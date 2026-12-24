//! Opens the consoles of Windows.

use crate::error::problem;
use rsvc_core::source::Problem;
use std::{os::windows::ffi::OsStringExt as _, path::PathBuf};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, GetLastError, MAX_PATH},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            SystemInformation::GetSystemDirectoryW,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, PCWSTR, w},
};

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

/// Windows asks for administrator rights first if the user has them. Refusing is not an error.
///
/// It returns when that question is answered, so never call it from the UI thread. `mmc.exe` is started directly, instead
/// of opening the `.msc` file: from M4 on, the file could be associated to this app.
pub fn open(console: Console) -> Result<(), Problem> {
    let system = system_directory()?;
    let program = HSTRING::from(system.join("mmc.exe").as_path());
    let argument = HSTRING::from(format!("\"{}\"", system.join(console.file()).display()));
    // SAFETY: the strings live until the end of the call, and COM is released only if it was obtained.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = ShellExecuteW(None, w!("open"), &program, &argument, PCWSTR::null(), SW_SHOWNORMAL);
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
        Some(path) if length > 0 => Ok(std::ffi::OsString::from_wide(path).into()),
        _ => Err(problem(unsafe { GetLastError() }.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_consoles_exist() {
        let system = system_directory().unwrap();
        for file in ["mmc.exe", Console::Services.file(), Console::TaskScheduler.file()] {
            assert!(system.join(file).is_file(), "{file}");
        }
    }
}
