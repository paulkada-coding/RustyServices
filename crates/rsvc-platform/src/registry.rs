//! Read-only access to the Windows registry through `Win32::System::Registry`.
//!
//! Raw UTF-16 units are used end to end instead of `windows-registry` so names with invalid UTF-16 or
//! unusual characters are preserved, and symbolic links can be inspected. No write functions are called.

use crate::error::source_error;
use rsvc_core::{
    registry::{
        KeyInfo, MOST_DATA, MOST_ENTRIES, MOST_WHOLE, RegistrySource,
        path::{KeyPath, Name, Root},
        too_many_entries,
        value::{Kind, Meaning, ValueSeen, meaning, utf16_units},
        zero_name_error,
    },
    source::SourceError,
};
use std::{ptr, sync::Arc};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
            FILETIME, SYSTEMTIME, WIN32_ERROR,
        },
        Globalization::{
            CP_ACP, DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS, WideCharToMultiByte,
        },
        System::{
            Registry::{
                HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_CONFIG, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
                HKEY_USERS, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_READ, KEY_WOW64_64KEY, REG_LINK,
                REG_OPTION_OPEN_LINK, REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW,
                RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW,
            },
            Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx},
        },
    },
    core::{PCSTR, PCWSTR, PWSTR, w},
};

/// Maximum UTF-16 units of a registry key name (Windows limit).
const MAX_KEY_NAME: usize = 255;
/// Maximum UTF-16 units of a registry value name (Windows limit).
const MAX_VALUE_NAME: usize = 16_383;
/// How many times a value or class that grows while being read is retried.
const RETRY_ATTEMPTS: usize = 4;

/// Reads the real Windows registry in the 64-bit view, without ever writing.
#[derive(Default)]
pub struct WindowsRegistry;

/// An open registry key handle returned by `RegOpenKeyExW`, closed automatically on drop.
pub(crate) struct OwnedKey(pub(crate) HKEY);

impl Drop for OwnedKey {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by `RegOpenKeyExW` and is closed once here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl RegistrySource for WindowsRegistry {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        query_key(key, true)
    }

