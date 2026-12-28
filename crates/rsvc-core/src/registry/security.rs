//! Registry key security descriptor model and Windows-aligned right names. No Windows calls here.

/// Windows registry access mask bits and standard combinations.
pub const KEY_QUERY_VALUE: u32 = 0x0001;
pub const KEY_SET_VALUE: u32 = 0x0002;
pub const KEY_CREATE_SUB_KEY: u32 = 0x0004;
pub const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
pub const KEY_NOTIFY: u32 = 0x0010;
pub const KEY_CREATE_LINK: u32 = 0x0020;

pub const DELETE: u32 = 0x0001_0000;
pub const READ_CONTROL: u32 = 0x0002_0000;
pub const WRITE_DAC: u32 = 0x0004_0000;
pub const WRITE_OWNER: u32 = 0x0008_0000;
pub const SYNCHRONIZE: u32 = 0x0010_0000;

pub const GENERIC_ALL: u32 = 0x1000_0000;
pub const GENERIC_EXECUTE: u32 = 0x2000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const GENERIC_READ: u32 = 0x8000_0000;

/// Standard `KEY_READ` mask (without `SYNCHRONIZE`).
pub const KEY_READ: u32 = READ_CONTROL | KEY_QUERY_VALUE | KEY_ENUMERATE_SUB_KEYS | KEY_NOTIFY;
/// Standard `KEY_ALL_ACCESS` mask (without `SYNCHRONIZE`).
pub const KEY_ALL_ACCESS: u32 = DELETE
    | READ_CONTROL
    | WRITE_DAC
    | WRITE_OWNER
    | KEY_QUERY_VALUE
    | KEY_SET_VALUE
    | KEY_CREATE_SUB_KEY
    | KEY_ENUMERATE_SUB_KEYS
    | KEY_NOTIFY
    | KEY_CREATE_LINK;

/// An account identified by its Windows SID and optional resolved display name (`DOMAIN\User`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub sid: String,
    pub name: Option<String>,
}

impl Account {
    pub fn named(sid: impl Into<String>, name: impl Into<String>) -> Self {
        Self { sid: sid.into(), name: Some(name.into()) }
    }

    pub fn unknown(sid: impl Into<String>) -> Self {
        Self { sid: sid.into(), name: None }
    }

    /// Resolved name when known, otherwise the raw SID string.
    pub fn display(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.sid)
    }
}

/// Which keys an access control entry applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    ThisKeyOnly,
    ThisKeyAndSubkeys,
    SubkeysOnly,
}

impl Applies {
    /// Plain-English description matching Windows' Registry Editor permissions dialog.
    pub fn words(self) -> &'static str {
        match self {
            Self::ThisKeyOnly => "This key only",
            Self::ThisKeyAndSubkeys => "This key and subkeys",
            Self::SubkeysOnly => "Subkeys only",
        }
    }
}

/// One access control entry (ACE) in the exact order returned by Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub account: Account,
    pub allow: bool,
    pub rights: u32,
    pub inherited: bool,
    pub applies: Applies,
}

/// Read-only view of a registry key's security descriptor (owner, group, and DACL).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    pub owner: Option<Account>,
    pub group: Option<Account>,
    pub entries: Vec<Entry>,
    /// Number of ACEs in the DACL whose type this app does not decode.
    pub unknown_entries: u32,
    /// `true` when `SE_DACL_PROTECTED` is set (inheritance from parent keys is blocked).
    pub protected: bool,
    /// `true` when the key has no DACL at all (everybody has full access), distinct from an empty
    /// `entries` list with `no_list: false` (nobody is granted access).
    pub no_list: bool,
}

/// Formats a Windows registry access mask in plain English as shown in Windows' permissions window.
pub fn rights_words(mask: u32) -> String {
    if mask == 0 {
        return "None".to_owned();
    }
    let clean = mask & !SYNCHRONIZE;
    if clean == KEY_ALL_ACCESS {
        return "Full Control".to_owned();
    }
    if clean == KEY_READ {
        return "Read".to_owned();
    }

    const FLAGS: [(u32, &str); 14] = [
        (KEY_QUERY_VALUE, "Query Value"),
        (KEY_SET_VALUE, "Set Value"),
        (KEY_CREATE_SUB_KEY, "Create Subkey"),
        (KEY_ENUMERATE_SUB_KEYS, "Enumerate Subkeys"),
        (KEY_NOTIFY, "Notify"),
        (KEY_CREATE_LINK, "Create Link"),
        (DELETE, "Delete"),
        (WRITE_DAC, "Write DAC"),
        (WRITE_OWNER, "Write Owner"),
        (READ_CONTROL, "Read Control"),
        (GENERIC_ALL, "Generic All"),
        (GENERIC_WRITE, "Generic Write"),
        (GENERIC_READ, "Generic Read"),
        (GENERIC_EXECUTE, "Generic Execute"),
    ];

    let mut parts = Vec::new();
    let mut covered = 0u32;
    for (bit, label) in FLAGS {
        if clean & bit != 0 {
            parts.push(label.to_owned());
            covered |= bit;
        }
    }
    let extra = clean & !covered;
    if extra != 0 {
        parts.push(format!("0x{extra:08x}"));
    }
    if parts.is_empty() {
        return "Synchronize".to_owned();
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_words_formats_full_read_special_generic_and_unknown() {
        assert_eq!(rights_words(0), "None");
        assert_eq!(rights_words(KEY_ALL_ACCESS), "Full Control");
        assert_eq!(rights_words(KEY_ALL_ACCESS | SYNCHRONIZE), "Full Control");
        assert_eq!(rights_words(KEY_READ), "Read");
        assert_eq!(rights_words(KEY_READ | SYNCHRONIZE), "Read");
        assert_eq!(
            rights_words(KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_ENUMERATE_SUB_KEYS),
            "Query Value, Set Value, Create Subkey, Enumerate Subkeys"
        );
        assert_eq!(
            rights_words(KEY_NOTIFY | KEY_CREATE_LINK | DELETE | WRITE_DAC | WRITE_OWNER | READ_CONTROL),
            "Notify, Create Link, Delete, Write DAC, Write Owner, Read Control"
        );
        assert_eq!(
            rights_words(GENERIC_ALL | GENERIC_WRITE | GENERIC_READ | GENERIC_EXECUTE),
            "Generic All, Generic Write, Generic Read, Generic Execute"
        );
        assert_eq!(rights_words(0x0100_0000), "0x01000000");
        assert_eq!(rights_words(SYNCHRONIZE), "Synchronize");
    }

    #[test]
    fn account_display_falls_back_to_sid_and_distinguishes_no_list_from_empty() {
        let known = Account::named("S-1-5-18", r"NT AUTHORITY\SYSTEM");
        let unknown = Account::unknown("S-1-5-21-1-2-3-999");
        assert_eq!(known.display(), r"NT AUTHORITY\SYSTEM");
        assert_eq!(unknown.display(), "S-1-5-21-1-2-3-999");

        let absent = Descriptor { no_list: true, ..Descriptor::default() };
        let empty = Descriptor { no_list: false, ..Descriptor::default() };
        assert_ne!(absent, empty);
        assert_eq!(Applies::ThisKeyOnly.words(), "This key only");
        assert_eq!(Applies::ThisKeyAndSubkeys.words(), "This key and subkeys");
        assert_eq!(Applies::SubkeysOnly.words(), "Subkeys only");
    }
}
