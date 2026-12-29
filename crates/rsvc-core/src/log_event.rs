//! Complete data of one Windows event, and pure functions to show, indent and copy it. No Windows code:
//! everything here is tested on invented data.

use crate::{
    events::visible,
    logs::{Level, Sentence},
    source::Problem,
    time::LocalTime,
};
use std::sync::Arc;

/// Maximum characters kept for a single event value or multi-line sentence.
pub const MAX_VALUE_CHARS: usize = 32_768;
/// Maximum characters kept for the event XML.
pub const MAX_XML_CHARS: usize = 512 * 1024;

pub const FIELD_LEVEL: &str = "Level";
pub const FIELD_KEYWORDS: &str = "Keywords";
pub const FIELD_TIME: &str = "Date and time";
pub const FIELD_SOURCE: &str = "Source";
pub const FIELD_ID: &str = "Event ID";
pub const FIELD_TASK: &str = "Task category";
pub const FIELD_USER: &str = "User";
pub const FIELD_OPCODE: &str = "Operational code";
pub const FIELD_LOG: &str = "Log";
pub const FIELD_COMPUTER: &str = "Computer";
pub const FIELD_PROCESS_ID: &str = "Process ID";
pub const FIELD_THREAD_ID: &str = "Thread ID";
pub const FIELD_PROCESSOR_ID: &str = "Processor ID";
pub const FIELD_SESSION_ID: &str = "Session ID";
pub const FIELD_KERNEL_TIME: &str = "Kernel time";
pub const FIELD_USER_TIME: &str = "User time";
pub const FIELD_PROCESSOR_TIME: &str = "Processor time";
pub const FIELD_CORRELATION_ID: &str = "Correlation ID";
pub const FIELD_RELATIVE_CORRELATION_ID: &str = "Relative correlation ID";
pub const FIELD_EVENT_SOURCE_NAME: &str = "Event source name";
pub const FIELD_SENTENCE: &str = "Sentence";
pub const FIELD_RECORD_NUMBER: &str = "Record number";
pub const FIELD_VERSION: &str = "Version";
pub const FIELD_QUALIFIERS: &str = "Qualifiers";

const CUT_SUFFIX: &str = "… (cut)";
const XML_CUT_SUFFIX: &str = "\n… (cut)";

/// Formats a Windows GUID packed in canonical big-endian field order as `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`.
pub fn format_guid(guid: u128) -> String {
    let d1 = (guid >> 96) as u32;
    let d2 = (guid >> 80) as u16;
    let d3 = (guid >> 64) as u16;
    let d4 = (guid >> 48) as u16;
    let d5 = (guid as u64) & 0x0000_FFFF_FFFF_FFFF;
    format!("{{{d1:08x}-{d2:04x}-{d3:04x}-{d4:04x}-{d5:012x}}}")
}

/// Parses a GUID with or without surrounding braces (`{8-4-4-4-12}`) into the layout used by [`format_guid`].
pub fn parse_guid(text: &str) -> Option<u128> {
    let inner = text.trim();
    let inner = inner.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or(inner);
    let mut parts = inner.split('-');
    let (p1, p2, p3, p4, p5) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || (p1.len(), p2.len(), p3.len(), p4.len(), p5.len()) != (8, 4, 4, 4, 12) {
        return None;
    }
    let d1 = u32::from_str_radix(p1, 16).ok()?;
    let d2 = u16::from_str_radix(p2, 16).ok()?;
    let d3 = u16::from_str_radix(p3, 16).ok()?;
    let d4 = u16::from_str_radix(p4, 16).ok()?;
    let d5 = u64::from_str_radix(p5, 16).ok()?;
    Some(
        (u128::from(d1) << 96)
            | (u128::from(d2) << 80)
            | (u128::from(d3) << 64)
            | (u128::from(d4) << 48)
            | u128::from(d5),
    )
}

