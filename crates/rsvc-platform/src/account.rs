use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::{Authorization::ConvertStringSidToSidW, LookupAccountSidW, PSID, SID_NAME_USE},
    },
    core::{HSTRING, PCWSTR, PWSTR},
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

#[cfg(test)]
mod tests {
    use super::account_name;

    #[test]
    fn known_and_unknown_accounts() {
        let system = account_name("S-1-5-18");
        assert!(system.contains('\\') && !system.contains("S-1-"), "{system}");
        for same in ["LocalSystem", "", "S-1-", "S-1-5-21-1-2-3-4"] {
            assert_eq!(account_name(same), same);
        }
    }
}
