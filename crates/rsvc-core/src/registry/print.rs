//! Streaming pagination of `Exporter`'s UTF-16LE text output for printing.
//!
//! Keeps at most one page of lines in memory at a time: wraps long lines with a 4-space continuation
//! indent, never splits a UTF-16 surrogate pair, expands tabs to spaces, replaces control characters with
//! `.`, and places a footer with the key on the left and the page number on the right.

use crate::registry::{
    export::Exported,
    path::{KeyPath, Name},
};

const CONTINUATION_INDENT: usize = 4;
const TAB_WIDTH: usize = 4;
const MIN_COLUMNS: usize = 8;

/// Summary of a completed print job, mirroring [`Exported`] with the printed page count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printed {
    pub keys: usize,
    pub pages: usize,
    pub closed: Vec<KeyPath>,
    pub closed_count: usize,
    pub links: Vec<KeyPath>,
    pub links_count: usize,
    pub too_big: usize,
    pub too_big_values: Vec<(KeyPath, Name)>,
}

impl Printed {
    pub fn from_exported(exported: Exported, pages: usize) -> Self {
        Self {
            keys: exported.keys,
            pages,
            closed: exported.closed,
            closed_count: exported.closed_count,
            links: exported.links,
            links_count: exported.links_count,
            too_big: exported.too_big,
            too_big_values: exported.too_big_values,
        }
    }
}

/// Converts streaming UTF-16LE text chunks into fixed-size pages without buffering the whole document.
pub struct Pages {
    footer_left: String,
    columns: usize,
    lines_per_page: usize,
    body_lines: usize,
    page_number: usize,
    seen_bom: bool,
    pending_byte: Option<u8>,
    pending_high: Option<u16>,
    pending_cr: bool,
    line: String,
    line_cols: usize,
    has_line_content: bool,
    page: Vec<String>,
}

impl Pages {
    /// Creates a paginator for pages of `columns` characters by `lines_per_page` lines.
    pub fn new(footer_left: impl Into<String>, columns: usize, lines_per_page: usize) -> Self {
        let columns = columns.max(MIN_COLUMNS);
        let lines_per_page = lines_per_page.max(1);
        let body_lines = if lines_per_page >= 3 { lines_per_page - 2 } else { 1 };
        let footer_left = sanitize_single_line(&footer_left.into());
        Self {
            footer_left,
            columns,
            lines_per_page,
            body_lines,
            page_number: 0,
            seen_bom: false,
            pending_byte: None,
            pending_high: None,
            pending_cr: false,
            line: String::new(),
            line_cols: 0,
            has_line_content: false,
            page: Vec::with_capacity(lines_per_page),
        }
    }

    /// Number of complete pages emitted so far.
    pub fn pages_emitted(&self) -> usize {
        self.page_number
    }

    /// Feeds raw UTF-16LE bytes (as written by [`crate::registry::export::Exporter`] in `Format::Text`),
    /// invoking `emit` for every full page ready to print.
    pub fn push_bytes<E>(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(&[String]) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut slice = bytes;
        if let Some(lo) = self.pending_byte.take() {
            if let Some((&hi, rest)) = slice.split_first() {
                self.push_unit(u16::from_le_bytes([lo, hi]), &mut emit)?;
                slice = rest;
            } else {
                self.pending_byte = Some(lo);
                return Ok(());
            }
        }
        let (pairs, tail) = slice.as_chunks::<2>();
        for &pair in pairs {
            self.push_unit(u16::from_le_bytes(pair), &mut emit)?;
        }
        if let Some(&odd) = tail.first() {
            self.pending_byte = Some(odd);
        }
        Ok(())
    }

    /// Flushes any trailing line or incomplete UTF-16 sequence and emits the final partial page, if any.
    pub fn finish<E>(&mut self, mut emit: impl FnMut(&[String]) -> Result<(), E>) -> Result<(), E> {
        if self.pending_byte.take().is_some() {
            self.push_char('\u{FFFD}', &mut emit)?;
        }
        if self.pending_high.take().is_some() {
            self.push_char('\u{FFFD}', &mut emit)?;
        }
        if self.pending_cr {
            self.pending_cr = false;
            self.finish_line(&mut emit)?;
        } else if self.has_line_content {
            self.finish_line(&mut emit)?;
        }
        if !self.page.is_empty() {
            self.flush_page(&mut emit)?;
        }
        Ok(())
    }