    fn key_quick(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        query_key(key, false)
    }

    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
        let handle = open_key(key, KEY_ENUMERATE_SUB_KEYS)?;
        let mut buf = vec![0u16; MAX_KEY_NAME + 1];
        let mut out = Vec::new();
        let mut index = 0u32;
        loop {
            let mut len = buf.len() as u32;
            // SAFETY: `buf` has `len` units and lives until the end of the call.
            let status = unsafe {
                RegEnumKeyExW(
                    handle.0,
                    index,
                    Some(PWSTR(buf.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            match status {
                ERROR_NO_MORE_ITEMS => return Ok(out),
                ERROR_SUCCESS => {
                    if out.len() == MOST_ENTRIES {
                        return Err(too_many_entries("keys"));
                    }
                    out.push(Name::from_units(&buf[..(len as usize).min(buf.len())]));
                    index += 1;
                }
                ERROR_MORE_DATA => {
                    if buf.len() > MAX_VALUE_NAME {
                        return Err(reg_error(status));
                    }
                    buf.resize(buf.len() * 2, 0);
                }
                other => return Err(reg_error(other)),
            }
        }
    }

    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
        let handle = open_key(key, KEY_QUERY_VALUE)?;
        let most = most.min(MOST_DATA);
        // Size both buffers from `RegQueryInfoKeyW` so typical keys do not allocate and zero 1 MB.
        let (mut value_count, mut max_name_len, mut max_data_len) = (0u32, 0u32, 0u32);
        // SAFETY: all output pointers refer to live local variables.
        let info_status = unsafe {
            RegQueryInfoKeyW(
                handle.0,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&mut value_count),
                Some(&mut max_name_len),
                Some(&mut max_data_len),
                None,
                None,
            )
        };
        let (name_cap, data_cap) = if info_status == ERROR_SUCCESS {
            if value_count == 0 {
                return Ok(Vec::new());
            }
            let name_cap = (max_name_len as usize).saturating_add(1).clamp(1, MAX_VALUE_NAME + 1);
            // Keep at least 1 byte when `most > 0` so a newly added non-empty value triggers ERROR_MORE_DATA.
            let data_cap = if most == 0 { 0 } else { (max_data_len as usize).clamp(1, most) };
            (name_cap, data_cap)
        } else {
            (MAX_VALUE_NAME + 1, most)
        };
        let mut name_buf = vec![0u16; name_cap];
        let mut data_buf = vec![0u8; data_cap];
        let mut whole_buf = Vec::new();
        let mut out = Vec::with_capacity((value_count as usize).min(MOST_ENTRIES));
        let mut index = 0u32;
        loop {
            let mut name_len = name_buf.len() as u32;
            let mut kind = 0u32;
            let mut data_len = data_buf.len() as u32;
            let data_ptr = if data_buf.is_empty() { None } else { Some(data_buf.as_mut_ptr()) };
            // SAFETY: both buffers have their declared lengths and live until the end of the call.
            let status = unsafe {
                RegEnumValueW(
                    handle.0,
                    index,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    data_ptr,
                    Some(&mut data_len),
                )
            };
            match status {
                ERROR_NO_MORE_ITEMS => return Ok(out),
                ERROR_SUCCESS => {
                    if out.len() == MOST_ENTRIES {
                        return Err(too_many_entries("values"));
                    }
                    let name = Name::from_units(&name_buf[..(name_len as usize).min(name_buf.len())]);
                    let size = data_len as usize;
                    let data: Arc<[u8]> = if data_ptr.is_some() {
                        Arc::from(&data_buf[..size.min(data_buf.len())])
                    } else {
                        Arc::from([])
                    };
                    out.push(ValueSeen { name, kind: Kind(kind), size, data });
                    index += 1;
                }
                ERROR_MORE_DATA => {
                    if out.len() == MOST_ENTRIES {
                        return Err(too_many_entries("values"));
                    }
                    // Ask without a data buffer to obtain the exact name, kind, and true byte length.
                    let mut name_len = name_buf.len() as u32;
                    let mut kind = 0u32;
                    let mut real_size = 0u32;
                    // SAFETY: `name_buf` has `name_len` units; `lpdata` is `None`, so only the size is
                    // written.
                    let size_status = unsafe {
                        RegEnumValueW(
                            handle.0,
                            index,
                            Some(PWSTR(name_buf.as_mut_ptr())),
                            &mut name_len,
                            None,
                            Some(&mut kind),
                            None,
                            Some(&mut real_size),
                        )
                    };
                    match size_status {
                        ERROR_NO_MORE_ITEMS => return Ok(out),
                        ERROR_MORE_DATA if name_buf.len() <= MAX_VALUE_NAME => {
                            // A longer value name appeared since `RegQueryInfoKeyW`; widen and retry.
                            name_buf.resize(MAX_VALUE_NAME + 1, 0);
                        }
                        ERROR_SUCCESS => {
                            let name = Name::from_units(&name_buf[..(name_len as usize).min(name_buf.len())]);
                            let real_size = real_size as usize;
                            if real_size > MOST_DATA || most == 0 || name.has_zero() {
                                out.push(ValueSeen {
                                    name,
                                    kind: Kind(kind),
                                    size: real_size,
                                    data: Arc::from([]),
                                });
                            } else if let Some((q_kind, q_size, has_data)) =
                                read_value_into(handle.0, &name, real_size, MOST_DATA, &mut whole_buf)?
                            {
                                let data: Arc<[u8]> = if has_data {
                                    Arc::from(&whole_buf[..q_size.min(most)])
                                } else {
                                    Arc::from([])
                                };
                                out.push(ValueSeen { name, kind: q_kind, size: q_size, data });
                            }
                            index += 1;
                        }
                        other => return Err(reg_error(other)),
                    }
                }
                other => return Err(reg_error(other)),
            }
        }
    }

    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        read_one(key, name, MOST_DATA)
    }

    fn whole(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        read_one(key, name, MOST_WHOLE)
    }

    fn is_forbidden(&mut self) -> bool {
        const POLICY: [&str; 6] =
            ["Software", "Microsoft", "Windows", "CurrentVersion", "Policies", "System"];
        let value_name = Name::from("DisableRegistryTools");
        for root in [Root::CurrentUser, Root::LocalMachine] {
            let path = KeyPath { root, names: POLICY.into_iter().map(Name::from).collect::<Vec<_>>().into() };
            if let Ok(seen) = self.value(&path, &value_name)
                && match meaning(seen.kind, &seen.data, seen.size) {
                    Meaning::Number32(number) => number != 0,
                    Meaning::Number64(number) => number != 0,
                    _ => false,
                }
            {
                return true;
            }
        }
        false
    }

