//! Registry value kinds, interpretation of raw bytes, and single-line summaries for the Data column.

use crate::registry::{path::Name, shown::visible};
use std::{fmt::Write as _, sync::Arc};

/// A Windows registry value type number, including unnamed ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Kind(pub u32);

impl Kind {
    pub const NONE: Self = Self(0);
    pub const SZ: Self = Self(1);
    pub const EXPAND_SZ: Self = Self(2);
    pub const BINARY: Self = Self(3);
    pub const DWORD: Self = Self(4);
    pub const DWORD_BIG_ENDIAN: Self = Self(5);
    pub const LINK: Self = Self(6);
    pub const MULTI_SZ: Self = Self(7);
    pub const RESOURCE_LIST: Self = Self(8);
    pub const FULL_RESOURCE_DESCRIPTOR: Self = Self(9);
    pub const RESOURCE_REQUIREMENTS_LIST: Self = Self(10);
    pub const QWORD: Self = Self(11);

    /// The Windows constant name, or a hexadecimal number for unnamed kinds.
    pub fn name(self) -> String {
        match self.0 {
            0 => "REG_NONE".into(),
            1 => "REG_SZ".into(),
            2 => "REG_EXPAND_SZ".into(),
            3 => "REG_BINARY".into(),
            4 => "REG_DWORD".into(),
            5 => "REG_DWORD_BIG_ENDIAN".into(),
            6 => "REG_LINK".into(),
            7 => "REG_MULTI_SZ".into(),
            8 => "REG_RESOURCE_LIST".into(),
            9 => "REG_FULL_RESOURCE_DESCRIPTOR".into(),
            10 => "REG_RESOURCE_REQUIREMENTS_LIST".into(),
            11 => "REG_QWORD".into(),
            other => format!("0x{other:08x}"),
        }
    }

    /// Plain-English description for the Kind column.
    pub fn words(self) -> String {
        match self.0 {
            0 => "None".into(),
            1 => "Text".into(),
            2 => "Text with variables".into(),
            3 => "Binary".into(),
            4 => "Number, 32 bit".into(),
            5 => "Number, 32 bit, reversed".into(),
            6 => "Link".into(),
            7 => "List of texts".into(),
            8 => "Resource list".into(),
            9 => "Resource descriptor".into(),
            10 => "Resource requirements".into(),
            11 => "Number, 64 bit".into(),
            other => format!("Unknown kind 0x{other:08x}"),
        }
    }
}

/// A value as read from the registry. `data` may hold only the beginning; `size` is always the true length
/// in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueSeen {
    pub name: Name,
    pub kind: Kind,
    pub size: usize,
    pub data: Arc<[u8]>,
}

impl ValueSeen {
    /// Whether all bytes of the value are present in `data`.
    pub fn is_whole(&self) -> bool {
        self.data.len() == self.size
    }
}

/// How the raw bytes of a value are interpreted according to its kind and true size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Meaning {
    Text(Vec<u16>),
    Texts(Vec<Vec<u16>>),
    Number32(u32),
    Number64(u64),
    Bytes,
    Invalid(&'static str),
}

/// Interprets `data` using `kind` and the true `size` in bytes.
///
/// When `data` is shorter than `size`, nothing is assumed about the missing tail.
pub fn meaning(kind: Kind, data: &[u8], size: usize) -> Meaning {
    let is_whole = data.len() >= size;
    match kind {
        Kind::DWORD | Kind::DWORD_BIG_ENDIAN => {
            if size != 4 {
                return Meaning::Invalid("Not a valid 32-bit number");
            }
            let Ok(bytes) = data.get(..4).unwrap_or_default().try_into() else {
                return Meaning::Bytes;
            };
            let number = if kind == Kind::DWORD_BIG_ENDIAN {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            };
            Meaning::Number32(number)
        }
        Kind::QWORD => {
            if size != 8 {
                return Meaning::Invalid("Not a valid 64-bit number");
            }
            let Ok(bytes) = data.get(..8).unwrap_or_default().try_into() else {
                return Meaning::Bytes;
            };
            Meaning::Number64(u64::from_le_bytes(bytes))
        }
        Kind::SZ | Kind::EXPAND_SZ | Kind::LINK => {
            if !size.is_multiple_of(2) {
                return Meaning::Invalid("Not a valid text");
            }
            let mut units = utf16_units(data);
            if is_whole && units.last() == Some(&0) {
                units.pop();
            }
            Meaning::Text(units)
        }
        Kind::MULTI_SZ => {
            if !size.is_multiple_of(2) {
                return Meaning::Invalid("Not a valid text");
            }
            let units = utf16_units(data);
            let mut slice = units.as_slice();
            let trim = if is_whole { 2 } else { 1 };
            for _ in 0..trim {
                if let Some(rest) = slice.strip_suffix(&[0]) {
                    slice = rest;
                }
            }
            if slice.is_empty() {
                return Meaning::Texts(Vec::new());
            }
            Meaning::Texts(slice.split(|&unit| unit == 0).map(ToOwned::to_owned).collect())
        }
        _ => Meaning::Bytes,
    }
}

/// Decodes complete little-endian UTF-16 code units from `data`, ignoring any trailing odd byte.
pub fn utf16_units(data: &[u8]) -> Vec<u16> {
    let (pairs, _) = data.as_chunks::<2>();
    pairs.iter().copied().map(u16::from_le_bytes).collect()
}

/// Maximum characters shown in the Data column for text values.
const MAX_TEXT_CHARS: usize = 260;
/// Maximum bytes shown in hexadecimal in the Data column.
const MAX_HEX_BYTES: usize = 64;

/// Single-line text for the Data column.
pub fn summary(value: &ValueSeen) -> String {
    let whole = value.is_whole();
    match meaning(value.kind, &value.data, value.size) {
        Meaning::Text(units) => shorten(&visible(&units), !whole),
        Meaning::Texts(items) => {
            let joined = items.iter().map(|item| visible(item)).collect::<Vec<_>>().join(" · ");
            shorten(&joined, !whole)
        }
        Meaning::Number32(number) => format!("0x{number:08x} ({number})"),
        Meaning::Number64(number) => format!("0x{number:016x} ({number})"),
        Meaning::Bytes => bytes_summary(&value.data, value.size),
        Meaning::Invalid(reason) => format!("{reason}: {}", bytes_summary(&value.data, value.size)),
    }
}

fn shorten(text: &str, truncated: bool) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(MAX_TEXT_CHARS).collect();
    if chars.next().is_some() || truncated {
        out.push('…');
    }
    out
}

fn bytes_summary(data: &[u8], size: usize) -> String {
    if size == 0 {
        return "(zero-length binary value)".into();
    }
    let shown = data.len().min(MAX_HEX_BYTES);
    if shown == 0 {
        return format!("… {} {}", thousands(size), if size == 1 { "byte" } else { "bytes" });
    }
    let mut out = String::with_capacity(shown * 3);
    for (ix, &byte) in data[..shown].iter().enumerate() {
        if ix > 0 {
            out.push(' ');
        }
        let _ = write!(out, "{byte:02x}");
    }
    if size > shown {
        let _ = write!(out, " … {} bytes", thousands(size));
    }
    out
}

/// Formats a non-negative count with comma thousands separators, such as `"2,048"`.
pub fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (ix, digit) in digits.bytes().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(char::from(digit));
    }
    out
}
