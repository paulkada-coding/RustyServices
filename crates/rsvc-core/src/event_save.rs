//! The events of a log written in a file: the formats of the Event Viewer (`docs/events.md`). No Windows code: `.evtx` is
//! written by Windows, the other three here.

use crate::{
    event_filter::Query,
    event_view::EventColumn,
    log_event::{Field, FullEvent, table_cell},
    logs::{LogKind, LogName, Sentence},
    source::Problem,
};
use std::{fmt::Write as _, path::PathBuf, sync::Arc};

/// As Windows ends the lines, and as RFC 4180 wants for a CSV.
const END_OF_LINE: &str = "\r\n";
/// Written at the beginning of text and CSV, as the Event Viewer does: without it Excel takes the letters with accents for
/// those of the old code page. The XML says in its first line how it is written, so it does not need it.
const UTF8_MARK: char = '\u{feff}';
const EVENT_SPACE: &str = "http://schemas.microsoft.com/win/2004/08/events/event";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SaveFormat {
    Evtx,
    Xml,
    /// Columns divided by tabs.
    Text,
    Csv,
}

impl SaveFormat {
    pub const ALL: [Self; 4] = [Self::Evtx, Self::Xml, Self::Text, Self::Csv];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Evtx => "evtx",
            Self::Xml => "xml",
            Self::Text => "txt",
            Self::Csv => "csv",
        }
    }
}

/// What to save, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveRequest {
    /// A log, a view or a file.
    pub log: LogName,
    pub kind: LogKind,
    /// The filter in use, or the question of the view.
    pub query: Option<Arc<Query>>,
    /// Only these events, by [`crate::logs::EventLine::number`]. `None`: all of them.
    pub numbers: Option<Vec<u64>>,
    pub format: SaveFormat,
    /// For [`SaveFormat::Text`] and [`SaveFormat::Csv`].
    pub columns: Vec<EventColumn>,
    /// For [`SaveFormat::Evtx`]: also the sentences, for a PC without the same programs.
    pub with_sentences: bool,
    pub target: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// `None`: Windows wrote the file and does not say it.
    pub events: Option<u64>,
    /// Events that could not be read, so are not in the file.
    pub unreadable: u64,
    /// The logs of a view that Windows refused, whose events are not in the file, and why.
    pub refused: Vec<(LogName, Problem)>,
    pub bytes: u64,
    /// The events are saved, but Windows did not add the sentences for another PC, that the user asked for.
    pub without_sentences: Option<Problem>,
}

/// What goes before the first event.
pub fn start(format: SaveFormat, columns: &[EventColumn]) -> String {
    match format {
        SaveFormat::Evtx => String::new(),
        SaveFormat::Xml => {
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>{END_OF_LINE}<Events>{END_OF_LINE}"
            )
        }
        SaveFormat::Text | SaveFormat::Csv => {
            let titles = row(format, columns, |column| column.label().into());
            format!("{UTF8_MARK}{titles}")
        }
    }
}

/// One event, with its line ending. In text and CSV it is always one line: the sentence is the last column, also when it is not
/// among those shown.
pub fn event(format: SaveFormat, columns: &[EventColumn], event: &FullEvent) -> String {
    match format {
        SaveFormat::Evtx => String::new(),
        SaveFormat::Xml if is_whole(&event.xml) => format!("{}{END_OF_LINE}", event.xml),
        SaveFormat::Xml => written_again(event),
        SaveFormat::Text | SaveFormat::Csv => row(format, columns, |column| value(event, column)),
    }
}

/// What goes after the last event.
pub fn end(format: SaveFormat) -> String {
    match format {
        SaveFormat::Xml => format!("</Events>{END_OF_LINE}"),
        SaveFormat::Evtx | SaveFormat::Text | SaveFormat::Csv => String::new(),
    }
}

fn row(format: SaveFormat, columns: &[EventColumn], cell: impl Fn(EventColumn) -> String) -> String {
    let shown = columns.iter().copied().filter(|column| *column != EventColumn::Sentence);
    let mut line = String::new();
    for (ix, column) in shown.chain([EventColumn::Sentence]).enumerate() {
        // Also a text file is opened by who counts with it: no value can become a formula there either.
        let cell = table_cell(&cell(column));
        match format {
            SaveFormat::Csv => {
                if ix > 0 {
                    line.push(',');
                }
                line.push_str(&quoted(cell));
            }
            _ => {
                if ix > 0 {
                    line.push('\t');
                }
                line.push_str(&cell);
            }
        }
    }
    line.push_str(END_OF_LINE);
    line
}

