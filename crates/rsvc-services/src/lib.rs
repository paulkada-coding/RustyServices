//! Reads the services through the Service Control Manager.

#![allow(unsafe_code)] // it exists to call Windows directly

use rsvc_core::{
    model::{Loadable, ServiceConfig, ServiceName, ServiceState, ServiceStatus, StartType},
    source::{Problem, ServiceSource, SourceError},
};
use rsvc_platform::error::{problem, source_error};
use windows::{
    Win32::{
        Foundation::{ERROR_MORE_DATA, ERROR_SERVICE_NEVER_STARTED, ERROR_SERVICE_SPECIFIC_ERROR},
        System::Services::*,
    },
    core::{Error, HSTRING, PCWSTR, PWSTR},
};

/// The documented maximum size of a configuration, in units of 8 bytes.
const CONFIG_SIZE: usize = 8192 / 8;

/// The services of this PC. Drivers are left out.
#[derive(Default)]
pub struct WindowsServices {
    manager: Option<Handle>,
    /// `u64` gives the alignment needed by the structures that Windows writes here.
    buffer: Vec<u64>,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and nobody else closes it.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

impl WindowsServices {
    fn manager(&mut self) -> Result<SC_HANDLE, Error> {
        if let Some(manager) = &self.manager {
            return Ok(manager.0);
        }
        let access = SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE;
        // SAFETY: null names mean this PC and its normal database.
        let manager = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access)? };
        self.manager = Some(Handle(manager));
        Ok(manager)
    }

    fn read_list(&mut self) -> Result<Vec<ServiceStatus>, Error> {
        let manager = self.manager()?;
        let (mut needed, mut count) = (0, 0);
        loop {
            // SAFETY: the buffer is valid and its size is passed with it.
            let result = unsafe {
                EnumServicesStatusExW(
                    manager,
                    SC_ENUM_PROCESS_INFO,
                    SERVICE_WIN32,
                    SERVICE_STATE_ALL,
                    Some(bytes(&mut self.buffer)),
                    &mut needed,
                    &mut count,
                    None,
                    PCWSTR::null(),
                )
            };
            match result {
                Ok(()) => break,
                // The number of services can grow between two calls, so this can happen more than once.
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => {
                    self.buffer.resize(self.buffer.len() + needed as usize / 8 + 256, 0);
                }
                Err(error) => return Err(error),
            }
        }
        // SAFETY: Windows filled the buffer with `count` structures, and the strings they point to are inside the
        // same buffer, which does not change until the end of the function.
        let entries = unsafe {
            std::slice::from_raw_parts(
                self.buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        Ok(entries.iter().map(status).collect())
    }

    fn read_config(&mut self, name: &ServiceName) -> Result<ServiceConfig, Error> {
        let manager = self.manager()?;
        // SAFETY: the name lives until the end of the call.
        let service =
            Handle(unsafe { OpenServiceW(manager, &HSTRING::from(&*name.0), SERVICE_QUERY_CONFIG)? });
        if self.buffer.len() < CONFIG_SIZE {
            self.buffer.resize(CONFIG_SIZE, 0);
        }
        let mut needed = 0;
        // SAFETY: the buffer has the declared size; the strings point inside it and are copied before it is reused.
        let (start_type, account, command) = unsafe {
            let config = self.buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            QueryServiceConfigW(service.0, Some(config), (CONFIG_SIZE * 8) as u32, &mut needed)?;
            let config = &*config;
            (config.dwStartType, text(config.lpServiceStartName), text(config.lpBinaryPathName))
        };
        // SAFETY: as above; the structure is the one documented for each level.
        let delayed = unsafe {
            self.query(&service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO)?
                .cast::<SERVICE_DELAYED_AUTO_START_INFO>()
                .read()
                .fDelayedAutostart
                .as_bool()
        };
        // SAFETY: as above; `pTriggers` points to `cTriggers` structures inside the buffer.
        let trigger_start = unsafe {
            let info = &*self.query(&service, SERVICE_CONFIG_TRIGGER_INFO)?.cast::<SERVICE_TRIGGER_INFO>();
            info.cTriggers > 0
                && !info.pTriggers.is_null()
                && std::slice::from_raw_parts(info.pTriggers, info.cTriggers as usize)
                    .iter()
                    .any(|trigger| trigger.dwAction == SERVICE_TRIGGER_ACTION_SERVICE_START)
        };
        let description = self
            .query(&service, SERVICE_CONFIG_DESCRIPTION)
            // SAFETY: as above.
            .map(|info| unsafe { text((*info.cast::<SERVICE_DESCRIPTIONW>()).lpDescription) })
            .map_err(source_error);
        Ok(ServiceConfig {
            start_type: match start_type {
                SERVICE_BOOT_START => StartType::Boot,
                SERVICE_SYSTEM_START => StartType::System,
                SERVICE_AUTO_START if delayed => StartType::AutomaticDelayed,
                SERVICE_AUTO_START => StartType::Automatic,
                SERVICE_DEMAND_START => StartType::Manual,
                SERVICE_DISABLED => StartType::Disabled,
                _ => StartType::Unknown,
            },
            trigger_start,
            account,
            command,
            description: Loadable::from(description),
        })
    }

    /// The result points into the buffer, and is valid until the next call.
    fn query(&mut self, service: &Handle, level: SERVICE_CONFIG) -> Result<*const u64, Error> {
        self.buffer.fill(0);
        let mut needed = 0;
        let size = CONFIG_SIZE;
        // SAFETY: the buffer has at least the declared size.
        unsafe {
            QueryServiceConfig2W(service.0, level, Some(bytes(&mut self.buffer[..size])), &mut needed)?
        };
        Ok(self.buffer.as_ptr())
    }
}

impl ServiceSource for WindowsServices {
    fn list(&mut self) -> Result<Vec<ServiceStatus>, SourceError> {
        self.read_list().map_err(|error| {
            self.manager = None; // the next call connects again
            source_error(error)
        })
    }

    fn config(&mut self, name: &ServiceName) -> Result<ServiceConfig, SourceError> {
        self.read_config(name).map_err(source_error)
    }
}

fn status(entry: &ENUM_SERVICE_STATUS_PROCESSW) -> ServiceStatus {
    let process = &entry.ServiceStatusProcess;
    let state = match process.dwCurrentState {
        SERVICE_RUNNING => ServiceState::Running,
        SERVICE_START_PENDING | SERVICE_CONTINUE_PENDING => ServiceState::Starting,
        SERVICE_STOP_PENDING => ServiceState::Stopping,
        SERVICE_PAUSED | SERVICE_PAUSE_PENDING => ServiceState::Paused,
        SERVICE_STOPPED => ServiceState::Stopped,
        _ => ServiceState::Unknown,
    };
    // SAFETY: Windows wrote both strings.
    let (name, display_name) = unsafe { (text(entry.lpServiceName), text(entry.lpDisplayName)) };
    ServiceStatus {
        display_name: if display_name.is_empty() { name.as_str().into() } else { display_name.into() },
        name: ServiceName(name.into()),
        state,
        pid: (process.dwProcessId != 0).then_some(process.dwProcessId),
        failure: (state == ServiceState::Stopped)
            .then(|| failure(process.dwWin32ExitCode, process.dwServiceSpecificExitCode))
            .flatten(),
    }
}

/// Why a stopped service stopped, if it was an error. "Never started since the PC was switched on" is not one.
fn failure(code: u32, specific: u32) -> Option<Problem> {
    if code == 0 || code == ERROR_SERVICE_NEVER_STARTED.0 {
        None
    } else if code == ERROR_SERVICE_SPECIFIC_ERROR.0 {
        // The number was chosen by the service: Windows' explanation of it would mislead.
        Some(Problem { code: specific, message: "The service reported".into() })
    } else {
        Some(problem(code))
    }
}

/// # Safety
/// `text` must be null or point to a text that ends with a zero.
unsafe fn text(text: PWSTR) -> String {
    if text.is_null() { String::new() } else { String::from_utf16_lossy(unsafe { text.as_wide() }) }
}

fn bytes(buffer: &mut [u64]) -> &mut [u8] {
    // SAFETY: same memory, and u8 has no alignment or validity requirement.
    unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), buffer.len() * 8) }
}

