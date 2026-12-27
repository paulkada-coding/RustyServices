//! Turning raw UTF-16 units into a single visible line where nothing deceptive can hide.

use std::fmt::Write as _;

enum Replacement {
    Sign(char),
    Code(u32),
}

fn replace_char(c: char) -> Option<Replacement> {
    match c as u32 {
        code @ 0x00..=0x1F => char::from_u32(0x2400 + code).map(Replacement::Sign),
        0x7F => Some(Replacement::Sign('\u{2421}')),
        code @ (0x0080..=0x009F
        | 0x00AD
        | 0x061C
        | 0x180E
        | 0x200B..=0x200F
        | 0x2028..=0x202E
        | 0x2060..=0x206F
        | 0xFEFF) => Some(Replacement::Code(code)),
        _ => None,
    }
}

/// Renders UTF-16 units as one line where control, invisible, direction, and invalid units become visible
/// signs.
///
/// Nothing is removed: someone inspecting the registry needs to see what is really there.
pub fn visible(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len());
    for item in char::decode_utf16(units.iter().copied()) {
        match item {
            Err(unpaired) => {
                let _ = write!(out, "‹{:04X}›", unpaired.unpaired_surrogate());
            }
            Ok(c) => match replace_char(c) {
                None => out.push(c),
                Some(Replacement::Sign(sign)) => out.push(sign),
                Some(Replacement::Code(code)) => {
                    let _ = write!(out, "‹{code:04X}›");
                }
            },
        }
    }
    out
}

/// `true` if [`visible`] had to replace at least one character or unpaired surrogate.
pub fn is_deceiving(units: &[u16]) -> bool {
    char::decode_utf16(units.iter().copied()).any(|item| match item {
        Err(_) => true,
        Ok(c) => replace_char(c).is_some(),
    })
}