/// RFC 4180.
fn quoted(cell: String) -> String {
    if cell.contains([',', '"', '\r', '\n']) { format!("\"{}\"", cell.replace('"', "\"\"")) } else { cell }
}

/// As [`crate::event_view::value`] shows it in the table. What could not be read is `unknown`.
fn value(event: &FullEvent, column: EventColumn) -> String {
    match column {
        EventColumn::Level => event.level.label().into_owned(),
        EventColumn::Keywords => event.keywords_text().unwrap_or_default(),
        EventColumn::Time => field(&event.time, |time| time.format()),
        EventColumn::Source => event.source.to_string(),
        EventColumn::Id => event.id.to_string(),
        EventColumn::Task => event.task_text().unwrap_or_default(),
        EventColumn::User => field(&event.user, Clone::clone),
        EventColumn::Opcode => event.opcode_text().unwrap_or_default(),
        EventColumn::Log => event.log.clone(),
        EventColumn::Computer => field(&event.computer, Clone::clone),
        EventColumn::ProcessId => field(&event.process_id, ToString::to_string),
        EventColumn::ThreadId => field(&event.thread_id, ToString::to_string),
        EventColumn::ProcessorId => field(&event.processor_id, ToString::to_string),
        EventColumn::SessionId => field(&event.session_id, ToString::to_string),
        EventColumn::KernelTime => field(&event.kernel_time, ToString::to_string),
        EventColumn::UserTime => field(&event.user_time, ToString::to_string),
        EventColumn::ProcessorTime => field(&event.processor_time, ToString::to_string),
        EventColumn::CorrelationId => field(&event.activity_id, Clone::clone),
        EventColumn::RelativeCorrelationId => field(&event.related_activity_id, Clone::clone),
        EventColumn::EventSourceName => field(&event.event_source_name, Clone::clone),
        EventColumn::Sentence => sentence(event),
    }
}

fn field<T>(field: &Field<T>, text: impl FnOnce(&T) -> String) -> String {
    match field {
        Field::Absent => String::new(),
        Field::Value(value) => text(value),
        Field::Unknown => "unknown".into(),
    }
}

/// Without a sentence there are still the values, which say what happened.
fn sentence(event: &FullEvent) -> String {
    let missing = match &event.sentence {
        Sentence::Text(text) => return text.to_string(),
        Sentence::Missing(_) => "No text for this event: its source is not installed, or does not have it.",
        Sentence::Gone => "No longer in the log.",
    };
    let values: Vec<String> =
        event.named_values().into_iter().map(|(name, value)| format!("{name}: {value}")).collect();
    if values.is_empty() { missing.into() } else { format!("{missing} {}", values.join("; ")) }
}

/// Whether the text is one element, closed as it was opened. A very long one was cut ([`crate::log_event::clean_xml`]), and
/// would break the whole file. It is enough because the text was already read as XML before it was cut.
fn is_whole(xml: &str) -> bool {
    let mut open: Vec<&str> = Vec::new();
    let mut has_root = false;
    let mut rest = xml.trim();
    while !rest.is_empty() {
        let after = if let Some(comment) = rest.strip_prefix("<!--") {
            comment.split_once("-->").map(|(_, after)| after)
        } else if let Some(text) = rest.strip_prefix("<![CDATA[") {
            text.split_once("]]>").map(|(_, after)| after).filter(|_| !open.is_empty())
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            None
        } else if let Some(closing) = rest.strip_prefix("</") {
            closing.split_once('>').filter(|(name, _)| open.pop() == Some(name.trim_end())).map(|(_, a)| a)
        } else if let Some(tag) = rest.strip_prefix('<') {
            tag_end(tag).and_then(|end| {
                let name = tag[..end].split([' ', '\t', '\r', '\n', '/']).next().filter(|n| is_name(n))?;
                if open.is_empty() && has_root {
                    return None;
                }
                has_root = true;
                if !tag[..end].ends_with('/') {
                    open.push(name);
                }
                Some(&tag[end + 1..])
            })
        } else {
            let (text, after) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
            (!open.is_empty() || text.trim().is_empty()).then_some(after)
        };
        let Some(after) = after else { return false };
        rest = after;
    }
    has_root && open.is_empty()
}

/// Where the `>` of a tag is, not counting those between quotes.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in tag.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == '>' => return Some(at),
            None => {}
        }
    }
    None
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

