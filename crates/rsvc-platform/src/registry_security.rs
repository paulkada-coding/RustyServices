//! Read-only registry key security descriptors and effective access via `GetSecurityInfo` and
//! `GetEffectiveRightsFromAclW`.
//!
//! `GetSecurityInfo` computes inheritance from ancestor keys even when a volatile hive (such as
//! `HKLM\HARDWARE`) does not store `INHERITED_ACE` flags on its DACL, matching Windows' permissions dialog.

use crate::{
    account::{self, account_name, find_sid, identifier},
    error::source_error,
    registry::{OwnedKey, open_raw, reg_error, wide_path},
};
use rsvc_core::{
    registry::{
        path::KeyPath,
        security::{Account, Applies, Descriptor, Entry, KEY_ALL_ACCESS},
    },
    source::{Problem, SourceError},
};
use std::{collections::HashMap, mem::offset_of, ptr};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE, ACCESS_DENIED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
            Authorization::{
                BuildTrusteeWithSidW, ConvertStringSidToSidW, GetEffectiveRightsFromAclW, GetSecurityInfo,
                SE_REGISTRY_KEY, TRUSTEE_W,
            },
            CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, GetAce,
            GetAclInformation, GetLengthSid, GetSecurityDescriptorControl, GetSecurityDescriptorLength,
            INHERIT_ONLY_ACE, INHERITED_ACE, IsValidSid, OBJECT_INHERIT_ACE, OBJECT_SECURITY_INFORMATION,
            OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
        },
        Storage::FileSystem::READ_CONTROL,
        System::Registry::{KEY_WOW64_64KEY, REG_SAM_FLAGS},
    },
    core::HSTRING,
};

const ACE_ALLOWED: u8 = 0;
const ACE_DENIED: u8 = 1;
const ACE_ALLOWED_CALLBACK: u8 = 9;
const ACE_DENIED_CALLBACK: u8 = 10;

/// Owns a security descriptor allocated by `GetSecurityInfo` and frees it once with `LocalFree`.
struct OwnedDescriptor(PSECURITY_DESCRIPTOR);

