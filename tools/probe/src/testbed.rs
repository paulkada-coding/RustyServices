//! A service made only to be started, stopped and changed by the tests in the virtual machine. It does nothing.

use std::sync::{
    Mutex, OnceLock,
    mpsc::{Sender, channel},
};
use std::time::Duration;
use windows::{
    Win32::{
        Foundation::{
            ERROR_CALL_NOT_IMPLEMENTED, ERROR_FILE_NOT_FOUND, ERROR_INVALID_DATA,
            ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR,
        },
        System::Services::*,
    },
    core::{Result, w},
};

/// Longer than `rsvc-helper` waits.
const SLOW_STOP: Duration = Duration::from_secs(75);

/// `normal`, `slow` (to stop) or `fails` (to start). The others are for `tools/vm/events.ps1`: `silent` never answers Windows, and `error`,
/// `own` and `crash` stop by themselves after a second, with an error of Windows, with one of their own, or badly.
static BEHAVIOR: OnceLock<String> = OnceLock::new();
static STOP: Mutex<Option<Sender<()>>> = Mutex::new(None);

/// Called by Windows, which starts this program as a service.
pub fn run(behavior: String) -> Result<()> {
    if behavior == "silent" {
        std::thread::sleep(Duration::from_secs(120));
        return Ok(());
    }
    let _ = BEHAVIOR.set(behavior);
    // The name does not count for a service with a process of its own.
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: windows::core::PWSTR(w!("").as_ptr().cast_mut()),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: the table ends with an empty entry and lives until the end of the call.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
}

unsafe extern "system" fn service_main(_: u32, _: *mut windows::core::PWSTR) {
    let behavior = BEHAVIOR.get().map(String::as_str);
    let (sender, stop) = channel();
    *STOP.lock().unwrap() = Some(sender);
    // SAFETY: the function stays valid for the whole life of the program.
    let Ok(handle) = (unsafe { RegisterServiceCtrlHandlerExW(w!(""), Some(on_control), None) }) else {
        return;
    };
    let report = |state: SERVICE_STATUS_CURRENT_STATE, error: u32, wait: Duration| {
        let accepted = if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP } else { 0 };
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: accepted,
            dwWin32ExitCode: error,
            // Read only with ERROR_SERVICE_SPECIFIC_ERROR.
            dwServiceSpecificExitCode: 42,
            dwWaitHint: wait.as_millis() as u32,
            ..Default::default()
        };
        // SAFETY: the structure lives until the end of the call.
        let _ = unsafe { SetServiceStatus(handle, &status) };
    };
    if behavior == Some("fails") {
        return report(SERVICE_STOPPED, ERROR_FILE_NOT_FOUND.0, Duration::ZERO);
    }
    report(SERVICE_RUNNING, NO_ERROR.0, Duration::ZERO);
    if let Some(end @ ("error" | "own" | "crash")) = behavior {
        std::thread::sleep(Duration::from_secs(1));
        match end {
            "error" => return report(SERVICE_STOPPED, ERROR_INVALID_DATA.0, Duration::ZERO),
            "own" => return report(SERVICE_STOPPED, ERROR_SERVICE_SPECIFIC_ERROR.0, Duration::ZERO),
            _ => crash(),
        }
    }
    let _ = stop.recv();
    if behavior == Some("slow") {
        report(SERVICE_STOP_PENDING, NO_ERROR.0, SLOW_STOP * 2);
        std::thread::sleep(SLOW_STOP);
    }
    report(SERVICE_STOPPED, NO_ERROR.0, Duration::ZERO);
}

/// Writes where nobody can, as a program with a defect.
pub fn crash() {
    // SAFETY: none. Windows ends the program here, and this is what it is for.
    unsafe { std::ptr::without_provenance_mut::<u8>(8).write_volatile(1) };
}

unsafe extern "system" fn on_control(
    control: u32,
    _: u32,
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP => {
            if let Some(stop) = &*STOP.lock().unwrap() {
                let _ = stop.send(());
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}