/// An event whose XML is not whole, from what is known of it. The comment says so, and has the local time: in the XML of Windows
/// only UTC has a place.
fn written_again(event: &FullEvent) -> String {
    let time = field(&event.time, |time| time.format());
    let mut xml = format!(
        "<!-- The XML of this event is too long: these are its fields. Local time: {time} -->{END_OF_LINE}\
         <Event xmlns=\"{EVENT_SPACE}\"><System><Provider Name=\"{}\"/><EventID>{}</EventID><Level>{}</Level>",
        escape(&event.source),
        event.id,
        event.level_raw,
    );
    let numbers = [
        ("Task", event.task.value().map(ToString::to_string)),
        ("Opcode", event.opcode.value().map(ToString::to_string)),
        ("Keywords", event.keywords.value().map(|keywords| format!("0x{keywords:x}"))),
        ("EventRecordID", event.record_number.value().map(ToString::to_string)),
        ("Channel", Some(escape(&event.log))),
        ("Computer", event.computer.value().map(|name| escape(name))),
    ];
    for (name, value) in numbers {
        if let Some(value) = value {
            let _ = write!(xml, "<{name}>{value}</{name}>");
        }
    }
    xml.push_str("</System><EventData>");
    for (name, value) in event.named_values() {
        let _ = write!(xml, "<Data Name=\"{}\">{}</Data>", escape(&name), escape(value));
    }
    xml.push_str("</EventData></Event>");
    xml.push_str(END_OF_LINE);
    xml
}

