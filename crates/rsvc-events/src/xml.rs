//! The text of an event. It comes from other programs: what makes no sense is left out, never guessed.

use roxmltree::{Attribute, Document, Node};
use rsvc_core::{
    event_filter::{MAX_XML_QUERY_CHARS, XmlError},
    events::Event,
    log_event::{
        EventTime, EventValue, Field, FullEvent, MAX_VALUE_CHARS, clean_inline, clean_multiline, clean_xml,
    },
    logs::{Level, LogName, Place, Sentence},
    time::LocalTime,
};

/// `None` if it is not an event with a number and a time.
pub fn event(text: &str, in_local_time: impl Fn(LocalTime) -> LocalTime) -> Option<Event> {
    let document = Document::parse(text).ok()?;
    let root = document.root_element();
    let system = child(root, "System")?;
    let (utc, millis) = time(child(system, "TimeCreated")?.attribute("SystemTime")?)?;
    let data = child(root, "EventData");
    let values =
        data.into_iter().flat_map(|data| data.children()).filter(|node| node.has_tag_name_like("Data"));
    let values = values.map(|node| (node.attribute("Name").unwrap_or_default().into(), content(node)));
    Some(Event {
        id: content(child(system, "EventID")?).trim().parse().ok()?,
        millis,
        time: in_local_time(utc),
        values: values.collect(),
        binary: data.and_then(|data| child(data, "Binary")).and_then(|node| binary(&content(node))),
        sentence: None,
    })
}

trait Named {
    fn has_tag_name_like(&self, name: &str) -> bool;
}

impl Named for Node<'_, '_> {
    /// Whatever its namespace is.
    fn has_tag_name_like(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|child| child.has_tag_name_like(name))
}

fn content(node: Node) -> String {
    node.text().unwrap_or_default().into()
}

/// `2026-12-26T11:38:28.1234567Z`: always in UTC. Also as milliseconds from 1970.
fn time(text: &str) -> Option<(LocalTime, i64)> {
    let (time, zone) = LocalTime::parse(text)?;
    let seconds: i64 = text.trim().get(17..19)?.parse().ok().filter(|seconds| (0..=60).contains(seconds))?;
    let fraction = text.trim().get(19..).and_then(|rest| rest.strip_prefix('.')).unwrap_or_default();
    let fraction = fraction.chars().map_while(|c| c.to_digit(10)).chain([0, 0, 0]).take(3);
    let millis = fraction.fold(0, |sum, digit| sum * 10 + i64::from(digit));
    (zone == Some(0)).then(|| (time, (time.minutes_from_1970() * 60 + seconds) * 1000 + millis))
}

/// The opposite of [`time`], from the seconds.
pub fn written(seconds: i64) -> String {
    const FROM_1601_TO_1970: i64 = 11_644_473_600;
    let time = u64::try_from((seconds + FROM_1601_TO_1970) * 10_000_000).ok();
    let time = time.and_then(LocalTime::from_file_time);
    // Before 2000 there is no event to look for.
    let Some(LocalTime { year, month, day, hour, minute }) = time else {
        return "2000-01-01T00:00:00Z".into();
    };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{:02}Z", seconds.rem_euclid(60))
}

/// The service manager writes a name here, as UTF-16 in hexadecimal. Others write anything: it is not a text, and does not count.
fn binary(text: &str) -> Option<String> {
    let digits: Vec<u32> = text.trim().chars().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
    if !digits.len().is_multiple_of(4) {
        return None;
    }
    let letters = digits.chunks(4).map(|d| (d[2] << 12 | d[3] << 8 | d[0] << 4 | d[1]) as u16);
    let text = String::from_utf16(&letters.collect::<Vec<_>>()).ok()?;
    let text = text.trim_end_matches('\0');
    (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.into())
}

/// Formatted names resolved from publisher metadata for one full event.
#[derive(Default)]
pub struct FormattedNames {
    pub level: Option<String>,
    pub task: Option<String>,
    pub opcode: Option<String>,
    pub keywords: Vec<String>,
}

