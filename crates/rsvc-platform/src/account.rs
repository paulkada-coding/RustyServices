use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_NONE_MAPPED, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW},
            GetTokenInformation, LookupAccountNameW, LookupAccountSidW, PSID, SID_NAME_USE, SidTypeUser,
            TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::{
            Threading::{GetCurrentProcess, OpenProcessToken},
            WindowsProgramming::GetComputerNameW,
        },
    },
    core::{Error, HSTRING, PCWSTR, PWSTR},
};

/// The name of an account written as an identifier (`S-1-5-18`), in the language of the system. Other texts, and
/// identifiers that Windows does not know, stay as they are.
pub fn account_name(account: &str) -> String {
    if !account.starts_with("S-1-") {
        return account.into();
    }
    let mut sid = PSID::default();
    // SAFETY: Windows allocates the identifier, which is freed below after its last use.
    if unsafe { ConvertStringSidToSidW(&HSTRING::from(account), &mut sid) }.is_err() {
        return account.into();
    }
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut name_length, mut domain_length) = (name.len() as u32, domain.len() as u32);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: the identifier is valid and the buffers have the declared lengths.
    let result = unsafe {
        let result = LookupAccountSidW(
            PCWSTR::null(),
            sid,
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_length,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_length,
            &mut kind,
        );
        LocalFree(Some(HLOCAL(sid.0)));
        result
    };
    if result.is_err() {
        return account.into();
    }
    // On success the lengths do not count the final zero.
    let name = String::from_utf16_lossy(&name[..name_length as usize]);
    match String::from_utf16_lossy(&domain[..domain_length as usize]) {
        domain if domain.is_empty() => name,
        domain => format!(r"{domain}\{name}"),
    }
}

/// The identifier of an account. `u64` gives the alignment that Windows wants; it has at most 68 bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sid([u64; 9]);

impl Sid {
    pub fn as_ptr(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast())
    }
}

/// Only users: not groups, nor the accounts of Windows.
pub fn find_user(account: &str) -> Result<Sid, Error> {
    // This function of Windows does not know the dot, which means this PC.
    let account = match account.strip_prefix(r".\") {
        Some(name) => format!(r"{}\{name}", computer_name()?),
        None => account.into(),
    };
    let mut sid = Sid([0; 9]);
    let mut domain = [0u16; 256];
    let (mut sid_length, mut domain_length) = (size_of_val(&sid.0) as u32, domain.len() as u32);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: the buffers have the declared lengths.
    unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            &HSTRING::from(account),
            Some(PSID(sid.0.as_mut_ptr().cast())),
            &mut sid_length,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_length,
            &mut kind,
        )?;
    }
    if kind == SidTypeUser { Ok(sid) } else { Err(ERROR_NONE_MAPPED.into()) }
}

pub fn computer_name() -> Result<String, Error> {
    let mut name = [0u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: the buffer has the declared length; on success the length does not count the final zero.
    unsafe { GetComputerNameW(Some(PWSTR(name.as_mut_ptr())), &mut length)? };
    Ok(String::from_utf16_lossy(&name[..length as usize]))
}

/// The identifier (`S-1-5-21-...`) of the user of this process.
pub fn current_user() -> std::io::Result<String> {
    // `u64` gives the alignment needed by the structure. An identifier has at most 68 bytes.
    let mut buffer = [0u64; 16];
    let mut needed = 0;
    // SAFETY: the buffer has the declared size, Windows writes in it the structure asked for, and what it allocates or
    // opens is released after its last use.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let result = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut needed,
        );
        let _ = CloseHandle(token);
        result?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let result = String::from_utf16_lossy(text.as_wide());
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_user_has_a_name() {
        let user = current_user().unwrap();
        assert!(user.starts_with("S-1-") && account_name(&user) != user);
    }

    #[test]
    fn users_are_found_by_name() {
        let full = account_name(&current_user().unwrap());
        let sid = find_user(&full).unwrap();
        let (place, name) = full.split_once('\\').unwrap();
        if place.eq_ignore_ascii_case(&computer_name().unwrap()) {
            assert_eq!(find_user(&format!(r".\{name}")).unwrap(), sid);
        }
        for other in [r".\rsvc-no-such-user", &account_name("S-1-5-18"), &account_name("S-1-5-32-544")] {
            assert!(find_user(other).is_err(), "{other}");
        }
    }

    #[test]
    fn known_and_unknown_accounts() {
        let system = account_name("S-1-5-18");
        assert!(system.contains('\\') && !system.contains("S-1-"), "{system}");
        for same in ["LocalSystem", "", "S-1-", "S-1-5-21-1-2-3-4"] {
            assert_eq!(account_name(same), same);
        }
    }
}