impl Drop for OwnedDescriptor {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: `self.0` was allocated by `GetSecurityInfo` and is freed once here.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

struct RawSecurity {
    sd: OwnedDescriptor,
    owner: PSID,
    group: PSID,
    dacl: *mut ACL,
}

/// Reads owner, group, and DACL of `key` using `READ_CONTROL` and `GetSecurityInfo`.
pub fn read(key: &KeyPath) -> Result<Descriptor, SourceError> {
    let handle = open_for_security(key)?;
    let info = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let raw = query_security(&handle, info)?;
    let mut names = HashMap::new();

    // SAFETY: `raw.owner` and `raw.group` point inside `raw.sd`, which lives until the end of this function.
    let owner = unsafe { read_sid(raw.owner, &mut names) }?;
    // SAFETY: same as above.
    let group = unsafe { read_sid(raw.group, &mut names) }?;
    let protected = is_dacl_protected(raw.sd.0)?;
    // SAFETY: `raw.sd.0` is a valid security descriptor allocated by `GetSecurityInfo`.
    let sd_len = unsafe { GetSecurityDescriptorLength(raw.sd.0) } as usize;
    let (no_list, entries, unknown_entries) =
        // SAFETY: `raw.dacl` (when non-null) points inside `[raw.sd.0, raw.sd.0 + sd_len)`.
        unsafe { read_dacl(raw.dacl, raw.sd.0.0.cast(), sd_len, &mut names) }?;

    Ok(Descriptor { owner, group, entries, unknown_entries, protected, no_list })
}

/// Computes the effective access mask of `account` (name or `S-1-…` SID) on `key`.
pub fn effective(key: &KeyPath, account: &str) -> Result<u32, SourceError> {
    let trimmed = account.trim();
    if trimmed.is_empty() {
        return Err(SourceError::Failed(Problem {
            code: 0,
            message: "Enter an account name or SID.".into(),
        }));
    }
    let handle = open_for_security(key)?;
    let raw = query_security(&handle, DACL_SECURITY_INFORMATION)?;

    // Resolve the account before checking for an absent DACL so an invented name never gets Full Control.
    let target = resolve_target_sid(trimmed)?;
    let dacl = (!raw.dacl.is_null()).then_some(raw.dacl as *const ACL);
    // SAFETY: `dacl` (if `Some`) stays valid while `raw.sd` is alive.
    unsafe { effective_for_dacl(&target, dacl) }
}

/// # Safety
/// If `dacl` is `Some`, it must point to a valid Windows `ACL`.
unsafe fn effective_for_dacl(target: &TargetSid, dacl: Option<*const ACL>) -> Result<u32, SourceError> {
    let Some(dacl) = dacl else {
        return Ok(KEY_ALL_ACCESS);
    };
    let mut trustee = TRUSTEE_W::default();
    // SAFETY: `target.as_ptr()` stays valid until after `GetEffectiveRightsFromAclW` returns.
    unsafe {
        BuildTrusteeWithSidW(&mut trustee, Some(target.as_ptr()));
        let mut rights = 0u32;
        let status = GetEffectiveRightsFromAclW(dacl, &trustee, &mut rights);
        if status != ERROR_SUCCESS {
            return Err(reg_error(status));
        }
        Ok(rights)
    }
}

fn open_for_security(key: &KeyPath) -> Result<OwnedKey, SourceError> {
    let wide = wide_path(key)?;
    open_raw(key.root, &wide, 0, REG_SAM_FLAGS(READ_CONTROL.0) | KEY_WOW64_64KEY).map_err(reg_error)
}

fn query_security(handle: &OwnedKey, info: OBJECT_SECURITY_INFORMATION) -> Result<RawSecurity, SourceError> {
    let want_owner = (info.0 & OWNER_SECURITY_INFORMATION.0) != 0;
    let want_group = (info.0 & GROUP_SECURITY_INFORMATION.0) != 0;
    let want_dacl = (info.0 & DACL_SECURITY_INFORMATION.0) != 0;
    let mut owner = PSID::default();
    let mut group = PSID::default();
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut sd = PSECURITY_DESCRIPTOR::default();

    // SAFETY: `handle.0` is an open registry key handle with `READ_CONTROL`; `sd` is wrapped in
    // `OwnedDescriptor` immediately after checking success so it is always freed with `LocalFree`.
    let status = unsafe {
        GetSecurityInfo(
            HANDLE(handle.0.0),
            SE_REGISTRY_KEY,
            info,
            want_owner.then_some(&mut owner),
            want_group.then_some(&mut group),
            want_dacl.then_some(&mut dacl),
            None,
            Some(&mut sd),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(reg_error(status));
    }
    if sd.0.is_null() {
        return Err(SourceError::Failed(Problem {
            code: 0,
            message: "Windows returned an empty security descriptor.".into(),
        }));
    }
    Ok(RawSecurity { sd: OwnedDescriptor(sd), owner, group, dacl })
}

/// # Safety
/// If non-null, `psid` must point inside a live security descriptor.
unsafe fn read_sid(
    psid: PSID,
    cache: &mut HashMap<String, Option<String>>,
) -> Result<Option<Account>, SourceError> {
    if psid.0.is_null() {
        return Ok(None);
    }
    // SAFETY: caller guarantees `psid` points inside a live security descriptor.
    if !unsafe { IsValidSid(psid) }.as_bool() {
        return Err(invalid_sid());
    }
    // SAFETY: validated non-null SID.
    Ok(Some(unsafe { account_from_sid(psid, cache) }?))
}

fn is_dacl_protected(sd: PSECURITY_DESCRIPTOR) -> Result<bool, SourceError> {
    let mut control = 0u16;
    let mut revision = 0u32;
    // SAFETY: `sd` is valid for the duration of this call.
    unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) }.map_err(source_error)?;
    Ok((control & SE_DACL_PROTECTED.0) != 0)
}