/// Parses a complete Windows Event XML into [`FullEvent`]. `None` if it is not a valid `<Event>` with a
/// `<System>` block and numeric `<EventID>`. Refuses DTDs.
pub fn full_event(
    text: &str,
    default_log: &str,
    sentence: Sentence,
    names: FormattedNames,
    in_local_time: impl Fn(LocalTime) -> LocalTime,
    mut resolve_user: impl FnMut(&str) -> String,
) -> Option<FullEvent> {
    let document = Document::parse(text).ok()?;
    let root = document.root_element();
    if !root.has_tag_name_like("Event") {
        return None;
    }
    let system = child(root, "System")?;
    let event_id_node = child(system, "EventID")?;
    let id: u32 = content(event_id_node).trim().parse().ok()?;
    let qualifiers = parse_u32_attr(Some(event_id_node), "Qualifiers");

    let provider = child(system, "Provider");
    let source = provider
        .and_then(|node| node.attribute("Name"))
        .map(|name| clean_inline(name, MAX_VALUE_CHARS))
        .unwrap_or_default();
    let event_source_name = parse_string_attr(provider, "EventSourceName");
    let log = child(system, "Channel")
        .map(|node| clean_inline(&content(node), MAX_VALUE_CHARS))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| clean_inline(default_log, MAX_VALUE_CHARS));

    let version = parse_u32_child(system, "Version");
    let level_raw: u8 =
        child(system, "Level").and_then(|node| content(node).trim().parse().ok()).unwrap_or(0);
    let task = parse_u32_child(system, "Task");
    let opcode = parse_u32_child(system, "Opcode");
    let keywords = parse_u64_child(system, "Keywords");
    let level = Level::from_raw(level_raw, keywords.value().copied().unwrap_or(0));

    let time = match child(system, "TimeCreated").and_then(|node| node.attribute("SystemTime")) {
        None => Field::Absent,
        Some(raw) => match time_with_second(raw) {
            Some((utc, second)) => Field::Value(EventTime { time: in_local_time(utc), second }),
            None => Field::Unknown,
        },
    };
    let record_number = parse_u64_child(system, "EventRecordID");

    let execution = child(system, "Execution");
    let process_id = parse_u32_attr(execution, "ProcessID");
    let thread_id = parse_u32_attr(execution, "ThreadID");
    let processor_id = parse_u32_attr(execution, "ProcessorID");
    let session_id = parse_u32_attr(execution, "SessionID");
    let kernel_time = parse_u64_attr(execution, "KernelTime");
    let user_time = parse_u64_attr(execution, "UserTime");
    let processor_time = parse_u64_attr(execution, "ProcessorTime");

    let correlation = child(system, "Correlation");
    let activity_id = parse_guid_attr(correlation, "ActivityID");
    let related_activity_id = parse_guid_attr(correlation, "RelatedActivityID");

    let computer = match child(system, "Computer") {
        None => Field::Absent,
        Some(node) => {
            let cleaned = clean_inline(&content(node), MAX_VALUE_CHARS);
            if cleaned.is_empty() { Field::Absent } else { Field::Value(cleaned) }
        }
    };
    let user = match child(system, "Security").and_then(|node| node.attribute("UserID")) {
        None => Field::Absent,
        Some(raw) if raw.trim().is_empty() => Field::Absent,
        Some(raw) => {
            let resolved = resolve_user(raw.trim());
            let cleaned = clean_inline(&resolved, MAX_VALUE_CHARS);
            if cleaned.is_empty() { Field::Absent } else { Field::Value(cleaned) }
        }
    };

    let mut values = Vec::new();
    let mut binary = Vec::new();
    for section in root.children().filter(|node| node.is_element()) {
        if section.has_tag_name_like("EventData") {
            collect_event_data(section, &mut values, &mut binary);
        } else if section.has_tag_name_like("UserData") {
            let mut path = Vec::new();
            for item in section.children().filter(|node| node.is_element()) {
                collect_nested(item, &mut path, &mut values);
            }
        }
    }

    let level_name = names.level.map(|s| clean_inline(&s, MAX_VALUE_CHARS)).filter(|s| !s.is_empty());
    let task_name = names.task.map(|s| clean_inline(&s, MAX_VALUE_CHARS)).filter(|s| !s.is_empty());
    let opcode_name = names.opcode.map(|s| clean_inline(&s, MAX_VALUE_CHARS)).filter(|s| !s.is_empty());
    let keyword_names: Vec<String> = names
        .keywords
        .into_iter()
        .map(|s| clean_inline(&s, MAX_VALUE_CHARS))
        .filter(|s| !s.is_empty())
        .collect();

    Some(FullEvent {
        log,
        source: source.into(),
        id,
        level,
        level_raw,
        level_name,
        task,
        task_name,
        opcode,
        opcode_name,
        keywords,
        keyword_names,
        user,
        computer,
        time,
        record_number,
        process_id,
        thread_id,
        processor_id,
        session_id,
        kernel_time,
        user_time,
        processor_time,
        activity_id,
        related_activity_id,
        event_source_name,
        version,
        qualifiers,
        sentence,
        values,
        binary,
        xml: clean_xml(text).into(),
    })
}