/// Formats a task category using Windows' formatted name when present, or the non-zero numeric task ID.
pub fn format_task(name: Option<&str>, raw: Option<u32>) -> Option<String> {
    if let Some(name) = name
        && !name.is_empty()
        && !name.eq_ignore_ascii_case("none")
    {
        return Some(name.to_owned());
    }
    match raw {
        None | Some(0) => None,
        Some(n) => Some(n.to_string()),
    }
}

/// Formats an operational code using Windows' formatted name when present, or its numeric code.
pub fn format_opcode(name: Option<&str>, raw: Option<u32>) -> Option<String> {
    if let Some(name) = name
        && !name.is_empty()
    {
        return Some(name.to_owned());
    }
    raw.map(|n| n.to_string())
}

/// Formats event keywords as comma-separated names when present, or hexadecimal when non-zero.
pub fn format_keywords(names: &[String], raw: Option<u64>) -> Option<String> {
    if !names.is_empty() {
        return Some(names.join(", "));
    }
    match raw {
        None | Some(0) => None,
        Some(bits) => Some(format!("0x{bits:X}")),
    }
}

/// A field of an event that may be absent or fail to parse.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Field<T> {
    /// The event does not have this field.
    #[default]
    Absent,
    Value(T),
    /// Present in the event, but could not be read.
    Unknown,
}

impl<T> Field<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Absent | Self::Unknown => None,
        }
    }
}

/// Local date and time of an event, down to the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventTime {
    pub time: LocalTime,
    pub second: u8,
}

impl EventTime {
    /// `2026-12-26 12:38:28`.
    pub fn format(self) -> String {
        format!("{}:{:02}", self.time, self.second)
    }
}

/// One item from `EventData` or `UserData`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventValue {
    /// `None` for an unnamed `<Data>` element.
    pub name: Option<String>,
    pub value: String,
}

/// Result of reading one full event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventRead {
    Ready(Box<FullEvent>),
    Gone,
    Failed(Problem),
}

/// Everything known about one Windows event, already cleaned of hidden characters and bounded in length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullEvent {
    pub log: String,
    pub source: Arc<str>,
    pub id: u32,
    pub level: Level,
    pub level_raw: u8,
    pub level_name: Option<String>,
    pub task: Field<u32>,
    pub task_name: Option<String>,
    pub opcode: Field<u32>,
    pub opcode_name: Option<String>,
    pub keywords: Field<u64>,
    pub keyword_names: Vec<String>,
    pub user: Field<String>,
    pub computer: Field<String>,
    pub time: Field<EventTime>,
    pub record_number: Field<u64>,
    pub process_id: Field<u32>,
    pub thread_id: Field<u32>,
    pub processor_id: Field<u32>,
    pub session_id: Field<u32>,
    pub kernel_time: Field<u64>,
    pub user_time: Field<u64>,
    pub processor_time: Field<u64>,
    pub activity_id: Field<String>,
    pub related_activity_id: Field<String>,
    pub event_source_name: Field<String>,
    pub version: Field<u32>,
    pub qualifiers: Field<u32>,
    pub sentence: Sentence,
    pub values: Vec<EventValue>,
    pub binary: Vec<u8>,
    /// As [`clean_xml`] leaves it.
    pub xml: Arc<str>,
}

impl FullEvent {
    /// Level text shown in fields and copies: Windows' formatted name when present, otherwise our label.
    pub fn level_text(&self) -> String {
        if let Some(name) = &self.level_name
            && !name.is_empty()
        {
            return name.clone();
        }
        match self.level {
            Level::Other(n) => n.to_string(),
            level => level.label().into_owned(),
        }
    }

    /// Task category text: `None` when the event has none (absent, or 0 without a formatted name).
    pub fn task_text(&self) -> Option<String> {
        if let Some(text) = format_task(self.task_name.as_deref(), self.task.value().copied()) {
            return Some(text);
        }
        matches!(self.task, Field::Unknown).then(|| "unknown".into())
    }

    /// Operational code text: `None` when absent.
    pub fn opcode_text(&self) -> Option<String> {
        if let Some(text) = format_opcode(self.opcode_name.as_deref(), self.opcode.value().copied()) {
            return Some(text);
        }
        matches!(self.opcode, Field::Unknown).then(|| "unknown".into())
    }

