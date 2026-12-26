//! Errors of Windows in the form used by the rest of the app.

use rsvc_core::source::{Problem, SourceError};
use std::sync::Arc;
use windows::{
    Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SERVICE_DOES_NOT_EXIST,
        WIN32_ERROR,
    },
    core::{Error, HRESULT},
};

/// Windows' own words for a code, in the language of the system. Empty if it has none.
pub fn message(code: u32) -> Arc<str> {
    let code = if code <= 0xFFFF { WIN32_ERROR(code).to_hresult() } else { HRESULT(code as i32) };
    Error::from_hresult(code).message().trim().into()
}

pub fn problem(code: u32) -> Problem {
    Problem { code, message: message(code) }
}

pub fn source_error(error: Error) -> SourceError {
    let code = error.code();
    if code == ERROR_ACCESS_DENIED.to_hresult() {
        return SourceError::Denied;
    }
    if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SERVICE_DOES_NOT_EXIST]
        .iter()
        .any(|missing| code == missing.to_hresult())
    {
        return SourceError::NotFound;
    }
    // 0x8007xxxx wraps a plain Windows error, which is easier to recognize and to search as a small number.
    let code = code.0 as u32;
    let code = if code >> 16 == 0x8007 { code & 0xFFFF } else { code };
    SourceError::Failed(problem(code))
}

/// The same for the errors of the standard library.
pub fn file_error(error: &std::io::Error) -> SourceError {
    match error.raw_os_error() {
        Some(code) => source_error(WIN32_ERROR(code as u32).to_hresult().into()),
        None => SourceError::Failed(Problem { code: 0, message: error.to_string().into() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_of_files() {
        let error = |code| file_error(&std::io::Error::from_raw_os_error(code));
        assert_eq!(
            (error(5), error(2), error(3)),
            (SourceError::Denied, SourceError::NotFound, SourceError::NotFound)
        );
        let SourceError::Failed(ours) = file_error(&std::io::Error::other("no")) else { panic!() };
        assert_eq!((ours.code, &*ours.message), (0, "no"));
    }

    #[test]
    fn known_errors() {
        let error = |code: u32| source_error(Error::from_hresult(HRESULT(code as i32)));
        assert_eq!(error(0x8007_0005), SourceError::Denied);
        assert_eq!(error(0x8007_0002), SourceError::NotFound);
        assert_eq!(error(0x8007_0424), SourceError::NotFound);
        let SourceError::Failed(busy) = error(0x8007_0020) else { panic!() };
        assert_eq!(busy.code, 32);
        assert!(!busy.message.is_empty());
        let SourceError::Failed(other) = error(0x8004_1326) else { panic!() };
        assert_eq!(other.code, 0x8004_1326);
    }
}