fn time_with_second(text: &str) -> Option<(LocalTime, u8)> {
    let trimmed = text.trim();
    let (time, zone) = LocalTime::parse(trimmed)?;
    let seconds: u8 = trimmed.get(17..19)?.parse().ok().filter(|s| *s <= 60)?;
    let utc = match zone {
        Some(0) => time,
        Some(offset) => time.plus_minutes(-offset),
        None => return None,
    };
    Some((utc, seconds.min(59)))
}

fn parse_u32(raw: &str) -> Option<u32> {
    let raw = raw.trim();
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        raw.parse().ok()
    }
}

fn parse_u64(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        raw.parse().ok()
    }
}

fn parse_u32_attr(node: Option<Node>, attr: &str) -> Field<u32> {
    match node.and_then(|node| node.attribute(attr)) {
        None => Field::Absent,
        Some(raw) => parse_u32(raw).map_or(Field::Unknown, Field::Value),
    }
}

fn parse_u64_attr(node: Option<Node>, attr: &str) -> Field<u64> {
    match node.and_then(|node| node.attribute(attr)) {
        None => Field::Absent,
        Some(raw) => parse_u64(raw).map_or(Field::Unknown, Field::Value),
    }
}

fn parse_u32_child(parent: Node, name: &str) -> Field<u32> {
    match child(parent, name) {
        None => Field::Absent,
        Some(node) => parse_u32(&content(node)).map_or(Field::Unknown, Field::Value),
    }
}

fn parse_u64_child(parent: Node, name: &str) -> Field<u64> {
    match child(parent, name) {
        None => Field::Absent,
        Some(node) => parse_u64(&content(node)).map_or(Field::Unknown, Field::Value),
    }
}

fn parse_string_attr(node: Option<Node>, attr: &str) -> Field<String> {
    match node.and_then(|node| node.attribute(attr)) {
        None => Field::Absent,
        Some(raw) => {
            let cleaned = clean_inline(raw, MAX_VALUE_CHARS);
            if cleaned.is_empty() { Field::Absent } else { Field::Value(cleaned) }
        }
    }
}

fn parse_guid_attr(node: Option<Node>, attr: &str) -> Field<String> {
    match parse_string_attr(node, attr) {
        Field::Value(raw) => Field::Value(
            rsvc_core::log_event::parse_guid(&raw).map_or(raw, rsvc_core::log_event::format_guid),
        ),
        other => other,
    }
}

/// Without the text of the elements inside it.
fn element_text(node: Node) -> String {
    node.children().filter(|child| child.is_text()).filter_map(|child| child.text()).collect()
}

fn collect_event_data(section: Node, values: &mut Vec<EventValue>, binary: &mut Vec<u8>) {
    let mut path = Vec::new();
    for item in section.children().filter(|node| node.is_element()) {
        if item.has_tag_name_like("Data") {
            let name = item
                .attribute("Name")
                .map(|name| clean_inline(name, MAX_VALUE_CHARS))
                .filter(|name| !name.is_empty());
            let value = clean_multiline(&element_text(item), MAX_VALUE_CHARS);
            values.push(EventValue { name, value });
        } else if item.has_tag_name_like("Binary") {
            if let Some(bytes) = hex_bytes(&element_text(item)) {
                binary.extend_from_slice(&bytes);
            }
        } else {
            collect_nested(item, &mut path, values);
        }
    }
}

fn collect_nested(node: Node, path: &mut Vec<String>, values: &mut Vec<EventValue>) {
    let tag = clean_inline(node.tag_name().name(), MAX_VALUE_CHARS);
    path.push(tag);
    let has_child_elements = node.children().any(|child| child.is_element());
    if has_child_elements {
        let direct = element_text(node);
        if !direct.trim().is_empty() {
            values.push(EventValue {
                name: Some(path.join(" / ")),
                value: clean_multiline(&direct, MAX_VALUE_CHARS),
            });
        }
        for child in node.children().filter(|child| child.is_element()) {
            collect_nested(child, path, values);
        }
    } else {
        values.push(EventValue {
            name: Some(path.join(" / ")),
            value: clean_multiline(&element_text(node), MAX_VALUE_CHARS),
        });
    }
    path.pop();
}

fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut high: Option<u8> = None;
    for ch in text.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        let digit = ch.to_digit(16)? as u8;
        match high.take() {
            None => high = Some(digit),
            Some(hi) => bytes.push((hi << 4) | digit),
        }
    }
    high.is_none().then_some(bytes)
}

/// Checks a hand-written XML filter query before sending it to Windows: length limit, no control characters
/// other than tabs and line breaks, well-formed XML (no DTD), `QueryList` root, and in every `Path` attribute only
/// what `open_log` allows ([`check_paths`]).
pub fn validate_query_xml(text: &str, open_log: &LogName) -> Result<(), XmlError> {
    if text.trim().is_empty() {
        return Err(XmlError::Empty);
    }
    if text.chars().count() > MAX_XML_QUERY_CHARS {
        return Err(XmlError::TooLong);
    }
    if text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n')) {
        return Err(XmlError::ControlChar);
    }
    let document = Document::parse(text).map_err(|_| XmlError::Malformed)?;
    let root = document.root_element();
    if !root.has_tag_name_like("QueryList") {
        return Err(XmlError::WrongRoot);
    }
    check_paths(&document, open_log)
}

/// The same check of the paths, for a question written by the app itself, which can be longer.
pub fn check_query_paths(text: &str, open_log: &LogName) -> Result<(), XmlError> {
    check_paths(&Document::parse(text).map_err(|_| XmlError::Malformed)?, open_log)
}

fn path_attributes<'a, 'b>(document: &'a Document<'b>) -> impl Iterator<Item = Attribute<'a, 'b>> {
    let elements = document.descendants().filter(|node| node.is_element());
    elements.flat_map(|node| node.attributes()).filter(|attr| attr.name().eq_ignore_ascii_case("path"))
}

/// For a log only that log, for a file only that file, whatever their case. For a view every log, and the files of this PC: who
/// opens one on another PC sends it the credentials of the user, and a view can be written by others.
fn check_paths(document: &Document, open_log: &LogName) -> Result<(), XmlError> {
    for attr in path_attributes(document) {
        let value = attr.value().trim();
        let named = LogName(value.into());
        match (open_log.place(), named.place()) {
            (Place::Log(_), Place::File(_)) => return Err(XmlError::FilePath),
            (Place::Log(open), _) if value.eq_ignore_ascii_case(open) => {}
            (Place::File(open), Place::File(path)) if same_path(open, path) => {}
            (Place::View(_), Place::File(path)) if is_on_this_pc(path) => {}
            (Place::View(_), Place::File(_)) => return Err(XmlError::NetworkPath),
            (Place::View(_), Place::Log(name)) if !name.starts_with(['\\', '/']) => {}
            _ => return Err(XmlError::OtherLog(value.to_owned())),
        }
    }
    Ok(())
}

fn same_path(a: &str, b: &str) -> bool {
    a.replace('/', "\\").to_lowercase() == b.replace('/', "\\").to_lowercase()
}