    /// Keywords text: comma-separated names when formatted, otherwise hexadecimal when non-zero.
    pub fn keywords_text(&self) -> Option<String> {
        if let Some(text) = format_keywords(&self.keyword_names, self.keywords.value().copied()) {
            return Some(text);
        }
        matches!(self.keywords, Field::Unknown).then(|| "unknown".into())
    }

    /// Every field for the General tab, in order. Absent fields are left out; unreadable ones are `"unknown"`.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::with_capacity(23);
        if !self.log.is_empty() {
            out.push((FIELD_LOG, self.log.clone()));
        }
        if !self.source.is_empty() {
            out.push((FIELD_SOURCE, self.source.to_string()));
        }
        out.push((FIELD_ID, self.id.to_string()));
        out.push((FIELD_LEVEL, self.level_text()));
        if let Some(task) = self.task_text() {
            out.push((FIELD_TASK, task));
        }
        if let Some(opcode) = self.opcode_text() {
            out.push((FIELD_OPCODE, opcode));
        }
        if let Some(keywords) = self.keywords_text() {
            out.push((FIELD_KEYWORDS, keywords));
        }
        push_field(&mut out, FIELD_USER, &self.user, Clone::clone);
        push_field(&mut out, FIELD_COMPUTER, &self.computer, Clone::clone);
        push_field(&mut out, FIELD_TIME, &self.time, |time| time.format());
        push_field(&mut out, FIELD_RECORD_NUMBER, &self.record_number, ToString::to_string);
        push_field(&mut out, FIELD_PROCESS_ID, &self.process_id, ToString::to_string);
        push_field(&mut out, FIELD_THREAD_ID, &self.thread_id, ToString::to_string);
        push_field(&mut out, FIELD_PROCESSOR_ID, &self.processor_id, ToString::to_string);
        push_field(&mut out, FIELD_SESSION_ID, &self.session_id, ToString::to_string);
        push_field(&mut out, FIELD_KERNEL_TIME, &self.kernel_time, ToString::to_string);
        push_field(&mut out, FIELD_USER_TIME, &self.user_time, ToString::to_string);
        push_field(&mut out, FIELD_PROCESSOR_TIME, &self.processor_time, ToString::to_string);
        push_field(&mut out, FIELD_CORRELATION_ID, &self.activity_id, Clone::clone);
        push_field(&mut out, FIELD_RELATIVE_CORRELATION_ID, &self.related_activity_id, Clone::clone);
        push_field(&mut out, FIELD_EVENT_SOURCE_NAME, &self.event_source_name, Clone::clone);
        push_field(&mut out, FIELD_VERSION, &self.version, ToString::to_string);
        push_field(&mut out, FIELD_QUALIFIERS, &self.qualifiers, ToString::to_string);
        out
    }

    /// Values for the Values tab, naming unnamed items `Value 1`, `Value 2`, ...
    pub fn named_values(&self) -> Vec<(String, &str)> {
        let mut unnamed = 0usize;
        self.values
            .iter()
            .map(|item| {
                let name = match &item.name {
                    Some(name) if !name.is_empty() => name.clone(),
                    _ => {
                        unnamed += 1;
                        format!("Value {unnamed}")
                    }
                };
                (name, item.value.as_str())
            })
            .collect()
    }

    /// Binary data formatted as hexadecimal lines of 16 bytes with readable ASCII next to them.
    pub fn hex_lines(&self) -> Vec<String> {
        hex_lines(&self.binary)
    }
}

fn push_field<T>(
    out: &mut Vec<(&'static str, String)>,
    name: &'static str,
    field: &Field<T>,
    format: impl FnOnce(&T) -> String,
) {
    match field {
        Field::Absent => {}
        Field::Value(value) => out.push((name, format(value))),
        Field::Unknown => out.push((name, "unknown".into())),
    }
}

/// Cleans untrusted single-line text: collapses line breaks and tabs to spaces, replaces hidden characters
/// with `?`, and cuts at `limit` characters with `… (cut)`.
pub fn clean_inline(text: &str, limit: usize) -> String {
    let mut chars = text
        .trim()
        .chars()
        .filter_map(|c| if matches!(c, '\r' | '\n' | '\t') { Some(' ') } else { visible(c) });
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.push_str(CUT_SUFFIX);
    }
    out
}