    fn push_unit<E>(
        &mut self,
        unit: u16,
        emit: &mut impl FnMut(&[String]) -> Result<(), E>,
    ) -> Result<(), E> {
        if !self.seen_bom {
            self.seen_bom = true;
            if unit == 0xFEFF {
                return Ok(());
            }
        }

        if let Some(high) = self.pending_high.take() {
            if (0xDC00..=0xDFFF).contains(&unit) {
                let code = 0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(unit) - 0xDC00);
                let ch = char::from_u32(code).unwrap_or('\u{FFFD}');
                return self.push_char(ch, emit);
            }
            // Previous high surrogate was unpaired; emit replacement then continue with `unit`.
            self.push_char('\u{FFFD}', emit)?;
        }

        if (0xD800..=0xDBFF).contains(&unit) {
            self.pending_high = Some(unit);
            return Ok(());
        }
        if (0xDC00..=0xDFFF).contains(&unit) {
            return self.push_char('\u{FFFD}', emit);
        }
        let ch = char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}');
        self.push_char(ch, emit)
    }

    fn push_char<E>(&mut self, ch: char, emit: &mut impl FnMut(&[String]) -> Result<(), E>) -> Result<(), E> {
        if self.pending_cr {
            self.pending_cr = false;
            self.finish_line(emit)?;
            if ch == '\n' {
                return Ok(());
            }
        }
        match ch {
            '\r' => {
                self.pending_cr = true;
                Ok(())
            }
            '\n' => self.finish_line(emit),
            '\t' => {
                let spaces = TAB_WIDTH - (self.line_cols % TAB_WIDTH);
                for _ in 0..spaces {
                    self.push_visible(' ', emit)?;
                }
                Ok(())
            }
            other if other.is_control() => self.push_visible('.', emit),
            other => self.push_visible(other, emit),
        }
    }

    fn push_visible<E>(
        &mut self,
        ch: char,
        emit: &mut impl FnMut(&[String]) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.line_cols >= self.columns {
            let wrapped = std::mem::take(&mut self.line);
            self.push_page_line(wrapped, emit)?;
            self.line.push_str("    ");
            self.line_cols = CONTINUATION_INDENT;
        }
        self.line.push(ch);
        self.line_cols += 1;
        self.has_line_content = true;
        Ok(())
    }

    fn finish_line<E>(&mut self, emit: &mut impl FnMut(&[String]) -> Result<(), E>) -> Result<(), E> {
        let finished = std::mem::take(&mut self.line);
        self.line_cols = 0;
        self.has_line_content = false;
        self.push_page_line(finished, emit)
    }

    fn push_page_line<E>(
        &mut self,
        line: String,
        emit: &mut impl FnMut(&[String]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.page.push(line);
        if self.page.len() >= self.body_lines {
            self.flush_page(emit)?;
        }
        Ok(())
    }

    fn flush_page<E>(&mut self, emit: &mut impl FnMut(&[String]) -> Result<(), E>) -> Result<(), E> {
        self.page_number += 1;
        if self.lines_per_page >= 2 {
            while self.page.len() < self.body_lines {
                self.page.push(String::new());
            }
            if self.lines_per_page >= 3 {
                self.page.push(String::new());
            }
            self.page.push(format_footer(&self.footer_left, self.page_number, self.columns));
        }
        let result = emit(&self.page);
        self.page.clear();
        result
    }
}

fn sanitize_single_line(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\t' | '\r' | '\n' => ' ',
            other if other.is_control() => '.',
            other => other,
        })
        .collect()
}

