//! Incremental export of a registry branch in `.reg` v5, `.reg` v4, and `regedit` text formats.
//!
//! Each [`Exporter::step`] visits one key through [`Walk`] and writes its block to `std::io::Write`,
//! allowing callers to report progress or stop cleanly between keys.

use crate::registry::{
    KeyInfo, RegistrySource,
    binary::ascii_char,
    path::{KeyPath, Name},
    value::{Kind, Meaning, ValueSeen, meaning, utf16_units},
    walk::{Step, Walk},
};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    io::{self, Write},
};

/// Maximum number of unreadable key paths stored in [`Exported::closed`].
pub const MAX_CLOSED_PATHS: usize = 100;

/// Column at which `reg export` breaks hex continuation lines after `xx,`.
const HEX_WRAP_COLUMN: usize = 77;
/// Value column alignment in `regedit` text export.
const TEXT_VALUE_COLUMN: usize = 19;
/// Width of the 16-byte hex section (`00 .. 07 - 08 .. 0f`) in text export.
const TEXT_HEX_WIDTH: usize = 49;

/// Output format produced by [`Exporter`].
pub enum Format<'a> {
    /// Windows Registry Editor Version 5.00 (UTF-16LE with BOM), matching `reg export` byte for byte.
    Reg5,
    /// `REGEDIT4` encoded with the caller's code page function.
    Reg4 { encode: &'a dyn Fn(&[u16]) -> Vec<u8> },
    /// Plain text matching `regedit` (UTF-16LE with BOM), with caller-formatted UTC file times.
    Text { format_time: &'a dyn Fn(u64) -> String },
}

/// Summary of what an [`Exporter`] wrote and what could not be exported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exported {
    pub keys: usize,
    pub values: usize,
    /// Up to [`MAX_CLOSED_PATHS`] keys that could not be opened or completely listed.
    pub closed: Vec<KeyPath>,
    /// Total number of unreadable or partially unreadable keys.
    pub closed_count: usize,
    /// Up to [`MAX_CLOSED_PATHS`] symbolic links not followed to prevent a cycle.
    pub links: Vec<KeyPath>,
    /// Total number of symbolic links not followed to prevent a cycle.
    pub links_count: usize,
    /// Number of values skipped because they exceeded `MOST_WHOLE` or failed when read whole.
    pub too_big: usize,
    /// Up to [`MAX_CLOSED_PATHS`] `(key, name)` pairs of values that could not be exported whole.
    pub too_big_values: Vec<(KeyPath, Name)>,
}

impl Exported {
    fn record_closed(&mut self, path: KeyPath) {
        self.closed_count += 1;
        if self.closed.len() < MAX_CLOSED_PATHS {
            self.closed.push(path);
        }
    }

    fn record_link(&mut self, path: KeyPath) {
        self.links_count += 1;
        if self.links.len() < MAX_CLOSED_PATHS {
            self.links.push(path);
        }
    }

    fn record_too_big(&mut self, path: KeyPath, name: Name) {
        self.too_big += 1;
        if self.too_big_values.len() < MAX_CLOSED_PATHS {
            self.too_big_values.push((path, name));
        }
    }
}

/// Writes one or more registry branches into one output stream, one key per [`step`](Self::step), with a
/// single header and one combined [`Exported`] report.
pub struct Exporter<'a> {
    walk: Option<Walk>,
    remaining: VecDeque<KeyPath>,
    format: Format<'a>,
    header_written: bool,
    done: bool,
    report: Exported,
    /// Reusable per-key byte buffer so each step performs a single write into the caller's sink.
    buf: Vec<u8>,
}

impl<'a> Exporter<'a> {
    /// Prepares an export covering each branch in `roots` in order, in `format`.
    pub fn new(roots: &[KeyPath], format: Format<'a>) -> Self {
        let mut remaining: VecDeque<KeyPath> = roots.iter().cloned().collect();
        let walk = remaining.pop_front().map(|first| Walk::new(&first));
        let done = walk.is_none();
        Self {
            walk,
            remaining,
            format,
            header_written: false,
            done,
            report: Exported::default(),
            buf: Vec::new(),
        }
    }