/// Cleans untrusted multi-line text: keeps line breaks (normalized to `\n`) and tabs, replaces other hidden
/// characters with `?`, and cuts at `limit` characters with `… (cut)`.
pub fn clean_multiline(text: &str, limit: usize) -> String {
    let (mut out, cut) = sanitize_multiline(text, limit);
    if cut {
        out.push_str(CUT_SUFFIX);
    }
    out
}

/// Cleans untrusted XML, indents it without altering text inside elements, and enforces [`MAX_XML_CHARS`].
pub fn clean_xml(xml: &str) -> String {
    let (cleaned, cut_before) = sanitize_multiline(xml, MAX_XML_CHARS);
    let indented = indent_xml(&cleaned);
    let mut chars = indented.chars();
    let mut out: String = chars.by_ref().take(MAX_XML_CHARS).collect();
    if cut_before || chars.next().is_some() {
        out.push_str(XML_CUT_SUFFIX);
    }
    out
}

fn sanitize_multiline(text: &str, limit: usize) -> (String, bool) {
    let mut out = String::with_capacity(text.len().min(limit));
    let mut count = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let mapped = match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                '\n'
            }
            '\n' | '\t' => c,
            other => match visible(other) {
                Some(shown) => shown,
                None => continue,
            },
        };
        if count == limit {
            return (out, true);
        }
        out.push(mapped);
        count += 1;
    }
    (out, false)
}

/// Formats binary data as hexadecimal lines of 16 bytes with the printable ASCII characters next to them.
pub fn hex_lines(bytes: &[u8]) -> Vec<String> {
    const BYTES_PER_LINE: usize = 16;
    let mut lines = Vec::with_capacity(bytes.len().div_ceil(BYTES_PER_LINE));
    for (row, chunk) in bytes.chunks(BYTES_PER_LINE).enumerate() {
        let mut line = String::with_capacity(74);
        use std::fmt::Write as _;
        let _ = write!(line, "{:04X}  ", row * BYTES_PER_LINE);
        for ix in 0..BYTES_PER_LINE {
            if ix == 8 {
                line.push(' ');
            }
            if ix > 0 {
                line.push(' ');
            }
            match chunk.get(ix) {
                Some(&byte) => {
                    let _ = write!(line, "{byte:02X}");
                }
                None => line.push_str("  "),
            }
        }
        line.push_str("  ");
        for &byte in chunk {
            let ch = if byte.is_ascii_graphic() || byte == b' ' { byte as char } else { '.' };
            line.push(ch);
        }
        lines.push(line);
    }
    lines
}

/// Copies events as text in Windows Event Viewer's format, one block per event.
pub fn copy_as_text(events: &[FullEvent], sentence_text: impl Fn(&Sentence) -> &str) -> String {
    let mut out = String::new();
    for (ix, event) in events.iter().enumerate() {
        if ix > 0 {
            out.push_str("\n\n");
        }
        let date = match event.time {
            Field::Value(time) => time.format(),
            Field::Unknown => "unknown".into(),
            Field::Absent => String::new(),
        };
        let task = event.task_text().unwrap_or_else(|| "None".into());
        let keywords = event.keywords_text().unwrap_or_else(|| "None".into());
        let user = match &event.user {
            Field::Value(user) => user.as_str(),
            Field::Unknown => "unknown",
            Field::Absent => "N/A",
        };
        let computer = match &event.computer {
            Field::Value(computer) => computer.as_str(),
            Field::Unknown => "unknown",
            Field::Absent => "",
        };
        let description = sentence_text(&event.sentence);
        let xml = &event.xml;
        use std::fmt::Write as _;
        let _ = write!(
            out,
            "Log Name:      {}\n\
             Source:        {}\n\
             Date:          {date}\n\
             Event ID:      {}\n\
             Task Category: {task}\n\
             Level:         {}\n\
             Keywords:      {keywords}\n\
             User:          {user}\n\
             Computer:      {computer}\n\
             Description:\n\
             {description}\n\
             Event Xml:\n\
             {xml}",
            event.log,
            event.source,
            event.id,
            event.level_text(),
        );
    }
    out
}