    fn security(&mut self, key: &KeyPath) -> Result<rsvc_core::registry::security::Descriptor, SourceError> {
        crate::registry_security::read(key)
    }

    fn effective(&mut self, key: &KeyPath, account: &str) -> Result<u32, SourceError> {
        crate::registry_security::effective(key, account)
    }
}

/// Converts raw UTF-16 units to the PC's ANSI code page (`CP_ACP`), substituting the code page's default
/// character for anything that cannot be represented, as `regedit` does for `REGEDIT4`.
pub fn to_code_page(units: &[u16]) -> Vec<u8> {
    if units.is_empty() {
        return Vec::new();
    }
    // SAFETY: `units` is a valid slice; passing `None` queries the exact output byte count.
    let needed = unsafe { WideCharToMultiByte(CP_ACP, 0, units, None, PCSTR::null(), None) };
    let Ok(len) = usize::try_from(needed) else {
        return Vec::new();
    };
    if len == 0 {
        return Vec::new();
    }
    let mut out = vec![0u8; len];
    // SAFETY: `out` has `len` bytes as queried above and lives until the end of the call.
    let written = unsafe { WideCharToMultiByte(CP_ACP, 0, units, Some(&mut out), PCSTR::null(), None) };
    let Ok(written) = usize::try_from(written) else {
        return Vec::new();
    };
    out.truncate(written);
    out
}

/// Formats a UTC Windows file time using the user's short local date and time, as in `regedit` text export.
pub fn local_file_time(file_time: u64) -> String {
    if file_time == 0 {
        return String::new();
    }
    let ft = FILETIME { dwLowDateTime: file_time as u32, dwHighDateTime: (file_time >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    // SAFETY: both structures live until the end of the call.
    if unsafe { FileTimeToSystemTime(&ft, &mut utc) }.is_err() {
        return String::new();
    }
    let mut local = SYSTEMTIME::default();
    // SAFETY: both structures live until the end of the call; `None` selects this PC's time zone.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local) }.is_err() {
        return String::new();
    }
    match (format_date(&local), format_time(&local)) {
        (Some(date), Some(time)) => format!("{date} - {time}"),
        _ => format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute
        ),
    }
}

fn format_date(local: &SYSTEMTIME) -> Option<String> {
    let mut buf = [0u16; 128];
    // SAFETY: `local` and `buf` live until the end of the call; null locale selects the user default.
    let len = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            Some(ptr::from_ref(local)),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    let len = usize::try_from(len).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(&buf[..len.min(buf.len())]))
}

fn format_time(local: &SYSTEMTIME) -> Option<String> {
    let mut buf = [0u16; 128];
    // SAFETY: `local` and `buf` live until the end of the call; null locale selects the user default.
    let len = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(ptr::from_ref(local)),
            PCWSTR::null(),
            Some(&mut buf),
        )
    };
    let len = usize::try_from(len).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(&buf[..len.min(buf.len())]))
}

fn query_key(key: &KeyPath, include_places: bool) -> Result<KeyInfo, SourceError> {
    let handle = open_key(key, KEY_QUERY_VALUE)?;
    let mut class = vec![0u16; MAX_KEY_NAME + 1];
    let (mut subkeys, mut values) = (0u32, 0u32);
    let mut written = FILETIME::default();
    for _ in 0..RETRY_ATTEMPTS {
        let mut class_len = class.len() as u32;
        // SAFETY: `class` has `class_len` units and all output pointers refer to live local variables.
        let status = unsafe {
            RegQueryInfoKeyW(
                handle.0,
                Some(PWSTR(class.as_mut_ptr())),
                Some(&mut class_len),
                None,
                Some(&mut subkeys),
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                Some(&mut written),
            )
        };
        if status == ERROR_MORE_DATA {
            let needed = (class_len as usize).saturating_add(1);
            if needed > MAX_VALUE_NAME + 1 {
                return Err(reg_error(status));
            }
            class.resize(needed.max(class.len() * 2), 0);
            continue;
        }
        if status != ERROR_SUCCESS {
            return Err(reg_error(status));
        }
        let class_name = Name::from_units(&class[..(class_len as usize).min(class.len())]);
        let written = (u64::from(written.dwHighDateTime) << 32) | u64::from(written.dwLowDateTime);
        return Ok(KeyInfo {
            keys: subkeys as usize,
            values: values as usize,
            class: class_name,
            written,
            link: read_link(key),
            places: if include_places { hkcr_places(key) } else { Vec::new() },
        });
    }
    Err(reg_error(ERROR_MORE_DATA))
}