    /// `true` once every reachable key has been processed.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Current export counters and skipped paths.
    pub fn report(&self) -> &Exported {
        &self.report
    }

    /// Finishes and returns the accumulated [`Exported`] report.
    pub fn into_report(self) -> Exported {
        self.report
    }

    /// Processes the next key and writes its output to `out`.
    ///
    /// Returns `Ok(true)` while more keys remain and `Ok(false)` once the branch is finished.
    pub fn step(
        &mut self,
        source: &mut (impl RegistrySource + ?Sized),
        out: &mut (impl Write + ?Sized),
    ) -> io::Result<bool> {
        if self.done {
            return Ok(false);
        }

        self.buf.clear();
        if !self.header_written {
            self.header_written = true;
            write_header(&self.format, &mut self.buf);
        }

        let next_step = loop {
            let Some(walk) = &mut self.walk else {
                break None;
            };
            if let Some(step) = walk.next(source) {
                break Some(step);
            }
            match self.remaining.pop_front() {
                Some(next_root) => self.walk = Some(Walk::new(&next_root)),
                None => {
                    self.walk = None;
                    break None;
                }
            }
        };

        match next_step {
            None => {
                self.done = true;
            }
            Some(Step::Closed { path, .. }) => {
                // Keys that cannot be opened are reported but not written, matching `reg export`.
                self.report.record_closed(path);
            }
            Some(Step::Key { path, info, values, keys_error, link_not_followed }) => {
                self.report.keys += 1;
                if link_not_followed {
                    self.report.record_link(path.clone());
                }
                let values_failed = values.is_err();
                if values_failed || keys_error.is_some() {
                    self.report.record_closed(path.clone());
                }
                let list = values.unwrap_or_default();
                let mut whole_values = Vec::with_capacity(list.len());
                for value in list {
                    if value.is_whole() {
                        self.report.values += 1;
                        whole_values.push(value);
                    } else {
                        // Fetch values over MOST_DATA one by one up to MOST_WHOLE so large values export.
                        match source.whole(&path, &value.name) {
                            Ok(full) if full.is_whole() => {
                                self.report.values += 1;
                                whole_values.push(full);
                            }
                            _ => self.report.record_too_big(path.clone(), value.name),
                        }
                    }
                }
                write_key(&self.format, &path, &info, &whole_values, &mut self.buf);
            }
        }

        if !self.buf.is_empty() {
            out.write_all(&self.buf)?;
        }
        if self.walk.as_ref().is_none_or(Walk::is_done) && self.remaining.is_empty() {
            self.done = true;
        }
        Ok(!self.done)
    }
}

fn write_header(format: &Format<'_>, out: &mut Vec<u8>) {
    match format {
        Format::Reg5 => {
            push_bom(out);
            push_utf16_str(out, "Windows Registry Editor Version 5.00\r\n\r\n");
        }
        Format::Reg4 { .. } => {
            out.extend_from_slice(b"REGEDIT4\r\n\r\n");
        }
        Format::Text { .. } => {
            push_bom(out);
        }
    }
}

fn write_key(format: &Format<'_>, path: &KeyPath, info: &KeyInfo, values: &[ValueSeen], out: &mut Vec<u8>) {
    match format {
        Format::Reg5 => write_reg5_key(path, values, out),
        Format::Reg4 { encode } => write_reg4_key(path, values, *encode, out),
        Format::Text { format_time } => write_text_key(path, info, values, *format_time, out),
    }
}

fn write_reg5_key(path: &KeyPath, values: &[ValueSeen], out: &mut Vec<u8>) {
    push_utf16_unit(out, u16::from(b'['));
    push_key_path_utf16(out, path);
    push_utf16_str(out, "]\r\n");

    for value in values {
        let col = write_reg5_name(out, &value.name);
        match value.kind {
            Kind::SZ => {
                let units = sz_units(&value.data);
                push_utf16_unit(out, u16::from(b'"'));
                push_sz_utf16(out, &units);
                push_utf16_str(out, "\"\r\n");
            }
            Kind::DWORD => {
                if let Ok(bytes) = <[u8; 4]>::try_from(value.data.as_ref()) {
                    let number = u32::from_le_bytes(bytes);
                    push_utf16_str(out, &format!("dword:{number:08x}\r\n"));
                } else {
                    write_hex_utf16(out, col, "hex(4):", &value.data);
                }
            }
            Kind::BINARY => write_hex_utf16(out, col, "hex:", &value.data),
            other => {
                let prefix = format!("hex({:x}):", other.0);
                write_hex_utf16(out, col, &prefix, &value.data);
            }
        }
    }

    push_utf16_str(out, "\r\n");
}