/// # Safety
/// `buf_start` must point to a valid buffer of `buf_len` bytes owning `dacl` (when non-null).
unsafe fn read_dacl(
    dacl: *mut ACL,
    buf_start: *const u8,
    buf_len: usize,
    cache: &mut HashMap<String, Option<String>>,
) -> Result<(bool, Vec<Entry>, u32), SourceError> {
    if dacl.is_null() {
        return Ok((true, Vec::new(), 0));
    }

    let buf_begin = buf_start as usize;
    let buf_end = buf_begin.saturating_add(buf_len);
    let dacl_addr = dacl as usize;
    if dacl_addr < buf_begin || dacl_addr.saturating_add(size_of::<ACL>()) > buf_end {
        return Err(invalid_acl());
    }

    let mut size_info = ACL_SIZE_INFORMATION::default();
    // SAFETY: `dacl` points to a valid `ACL` header within the security descriptor buffer.
    unsafe {
        GetAclInformation(
            dacl,
            ptr::from_mut(&mut size_info).cast(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    }
    .map_err(source_error)?;

    // SAFETY: `dacl` is within `[buf_begin, buf_end)` with at least `size_of::<ACL>()` bytes.
    let acl_size = usize::from(unsafe { (*dacl).AclSize });
    let dacl_end = dacl_addr.saturating_add(acl_size);
    if acl_size < size_of::<ACL>() || dacl_end > buf_end {
        return Err(invalid_acl());
    }

    let mut entries = Vec::with_capacity(size_info.AceCount as usize);
    let mut unknown_entries = 0u32;
    for ix in 0..size_info.AceCount {
        let mut ace_ptr = ptr::null_mut();
        // SAFETY: `dacl` is valid and `ix < size_info.AceCount`.
        unsafe { GetAce(dacl, ix, &mut ace_ptr) }.map_err(source_error)?;
        let ace_addr = ace_ptr as usize;
        if ace_ptr.is_null()
            || ace_addr < dacl_addr
            || ace_addr.saturating_add(size_of::<ACE_HEADER>()) > dacl_end
        {
            return Err(invalid_acl());
        }
        // SAFETY: `ACE_HEADER` fits within `[dacl_addr, dacl_end)`.
        let header = unsafe { *ace_ptr.cast::<ACE_HEADER>() };
        let ace_size = usize::from(header.AceSize);
        if ace_size < size_of::<ACE_HEADER>() || ace_addr.saturating_add(ace_size) > dacl_end {
            return Err(invalid_acl());
        }

        let (allow, mask, sid_offset) = match header.AceType {
            ACE_ALLOWED | ACE_ALLOWED_CALLBACK => {
                let offset = offset_of!(ACCESS_ALLOWED_ACE, SidStart);
                if ace_size < offset + 8 {
                    return Err(invalid_acl());
                }
                // SAFETY: `ace_size >= offset + 8` covers `Header` and `Mask`.
                let mask = unsafe { (*ace_ptr.cast::<ACCESS_ALLOWED_ACE>()).Mask };
                (true, mask, offset)
            }
            ACE_DENIED | ACE_DENIED_CALLBACK => {
                let offset = offset_of!(ACCESS_DENIED_ACE, SidStart);
                if ace_size < offset + 8 {
                    return Err(invalid_acl());
                }
                // SAFETY: `ace_size >= offset + 8` covers `Header` and `Mask`.
                let mask = unsafe { (*ace_ptr.cast::<ACCESS_DENIED_ACE>()).Mask };
                (false, mask, offset)
            }
            _ => {
                unknown_entries = unknown_entries.saturating_add(1);
                continue;
            }
        };

        // SAFETY: `sid_offset + 8 <= ace_size` and stays inside the validated ACE.
        let sid_ptr = PSID(unsafe { ace_ptr.cast::<u8>().add(sid_offset) }.cast());
        // SAFETY: `sid_ptr` points to at least the 8-byte SID header inside the ACE.
        if !unsafe { IsValidSid(sid_ptr) }.as_bool() {
            return Err(invalid_acl());
        }
        // SAFETY: `sid_ptr` was validated by `IsValidSid`.
        let sid_len = unsafe { GetLengthSid(sid_ptr) } as usize;
        if sid_offset.saturating_add(sid_len) > ace_size {
            return Err(invalid_acl());
        }

        // SAFETY: `sid_ptr` fits completely inside the validated ACE.
        let account = unsafe { account_from_sid(sid_ptr, cache) }?;
        let flags = u32::from(header.AceFlags);
        let inherited = (flags & INHERITED_ACE.0) != 0;
        let inherit_only = (flags & INHERIT_ONLY_ACE.0) != 0;
        let subkeys = (flags & (CONTAINER_INHERIT_ACE.0 | OBJECT_INHERIT_ACE.0)) != 0;
        let applies = if inherit_only {
            Applies::SubkeysOnly
        } else if subkeys {
            Applies::ThisKeyAndSubkeys
        } else {
            Applies::ThisKeyOnly
        };

        entries.push(Entry { account, allow, rights: mask, inherited, applies });
    }
    Ok((false, entries, unknown_entries))
}

/// # Safety
/// `sid` must point to a valid, in-bounds Windows SID.
unsafe fn account_from_sid(
    sid: PSID,
    cache: &mut HashMap<String, Option<String>>,
) -> Result<Account, SourceError> {
    // SAFETY: caller guarantees `sid` is valid.
    let sid_text = unsafe { identifier(sid) }.map_err(source_error)?;
    let name = cache
        .entry(sid_text.clone())
        .or_insert_with(|| {
            let resolved = account_name(&sid_text);
            (resolved != sid_text).then_some(resolved)
        })
        .clone();
    Ok(Account { sid: sid_text, name })
}

enum TargetSid {
    Local(account::Sid),
    Heap(PSID),
}

impl TargetSid {
    fn as_ptr(&self) -> PSID {
        match self {
            Self::Local(sid) => sid.as_ptr(),
            Self::Heap(psid) => *psid,
        }
    }
}

impl Drop for TargetSid {
    fn drop(&mut self) {
        if let Self::Heap(psid) = self {
            // SAFETY: allocated by `ConvertStringSidToSidW` and freed once here.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(psid.0)));
            }
        }
    }
}

fn resolve_target_sid(account: &str) -> Result<TargetSid, SourceError> {
    if account.starts_with("S-1-") {
        let mut psid = PSID::default();
        // SAFETY: `ConvertStringSidToSidW` allocates `psid`, owned and freed by `TargetSid::Heap`.
        unsafe { ConvertStringSidToSidW(&HSTRING::from(account), &mut psid) }.map_err(source_error)?;
        return Ok(TargetSid::Heap(psid));
    }
    find_sid(account).map(TargetSid::Local).map_err(source_error)
}

fn invalid_acl() -> SourceError {
    SourceError::Failed(Problem {
        code: 0,
        message: "The security descriptor has an invalid access list.".into(),
    })
}

fn invalid_sid() -> SourceError {
    SourceError::Failed(Problem {
        code: 0,
        message: "The security descriptor has an invalid account identifier.".into(),
    })
}

/// Read-only tests against keys present on every Windows installation.
#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::registry::security::KEY_READ;

    #[test]
    fn reads_hklm_software_descriptor_and_effective_rights() {
        let key = KeyPath::parse(r"HKEY_LOCAL_MACHINE\SOFTWARE").unwrap();
        let desc = read(&key).unwrap();
        assert!(desc.owner.is_some());
        assert!(!desc.no_list);
        assert!(!desc.entries.is_empty());

        let system_rights = effective(&key, "S-1-5-18").unwrap();
        assert_eq!(system_rights & KEY_READ, KEY_READ);

        let missing = effective(&key, "rsvc-no-such-account-12345");
        assert!(missing.is_err());
    }

    #[test]
    fn hklm_hardware_entries_are_reported_as_inherited() {
        let key = KeyPath::parse(r"HKEY_LOCAL_MACHINE\HARDWARE").unwrap();
        let desc = read(&key).unwrap();
        assert!(!desc.no_list && !desc.entries.is_empty());
        assert!(
            desc.entries.iter().any(|entry| entry.inherited),
            "GetSecurityInfo must detect inherited entries on HKLM\\HARDWARE: {:?}",
            desc.entries
        );
    }

    #[test]
    fn effective_with_no_dacl_still_rejects_unknown_account() {
        assert!(resolve_target_sid("rsvc-no-such-account-12345").is_err());
        let system = resolve_target_sid("S-1-5-18").unwrap();
        // SAFETY: `None` passes no ACL pointer and returns `KEY_ALL_ACCESS` for a resolved account.
        assert_eq!(unsafe { effective_for_dacl(&system, None) }.unwrap(), KEY_ALL_ACCESS);
    }
}
