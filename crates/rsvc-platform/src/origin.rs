//! Asks Windows what `rsvc_core::origin` needs to know.

use crate::{
    error::{problem, source_error},
    safety::{is_in, protected_folders},
    signature::Verifier,
};
use rsvc_core::{
    model::{Action, Origin, Provenance, ServiceName, TaskPath},
    origin::{self, Lookup, Root},
    source::{OriginSource, Problem, SourceError},
    startup::{FILE_NOT_FOUND, StartupPlace},
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
        Storage::FileSystem::GetDriveTypeW,
        System::{
            Environment::ExpandEnvironmentStringsW,
            Registry::{
                HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
                RegGetValueW,
            },
            SystemInformation::GetSystemWindowsDirectoryW,
            WindowsProgramming::DRIVE_REMOTE,
        },
    },
    core::HSTRING,
};

#[derive(Default)]
pub struct WindowsOrigins {
    verifier: Option<Verifier>,
    /// Many entries share their file. A file that changes is checked again.
    known: HashMap<String, (Version, Origin)>,
}

type Version = (Option<SystemTime>, u64);

impl OriginSource for WindowsOrigins {
    fn service(&mut self, name: &ServiceName, command: &str) -> Result<Provenance, SourceError> {
        origin::service(self, name, command)
    }

    fn task(&mut self, path: &TaskPath, actions: &[Action]) -> Result<Provenance, SourceError> {
        origin::task(self, path, actions)
    }

    fn startup(&mut self, place: StartupPlace, command: &str) -> Result<Provenance, SourceError> {
        origin::startup(self, place, command)
    }
}

impl Lookup for WindowsOrigins {
    fn expand(&self, text: &str) -> String {
        let source = HSTRING::from(text);
        let mut buffer = vec![0u16; 1024];
        loop {
            // SAFETY: the text and the buffer are valid until the end of the call.
            let length = unsafe { ExpandEnvironmentStringsW(&source, Some(&mut buffer)) } as usize;
            match length {
                0 => return text.into(),
                length if length <= buffer.len() => return String::from_utf16_lossy(&buffer[..length - 1]),
                length => buffer.resize(length, 0),
            }
        }
    }

    fn locate(&self, file: &str) -> Result<String, SourceError> {
        // A name alone could be in a folder where Windows looks and this app does not: it is not certainly missing.
        let is_complete = file.trim().trim_matches('"').as_bytes().get(1) == Some(&b':');
        let mut last = SourceError::Failed(Problem {
            code: if is_complete { FILE_NOT_FOUND } else { 0 },
            message: format!("The file does not exist: {file}.").into(),
        });
        for path in candidates(file, &windows_folder())
            .ok_or_else(|| failure(format!("The file is on the network, so it was not opened: {file}.")))?
        {
            // Asking is enough to contact another computer, if the drive is there.
            if is_remote(&path) {
                return Err(failure(format!("The file is on the network, so it was not opened: {file}.")));
            }
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_file() => {
                    // It removes `..`, which would otherwise hide the real folder.
                    let path = std::path::absolute(&path).unwrap_or(path);
                    return Ok(path.to_string_lossy().into_owned());
                }
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                    last = SourceError::Denied;
                }
                _ => {}
            }
        }
        Err(last)
    }

    fn signer(&mut self, path: &str) -> Result<Origin, SourceError> {
        let metadata = fs::metadata(path).map_err(|error| problem_of(error.raw_os_error()))?;
        let version = (metadata.modified().ok(), metadata.len());
        let key = path.to_lowercase();
        if let Some((known, origin)) = self.known.get(&key)
            && *known == version
        {
            return Ok(origin.clone());
        }
        let verifier = match self.verifier.take() {
            Some(verifier) => verifier,
            None => Verifier::new().map_err(source_error)?,
        };
        let signer = verifier.signer(Path::new(path));
        self.verifier = Some(verifier);
        let origin = match signer.map_err(source_error)? {
            Some(signer) => signer.origin(is_protected(&key)),
            None => Origin::Unsigned,
        };
        self.known.insert(key, (version, origin.clone()));
        Ok(origin)
    }

    fn registry(&self, root: Root, key: &str, value: &str) -> Result<Option<String>, SourceError> {
        let root = match root {
            Root::Machine => HKEY_LOCAL_MACHINE,
            Root::User => HKEY_CURRENT_USER,
        };
        let (key, value) = (HSTRING::from(key), HSTRING::from(value));
        let mut buffer = vec![0u16; 512];
        loop {
            let mut size = (buffer.len() * 2) as u32;
            // SAFETY: the buffer has the declared size, in bytes. Only texts are accepted.
            let result = unsafe {
                let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
                let data = Some(buffer.as_mut_ptr().cast());
                RegGetValueW(root, &key, &value, flags, None, data, Some(&mut size))
            };
            if result == ERROR_MORE_DATA {
                buffer.resize(size as usize / 2 + 1, 0);
                continue;
            }
            return match result {
                ERROR_SUCCESS => {
                    let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
                    let text = String::from_utf16_lossy(&buffer[..length]);
                    Ok(Some(text).filter(|text| !text.trim().is_empty()))
                }
                ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
                error => Err(source_error(error.to_hresult().into())),
            };
        }
    }
}