fn read_one(key: &KeyPath, name: &Name, limit: usize) -> Result<ValueSeen, SourceError> {
    if name.has_zero() {
        return Err(zero_name_error());
    }
    let handle = open_key(key, KEY_QUERY_VALUE)?;
    let wide = wide_name(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    // SAFETY: `wide` ends with a zero and lives until the end of the call.
    let status = unsafe {
        RegQueryValueExW(handle.0, PCWSTR(wide.as_ptr()), None, Some(&mut kind), None, Some(&mut size))
    };
    if status != ERROR_SUCCESS {
        return Err(reg_error(status));
    }
    let size = size as usize;
    if size == 0 || size > limit {
        return Ok(ValueSeen { name: name.clone(), kind: Kind(kind.0), size, data: Arc::from([]) });
    }
    let mut buf = Vec::new();
    let (q_kind, q_size, has_data) =
        read_value_into(handle.0, name, size, limit, &mut buf)?.ok_or(SourceError::NotFound)?;
    let data: Arc<[u8]> = if has_data {
        buf.truncate(q_size);
        buf.into()
    } else {
        Arc::from([])
    };
    Ok(ValueSeen { name: name.clone(), kind: q_kind, size: q_size, data })
}

fn root_hkey(root: Root) -> HKEY {
    match root {
        Root::ClassesRoot => HKEY_CLASSES_ROOT,
        Root::CurrentUser => HKEY_CURRENT_USER,
        Root::LocalMachine => HKEY_LOCAL_MACHINE,
        Root::Users => HKEY_USERS,
        Root::CurrentConfig => HKEY_CURRENT_CONFIG,
    }
}

fn open_key(key: &KeyPath, fallback: REG_SAM_FLAGS) -> Result<OwnedKey, SourceError> {
    let wide = wide_path(key)?;
    match open_raw(key.root, &wide, 0, KEY_READ | KEY_WOW64_64KEY) {
        Ok(handle) => Ok(handle),
        Err(ERROR_ACCESS_DENIED) if fallback != KEY_READ => {
            open_raw(key.root, &wide, 0, fallback | KEY_WOW64_64KEY).map_err(reg_error)
        }
        Err(error) => Err(reg_error(error)),
    }
}

pub(crate) fn open_raw(
    root: Root,
    subkey: &[u16],
    options: u32,
    access: REG_SAM_FLAGS,
) -> Result<OwnedKey, WIN32_ERROR> {
    let mut handle = HKEY::default();
    // SAFETY: `subkey` ends with a zero and lives until the end of the call.
    let status = unsafe {
        RegOpenKeyExW(root_hkey(root), PCWSTR(subkey.as_ptr()), Some(options), access, &mut handle)
    };
    if status == ERROR_SUCCESS { Ok(OwnedKey(handle)) } else { Err(status) }
}

/// Joins subkey names with `\` and a terminating zero, never passing through UTF-8.
pub(crate) fn wide_path(key: &KeyPath) -> Result<Vec<u16>, SourceError> {
    if key.names.iter().any(Name::has_zero) {
        return Err(zero_name_error());
    }
    let total: usize = key.names.iter().map(|part| part.units().len() + 1).sum();
    let mut wide = Vec::with_capacity(total.max(1));
    for (ix, part) in key.names.iter().enumerate() {
        if ix > 0 {
            wide.push(u16::from(b'\\'));
        }
        wide.extend_from_slice(part.units());
    }
    wide.push(0);
    Ok(wide)
}

fn wide_name(name: &Name) -> Vec<u16> {
    let mut wide = Vec::with_capacity(name.units().len() + 1);
    wide.extend_from_slice(name.units());
    wide.push(0);
    wide
}

/// Reads `name` into `buf` (up to `limit`). Returns `Ok(None)` if the value vanished; otherwise
/// `Ok(Some((kind, real_size, filled)))`, with `filled == false` when the value exceeds `limit`.
fn read_value_into(
    handle: HKEY,
    name: &Name,
    initial_size: usize,
    limit: usize,
    buf: &mut Vec<u8>,
) -> Result<Option<(Kind, usize, bool)>, SourceError> {
    let wide = wide_name(name);
    let mut expected = initial_size;
    for _ in 0..RETRY_ATTEMPTS {
        if buf.len() < expected {
            buf.resize(expected, 0);
        }
        let mut kind = REG_VALUE_TYPE::default();
        let mut len = expected as u32;
        let data_ptr = if expected == 0 { None } else { Some(buf.as_mut_ptr()) };
        // SAFETY: `wide` ends with a zero, and `buf` has at least `len` bytes when `data_ptr` is `Some`.
        let status = unsafe {
            RegQueryValueExW(handle, PCWSTR(wide.as_ptr()), None, Some(&mut kind), data_ptr, Some(&mut len))
        };
        match status {
            ERROR_SUCCESS if data_ptr.is_none() && len > 0 => {
                if len as usize > limit {
                    return Ok(Some((Kind(kind.0), len as usize, false)));
                }
                expected = len as usize;
            }
            ERROR_SUCCESS => return Ok(Some((Kind(kind.0), len as usize, true))),
            ERROR_MORE_DATA => {
                if len as usize > limit {
                    return Ok(Some((Kind(kind.0), len as usize, false)));
                }
                expected = len as usize;
            }
            ERROR_FILE_NOT_FOUND => return Ok(None),
            other => return Err(reg_error(other)),
        }
    }
    Err(reg_error(ERROR_MORE_DATA))
}

/// Reads the target of a symbolic link key. Denied or missing link metadata is `None`, never an error.
fn read_link(key: &KeyPath) -> Option<Name> {
    if key.names.is_empty() {
        return None;
    }
    let wide = wide_path(key).ok()?;
    let handle = open_raw(key.root, &wide, REG_OPTION_OPEN_LINK.0, KEY_QUERY_VALUE | KEY_WOW64_64KEY).ok()?;
    let value_name = w!("SymbolicLinkValue");
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    // SAFETY: `value_name` is a static null-terminated wide string.
    let status =
        unsafe { RegQueryValueExW(handle.0, value_name, None, Some(&mut kind), None, Some(&mut size)) };
    if status != ERROR_SUCCESS || kind != REG_LINK || size == 0 || size as usize > MOST_DATA {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    for _ in 0..RETRY_ATTEMPTS {
        let mut len = buf.len() as u32;
        // SAFETY: `buf` has `len` bytes and lives until the end of the call.
        let status = unsafe {
            RegQueryValueExW(
                handle.0,
                value_name,
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr()),
                Some(&mut len),
            )
        };
        if status == ERROR_MORE_DATA {
            if len as usize > MOST_DATA {
                return None;
            }
            buf.resize(len as usize, 0);
            continue;
        }
        if status != ERROR_SUCCESS || kind != REG_LINK || !(len as usize).is_multiple_of(2) {
            return None;
        }
        let mut units = utf16_units(&buf[..len as usize]);
        if units.last() == Some(&0) {
            units.pop();
        }
        return Some(Name::from_units(units));
    }
    None
}

/// For `HKEY_CLASSES_ROOT`, returns the backing keys in `HKCU` and `HKLM` that exist, user first.
fn hkcr_places(key: &KeyPath) -> Vec<KeyPath> {
    if key.root != Root::ClassesRoot {
        return Vec::new();
    }
    let mut places = Vec::new();
    for (root, software) in [(Root::CurrentUser, "Software"), (Root::LocalMachine, "SOFTWARE")] {
        let mut names = Vec::with_capacity(key.names.len() + 2);
        names.push(Name::from(software));
        names.push(Name::from("Classes"));
        names.extend(key.names.iter().cloned());
        let candidate = KeyPath { root, names: names.into() };
        let Ok(wide) = wide_path(&candidate) else { continue };
        match open_raw(candidate.root, &wide, 0, KEY_QUERY_VALUE | KEY_WOW64_64KEY) {
            Ok(_) | Err(ERROR_ACCESS_DENIED) => places.push(candidate),
            Err(_) => {}
        }
    }
    places
}

pub(crate) fn reg_error(error: WIN32_ERROR) -> SourceError {
    source_error(error.to_hresult().into())
}

/// Read-only tests against keys present on every Windows installation. Nothing is created, modified, or
/// deleted.
#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::registry::shown::visible;

    #[test]
    fn five_roots_open() {
        let mut reg = WindowsRegistry;
        for root in Root::ALL {
            let path = KeyPath::root(root);
            let info = reg.key(&path).unwrap();
            assert!(info.link.is_none(), "{root}");
            let children = reg.keys(&path).unwrap();
            assert!(!children.is_empty(), "{root}");
        }
    }

    #[test]
    fn current_build_number_is_digits() {
        let mut reg = WindowsRegistry;
        let path = KeyPath::parse(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion").unwrap();
        let seen = reg.value(&path, &Name::from("CurrentBuildNumber")).unwrap();
        assert!(seen.is_whole());
        let Meaning::Text(units) = meaning(seen.kind, &seen.data, seen.size) else {
            panic!("expected text, got {:?}", seen.kind);
        };
        let text = visible(&units);
        assert!(!text.is_empty() && text.chars().all(|c| c.is_ascii_digit()), "{text:?}");

        // Exercise partial reads (`ERROR_MORE_DATA` path) on the same key.
        let values = reg.values(&path, 4).unwrap();
        let build = values.iter().find(|v| v.name.same(&Name::from("CurrentBuildNumber"))).unwrap();
        assert_eq!(build.size, seen.size);
        assert_eq!(build.data.len(), seen.size.min(4));
    }

    #[test]
    fn missing_key_is_not_found() {
        let mut reg = WindowsRegistry;
        let missing = KeyPath::parse(r"HKLM\SOFTWARE\rsvc-no-such-registry-key-ever").unwrap();
        assert_eq!(reg.key(&missing), Err(SourceError::NotFound));
        assert_eq!(reg.keys(&missing), Err(SourceError::NotFound));
        assert_eq!(reg.values(&missing, 64), Err(SourceError::NotFound));
    }

    #[test]
    fn security_is_denied_for_non_administrators() {
        if crate::privilege::is_raised().unwrap_or(false) {
            return;
        }
        let mut reg = WindowsRegistry;
        let security = KeyPath::parse(r"HKLM\SECURITY").unwrap();
        assert_eq!(reg.key(&security), Err(SourceError::Denied));
        assert_eq!(reg.keys(&security), Err(SourceError::Denied));
    }

    #[test]
    fn current_control_set_is_a_link() {
        let mut reg = WindowsRegistry;
        let path = KeyPath::parse(r"HKLM\SYSTEM\CurrentControlSet").unwrap();
        let info = reg.key(&path).unwrap();
        let target = info.link.expect("CurrentControlSet should be a symbolic link");
        let text = visible(target.units());
        assert!(text.to_ascii_lowercase().contains("controlset"), "{text:?}");
        assert!(info.keys > 0);
    }

    #[test]
    fn zero_name_is_rejected_without_calling_windows() {
        let mut reg = WindowsRegistry;
        let bad = KeyPath::root(Root::LocalMachine).child(&Name::from("a\0b"));
        let expected = zero_name_error();
        assert_eq!(reg.key(&bad).unwrap_err(), expected);
        assert_eq!(reg.value(&KeyPath::root(Root::LocalMachine), &Name::from("a\0b")).unwrap_err(), expected);
    }

    #[test]
    fn classes_root_reports_real_places() {
        let mut reg = WindowsRegistry;
        let clsid = KeyPath::parse(r"HKCR\CLSID").unwrap();
        let info = reg.key(&clsid).unwrap();
        let machine = KeyPath::parse(r"HKLM\SOFTWARE\Classes\CLSID").unwrap();
        assert!(info.places.contains(&machine), "{:?}", info.places);

        let quick = reg.key_quick(&clsid).unwrap();
        assert!(quick.places.is_empty());
        assert_eq!(quick.keys, info.keys);
    }

    #[test]
    fn whole_code_page_and_local_file_time_work() {
        let mut reg = WindowsRegistry;
        let path = KeyPath::parse(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion").unwrap();
        let seen = reg.whole(&path, &Name::from("CurrentBuildNumber")).unwrap();
        assert!(seen.is_whole());

        assert!(to_code_page(&[]).is_empty());
        let ascii: Vec<u16> = "Hello\0World".encode_utf16().collect();
        assert_eq!(to_code_page(&ascii), b"Hello\0World");

        assert_eq!(local_file_time(0), "");
        let formatted = local_file_time(134_426_898_590_000_000);
        assert!(formatted.contains(" - "), "{formatted:?}");
        assert!(formatted.contains("26"), "{formatted:?}");
    }
}