fn write_reg5_name(out: &mut Vec<u8>, name: &Name) -> usize {
    if name.is_empty() {
        push_utf16_str(out, "@=");
        return 2;
    }
    push_utf16_unit(out, u16::from(b'"'));
    let escaped = push_escaped_utf16(out, name.units());
    push_utf16_str(out, "\"=");
    escaped + 3
}

fn write_hex_utf16(out: &mut Vec<u8>, start_col: usize, prefix: &str, data: &[u8]) {
    push_utf16_str(out, prefix);
    let mut col = start_col + prefix.len();
    for (ix, &byte) in data.iter().enumerate() {
        let is_last = ix + 1 == data.len();
        push_hex_byte_utf16(out, byte);
        col += 2;
        if !is_last {
            push_utf16_unit(out, u16::from(b','));
            col += 1;
            if col >= HEX_WRAP_COLUMN {
                push_utf16_str(out, "\\\r\n  ");
                col = 2;
            }
        }
    }
    push_utf16_str(out, "\r\n");
}

fn write_reg4_key(
    path: &KeyPath,
    values: &[ValueSeen],
    encode: &dyn Fn(&[u16]) -> Vec<u8>,
    out: &mut Vec<u8>,
) {
    out.push(b'[');
    out.extend_from_slice(path.root.name().as_bytes());
    for part in path.names.iter() {
        out.push(b'\\');
        out.extend(encode_units(part.units(), encode));
    }
    out.extend_from_slice(b"]\r\n");

    for value in values {
        let col = write_reg4_name(out, &value.name, encode);
        match value.kind {
            Kind::SZ => {
                let units = sz_units(&value.data);
                out.push(b'"');
                out.extend(encode_sz(&units, encode));
                out.extend_from_slice(b"\"\r\n");
            }
            Kind::DWORD => {
                if let Ok(bytes) = <[u8; 4]>::try_from(value.data.as_ref()) {
                    let number = u32::from_le_bytes(bytes);
                    out.extend_from_slice(format!("dword:{number:08x}\r\n").as_bytes());
                } else {
                    write_hex_bytes(out, col, "hex(4):", &value.data);
                }
            }
            Kind::BINARY => write_hex_bytes(out, col, "hex:", &value.data),
            Kind::EXPAND_SZ | Kind::MULTI_SZ => {
                let prefix = format!("hex({:x}):", value.kind.0);
                // Convert valid UTF-16LE text bytes into the target code page for REGEDIT4.
                if value.data.len().is_multiple_of(2) {
                    let converted = encode_units(&utf16_units(&value.data), encode);
                    write_hex_bytes(out, col, &prefix, &converted);
                } else {
                    write_hex_bytes(out, col, &prefix, &value.data);
                }
            }
            other => {
                let prefix = format!("hex({:x}):", other.0);
                write_hex_bytes(out, col, &prefix, &value.data);
            }
        }
    }

    out.extend_from_slice(b"\r\n");
}

fn write_reg4_name(out: &mut Vec<u8>, name: &Name, encode: &dyn Fn(&[u16]) -> Vec<u8>) -> usize {
    if name.is_empty() {
        out.extend_from_slice(b"@=");
        return 2;
    }
    let encoded = encode_escaped(name.units(), encode);
    out.push(b'"');
    out.extend_from_slice(&encoded);
    out.extend_from_slice(b"\"=");
    encoded.len() + 3
}

fn write_hex_bytes(out: &mut Vec<u8>, start_col: usize, prefix: &str, data: &[u8]) {
    out.extend_from_slice(prefix.as_bytes());
    let mut col = start_col + prefix.len();
    for (ix, &byte) in data.iter().enumerate() {
        let is_last = ix + 1 == data.len();
        out.extend_from_slice(&hex_pair(byte));
        col += 2;
        if !is_last {
            out.push(b',');
            col += 1;
            if col >= HEX_WRAP_COLUMN {
                out.extend_from_slice(b"\\\r\n  ");
                col = 2;
            }
        }
    }
    out.extend_from_slice(b"\r\n");
}