/// For a text or an attribute. What XML does not allow at all becomes `?`.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' => out.push(c),
            '\r' => out.push_str("&#xD;"),
            '\u{fffe}' | '\u{ffff}' => out.push('?'),
            c if c < ' ' => out.push('?'),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        event_view,
        log_event::{EventTime, EventValue},
        logs::{EventLine, Level, MoreFields},
        source::Problem,
        time::LocalTime,
    };

    const GUID: u128 = 0x1111_1111_1111_1111_1111_1111_1111_1111;
    const TIME: LocalTime = LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 };

    /// `text` in every field that is a text.
    fn sample(text: &str) -> FullEvent {
        let value = || Field::Value(text.to_owned());
        FullEvent {
            log: text.into(),
            source: text.into(),
            id: 7034,
            level: Level::Error,
            level_raw: 2,
            level_name: Some("Errore".into()),
            task: Field::Value(12),
            task_name: Some(text.into()),
            opcode: Field::Value(0),
            opcode_name: Some(text.into()),
            keywords: Field::Value(0x80),
            keyword_names: vec![text.into()],
            user: value(),
            computer: value(),
            time: Field::Value(EventTime { time: TIME, second: 28 }),
            record_number: Field::Value(42),
            process_id: Field::Value(800),
            thread_id: Field::Value(1234),
            processor_id: Field::Value(1),
            session_id: Field::Value(0),
            kernel_time: Field::Value(15),
            user_time: Field::Value(30),
            processor_time: Field::Value(45),
            activity_id: Field::Value(crate::log_event::format_guid(GUID)),
            related_activity_id: Field::Value(crate::log_event::format_guid(GUID)),
            event_source_name: value(),
            version: Field::Absent,
            qualifiers: Field::Absent,
            sentence: Sentence::Text(text.into()),
            values: vec![EventValue { name: Some("a<b".into()), value: text.into() }],
            binary: Vec::new(),
            xml: "<Event><System><EventID>7034</EventID></System></Event>".into(),
        }
    }

    /// The same event, as the table has it.
    fn line(text: &str) -> EventLine {
        let text = || Some(Arc::from(text));
        EventLine {
            number: 42,
            time: TIME,
            second: 28,
            level: Level::Error,
            source: text().unwrap(),
            id: 7034,
            more: Some(Box::new(MoreFields {
                keywords: text(),
                task: text(),
                user: text(),
                opcode: text(),
                log: text(),
                computer: text(),
                process_id: Some(800),
                thread_id: Some(1234),
                processor_id: Some(1),
                session_id: Some(0),
                kernel_time: Some(15),
                user_time: Some(30),
                processor_time: Some(45),
                correlation_id: Some(GUID),
                relative_correlation_id: Some(GUID),
                event_source_name: text(),
            })),
        }
    }

    #[test]
    fn every_column_has_the_title_and_the_value_of_the_table() {
        let (event, line) = (sample("Example"), line("Example"));
        for column in EventColumn::ALL.into_iter().filter(|column| *column != EventColumn::Sentence) {
            assert_eq!(value(&event, column), event_view::value(&line, column), "{column:?}");
            for (format, mark) in [(SaveFormat::Text, "\t"), (SaveFormat::Csv, ",")] {
                let titles = start(format, &[column]);
                assert_eq!(titles, format!("\u{feff}{}{mark}Sentence\r\n", column.label()));
                let written = super::event(format, &[column], &event);
                assert_eq!(written, format!("{}{mark}Example\r\n", event_view::value(&line, column)));
            }
        }
    }

    #[test]
    fn the_sentence_is_always_there_once_and_at_the_end() {
        let columns = [EventColumn::Sentence, EventColumn::Id];
        assert_eq!(start(SaveFormat::Text, &columns), "\u{feff}Event ID\tSentence\r\n");
        assert_eq!(event(SaveFormat::Text, &columns, &sample("x")), "7034\tx\r\n");
        assert_eq!(event(SaveFormat::Csv, &[], &sample("x")), "x\r\n");
    }

    #[test]
    fn no_value_breaks_a_row_or_becomes_a_formula() {
        let event = sample("=cmd|' /c'!A1\t\"a\", b\r\nc");
        let text = super::event(SaveFormat::Text, &EventColumn::ALL, &event);
        assert_eq!(text.matches('\n').count(), 1);
        assert_eq!(text.trim_end().split('\t').count(), EventColumn::ALL.len());
        let csv = super::event(SaveFormat::Csv, &EventColumn::ALL, &event);
        assert_eq!(csv.matches('\n').count(), 1);
        assert_eq!(super::event(SaveFormat::Csv, &[], &event), "\"'=cmd|' /c'!A1 \"\"a\"\", b  c\"\r\n");
        for cell in text.trim_end().split('\t') {
            assert!(!cell.starts_with(['=', '+', '-', '@']), "{cell}");
        }
        for start in ["+1", "-1", "@a", "  =1"] {
            assert!(super::event(SaveFormat::Text, &[], &sample(start)).starts_with('\''), "{start}");
        }
    }

    #[test]
    fn what_is_not_known_is_said() {
        let mut event = sample("x");
        event.user = Field::Unknown;
        event.computer = Field::Absent;
        event.sentence = Sentence::Missing(Problem { code: 15027, message: "".into() });
        let columns = [EventColumn::User, EventColumn::Computer];
        let written = super::event(SaveFormat::Text, &columns, &event);
        assert!(written.starts_with("unknown\t\tNo text for this event"), "{written}");
        assert!(written.ends_with(" a<b: x\r\n"), "{written}");
    }

    #[test]
    fn the_xml_is_that_of_windows_inside_one_element() {
        let written = [
            start(SaveFormat::Xml, &EventColumn::DEFAULT),
            event(SaveFormat::Xml, &EventColumn::DEFAULT, &sample("x")),
            end(SaveFormat::Xml),
        ]
        .concat();
        let lines: Vec<&str> = written.split_terminator("\r\n").collect();
        assert_eq!(
            lines,
            [
                "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>",
                "<Events>",
                "<Event><System><EventID>7034</EventID></System></Event>",
                "</Events>",
            ]
        );
    }

    #[test]
    fn a_cut_event_does_not_break_the_file() {
        let whole = "<Event a='>'>\n<!-- <x> --><b:c d=\"/\"/><e>t &amp; <![CDATA[</z>]]></e></Event>";
        assert!(is_whole(whole));
        for (cut, _) in whole.char_indices() {
            assert!(!is_whole(&whole[..cut]), "{}", &whole[..cut]);
        }
        for wrong in ["", "text", "<a></b>", "<a/><b/>", "<a></a>\n… (cut)", "<?x?><a/>", "<a><?/></a>"] {
            assert!(!is_whole(wrong), "{wrong}");
        }

        let mut long = sample("<&\"\u{1}\u{ffff}");
        long.xml = "<Event><System>\n… (cut)".into();
        let written = event(SaveFormat::Xml, &[], &long);
        assert!(written.contains("Local time: 2026-12-26 12:38:28 -->"), "{written}");
        assert!(written.contains("<EventID>7034</EventID>") && written.contains("<Keywords>0x80</Keywords>"));
        assert!(written.contains("<Data Name=\"a&lt;b\">&lt;&amp;&quot;??</Data>"), "{written}");
        let (_, element) = written.split_once("-->").unwrap();
        assert!(is_whole(element));
    }

    #[test]
    fn an_evtx_is_not_written_here() {
        assert_eq!(start(SaveFormat::Evtx, &[]) + &event(SaveFormat::Evtx, &[], &sample("x")), "");
        assert_eq!(end(SaveFormat::Evtx), "");
    }
}