/// Formats the bottom footer line: key on the left, page number on the right, padded to `columns`.
pub fn format_footer(left: &str, page_number: usize, columns: usize) -> String {
    let right = format!("Page {page_number}");
    let right_len = right.chars().count();
    if right_len >= columns {
        return right.chars().take(columns).collect();
    }
    let max_left = columns.saturating_sub(right_len + 2);
    let left_chars: Vec<char> = left.chars().collect();
    let shown_left: String = if left_chars.len() <= max_left {
        left.to_owned()
    } else if max_left >= 2 {
        let mut out: String = left_chars[..max_left - 1].iter().collect();
        out.push('…');
        out
    } else {
        left_chars.into_iter().take(max_left).collect()
    };
    let left_len = shown_left.chars().count();
    let gap = columns.saturating_sub(left_len + right_len);
    format!("{shown_left}{}{right}", " ".repeat(gap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_utf16le(text: &str, with_bom: bool) -> Vec<u8> {
        let mut out = Vec::new();
        if with_bom {
            out.extend_from_slice(&[0xFF, 0xFE]);
        }
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }

    #[test]
    fn wraps_long_lines_with_four_space_indent_and_never_splits_surrogates() {
        // 10-column page; emoji 😀 is a UTF-16 surrogate pair placed right across the wrap boundary.
        let text = "123456789😀XYZ\r\n";
        let bytes = to_utf16le(text, true);
        let mut pages = Pages::new("HKLM\\Demo", 10, 6);
        let mut out = Vec::new();
        // Feed 1 byte at a time to test splitting inside UTF-16 units, surrogate pairs, and CRLF.
        for b in &bytes {
            pages
                .push_bytes(std::slice::from_ref(b), |p| -> Result<(), ()> {
                    out.push(p.to_vec());
                    Ok(())
                })
                .unwrap();
        }
        pages
            .finish(|p| -> Result<(), ()> {
                out.push(p.to_vec());
                Ok(())
            })
            .unwrap();

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), 6);
        assert_eq!(out[0][0], "123456789😀");
        assert_eq!(out[0][1], "    XYZ");
        assert_eq!(out[0][5].chars().count(), 10);
        assert!(out[0][5].ends_with("Page 1"));
    }

    #[test]
    fn expands_tabs_replaces_controls_and_paginates_with_footer() {
        let text = "a\tb\x01\x07\r\nline2\r\nline3\r\nline4\r\n";
        let bytes = to_utf16le(text, true);
        // 5 lines per page => 3 body lines + 1 blank + 1 footer.
        let mut pages = Pages::new(r"HKEY_LOCAL_MACHINE\SOFTWARE", 40, 5);
        let mut out = Vec::new();
        pages
            .push_bytes(&bytes, |p| -> Result<(), ()> {
                out.push(p.to_vec());
                Ok(())
            })
            .unwrap();
        pages
            .finish(|p| -> Result<(), ()> {
                out.push(p.to_vec());
                Ok(())
            })
            .unwrap();

        assert_eq!(out.len(), 2);
        assert_eq!(out[0][0], "a   b..");
        assert_eq!(out[0][1], "line2");
        assert_eq!(out[0][2], "line3");
        assert_eq!(out[0][3], "");
        assert!(out[0][4].starts_with(r"HKEY_LOCAL_MACHINE\SOFTWARE"));
        assert!(out[0][4].ends_with("Page 1"));
        assert_eq!(out[0][4].chars().count(), 40);

        assert_eq!(out[1][0], "line4");
        assert_eq!(out[1][1], "");
        assert_eq!(out[1][2], "");
        assert_eq!(out[1][3], "");
        assert!(out[1][4].ends_with("Page 2"));
        assert_eq!(pages.pages_emitted(), 2);
    }

    #[test]
    fn split_crlf_and_empty_branch_emit_expected_pages() {
        // Split right between CR and LF across two chunks.
        let part1 = to_utf16le("first\r", true);
        let part2 = to_utf16le("\nsecond\r\n", false);
        let mut pages = Pages::new("Key", 20, 5);
        let mut out = Vec::new();
        pages
            .push_bytes(&part1, |p| -> Result<(), ()> {
                out.push(p.to_vec());
                Ok(())
            })
            .unwrap();
        pages
            .push_bytes(&part2, |p| -> Result<(), ()> {
                out.push(p.to_vec());
                Ok(())
            })
            .unwrap();
        pages
            .finish(|p| -> Result<(), ()> {
                out.push(p.to_vec());
                Ok(())
            })
            .unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0][0], "first");
        assert_eq!(out[0][1], "second");
        assert_eq!(out[0][2], "");

        // Empty branch (BOM only or 0 bytes) emits zero pages.
        let mut empty = Pages::new("Empty", 20, 5);
        let mut empty_out = Vec::new();
        empty
            .push_bytes(&[0xFF, 0xFE], |p| -> Result<(), ()> {
                empty_out.push(p.to_vec());
                Ok(())
            })
            .unwrap();
        empty
            .finish(|p| -> Result<(), ()> {
                empty_out.push(p.to_vec());
                Ok(())
            })
            .unwrap();
        assert!(empty_out.is_empty());
        assert_eq!(empty.pages_emitted(), 0);
    }
}
