//! The only calls that change a service. They work only with administrator rights, so only for `rsvc-helper`: for
//! everybody else Windows denies the access.

use crate::{Handle, WindowsServices, slice, text};
use rsvc_core::{
    account::{self, AccountKind},
    model::{OnFailure, RecoveryAction, ServiceName, StartType},
    source::{ServiceControl, SourceError},
    words,
};
use rsvc_platform::{
    approval::{self, ServiceUser},
    error::source_error,
    privilege,
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE,
        },
        System::{Services::*, Threading::INFINITE},
    },
    core::{Error, HSTRING, PCWSTR, PWSTR},
};

impl WindowsServices {
    fn open(&mut self, name: &ServiceName, access: u32) -> Result<Handle, Error> {
        let manager = self.manager()?;
        // SAFETY: the name lives until the end of the call.
        unsafe { OpenServiceW(manager, &HSTRING::from(&*name.0), access).map(Handle) }
    }

    fn read_running_dependents(&mut self, name: &ServiceName) -> Result<Vec<String>, Error> {
        let service = self.open(name, SERVICE_ENUMERATE_DEPENDENTS)?;
        let (mut needed, mut count) = (0, 0);
        loop {
            let size = (self.buffer.len() * 8) as u32;
            let entries = self.buffer.as_mut_ptr().cast::<ENUM_SERVICE_STATUSW>();
            // SAFETY: the buffer has the declared size.
            let result = unsafe {
                EnumDependentServicesW(
                    service.0,
                    SERVICE_ACTIVE,
                    Some(entries),
                    size,
                    &mut needed,
                    &mut count,
                )
            };
            match result {
                // SAFETY: Windows wrote `count` structures, whose strings are in the same buffer.
                Ok(()) => unsafe {
                    return Ok(slice(entries, count).iter().map(|entry| text(entry.lpServiceName)).collect());
                },
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => {
                    self.buffer.resize(self.buffer.len() + needed as usize / 8 + 256, 0);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn write_start_type(&mut self, name: &ServiceName, to: StartType) -> Result<(), Error> {
        let (start_type, delayed) = match to {
            StartType::Automatic => (SERVICE_AUTO_START, false),
            StartType::AutomaticDelayed => (SERVICE_AUTO_START, true),
            StartType::Manual => (SERVICE_DEMAND_START, false),
            StartType::Disabled => (SERVICE_DISABLED, false),
            StartType::Boot | StartType::System | StartType::Unknown => {
                return Err(ERROR_INVALID_PARAMETER.into());
            }
        };
        let was_delayed = self.read_config(name)?.start_type == StartType::AutomaticDelayed;
        let service = self.open(name, SERVICE_CHANGE_CONFIG)?;
        let set_delayed = |delayed: bool| {
            let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: delayed.into() };
            let info: *const SERVICE_DELAYED_AUTO_START_INFO = &info;
            // SAFETY: the structure lives until the end of the call, and is the one documented for this level.
            unsafe {
                ChangeServiceConfig2W(service.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(info.cast()))
            }
        };
        // The delay belongs to automatic services: it is removed before leaving that type.
        if was_delayed && !delayed {
            set_delayed(false)?;
        }
        let same = PCWSTR::null();
        // SAFETY: null values mean "leave it as it is".
        unsafe {
            ChangeServiceConfigW(
                service.0,
                ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                start_type,
                SERVICE_ERROR(SERVICE_NO_CHANGE),
                same,
                same,
                None,
                same,
                same,
                same,
                same,
            )?;
        }
        if delayed { set_delayed(true) } else { Ok(()) }
    }

    fn write_on_failure(&mut self, name: &ServiceName, to: &OnFailure) -> Result<(), Error> {
        let mut access = SERVICE_CHANGE_CONFIG;
        let mut actions = Vec::new();
        for &(action, delay) in &to.actions {
            let kind = match action {
                RecoveryAction::Nothing => SC_ACTION_NONE,
                RecoveryAction::Restart => SC_ACTION_RESTART,
                RecoveryAction::OwnRestart => SC_ACTION_OWN_RESTART,
                RecoveryAction::RestartPc => SC_ACTION_REBOOT,
                RecoveryAction::RunCommand => SC_ACTION_RUN_COMMAND,
                RecoveryAction::Unknown => return Err(ERROR_INVALID_PARAMETER.into()),
            };
            // Windows asks for the right to do what the service will do.
            match action {
                RecoveryAction::Restart | RecoveryAction::OwnRestart => access |= SERVICE_START,
                RecoveryAction::RestartPc => privilege::allow_shutdown()?,
                _ => {}
            }
            actions.push(SC_ACTION { Type: kind, Delay: delay });
        }
        let count = actions.len() as u32;
        // Without actions there still has to be a list, or Windows would leave everything as it is.
        actions.push(SC_ACTION::default());
        let info = SERVICE_FAILURE_ACTIONSW {
            dwResetPeriod: to.forget_after.unwrap_or(INFINITE),
            // Null: the message and the command stay as they are.
            lpRebootMsg: PWSTR::null(),
            lpCommand: PWSTR::null(),
            cActions: count,
            lpsaActions: actions.as_mut_ptr(),
        };
        let flag = SERVICE_FAILURE_ACTIONS_FLAG { fFailureActionsOnNonCrashFailures: to.on_errors.into() };
        let service = self.open(name, access)?;
        let (info, flag): (*const _, *const _) = (&info, &flag);
        // SAFETY: the structures are those documented for each level; they and the list live until the end of the calls.
        unsafe {
            ChangeServiceConfig2W(service.0, SERVICE_CONFIG_FAILURE_ACTIONS, Some(info.cast()))?;
            ChangeServiceConfig2W(service.0, SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, Some(flag.cast()))
        }
    }
}

impl WindowsServices {
    fn write_account(&mut self, name: &ServiceName, to: &str) -> Result<bool, Error> {
        let kind = AccountKind::of(to, name).ok_or(ERROR_INVALID_PARAMETER)?;
        let command = self.read_config(name)?.command;
        // Before asking anything: there may be no right to do it.
        let service = self.open(name, SERVICE_CHANGE_CONFIG)?;
        let what =
            format!("Service: {}\nProgram: {command}\nNew account: {}", name.0, words::account(to, name));
        let has_password = account::needs_password(to, name);
        let user = if kind == AccountKind::User {
            let message = if has_password {
                format!("{what}\n\nWrite the password of this account, not the PIN.")
            } else {
                format!("{what}\n\nChange the account?")
            };
            let Some(user) = approval::service_user(to, has_password, &message)? else { return Ok(false) };
            user
        } else {
            let power = match kind {
                AccountKind::System => "\n\nThis program will be able to do anything on this PC.",
                _ => "",
            };
            if !approval::confirm(&format!("{what}{power}\n\nChange the account?")) {
                return Ok(false);
            }
            ServiceUser::default()
        };
        let empty = HSTRING::new();
        let password = match (&user.password, kind) {
            (Some(password), _) => password.as_ptr(),
            // Without a password, or managed by a domain or by Windows.
            (None, AccountKind::User | AccountKind::Own) => PCWSTR::null(),
            (None, _) => PCWSTR(empty.as_ptr()),
        };
        let same = PCWSTR::null();
        // SAFETY: null values mean "leave it as it is"; the texts live until the end of the call.
        let result = unsafe {
            ChangeServiceConfigW(
                service.0,
                ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                SERVICE_START_TYPE(SERVICE_NO_CHANGE),
                SERVICE_ERROR(SERVICE_NO_CHANGE),
                same,
                same,
                None,
                same,
                &HSTRING::from(to),
                password,
                same,
            )
        };
        if result.is_err() {
            user.take_back();
        }
        result.map(|()| true)
    }
}

impl ServiceControl for WindowsServices {
    fn running_dependents(&mut self, name: &ServiceName) -> Result<Vec<String>, SourceError> {
        self.read_running_dependents(name).map_err(source_error)
    }

    fn start(&mut self, name: &ServiceName) -> Result<(), SourceError> {
        let service = self.open(name, SERVICE_START).map_err(source_error)?;
        // SAFETY: the handle is open.
        match unsafe { StartServiceW(service.0, None) } {
            Err(error) if error.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => {
                Err(source_error(error))
            }
            _ => Ok(()),
        }
    }

    fn stop(&mut self, name: &ServiceName) -> Result<(), SourceError> {
        let service = self.open(name, SERVICE_STOP).map_err(source_error)?;
        let mut status = SERVICE_STATUS::default();
        // SAFETY: the handle is open and the structure is valid.
        match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } {
            Err(error) if error.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult() => Err(source_error(error)),
            _ => Ok(()),
        }
    }

    fn set_start_type(&mut self, name: &ServiceName, to: StartType) -> Result<(), SourceError> {
        self.write_start_type(name, to).map_err(source_error)
    }

    fn set_account(&mut self, name: &ServiceName, to: &str) -> Result<bool, SourceError> {
        self.write_account(name, to).map_err(source_error)
    }

    fn set_on_failure(&mut self, name: &ServiceName, to: &OnFailure) -> Result<(), SourceError> {
        self.write_on_failure(name, to).map_err(source_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The only name for which it is safe to call these on a real PC. The rest is tested in a virtual machine.
    #[test]
    fn a_service_that_does_not_exist() {
        let name = ServiceName("rsvc-no-such-service".into());
        let mut source = WindowsServices::default();
        assert_eq!(source.start(&name), Err(SourceError::NotFound));
        assert_eq!(source.stop(&name), Err(SourceError::NotFound));
        assert_eq!(source.set_start_type(&name, StartType::Manual), Err(SourceError::NotFound));
        assert_eq!(source.set_on_failure(&name, &OnFailure::default()), Err(SourceError::NotFound));
        assert_eq!(source.set_account(&name, "LocalSystem"), Err(SourceError::NotFound));
        assert_eq!(source.running_dependents(&name), Err(SourceError::NotFound));
    }

    /// It only reads.
    #[test]
    fn running_dependents_of_a_real_service() {
        let name = ServiceName("CryptSvc".into());
        let mut source = WindowsServices::default();
        source.running_dependents(&name).unwrap();
    }
}