fn write_text_key(
    path: &KeyPath,
    info: &KeyInfo,
    values: &[ValueSeen],
    format_time: &dyn Fn(u64) -> String,
    out: &mut Vec<u8>,
) {
    push_text_label(out, "Key Name:");
    push_key_path_utf16(out, path);
    push_utf16_str(out, "\r\n");

    push_text_label(out, "Class Name:");
    if info.class.is_empty() {
        push_utf16_str(out, "<NO CLASS>");
    } else {
        push_utf16_units(out, info.class.units());
    }
    push_utf16_str(out, "\r\n");

    push_text_label(out, "Last Write Time:");
    push_utf16_str(out, &format_time(info.written));
    push_utf16_str(out, "\r\n");

    for (ix, value) in values.iter().enumerate() {
        push_utf16_str(out, &format!("Value {ix}\r\n"));

        push_text_label(out, "  Name:");
        if value.name.is_empty() {
            push_utf16_str(out, "<NO NAME>");
        } else {
            push_utf16_units(out, value.name.units());
        }
        push_utf16_str(out, "\r\n");

        push_text_label(out, "  Type:");
        push_utf16_str(out, &value.kind.name());
        push_utf16_str(out, "\r\n");

        push_text_label(out, "  Data:");
        write_text_data(out, value);
        push_utf16_str(out, "\r\n");
    }

    push_utf16_str(out, "\r\n");
}

fn push_text_label(out: &mut Vec<u8>, label: &str) {
    push_utf16_str(out, label);
    for _ in label.len()..TEXT_VALUE_COLUMN {
        push_utf16_unit(out, u16::from(b' '));
    }
}

fn write_text_data(out: &mut Vec<u8>, value: &ValueSeen) {
    match meaning(value.kind, &value.data, value.size) {
        Meaning::Text(units) => {
            push_utf16_units(out, &units);
            push_utf16_str(out, "\r\n");
        }
        Meaning::Texts(items) => {
            if let Some((first, rest)) = items.split_first() {
                push_utf16_units(out, first);
                push_utf16_str(out, "\r\n");
                for item in rest {
                    for _ in 0..TEXT_VALUE_COLUMN {
                        push_utf16_unit(out, u16::from(b' '));
                    }
                    push_utf16_units(out, item);
                    push_utf16_str(out, "\r\n");
                }
            } else {
                push_utf16_str(out, "\r\n");
            }
        }
        Meaning::Number32(n) => {
            push_utf16_str(out, &format!("0x{n:x}\r\n"));
        }
        Meaning::Number64(n) => {
            push_utf16_str(out, &format!("0x{n:x}\r\n"));
        }
        Meaning::Bytes | Meaning::Invalid(_) => {
            push_utf16_str(out, "\r\n");
            write_text_bytes(out, &value.data);
        }
    }
}

fn write_text_bytes(out: &mut Vec<u8>, data: &[u8]) {
    let mut line = String::with_capacity(80);
    for (row_ix, chunk) in data.chunks(16).enumerate() {
        line.clear();
        let offset = row_ix * 16;
        let _ = write!(line, "{offset:08x}   ");
        let hex_start = line.len();
        for (ix, &byte) in chunk.iter().enumerate() {
            if ix == 8 {
                line.push_str(" - ");
            } else if ix > 0 {
                line.push(' ');
            }
            let _ = write!(line, "{byte:02x}");
        }
        let hex_len = line.len() - hex_start;
        for _ in hex_len..TEXT_HEX_WIDTH {
            line.push(' ');
        }
        line.push_str("  ");
        for &byte in chunk {
            line.push(ascii_char(byte));
        }
        line.push_str("\r\n");
        push_utf16_str(out, &line);
    }
}