/// They only read, so they are safe on any PC.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_services_can_be_listed() {
        let mut source = WindowsServices::default();
        let services = source.list().unwrap();
        assert!(services.len() > 50, "{} services", services.len());
        let rpc = services.iter().find(|service| &*service.name.0 == "RpcSs").expect("always present");
        assert_eq!(rpc.state, ServiceState::Running);
        assert!(rpc.pid.is_some() && rpc.failure.is_none() && !rpc.display_name.is_empty());
        assert_eq!(source.list().unwrap().len(), services.len(), "the buffer can be reused");
    }

    #[test]
    fn the_real_configurations_can_be_read() {
        let mut source = WindowsServices::default();
        let config = source.config(&ServiceName("RpcSs".into())).unwrap();
        assert_eq!(config.start_type, StartType::Automatic);
        assert!(config.command.to_lowercase().contains("svchost.exe"), "{}", config.command);
        assert!(!config.account.is_empty());
        assert!(config.description.ready().is_some_and(|text| !text.is_empty()));

        let services = source.list().unwrap();
        let read = services.iter().filter(|service| source.config(&service.name).is_ok()).count();
        assert!(read * 10 > services.len() * 9, "only {read} of {} could be read", services.len());
    }

    #[test]
    fn a_service_that_does_not_exist() {
        let name = ServiceName("rsvc-no-such-service".into());
        assert_eq!(WindowsServices::default().config(&name), Err(SourceError::NotFound));
    }

    #[test]
    fn reasons_for_stopping() {
        assert_eq!(failure(0, 0), None);
        assert_eq!(failure(1077, 0), None);
        assert_eq!(failure(1066, 42).unwrap().code, 42);
        assert!(!failure(1053, 0).unwrap().message.is_empty());
    }
}