/// Only `C:\…`. All the other forms can lead to another PC.
fn is_on_this_pc(path: &str) -> bool {
    let bytes = path.as_bytes();
    matches!(bytes, [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

/// The logs and the files that a question names, once each, in order. Empty if it is not XML.
pub fn query_paths(text: &str) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let Ok(document) = Document::parse(text) else { return paths };
    for attr in path_attributes(&document) {
        let path = attr.value().trim();
        if !path.is_empty() && !paths.iter().any(|known| known.eq_ignore_ascii_case(path)) {
            paths.push(path.to_owned());
        }
    }
    paths
}

/// Windows finds nothing, and does not say it, when a question in XML looks for a text with a space after a character written as
/// `&amp;`, `&lt;` or `&gt;`: it loses the space. The same condition, given without XML, works.
pub fn has_text_lost_in_xml(text: &str) -> bool {
    let Ok(document) = Document::parse(text) else { return false };
    let conditions = document.descendants().filter(|node| node.is_text());
    conditions.filter_map(|node| text.get(node.range())).any(has_lost_space)
}

/// As it is written in the XML. Only what is between quotes matters: elsewhere a space changes nothing.
fn has_lost_space(condition: &str) -> bool {
    let (mut quote, mut rest) = (None, condition);
    while let Some(c) = rest.chars().next() {
        let entity = if c == '&' { rest.split_once(';') } else { None };
        let (c, after) = match entity {
            Some(("&apos", after)) => ('\'', after),
            Some(("&quot", after)) => ('"', after),
            Some((_, after)) => ('&', after),
            None => (c, &rest[c.len_utf8()..]),
        };
        if quote == Some(c) {
            quote = None;
        } else if quote.is_none() && ['\'', '"'].contains(&c) {
            quote = Some(c);
        }
        if entity.is_some() && quote.is_some() && after.starts_with(char::is_whitespace) {
            return true;
        }
        rest = after;
    }
    false
}

/// The condition of a question that has only one, to be given to Windows without XML. `None`: there is more than that.
pub fn only_condition(text: &str) -> Option<String> {
    let document = Document::parse(text).ok()?;
    let query = document.root_element().children().filter(|node| node.is_element());
    let mut parts = query.flat_map(|query| query.children()).filter(|node| node.is_element());
    let select = parts.next().filter(|part| part.has_tag_name_like("Select"))?;
    parts.next().is_none().then(|| select.text().unwrap_or("*").trim().to_owned())
}

/// The question without the names of the logs, for a file whose path is given apart: Windows does not understand a path
/// with `&` or `'` written as XML wants it.
pub fn without_paths(text: &str) -> String {
    let Ok(document) = Document::parse(text) else { return text.to_owned() };
    let mut kept = String::with_capacity(text.len());
    let mut from = 0;
    for attr in path_attributes(&document) {
        let range = attr.range();
        kept.push_str(&text[from..range.start]);
        from = range.end;
    }
    kept.push_str(&text[from..]);
    kept
}

/// The question of a view with each `'` of the paths as it is, for the same reason. For `&` there is no way.
pub fn with_plain_paths(text: &str) -> String {
    let Ok(document) = Document::parse(text) else { return text.to_owned() };
    let mut plain = String::with_capacity(text.len());
    let mut from = 0;
    for attr in path_attributes(&document) {
        let range = attr.range_value();
        // Inside single quotes it would end the path.
        if !text[..range.start].ends_with('"') {
            continue;
        }
        plain.push_str(&text[from..range.start]);
        plain.push_str(&text[range.clone()].replace("&apos;", "'").replace("&#39;", "'"));
        from = range.end;
    }
    plain.push_str(&text[from..]);
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: &str = "http://schemas.microsoft.com/win/2004/08/events/event";

    fn written_event(system: &str, data: &str) -> String {
        format!("<Event xmlns='{SPACE}'><System>{system}</System>{data}</Event>")
    }

    fn parse(system: &str, data: &str) -> Option<Event> {
        event(&written_event(system, data), |utc| utc.plus_minutes(60))
    }

    const SYSTEM: &str = "<Provider Name='Service Control Manager'/><EventID Qualifiers='49152'>7034</EventID>\
        <Level>2</Level><TimeCreated SystemTime='2026-12-26T11:38:28.1234567Z'/>";

    #[test]
    fn spaces_that_windows_loses() {
        let lost = |condition: &str| {
            let select = format!("<Select Path='System'>{condition}</Select>");
            has_text_lost_in_xml(&format!("<QueryList><Query Id='0'>{select}</Query></QueryList>"))
        };
        for condition in [
            "*[A='B &amp; C']",
            "*[A='B &lt;\tC']",
            "*[A='> &gt; C']",
            "*[A=\"Bob's &amp; C\"]",
            "*[A=&apos; C']",
        ] {
            assert!(lost(condition), "{condition}");
        }
        for condition in [
            "*[A='B > C']",
            "*[A='B &amp;C &lt;D>']",
            "*[A &lt; 5 and B='C']",
            "*[A='B&amp;' and B='C']",
            "*",
        ] {
            assert!(!lost(condition), "{condition}");
        }
    }

    #[test]
    fn an_event_as_windows_writes_it() {
        let data = "<EventData><Data Name='param1'>Example &amp; Co</Data><Data Name='param2'>2</Data><Data/>\
            <Binary>4500780041000000</Binary></EventData>";
        let event = parse(SYSTEM, data).unwrap();
        assert_eq!((event.id, event.millis), (7034, 1_798_285_108_123));
        assert_eq!(event.time.to_string(), "2026-12-26 12:38");
        assert_eq!(event.values[0], ("param1".into(), "Example & Co".into()));
        assert_eq!((event.values.len(), &*event.values[2].1), (3, ""));
        assert_eq!(event.binary.as_deref(), Some("ExA"));
    }

    #[test]
    fn events_with_little_or_nothing_inside() {
        let event = parse(SYSTEM, "").unwrap();
        assert_eq!((event.values, event.binary), (Vec::new(), None));
        assert!(parse(&SYSTEM.replace("7034", "many"), "").is_none());
        assert!(parse(&SYSTEM.replace("2026-12-26T11:38:28.1234567Z", "yesterday"), "").is_none());
        assert!(parse("<EventID>1</EventID>", "").is_none());
        for broken in ["", "<Event>", "<Event/>", "<!DOCTYPE a [<!ENTITY b 'c'>]><Event>&b;</Event>"] {
            assert!(super::event(broken, |utc| utc).is_none(), "{broken}");
        }
    }

    #[test]
    fn what_is_not_a_name_is_not_a_text() {
        assert_eq!(binary("4c003100"), Some("L1".into()));
        for other in ["", "0000", "4c", "zz00", "02000000", "00d8", "4c000000 "] {
            assert_eq!(binary(other).as_deref(), (other == "4c000000 ").then_some("L"), "{other}");
        }
    }

    #[test]
    fn times_go_and_come_back() {
        for text in ["2026-12-26T11:38:28Z", "2024-02-29T23:59:59Z", "2000-01-01T00:00:00Z"] {
            assert_eq!(written(time(text).unwrap().1 / 1000), text);
        }
        let millis = |fraction: &str| time(&format!("1970-01-01T00:00:01{fraction}Z")).unwrap().1;
        assert_eq!([".5", ".0419999", "."].map(millis), [1500, 1041, 1000]);
        assert_eq!(written(i64::from(i32::MIN)), "2000-01-01T00:00:00Z");
        for wrong in ["2026-12-26T11:38:28+01:00", "2026-12-26T11:38", "2026-12-26T11:38:xxZ", ""] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn full_event_parses_all_fields_values_user_data_and_binary() {
        let xml = format!(
            "<Event xmlns='{SPACE}'><System>\
             <Provider Name='Service Control Manager'/>\
             <EventID Qualifiers='49152'>7034</EventID>\
             <Version>1</Version>\
             <Level>2</Level>\
             <Task>5</Task>\
             <Opcode>0</Opcode>\
             <Keywords>0x8080000000000000</Keywords>\
             <TimeCreated SystemTime='2026-12-26T11:38:28.123Z'/>\
             <EventRecordID>99</EventRecordID>\
             <Correlation ActivityID='{{AAA}}' RelatedActivityID='{{BBB}}'/>\
             <Execution ProcessID='10' ThreadID='20' ProcessorID='1' SessionID='2' \
               KernelTime='3' UserTime='4' ProcessorTime='7'/>\
             <Channel>System</Channel>\
             <Computer>PC1</Computer>\
             <Security UserID='S-1-5-18'/>\
             </System>\
             <EventData>\
             <Data Name='param1'>Line 1\nLine 2\u{202E}</Data>\
             <Data>Unnamed value</Data>\
             <Binary>486900</Binary>\
             </EventData></Event>"
        );
        let names = FormattedNames {
            level: Some("Error".into()),
            task: Some("State".into()),
            opcode: Some("Info".into()),
            keywords: vec!["Classic".into(), "Audit".into()],
        };
        let ev = full_event(
            &xml,
            "Fallback",
            Sentence::Text("Stopped.".into()),
            names,
            |utc| utc.plus_minutes(60),
            |sid| if sid == "S-1-5-18" { r"NT AUTHORITY\SYSTEM".into() } else { sid.into() },
        )
        .unwrap();
        assert_eq!(ev.log, "System");
        assert_eq!(&*ev.source, "Service Control Manager");
        assert_eq!(ev.id, 7034);
        assert_eq!(ev.qualifiers, Field::Value(49152));
        assert_eq!(ev.version, Field::Value(1));
        assert_eq!(ev.record_number, Field::Value(99));
        assert_eq!(ev.process_id, Field::Value(10));
        assert_eq!(ev.thread_id, Field::Value(20));
        assert_eq!(ev.processor_id, Field::Value(1));
        assert_eq!(ev.session_id, Field::Value(2));
        assert_eq!(ev.kernel_time, Field::Value(3));
        assert_eq!(ev.user_time, Field::Value(4));
        assert_eq!(ev.processor_time, Field::Value(7));
        assert_eq!(ev.activity_id, Field::Value("{AAA}".into()));
        assert_eq!(ev.related_activity_id, Field::Value("{BBB}".into()));
        assert_eq!(ev.user, Field::Value(r"NT AUTHORITY\SYSTEM".into()));
        assert_eq!(ev.computer, Field::Value("PC1".into()));
        assert_eq!(ev.time.value().unwrap().format(), "2026-12-26 12:38:28");
        assert_eq!(
            ev.named_values(),
            [("param1".into(), "Line 1\nLine 2?"), ("Value 1".into(), "Unnamed value")]
        );
        assert_eq!(ev.binary, b"Hi\x00");
    }

    #[test]
    fn full_event_parses_nested_user_data_and_unknown_fields() {
        let xml = format!(
            "<Event xmlns='{SPACE}'><System>\
             <Provider Name='App'/>\
             <EventID>100</EventID>\
             <Execution ProcessID='bad'/>\
             </System>\
             <UserData><EventXML><First>1</First><Parent><Child>2</Child></Parent></EventXML></UserData>\
             </Event>"
        );
        let ev =
            full_event(&xml, "MyLog", Sentence::Gone, FormattedNames::default(), |utc| utc, |sid| sid.into())
                .unwrap();
        assert_eq!(ev.log, "MyLog");
        assert_eq!(ev.process_id, Field::Unknown);
        assert_eq!(ev.thread_id, Field::Absent);
        assert_eq!(
            ev.named_values(),
            [("EventXML / First".into(), "1"), ("EventXML / Parent / Child".into(), "2")]
        );
        // DTD is refused.
        let dtd = "<!DOCTYPE a [<!ENTITY b 'c'>]><Event><System><EventID>1</EventID></System></Event>";
        let parsed = full_event(dtd, "Sys", Sentence::Gone, FormattedNames::default(), |u| u, |s| s.into());
        assert!(parsed.is_none());
    }

    #[test]
    fn manual_xml_validation_rules() {
        let sys = LogName("System".into());

        // Valid in another case.
        let valid = concat!(
            "<QueryList><Query Id=\"0\" Path=\"SYSTEM\">",
            "<Select Path=\"system\">*</Select></Query></QueryList>",
        );
        assert_eq!(validate_query_xml(valid, &sys), Ok(()));

        // Another log in Select or Suppress is refused.
        let other = concat!(
            "<QueryList><Query Id=\"0\" Path=\"System\">",
            "<Select Path=\"Application\">*</Select></Query></QueryList>",
        );
        assert_eq!(validate_query_xml(other, &sys), Err(XmlError::OtherLog("Application".into())));
        let suppress_other = concat!(
            "<QueryList><Query Id=\"0\" Path=\"System\">",
            "<Select Path=\"System\">*</Select>",
            "<Suppress Path=\"Setup\">*</Suppress></Query></QueryList>",
        );
        assert_eq!(validate_query_xml(suppress_other, &sys), Err(XmlError::OtherLog("Setup".into())));

        // file:// path is refused (any case).
        let file = concat!(
            "<QueryList><Query Id=\"0\" Path=\"file://C:/a.evtx\">",
            "<Select Path=\"FILE://C:/a.evtx\">*</Select></Query></QueryList>",
        );
        assert_eq!(validate_query_xml(file, &sys), Err(XmlError::FilePath));

        // Cutting it at a fixed place must not break a longer character.
        let accents = "<QueryList><Query Id=\"0\" Path=\"abcdeféé\"/></QueryList>";
        assert_eq!(validate_query_xml(accents, &sys), Err(XmlError::OtherLog("abcdeféé".into())));

        // Broken XML, DTD, other root, empty, control char, too long.
        assert_eq!(validate_query_xml("", &sys), Err(XmlError::Empty));
        assert_eq!(validate_query_xml("<QueryList><Query>", &sys), Err(XmlError::Malformed));
        assert_eq!(validate_query_xml("<!DOCTYPE a><QueryList/>", &sys), Err(XmlError::Malformed));
        assert_eq!(validate_query_xml("<Query Id=\"0\" Path=\"System\"/>", &sys), Err(XmlError::WrongRoot));
        assert_eq!(validate_query_xml("<QueryList>\u{0007}</QueryList>", &sys), Err(XmlError::ControlChar));

        let too_long = format!("<QueryList><!-- {} --></QueryList>", "a".repeat(MAX_XML_QUERY_CHARS));
        assert_eq!(validate_query_xml(&too_long, &sys), Err(XmlError::TooLong));
    }

    fn question(paths: &[&str]) -> String {
        let selects: String =
            paths.iter().map(|path| format!("<Select Path=\"{path}\">*[System[Level=2]]</Select>")).collect();
        format!("<QueryList><Query Id=\"0\" Path=\"{}\">{selects}</Query></QueryList>", paths[0])
    }

    #[test]
    fn a_view_names_every_log_and_the_files_of_this_pc() {
        let view = LogName::view("mine");
        let check = |path: &str| validate_query_xml(&question(&["System", path]), &view);
        for good in ["Security", "A-B/Operational", r"file://C:\a b\c.evtx", "FILE://d:/x.etl"] {
            assert_eq!(check(good), Ok(()), "{good}");
        }
        for file in [
            r"file://\\server\share\a.evtx",
            "file:////server/share/a.evtx",
            "file://server/share/a.evtx",
            r"file://\\?\UNC\server\share\a.evtx",
            r"file://\\.\pipe\a",
            r"file://&#92;&#92;server\a.evtx",
            r" file://\\server\a.evtx",
            r"file://%X%\a.evtx",
            r"file://C:a.evtx",
        ] {
            assert_eq!(check(file), Err(XmlError::NetworkPath), "{file}");
        }
        for other in [r"\\server\share\a.evtx", "//server/a.evtx", "view:other"] {
            assert_eq!(check(other), Err(XmlError::OtherLog(other.into())), "{other}");
        }
    }

    #[test]
    fn a_file_names_only_itself_also_on_the_network() {
        for path in [r"C:\Logs\a.evtx", r"\\server\share\a.evtx"] {
            let file = LogName::file(path);
            assert_eq!(validate_query_xml(&question(&[&*file.0]), &file), Ok(()));
            let same = format!("FILE://{}", path.replace('\\', "/").to_uppercase());
            assert_eq!(validate_query_xml(&question(&[&same]), &file), Ok(()));
            for other in [r"file://\\server\share\b.evtx", r"file://C:\b.evtx", "System"] {
                let refused = validate_query_xml(&question(&[&*file.0, other]), &file);
                assert_eq!(refused, Err(XmlError::OtherLog(other.into())));
            }
        }
    }

    #[test]
    fn a_question_of_the_app_can_be_longer() {
        let long = question(&vec!["System"; 2_000]);
        assert!(long.len() > MAX_XML_QUERY_CHARS);
        assert_eq!(check_query_paths(&long, &LogName::view("mine")), Ok(()));
        assert!(check_query_paths(&long, &LogName("Setup".into())).is_err());
    }

    #[test]
    fn paths_of_a_question() {
        let text = question(&["System", "Application", "SYSTEM", r"file://C:\a &amp; b.evtx", "Application"]);
        assert_eq!(query_paths(&text), ["System", "Application", r"file://C:\a & b.evtx"]);
        assert!(query_paths("<QueryList><Query Id='0'/></QueryList>").is_empty());
        assert!(query_paths("not a question").is_empty());

        let bare = without_paths(&text);
        assert!(!bare.contains("Path") && !bare.contains("evtx"), "{bare}");
        let document = Document::parse(&bare).unwrap();
        assert_eq!(document.descendants().filter(|node| node.has_tag_name("Select")).count(), 5);
        assert!(bare.contains("<Query Id=\"0\" >"), "{bare}");
    }

    #[test]
    fn only_the_paths_have_plain_apostrophes() {
        let text = r#"<QueryList><Query Path="file://C:\Bob&apos;s.evtx"><Select Path='file://C:\Bob&apos;s.evtx'>*[System[Computer=&apos;a&apos;]]</Select></Query></QueryList>"#;
        let plain = with_plain_paths(text);
        assert_eq!(plain, text.replacen("&apos;", "'", 1));
        assert!(Document::parse(&plain).is_ok());
    }
}