/// Extracts the UTF-16 units of a `REG_SZ` up to the first zero, ignoring any trailing odd byte.
///
/// Windows `reg export` always writes `REG_SZ` as quoted text, never as `hex(1):`.
fn sz_units(data: &[u8]) -> Vec<u16> {
    let mut units = utf16_units(data);
    if let Some(zero) = units.iter().position(|&unit| unit == 0) {
        units.truncate(zero);
    }
    units
}

/// Encodes `units` through `encode`, preserving every `0` unit as a single `0` byte.
fn encode_units(units: &[u16], encode: &dyn Fn(&[u16]) -> Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len());
    for (ix, part) in units.split(|&u| u == 0).enumerate() {
        if ix > 0 {
            out.push(0);
        }
        if !part.is_empty() {
            out.extend(encode(part));
        }
    }
    out
}

/// Escapes `\` and `"` on UTF-16 units before encoding so DBCS trail bytes cannot be misidentified.
fn encode_escaped(units: &[u16], encode: &dyn Fn(&[u16]) -> Vec<u8>) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(units.len());
    for &unit in units {
        if unit == u16::from(b'\\') || unit == u16::from(b'"') {
            escaped.push(u16::from(b'\\'));
        }
        escaped.push(unit);
    }
    encode_units(&escaped, encode)
}

/// Escapes `\` and `"` and turns bare `\n` into `\r\n` on UTF-16 units before code-page encoding.
fn encode_sz(units: &[u16], encode: &dyn Fn(&[u16]) -> Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len());
    let mut prev = 0u16;
    for &unit in units {
        if unit == u16::from(b'\n') && prev != u16::from(b'\r') {
            out.push(u16::from(b'\r'));
        } else if unit == u16::from(b'\\') || unit == u16::from(b'"') {
            out.push(u16::from(b'\\'));
        }
        out.push(unit);
        prev = unit;
    }
    encode_units(&out, encode)
}

fn push_bom(out: &mut Vec<u8>) {
    out.extend_from_slice(&0xFEFFu16.to_le_bytes());
}

fn push_utf16_unit(out: &mut Vec<u8>, unit: u16) {
    out.extend_from_slice(&unit.to_le_bytes());
}

fn push_utf16_units(out: &mut Vec<u8>, units: &[u16]) {
    for &unit in units {
        push_utf16_unit(out, unit);
    }
}

fn push_utf16_str(out: &mut Vec<u8>, text: &str) {
    for unit in text.encode_utf16() {
        push_utf16_unit(out, unit);
    }
}

fn push_key_path_utf16(out: &mut Vec<u8>, path: &KeyPath) {
    push_utf16_str(out, path.root.name());
    for part in path.names.iter() {
        push_utf16_unit(out, u16::from(b'\\'));
        push_utf16_units(out, part.units());
    }
}

/// Writes `units` with `\` and `"` preceded by `\` and bare `\n` normalized to `\r\n`.
fn push_sz_utf16(out: &mut Vec<u8>, units: &[u16]) {
    let mut prev = 0u16;
    for &unit in units {
        if unit == u16::from(b'\n') && prev != u16::from(b'\r') {
            push_utf16_unit(out, u16::from(b'\r'));
        } else if unit == u16::from(b'\\') || unit == u16::from(b'"') {
            push_utf16_unit(out, u16::from(b'\\'));
        }
        push_utf16_unit(out, unit);
        prev = unit;
    }
}

/// Writes `units` with `\` and `"` preceded by `\` and returns the number of emitted UTF-16 units.
fn push_escaped_utf16(out: &mut Vec<u8>, units: &[u16]) -> usize {
    let mut count = 0;
    for &unit in units {
        if unit == u16::from(b'\\') || unit == u16::from(b'"') {
            push_utf16_unit(out, u16::from(b'\\'));
            count += 1;
        }
        push_utf16_unit(out, unit);
        count += 1;
    }
    count
}

fn push_hex_byte_utf16(out: &mut Vec<u8>, byte: u8) {
    let [hi, lo] = hex_pair(byte);
    push_utf16_unit(out, u16::from(hi));
    push_utf16_unit(out, u16::from(lo));
}

fn hex_pair(byte: u8) -> [u8; 2] {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    [DIGITS[usize::from(byte >> 4)], DIGITS[usize::from(byte & 0x0F)]]
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