/// Copies events as a tab-separated table. Sentences go on one line, and any cell that would be parsed as a
/// spreadsheet formula (`=`, `+`, `-`, `@`) is prefixed with `'`.
pub fn copy_as_table(events: &[FullEvent], sentence_text: impl Fn(&Sentence) -> &str) -> String {
    let mut out = String::from("Level\tDate and time\tSource\tEvent ID\tTask category\tSentence");
    for event in events {
        out.push('\n');
        let date = match event.time {
            Field::Value(time) => time.format(),
            Field::Unknown => "unknown".into(),
            Field::Absent => String::new(),
        };
        let task = event.task_text().unwrap_or_default();
        let cells = [
            event.level_text(),
            date,
            event.source.to_string(),
            event.id.to_string(),
            task,
            sentence_text(&event.sentence).to_owned(),
        ];
        for (ix, cell) in cells.iter().enumerate() {
            if ix > 0 {
                out.push('\t');
            }
            out.push_str(&table_cell(cell));
        }
    }
    out
}

/// Copies indented XML of the events, separated by a blank line.
pub fn copy_as_xml(events: &[FullEvent]) -> String {
    events.iter().map(|event| &*event.xml).collect::<Vec<_>>().join("\n\n")
}

/// One cell of a copied table: single line, no tabs, no hidden characters, and safe from spreadsheet formulas.
pub(crate) fn table_cell(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\r' | '\n' | '\t') {
            cleaned.push(' ');
        } else {
            cleaned.extend(visible(c));
        }
    }
    if cleaned.trim_start().starts_with(['=', '+', '-', '@']) {
        cleaned.insert(0, '\'');
    }
    cleaned
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'a> {
    Open(&'a str),
    SelfClose(&'a str),
    Close(&'a str),
    Cdata(&'a str),
    Other(&'a str),
    Text(&'a str),
}

fn tokenize_xml(xml: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let bytes = xml.as_bytes();
    let mut pos = 0;

    while pos < bytes.len() {
        if bytes[pos] != b'<' {
            let start = pos;
            while pos < bytes.len() && bytes[pos] != b'<' {
                pos += 1;
            }
            tokens.push(Token::Text(&xml[start..pos]));
            continue;
        }
        let rest = &xml[pos..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(bytes.len(), |off| pos + off + 3);
            tokens.push(Token::Other(&xml[pos..end]));
            pos = end;
        } else if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").map_or(bytes.len(), |off| pos + off + 3);
            tokens.push(Token::Cdata(&xml[pos..end]));
            pos = end;
        } else {
            let start = pos;
            pos += 1;
            let mut quote: Option<u8> = None;
            let mut closed = false;
            while pos < bytes.len() {
                let b = bytes[pos];
                pos += 1;
                if let Some(q) = quote {
                    if b == q {
                        quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    closed = true;
                    break;
                }
            }
            let slice = &xml[start..pos];
            if !closed {
                tokens.push(Token::Text(slice));
            } else if slice.starts_with("</") {
                tokens.push(Token::Close(slice));
            } else if slice.starts_with("<?") || slice.starts_with("<!") {
                tokens.push(Token::Other(slice));
            } else if slice.ends_with("/>") {
                tokens.push(Token::SelfClose(slice));
            } else {
                tokens.push(Token::Open(slice));
            }
        }
    }
    tokens
}

/// Indents XML with 2 spaces per level without changing anything inside an element that contains text.
pub fn indent_xml(xml: &str) -> String {
    let tokens = tokenize_xml(xml);
    let mut out = String::with_capacity(xml.len() + xml.len() / 4);
    let mut depth = 0usize;
    let mut has_children: Vec<bool> = Vec::new();
    let mut preserve_depth: Option<usize> = None;

    for (ix, &token) in tokens.iter().enumerate() {
        if let Some(preserved) = preserve_depth {
            match token {
                Token::Open(raw) => {
                    out.push_str(raw);
                    depth += 1;
                    has_children.push(false);
                }
                Token::Close(raw) => {
                    out.push_str(raw);
                    depth = depth.saturating_sub(1);
                    has_children.pop();
                    if depth < preserved {
                        preserve_depth = None;
                    }
                }
                Token::SelfClose(raw) | Token::Cdata(raw) | Token::Other(raw) | Token::Text(raw) => {
                    out.push_str(raw);
                }
            }
            continue;
        }

        match token {
            Token::Text(raw) => {
                let is_only_space = raw.bytes().all(|b| b.is_ascii_whitespace());
                let is_element_space = is_only_space
                    && has_children.last() == Some(&false)
                    && matches!(tokens.get(ix + 1), Some(Token::Close(_)));
                if !is_only_space || is_element_space {
                    out.push_str(raw);
                    if depth > 0 {
                        preserve_depth = Some(depth);
                    }
                }
            }
            Token::Cdata(raw) => {
                out.push_str(raw);
                if depth > 0 {
                    preserve_depth = Some(depth);
                }
            }
            Token::Open(raw) => {
                if depth > 0 {
                    if let Some(last) = has_children.last_mut() {
                        *last = true;
                    }
                    push_indent(&mut out, depth);
                } else if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(raw);
                depth += 1;
                has_children.push(false);
            }
            Token::SelfClose(raw) => {
                if depth > 0 {
                    if let Some(last) = has_children.last_mut() {
                        *last = true;
                    }
                    push_indent(&mut out, depth);
                } else if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(raw);
            }
            Token::Close(raw) => {
                depth = depth.saturating_sub(1);
                let had_children = has_children.pop().unwrap_or(false);
                if had_children {
                    push_indent(&mut out, depth);
                }
                out.push_str(raw);
            }
            Token::Other(raw) => {
                if depth > 0 {
                    if let Some(last) = has_children.last_mut() {
                        *last = true;
                    }
                    push_indent(&mut out, depth);
                } else if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(raw);
            }
        }
    }
    out
}

fn push_indent(out: &mut String, depth: usize) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("  ");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_event() -> FullEvent {
        FullEvent {
            log: "System".into(),
            source: "Service Control Manager".into(),
            id: 7034,
            level: Level::Error,
            level_raw: 2,
            level_name: Some("Error".into()),
            task: Field::Value(12),
            task_name: Some("Service state".into()),
            opcode: Field::Value(0),
            opcode_name: Some("Info".into()),
            keywords: Field::Value(0x8080_0000_0000_0000),
            keyword_names: vec!["Classic".into(), "Audit Success".into()],
            user: Field::Value(r"NT AUTHORITY\SYSTEM".into()),
            computer: Field::Value("PC1".into()),
            time: Field::Value(EventTime {
                time: LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 },
                second: 28,
            }),
            record_number: Field::Value(42),
            process_id: Field::Value(800),
            thread_id: Field::Value(1234),
            processor_id: Field::Value(1),
            session_id: Field::Value(0),
            kernel_time: Field::Value(15),
            user_time: Field::Value(30),
            processor_time: Field::Value(45),
            activity_id: Field::Value("{11111111-1111-1111-1111-111111111111}".into()),
            related_activity_id: Field::Value("{22222222-2222-2222-2222-222222222222}".into()),
            event_source_name: Field::Value("Service Control Manager".into()),
            version: Field::Value(1),
            qualifiers: Field::Value(49152),
            sentence: Sentence::Text("Line 1\n\tLine 2".into()),
            values: vec![
                EventValue { name: Some("param1".into()), value: "Example".into() },
                EventValue { name: None, value: "First unnamed".into() },
                EventValue { name: None, value: "Second unnamed".into() },
            ],
            binary: b"Hello, world!\x00\xFF\x01AB".to_vec(),
            xml: clean_xml("<Event><System><EventID>7034</EventID></System></Event>").into(),
        }
    }

    #[test]
    fn fields_include_all_present_omit_absent_and_mark_unknown() {
        let event = sample_event();
        let fields = event.fields();
        let names: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "Log",
                "Source",
                "Event ID",
                "Level",
                "Task category",
                "Operational code",
                "Keywords",
                "User",
                "Computer",
                "Date and time",
                "Record number",
                "Process ID",
                "Thread ID",
                "Processor ID",
                "Session ID",
                "Kernel time",
                "User time",
                "Processor time",
                "Correlation ID",
                "Relative correlation ID",
                "Event source name",
                "Version",
                "Qualifiers",
            ]
        );
        assert_eq!(fields[6].1, "Classic, Audit Success");

        // Absent fields are omitted; unreadable ones are "unknown"; fallback to numbers when names are absent.
        let minimal = FullEvent {
            level_name: None,
            task: Field::Value(0),
            task_name: None,
            opcode: Field::Value(7),
            opcode_name: None,
            keywords: Field::Value(0x8000),
            keyword_names: Vec::new(),
            user: Field::Absent,
            computer: Field::Unknown,
            process_id: Field::Absent,
            thread_id: Field::Unknown,
            processor_id: Field::Absent,
            session_id: Field::Absent,
            kernel_time: Field::Absent,
            user_time: Field::Absent,
            processor_time: Field::Absent,
            activity_id: Field::Absent,
            related_activity_id: Field::Absent,
            event_source_name: Field::Absent,
            version: Field::Absent,
            qualifiers: Field::Absent,
            ..event
        };
        let fields = minimal.fields();
        let get = |key: &str| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str());
        assert_eq!(get("Task category"), None);
        assert_eq!(get("Operational code"), Some("7"));
        assert_eq!(get("Keywords"), Some("0x8000"));
        assert_eq!(get("User"), None);
        assert_eq!(get("Computer"), Some("unknown"));
        assert_eq!(get("Thread ID"), Some("unknown"));
        assert_eq!(get("Process ID"), None);
    }

    #[test]
    fn unnamed_and_nested_values() {
        let mut event = sample_event();
        event.values.push(EventValue { name: Some("Parent / Child".into()), value: "nested".into() });
        assert_eq!(
            event.named_values(),
            [
                ("param1".into(), "Example"),
                ("Value 1".into(), "First unnamed"),
                ("Value 2".into(), "Second unnamed"),
                ("Parent / Child".into(), "nested"),
            ]
        );
    }

    #[test]
    fn binary_hex_lines_are_16_bytes_wide_with_ascii() {
        assert!(hex_lines(&[]).is_empty());
        let bytes = b"Hello, world!\x00\xFF\x01AB";
        let lines = hex_lines(bytes);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "0000  48 65 6C 6C 6F 2C 20 77  6F 72 6C 64 21 00 FF 01  Hello, world!...");
        assert_eq!(lines[1], "0010  41 42                                             AB");
    }

    #[test]
    fn copy_as_text_follows_windows_format() {
        let mut second = sample_event();
        second.id = 7035;
        second.user = Field::Absent;
        second.task = Field::Absent;
        second.task_name = None;
        let copied = copy_as_text(&[sample_event(), second], |s| match s {
            Sentence::Text(t) => t,
            _ => "",
        });
        assert!(copied.contains("Log Name:      System\n"));
        assert!(copied.contains("Source:        Service Control Manager\n"));
        assert!(copied.contains("Date:          2026-12-26 12:38:28\n"));
        assert!(copied.contains("Event ID:      7034\n"));
        assert!(copied.contains("Task Category: Service state\n"));
        assert!(copied.contains("Level:         Error\n"));
        assert!(copied.contains("Keywords:      Classic, Audit Success\n"));
        assert!(copied.contains("User:          NT AUTHORITY\\SYSTEM\n"));
        assert!(copied.contains("Computer:      PC1\n"));
        assert!(copied.contains("Description:\nLine 1\n\tLine 2\nEvent Xml:\n<Event>\n"));
        assert!(copied.contains("User:          N/A\n"));
        assert!(copied.contains("Task Category: None\n"));
    }

    #[test]
    fn copy_as_table_keeps_one_line_and_guards_formulas() {
        let mut hostile = sample_event();
        hostile.source = "=HYPERLINK(\"http://evil\")".into();
        hostile.task_name = Some("+SUM(A1:A2)".into());
        hostile.sentence = Sentence::Text("-2+3\r\n@cmd\t\u{202E}end".into());

        let mut at_event = sample_event();
        at_event.source = "@evil".into();
        at_event.sentence = Sentence::Text("  =1+1".into());

        let table = copy_as_table(&[hostile, at_event], |s| match s {
            Sentence::Text(t) => t,
            _ => "",
        });
        let rows: Vec<&str> = table.lines().collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], "Level\tDate and time\tSource\tEvent ID\tTask category\tSentence");
        let cols: Vec<&str> = rows[1].split('\t').collect();
        assert_eq!(cols.len(), 6);
        assert_eq!(cols[2], "'=HYPERLINK(\"http://evil\")");
        assert_eq!(cols[4], "'+SUM(A1:A2)");
        assert_eq!(cols[5], "'-2+3  @cmd ?end");

        let cols2: Vec<&str> = rows[2].split('\t').collect();
        assert_eq!(cols2[2], "'@evil");
        assert_eq!(cols2[5], "'  =1+1");
    }

    #[test]
    fn hidden_characters_and_cut_limits() {
        assert_eq!(clean_multiline("a\r\nb\tc\u{202E}d\u{0007}", 100), "a\nb\tc?d?");
        assert_eq!(clean_multiline("at \u{200e}2026\u{200e}-\u{200e}12,\u{a0}ok", 14), "at 2026-12, ok");
        assert_eq!(clean_inline("\u{200e}2026\u{200e}-\u{200e}12\u{a0}ok\u{200f}", 100), "2026-12 ok?");
        assert_eq!(clean_inline("a\nb\tc\u{202E}", 100), "a b c?");

        let long_val = "x".repeat(MAX_VALUE_CHARS + 50);
        let cleaned = clean_multiline(&long_val, MAX_VALUE_CHARS);
        assert!(cleaned.ends_with("… (cut)"));
        assert_eq!(cleaned.chars().count(), MAX_VALUE_CHARS + CUT_SUFFIX.chars().count());

        let long_xml = format!("<Event>{}</Event>", "a".repeat(MAX_XML_CHARS + 20));
        let cleaned_xml = clean_xml(&long_xml);
        assert!(cleaned_xml.ends_with("\n… (cut)"));
    }

    #[test]
    fn indent_xml_preserves_text_inside_elements() {
        let raw = "<Event xmlns='ns'><System><Provider Name='a>b'/><EventID>7034</EventID></System>\
            <EventData><Data Name='p1'>line 1\n  line 2</Data><Data Name='sp'>  </Data>\
            <Data Name='empty'></Data><Data Name='mixed'>hi<b>bold</b>!</Data></EventData></Event>";
        let expected = "\
<Event xmlns='ns'>
  <System>
    <Provider Name='a>b'/>
    <EventID>7034</EventID>
  </System>
  <EventData>
    <Data Name='p1'>line 1
  line 2</Data>
    <Data Name='sp'>  </Data>
    <Data Name='empty'></Data>
    <Data Name='mixed'>hi<b>bold</b>!</Data>
  </EventData>
</Event>";
        assert_eq!(indent_xml(raw), expected);
    }

    #[test]
    fn guid_round_trip_and_invalid_rejected() {
        let text = "{12345678-9abc-def0-1122-334455667788}";
        let parsed = parse_guid("{12345678-9ABC-DEF0-1122-334455667788}").unwrap();
        assert_eq!(format_guid(parsed), text);
        assert_eq!(parse_guid("12345678-9abc-def0-1122-334455667788"), Some(parsed));
        assert_eq!(parse_guid("{AAA}"), None);
        assert_eq!(parse_guid("12345678-9abc-def0-1122-33445566778g"), None);
    }
}
