//! Reads and changes the services through the Service Control Manager.

#![allow(unsafe_code)] // it exists to call Windows directly

mod control;
mod english;

use rsvc_core::{
    model::{
        Dependency, Loadable, OnFailure, Recovery, RecoveryAction, ServiceConfig, ServiceName, ServiceState,
        ServiceStatus, ServiceTrigger, ServiceTriggerKind, StartType,
    },
    source::{Problem, ServiceSource, SourceError},
};
use rsvc_platform::error::{problem, source_error};
use windows::{
    Win32::{
        Foundation::{
            ERROR_MORE_DATA, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NEVER_STARTED,
            ERROR_SERVICE_SPECIFIC_ERROR,
        },
        System::{Services::*, Threading},
    },
    core::{Error, HSTRING, PCWSTR, PWSTR},
};

/// The documented maximum size of a configuration, in units of 8 bytes.
const CONFIG_SIZE: usize = 8192 / 8;

/// `SERVICE_USERSERVICE_INSTANCE`, which the `windows` crate does not have.
const USER_COPY: u32 = 0x80;

/// `SERVICE_USER_SERVICE`: Windows makes a copy of it for each user who signs in.
const USER_TEMPLATE: u32 = 0x40;

/// The services of this PC. Drivers are left out.
#[derive(Default)]
pub struct WindowsServices {
    manager: Option<Handle>,
    /// `u64` gives the alignment needed by the structures that Windows writes here.
    buffer: Vec<u64>,
    /// `None`: nobody asked for them.
    english: Option<english::Texts>,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and nobody else closes it.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

impl WindowsServices {
    /// It reads the English texts too, which only the app shows.
    pub fn with_english() -> Self {
        Self { english: Some(Default::default()), ..Default::default() }
    }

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
        let (kind, start_type, account, command, mut depends_on): (_, _, _, _, Vec<_>) = unsafe {
            let config = self.buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            QueryServiceConfigW(service.0, Some(config), (CONFIG_SIZE * 8) as u32, &mut needed)?;
            let config = &*config;
            (
                config.dwServiceType.0,
                config.dwStartType,
                text(config.lpServiceStartName),
                text(config.lpBinaryPathName),
                texts(config.lpDependencies).into_iter().map(dependency).collect(),
            )
        };
        if depends_on.is_empty() {
            depends_on = self.needs_of_template(manager, name)?;
        }
        // SAFETY: as above; the structure is the one documented for each level.
        let delayed = unsafe {
            self.query(&service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO)?
                .cast::<SERVICE_DELAYED_AUTO_START_INFO>()
                .read()
                .fDelayedAutostart
                .as_bool()
        };
        // SAFETY: as above; `pTriggers` points to `cTriggers` structures inside the buffer.
        let triggers = unsafe {
            let info = &*self.query(&service, SERVICE_CONFIG_TRIGGER_INFO)?.cast::<SERVICE_TRIGGER_INFO>();
            slice(info.pTriggers, info.cTriggers).iter().map(trigger).collect()
        };
        let recovery = self
            .query(&service, SERVICE_CONFIG_FAILURE_ACTIONS)
            // SAFETY: as above.
            .map(|info| unsafe { recovery(&*info.cast::<SERVICE_FAILURE_ACTIONSW>()) })
            .and_then(|mut recovery| {
                let info = self.query(&service, SERVICE_CONFIG_FAILURE_ACTIONS_FLAG)?;
                // SAFETY: as above.
                let info = unsafe { &*info.cast::<SERVICE_FAILURE_ACTIONS_FLAG>() };
                recovery.on_failure.on_errors = info.fFailureActionsOnNonCrashFailures.as_bool();
                Ok(recovery)
            })
            .map_err(source_error);
        let protected = self
            .query(&service, SERVICE_CONFIG_LAUNCH_PROTECTED)
            // SAFETY: as above.
            .map(|info| unsafe { (*info.cast::<SERVICE_LAUNCH_PROTECTED_INFO>()).dwLaunchProtected })
            .map(|level| level != SERVICE_LAUNCH_PROTECTED_NONE)
            .map_err(source_error);
        let template = user_copy(&name.0).filter(|_| kind & USER_COPY != 0).map(|(template, _)| template);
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
            triggers,
            account,
            command,
            depends_on,
            recovery: Loadable::from(recovery),
            protected: Loadable::from(protected),
            shares_process: kind & SERVICE_WIN32_SHARE_PROCESS.0 != 0,
            description: Loadable::from(description),
            english: self.english.as_mut().map(|texts| texts.of(name, template).into()).unwrap_or_default(),
        })
    }

    /// Windows does not say what the copies made for a user need: only their template has it. Among the services it names,
    /// those that have a copy for the same user stand for that copy. Empty if `name` is not such a copy.
    fn needs_of_template(
        &mut self,
        manager: SC_HANDLE,
        name: &ServiceName,
    ) -> Result<Vec<Dependency>, Error> {
        let Some((template, user)) = user_copy(&name.0) else { return Ok(Vec::new()) };
        // SAFETY: the name lives until the end of the call.
        let open = |name: &str| unsafe {
            OpenServiceW(manager, &HSTRING::from(name), SERVICE_QUERY_CONFIG).map(Handle)
        };
        let service = match open(template) {
            Ok(service) => service,
            // The name only looks like that of a copy.
            Err(error) if error.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut needed = 0;
        // SAFETY: `read_config` gave the buffer the declared size; the strings point inside it.
        let (kind, needs) = unsafe {
            let config = self.buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            QueryServiceConfigW(service.0, Some(config), (CONFIG_SIZE * 8) as u32, &mut needed)?;
            ((*config).dwServiceType.0, texts((*config).lpDependencies))
        };
        if kind & USER_TEMPLATE == 0 {
            return Ok(Vec::new());
        }
        let needs = needs.into_iter().map(|needed| {
            let copy = format!("{needed}_{user}");
            dependency(if open(&copy).is_ok() { copy } else { needed })
        });
        Ok(needs.collect())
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
        accepts_stop: process.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
        is_user_copy: process.dwServiceType.0 & USER_COPY != 0,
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

/// The texts of a list that ends with an empty one.
///
/// # Safety
/// `list` must be null or point to such a list.
unsafe fn texts(list: PWSTR) -> Vec<String> {
    let mut texts = Vec::new();
    let mut next = list;
    // SAFETY: each text ends with a zero and is followed by another one, until the empty one.
    unsafe {
        while !next.is_null() && *next.0 != 0 {
            let text = next.as_wide();
            texts.push(String::from_utf16_lossy(text));
            next = PWSTR(next.0.add(text.len() + 1));
        }
    }
    texts
}

/// # Safety
/// `first` must be null or point to `count` values, which must live as long as the result is used.
unsafe fn slice<'a, T>(first: *const T, count: u32) -> &'a [T] {
    if first.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(first, count as usize) } }
}

