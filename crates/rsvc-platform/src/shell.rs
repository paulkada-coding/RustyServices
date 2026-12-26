//! What only the shell of Windows knows: where its folders are, and what its shortcuts say.

use crate::error::{problem, source_error};
use rsvc_core::source::{Problem, SourceError};
use std::{
    marker::PhantomData,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::GetLastError,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance,
            CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
        },
        UI::Shell::{
            FOLDERID_CommonStartup, FOLDERID_Startup, ILCreateFromPathW, ILFree, IShellLinkW,
            KF_FLAG_DEFAULT, SHGetKnownFolderPath, SHOpenFolderAndSelectItems, SLGP_RAWPATH, ShellLink,
        },
    },
    core::{HSTRING, Interface as _, Result},
};

/// The folder whose files start at sign-in: that of the user, or the one of the PC, for everyone.
pub fn startup_folder(for_everyone: bool) -> std::result::Result<PathBuf, SourceError> {
    let folder = if for_everyone { FOLDERID_CommonStartup } else { FOLDERID_Startup };
    // SAFETY: Windows gives a text that ends with a zero, and it is released once, after copying it.
    let path = unsafe {
        let path = SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None).map_err(source_error)?;
        let text = path.to_hstring();
        CoTaskMemFree(Some(path.0.cast()));
        text.to_os_string()
    };
    Ok(path.into())
}

/// Use of COM by the current thread: this type cannot move to another.
struct Com(PhantomData<*const ()>);

impl Com {
    fn new(kind: COINIT) -> Result<Self> {
        // SAFETY: paired with the call in `drop`, in the same thread.
        unsafe { CoInitializeEx(None, kind).ok()? };
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: see `new`.
        unsafe { CoUninitialize() };
    }
}

/// Opens the folder of a file, with the file selected. Never from the UI thread, because it can wait for the window.
pub fn show_in_folder(file: &str) -> std::result::Result<(), Problem> {
    let com = |error: windows::core::Error| Problem::from(source_error(error));
    let _com = Com::new(COINIT_APARTMENTTHREADED).map_err(com)?;
    // SAFETY: the list is released once, after its last use.
    unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(file));
        if item.is_null() {
            return Err(problem(GetLastError().0));
        }
        let result = SHOpenFolderAndSelectItems(item, None, 0);
        ILFree(Some(item));
        result.map_err(com)
    }
}

/// As they are written: with their variables, such as `%ProgramFiles%`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// Empty when the shortcut is not to a file.
    pub target: String,
    pub arguments: String,
}

/// Reads the shortcuts. It must stay in the thread that uses it.
pub struct Shortcuts {
    _com: Com,
}

impl Shortcuts {
    pub fn new() -> std::result::Result<Self, SourceError> {
        Ok(Self { _com: Com::new(COINIT_MULTITHREADED).map_err(source_error)? })
    }

    /// Only reads the file. `Resolve` is not called: it would look for a target that is missing, also on the network.
    pub fn read(&self, path: &Path) -> std::result::Result<Shortcut, SourceError> {
        let read = || -> Result<Shortcut> {
            // SAFETY: COM is in use as long as `self` lives, and the buffers are valid until the end of the calls, which
            // are told their length.
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.cast::<IPersistFile>()?.Load(&HSTRING::from(path), STGM_READ)?;
                let (mut target, mut arguments) = (vec![0; 1024], vec![0; 4096]);
                link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
                link.GetArguments(&mut arguments)?;
                Ok(Shortcut { target: text(&target), arguments: text(&arguments) })
            }
        };
        read().map_err(source_error)
    }
}

fn text(buffer: &[u16]) -> String {
    let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_ends_at_the_first_zero() {
        assert_eq!(text(&[65, 66, 0, 67]), "AB");
        assert_eq!(text(&[65, 66]), "AB");
        assert_eq!(text(&[]), "");
    }

    /// They only read, so they are safe on any PC.
    #[test]
    fn the_folders_are_two() {
        let (user, everyone) = (startup_folder(false).unwrap(), startup_folder(true).unwrap());
        assert!(user.is_absolute() && everyone.is_absolute() && user != everyone);
    }

    #[test]
    fn a_missing_shortcut_is_an_error() {
        let missing = std::env::temp_dir().join("rsvc-no-such-shortcut.lnk");
        assert!(Shortcuts::new().unwrap().read(&missing).is_err());
    }
}
