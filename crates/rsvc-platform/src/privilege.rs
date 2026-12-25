//! Rights that an administrator has, but that are switched off until a program asks for them.

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{
            AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
            SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION_TYPE, TOKEN_PRIVILEGES, TOKEN_QUERY,
            TokenElevationType, TokenElevationTypeFull,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::{Error, PCWSTR},
};

/// Windows wants it from who tells it to restart the PC when a service fails. If this user cannot have it there is no
/// error here: the next call gives one.
pub fn allow_shutdown() -> Result<(), Error> {
    let mut privileges = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
    privileges.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    let mut token = HANDLE::default();
    // SAFETY: the structures live until the end of the calls, and the token is closed once.
    unsafe {
        LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut privileges.Privileges[0].Luid)?;
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token)?;
        let result = AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None);
        let _ = CloseHandle(token);
        result
    }
}

/// Whether this program was given full rights that its user does not normally use: by the permission prompt, or by a program
/// that already had them. It is false where the prompt is switched off, because there is no other way to run.
pub fn is_raised() -> Result<bool, Error> {
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let size = size_of::<TOKEN_ELEVATION_TYPE>() as u32;
    let mut token = HANDLE::default();
    // SAFETY: the buffer is as long as it says and lives until the end of the calls, and the token is closed once.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let data = (&raw mut kind).cast();
        let result = GetTokenInformation(token, TokenElevationType, Some(data), size, &mut 0);
        let _ = CloseHandle(token);
        result?;
    }
    Ok(kind == TokenElevationTypeFull)
}
