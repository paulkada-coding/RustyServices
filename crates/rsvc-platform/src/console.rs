//! Opens the consoles of Windows, and its Settings.

use crate::error::problem;
use rsvc_core::source::Problem;
use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::{OsStrExt as _, OsStringExt as _},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, GetLastError, MAX_PATH},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Environment::GetCommandLineW,
            SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW},
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, PCWSTR, w},
};

const EVENT_VIEWER: &str = "eventvwr.msc";
const REGISTRY_EDITOR: &str = "regedit.exe";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Console {
    Services,
    TaskScheduler,
}

impl Console {
    fn file(self) -> &'static str {
        match self {
            Self::Services => "services.msc",
            Self::TaskScheduler => "taskschd.msc",
        }
    }
}

/// The console that a program asked Windows to open, if this app can take its place. `arguments` are the file and what follows.
///
/// `/s` only leaves out the first picture. Anything else, such as the name of another computer, means something that
/// this app does not do.
pub fn replaceable(arguments: &[OsString]) -> Option<Console> {
    replaceable_in(&system_directory().ok()?, arguments)
}

fn replaceable_in(system: &Path, arguments: &[OsString]) -> Option<Console> {
    let (file, options) = arguments.split_first()?;
    if options.iter().any(|option| !option.eq_ignore_ascii_case("/s")) {
        return None;
    }
    [Console::Services, Console::TaskScheduler]
        .into_iter()
        .find(|console| file.eq_ignore_ascii_case(system.join(console.file())))
}

/// Windows asks for administrator rights first if the user has them. Refusing is not an error.
///
/// It returns when that question is answered, so never call it from the UI thread. `mmc.exe` is started directly, instead
/// of opening the `.msc` file: the file could be associated to this app.
pub fn open(console: Console) -> Result<(), Problem> {
    let file = system_directory()?.join(console.file());
    start_mmc(&HSTRING::from(format!("\"{}\"", file.display())))
}

/// Gives to `mmc.exe` what this program was started with, exactly as it was written, without the first word: it is for us.
pub fn pass_on() -> Result<(), Problem> {
    // SAFETY: Windows gives a text that ends with a zero and lives as long as the program.
    let line = unsafe { GetCommandLineW().to_hstring() };
    start_mmc(&HSTRING::from(after_word(&after_word(&line.to_os_string())).as_os_str()))
}

/// What follows the first word, which can be in quotes.
fn after_word(line: &OsStr) -> OsString {
    let line: Vec<u16> = line.encode_wide().collect();
    let is_space = |letter: &u16| b" \t".map(u16::from).contains(letter);
    let mut in_quotes = false;
    let end = line.iter().position(|letter| {
        in_quotes ^= *letter == u16::from(b'"');
        !in_quotes && is_space(letter)
    });
    let rest = &line[end.unwrap_or(line.len())..];
    let start = rest.iter().position(|letter| !is_space(letter)).unwrap_or(rest.len());
    OsString::from_wide(&rest[start..])
}

/// Opens the Event Viewer. The same as [`open`]: this app never takes its place.
pub fn open_event_viewer() -> Result<(), Problem> {
    let file = system_directory()?.join(EVENT_VIEWER);
    start_mmc(&HSTRING::from(format!("\"{}\"", file.display())))
}

/// Opens Registry Editor from the Windows folder. As for [`open`], never from the UI thread.
pub fn open_registry_editor() -> Result<(), Problem> {
    let file = windows_directory()?.join(REGISTRY_EDITOR);
    execute(&HSTRING::from(file.as_path()), &HSTRING::new())
}

/// Opens the page of the startup apps. As for [`open`], never from the UI thread.
pub fn open_startup_settings() -> Result<(), Problem> {
    execute(&HSTRING::from("ms-settings:startupapps"), &HSTRING::new())
}

fn start_mmc(arguments: &HSTRING) -> Result<(), Problem> {
    execute(&HSTRING::from(system_directory()?.join("mmc.exe").as_path()), arguments)
}

fn execute(file: &HSTRING, arguments: &HSTRING) -> Result<(), Problem> {
    // SAFETY: the strings live until the end of the call, and COM is released only if it was obtained.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = ShellExecuteW(None, w!("open"), file, arguments, PCWSTR::null(), SW_SHOWNORMAL);
        let error = GetLastError();
        if com.is_ok() {
            CoUninitialize();
        }
        // Up to 32 it is an error; above, it has no meaning.
        if result.0 as usize > 32 || error == ERROR_CANCELLED { Ok(()) } else { Err(problem(error.0)) }
    }
}

fn system_directory() -> Result<PathBuf, Problem> {
    let mut buffer = [0u16; MAX_PATH as usize];
    // SAFETY: the buffer is valid, and its length is passed with it.
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    match buffer.get(..length) {
        Some(path) if length > 0 => Ok(OsString::from_wide(path).into()),
        _ => Err(problem(unsafe { GetLastError() }.0)),
    }
}

fn windows_directory() -> Result<PathBuf, Problem> {
    let mut buffer = [0u16; MAX_PATH as usize];
    // SAFETY: the buffer is valid, and its length is passed with it.
    let length = unsafe { GetWindowsDirectoryW(Some(&mut buffer)) } as usize;
    match buffer.get(..length) {
        Some(path) if length > 0 => Ok(OsString::from_wide(path).into()),
        _ => Err(problem(unsafe { GetLastError() }.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_consoles_exist() {
        let system = system_directory().unwrap();
        for file in ["mmc.exe", Console::Services.file(), Console::TaskScheduler.file(), EVENT_VIEWER] {
            assert!(system.join(file).is_file(), "{file}");
        }
        assert!(windows_directory().unwrap().join(REGISTRY_EDITOR).is_file(), "{REGISTRY_EDITOR}");
    }

    #[test]
    fn only_the_two_consoles_of_this_pc_are_replaced() {
        let console = |arguments: &[&str]| {
            let arguments: Vec<_> = arguments.iter().map(OsString::from).collect();
            replaceable_in(Path::new(r"C:\Windows\system32"), &arguments)
        };
        let (services, tasks) = (r"C:\Windows\system32\services.msc", r"C:\WINDOWS\System32\TaskSchd.msc");
        assert_eq!(console(&[services]), Some(Console::Services));
        assert_eq!(console(&[tasks]), Some(Console::TaskScheduler));
        assert_eq!(console(&[tasks, "/s"]), Some(Console::TaskScheduler), "as the Start menu does");
        for other in [
            &[][..],
            &["services.msc"],
            &[r"C:\Windows\system32\eventvwr.msc", "/s"],
            &[r"C:\Users\Ann\services.msc"],
            &[r"C:\Windows\SysWOW64\services.msc"],
            &[services, "/computer=SERVER"],
            &[services, "/s", "/a"],
        ] {
            assert_eq!(console(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_arguments_are_passed_on_as_they_were_written() {
        let rest = |line: &str| after_word(&after_word(line.as_ref())).into_string().unwrap();
        let file = r#""C:\Windows\system32\compmgmt.msc" /s  /computer="A B""#;
        assert_eq!(
            rest(&format!(r#""C:\Program Files\RustyServices\rsvc-launcher.exe" --consoles=both {file}"#)),
            file
        );
        assert_eq!(rest(&format!("rsvc-launcher.exe \t --consoles=both  {file}")), file);
        assert_eq!(rest(r#""C:\Program Files\a.exe" --consoles=both"#), "");
        assert_eq!(rest(""), "");
    }
}