/// "AarSvc_ac749f" is the copy of "AarSvc" for the user "ac749f".
fn user_copy(name: &str) -> Option<(&str, &str)> {
    let (template, user) = name.rsplit_once('_')?;
    let is_number = !user.is_empty() && user.chars().all(|c| c.is_ascii_hexdigit());
    (is_number && !template.is_empty()).then_some((template, user))
}

fn dependency(name: String) -> Dependency {
    // Windows writes groups with a plus sign before their name.
    match name.strip_prefix('+') {
        Some(group) => Dependency::Group(group.into()),
        None => Dependency::Service(ServiceName(name.into())),
    }
}

fn trigger(trigger: &SERVICE_TRIGGER) -> ServiceTrigger {
    ServiceTrigger {
        kind: match trigger.dwTriggerType {
            SERVICE_TRIGGER_TYPE_DEVICE_INTERFACE_ARRIVAL => ServiceTriggerKind::Device,
            SERVICE_TRIGGER_TYPE_IP_ADDRESS_AVAILABILITY => ServiceTriggerKind::Network,
            SERVICE_TRIGGER_TYPE_DOMAIN_JOIN => ServiceTriggerKind::Domain,
            SERVICE_TRIGGER_TYPE_FIREWALL_PORT_EVENT => ServiceTriggerKind::Firewall,
            SERVICE_TRIGGER_TYPE_GROUP_POLICY => ServiceTriggerKind::GroupPolicy,
            SERVICE_TRIGGER_TYPE_NETWORK_ENDPOINT => ServiceTriggerKind::Request,
            SERVICE_TRIGGER_TYPE(SERVICE_TRIGGER_TYPE_CUSTOM_SYSTEM_STATE_CHANGE) => {
                ServiceTriggerKind::Signal
            }
            SERVICE_TRIGGER_TYPE_CUSTOM => ServiceTriggerKind::Event,
            _ => ServiceTriggerKind::Other,
        },
        starts: trigger.dwAction == SERVICE_TRIGGER_ACTION_SERVICE_START,
    }
}