pub(crate) fn failure(message: String) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

pub(crate) fn problem_of(code: Option<i32>) -> SourceError {
    match code {
        Some(5) => SourceError::Denied,
        code => SourceError::Failed(problem(code.unwrap_or(0) as u32)),
    }
}

/// Asked to Windows, because any program can change the variables of its user.
pub(crate) fn windows_folder() -> String {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is valid until the end of the call.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut buffer)) } as usize;
    match buffer.get(..length) {
        Some(folder) if length > 0 => String::from_utf16_lossy(folder),
        _ => r"C:\Windows".into(),
    }
}

/// Where a file can be, in order. `None` if it is on another computer: opening it would identify the user to it.
fn candidates(file: &str, windows: &str) -> Option<Vec<PathBuf>> {
    let file = file.trim().trim_matches('"').replace('/', r"\");
    let file = file.strip_prefix(r"\??\").unwrap_or(&file);
    if file.starts_with(r"\\") {
        return None;
    }
    let lower = file.to_ascii_lowercase();
    let windows = Path::new(windows);
    let bases = if let Some(rest) = lower.strip_prefix(r"\systemroot\") {
        vec![windows.join(rest)]
    } else if file.as_bytes().get(1) == Some(&b':') {
        vec![PathBuf::from(file)]
    } else if file.starts_with('\\') || file.is_empty() {
        Vec::new()
    } else {
        // Joined as they are, these names cannot leave the drive: they have neither a drive nor a root.
        vec![windows.join("System32").join(file), windows.join(file)]
    };
    let has_extension = file.rsplit('\\').next().is_some_and(|name| name.contains('.'));
    let with_exe = |path: PathBuf| {
        let mut other = path.clone().into_os_string();
        other.push(".exe");
        if has_extension { vec![path] } else { vec![PathBuf::from(other), path] }
    };
    Some(bases.into_iter().flat_map(with_exe).collect())
}

fn is_remote(path: &Path) -> bool {
    let root: String = path.to_string_lossy().chars().take(2).chain(['\\']).collect();
    // SAFETY: the text is valid until the end of the call. It does not contact the drive.
    unsafe { GetDriveTypeW(&HSTRING::from(root)) == DRIVE_REMOTE }
}

/// Folders where Windows is, and where only administrators can write. `path` is in lower case.
fn is_protected(path: &str) -> bool {
    !is_in(path, &Path::new(&windows_folder()).join("Temp"))
        && protected_folders().iter().any(|folder| is_in(path, folder))
}

/// They only read, so they are safe on any PC.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_where_a_file_can_be() {
        let places = |file| {
            let places = candidates(file, r"C:\Windows")?;
            Some(places.iter().map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>())
        };
        assert_eq!(places(r"C:\a\b.exe").unwrap(), [r"C:\a\b.exe"]);
        assert_eq!(places(r"\??\C:\a\b.exe").unwrap(), [r"C:\a\b.exe"]);
        assert_eq!(places(r"\SystemRoot\System32\a.exe").unwrap(), [r"C:\Windows\system32\a.exe"]);
        assert_eq!(places("a.dll").unwrap(), [r"C:\Windows\System32\a.dll", r"C:\Windows\a.dll"]);
        assert_eq!(places(r"C:\a\b").unwrap(), [r"C:\a\b.exe", r"C:\a\b"]);
        assert!(places("").unwrap().is_empty());
        for network in [r"\\server\a.exe", "//server/a.exe", r"\\?\UNC\server\a.exe", r"\??\\\server\a.exe"] {
            assert_eq!(places(network), None, "{network}");
        }
    }

    #[test]
    fn protected_folders() {
        let windows = windows_folder().to_lowercase();
        assert!(is_protected(&format!(r"{windows}\system32\a.dll")));
        assert!(!is_protected(&format!(r"{windows}\temp\a.dll")));
        assert!(!is_protected(&format!(r"{windows}2\a.dll")));
        assert!(!is_protected(r"c:\users\public\a.dll"));
    }

    #[test]
    fn real_entries() {
        let mut origins = WindowsOrigins::default();
        let command = r"%SystemRoot%\system32\svchost.exe -k netsvcs -p";
        let found = origins.service(&ServiceName("Schedule".into()), command).unwrap();
        assert_eq!(found.origin, Origin::Windows);
        assert!(found.file.to_lowercase().ends_with("schedsvc.dll"), "{}", found.file);
        assert_eq!(origins.registry(Root::Machine, r"SOFTWARE\rsvc-no-such-key", "").unwrap(), None);
        let missing = |file: &str| match origins.locate(file) {
            Err(SourceError::Failed(problem)) => problem.code == FILE_NOT_FOUND,
            _ => false,
        };
        assert!(missing(r"C:\rsvc-no-such-folder\a.exe"));
        assert!(!missing("rsvc-no-such-program.exe"), "it could be elsewhere");
        let hidden = Path::new(&windows_folder()).join(r"System32\..\System32\cmd.exe");
        assert!(!origins.locate(&hidden.to_string_lossy()).unwrap().contains(".."));
    }
}
