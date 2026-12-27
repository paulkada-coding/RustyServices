//! Formats raw value bytes one row at a time for the binary viewer.
//!
//! Each row covers [`BYTES_PER_ROW`] bytes and is computed independently so large values (up to 1 MB)
//! can be rendered on demand without formatting the whole buffer up front.

use std::fmt::Write as _;

/// Number of raw bytes shown on each row regardless of [`Width`].
pub const BYTES_PER_ROW: usize = 16;

/// Element size for grouping little-endian values on each row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Width {
    #[default]
    One,
    Two,
    Four,
    Eight,
}

impl Width {
    /// Number of bytes per formatted value.
    pub fn bytes(self) -> usize {
        match self {
            Self::One => 1,
            Self::Two => 2,
            Self::Four => 4,
            Self::Eight => 8,
        }
    }
}

/// One formatted row of binary data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Byte offset of the first byte in this row.
    pub offset: usize,
    /// Zero-padded 8-digit lowercase hexadecimal offset.
    pub offset_text: String,
    /// Little-endian hexadecimal groups separated by single spaces.
    pub hex: String,
    /// Printable ASCII characters (`0x20..=0x7E`), with `.` for every other byte.
    pub chars: String,
}

/// Total number of rows needed to display `len` bytes.
pub fn rows(len: usize) -> usize {
    len.div_ceil(BYTES_PER_ROW)
}

/// Formats row `index` of `data` with elements of `width` bytes in little-endian order.
///
/// Out-of-range indices return an empty row at the saturated offset without panicking.
pub fn row(data: &[u8], width: Width, index: usize) -> Row {
    let offset = index.saturating_mul(BYTES_PER_ROW);
    let offset_text = format!("{offset:08x}");
    let Some(tail) = data.get(offset..) else {
        return Row { offset, offset_text, hex: String::new(), chars: String::new() };
    };
    let slice = &tail[..tail.len().min(BYTES_PER_ROW)];

    let step = width.bytes();
    let mut hex = String::with_capacity(BYTES_PER_ROW * 3);
    for (ix, chunk) in slice.chunks(step).enumerate() {
        if ix > 0 {
            hex.push(' ');
        }
        // Reverse each chunk so multi-byte little-endian values read most-significant byte first,
        // without fabricating zero bytes on a partial trailing chunk.
        for &byte in chunk.iter().rev() {
            let _ = write!(hex, "{byte:02x}");
        }
    }

    let mut chars = String::with_capacity(slice.len());
    for &byte in slice {
        chars.push(ascii_char(byte));
    }

    Row { offset, offset_text, hex, chars }
}

/// Printable ASCII byte as a character, or `.` for control and non-ASCII bytes.
pub(crate) fn ascii_char(byte: u8) -> char {
    if (0x20..=0x7E).contains(&byte) { char::from(byte) } else { '.' }
}

#[cfg(test)]
#[path = "binary_tests.rs"]
mod tests;