/// # Safety
/// The pointers in `info` must be null or valid.
unsafe fn recovery(info: &SERVICE_FAILURE_ACTIONSW) -> Recovery {
    // SAFETY: guaranteed by the caller.
    let (actions, command) = unsafe { (slice(info.lpsaActions, info.cActions), text(info.lpCommand)) };
    let action = |action: &SC_ACTION| {
        let kind = match action.Type {
            SC_ACTION_NONE => RecoveryAction::Nothing,
            SC_ACTION_RESTART => RecoveryAction::Restart,
            SC_ACTION_OWN_RESTART => RecoveryAction::OwnRestart,
            SC_ACTION_REBOOT => RecoveryAction::RestartPc,
            SC_ACTION_RUN_COMMAND => RecoveryAction::RunCommand,
            _ => RecoveryAction::Unknown,
        };
        (kind, action.Delay)
    };
    let actions: Vec<_> = actions.iter().map(action).collect();
    // Without actions the time means nothing, and Windows forgets it.
    let forget_after =
        Some(info.dwResetPeriod).filter(|&time| time != Threading::INFINITE && !actions.is_empty());
    Recovery { on_failure: OnFailure { actions, forget_after, on_errors: false }, command }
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
        assert!(!config.account.is_empty() && config.shares_process);
        assert!(config.description.ready().is_some_and(|text| !text.is_empty()));

        let system = |name: &str| Dependency::Service(ServiceName(name.into()));
        assert!(config.depends_on.contains(&system("RpcEptMapper")), "{:?}", config.depends_on);
        assert!(config.recovery.ready().is_some());
        assert!(!rpc_accepts_stop(&mut source), "Windows cannot work without it");

        let services = source.list().unwrap();
        let configs: Vec<_> =
            services.iter().filter_map(|service| source.config(&service.name).ok()).collect();
        assert!(configs.iter().any(|config| config.triggers.iter().any(|trigger| trigger.starts)));
        assert!(configs.iter().any(|config| {
            config.recovery.ready().is_some_and(|recovery| !recovery.on_failure.actions.is_empty())
        }));
        let read = services.iter().filter(|service| source.config(&service.name).is_ok()).count();
        let known = configs.iter().filter(|config| config.protected.ready().is_some()).count();
        assert_eq!(known, configs.len(), "whether Windows protects them");
        assert!(services.iter().any(|service| service.accepts_stop));
        assert!(read * 10 > services.len() * 9, "only {read} of {} could be read", services.len());
    }

    fn rpc_accepts_stop(source: &mut WindowsServices) -> bool {
        source.list().unwrap().iter().any(|service| &*service.name.0 == "RpcSs" && service.accepts_stop)
    }

    #[test]
    fn a_service_that_does_not_exist() {
        let name = ServiceName("rsvc-no-such-service".into());
        assert_eq!(WindowsServices::default().config(&name), Err(SourceError::NotFound));
    }

    #[test]
    fn names_of_the_copies_for_a_user() {
        assert_eq!(user_copy("AarSvc_ac749f"), Some(("AarSvc", "ac749f")));
        for name in ["AarSvc", "AarSvc_", "_12", "Example_Updater", "brave-é_x"] {
            assert_eq!(user_copy(name), None, "{name}");
        }
    }

    /// Where nobody is signed in, there are no copies and nothing to check.
    #[test]
    fn copies_for_a_user_need_what_their_template_needs() {
        let mut source = WindowsServices::default();
        for service in source.list().unwrap() {
            if service.is_user_copy && service.name.0.starts_with("PimIndexMaintenanceSvc_") {
                let (_, user) = user_copy(&service.name.0).unwrap();
                let needed = Dependency::Service(ServiceName(format!("UnistoreSvc_{user}").into()));
                assert_eq!(source.config(&service.name).unwrap().depends_on, [needed]);
            }
        }
    }

    #[test]
    fn reasons_for_stopping() {
        assert_eq!(failure(0, 0), None);
        assert_eq!(failure(1077, 0), None);
        assert_eq!(failure(1066, 42).unwrap().code, 42);
        assert!(!failure(1053, 0).unwrap().message.is_empty());
    }
}
