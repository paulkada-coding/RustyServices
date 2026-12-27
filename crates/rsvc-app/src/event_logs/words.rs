//! Every word of the Event logs tab, and the rules that turn the state of a log into what the user reads.

use rsvc_core::{
    event_view::{EventColumn, EventSort},
    log_event::{FIELD_ID, FIELD_LEVEL, FIELD_LOG, FIELD_RECORD_NUMBER, FIELD_SOURCE, FIELD_TIME},
    logs::{EventLine, LogInfo, LogName, Sentence},
    model::Loadable,
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_engine::Reading;

pub const TAB: &str = "Event logs";
pub const LOGS_TREE: &str = "Event logs";
pub const EVENTS_TABLE: &str = "Events";

pub const COLUMNS: &str = "Columns";
pub const RESTORE_DEFAULTS: &str = "Restore defaults";
pub const SORT_BY: &str = "Sort by";
pub const NEWEST_FIRST: &str = "Newest first";
pub const ASCENDING: &str = "Ascending";
pub const DESCENDING: &str = "Descending";
pub const GROUP_BY: &str = "Group by";
pub const GROUP_NONE: &str = "None";
pub const EXPAND: &str = "Expand";
pub const COLLAPSE: &str = "Collapse";
pub const EXPAND_ALL: &str = "Expand all";
pub const COLLAPSE_ALL: &str = "Collapse all";
pub const PAUSE: &str = "Pause";
pub const RESUME: &str = "Resume";
pub const PAUSED: &str = "Paused";
pub const READING_PAUSED: &str = "Reading paused.";

pub const FIND_LOG: &str = "Find a log…";
pub const ANALYTIC_AND_DEBUG: &str = "Analytic and debug logs";
pub const DIRECT_ORDER_NOTE: &str = "Analytic and debug logs are read from the oldest event.";
pub const OFF: &str = "off";
/// In place of the number of events, when it could not be read.
pub const UNKNOWN: &str = "?";
pub const DENIED_SHORT: &str = "Access denied";
pub const READING: &str = "Reading…";
pub const READING_LOGS: &str = "Reading the list of logs…";
pub const NO_MATCHING_LOGS: &str = "No log matches the search.";

pub const SENTENCE_MISSING: &str =
    "No text for this event: its source is not installed, or does not have it.";
pub const SENTENCE_GONE: &str = "No longer in the log.";

pub const NO_LOG_CHOSEN: &str = "Choose a log on the left to read its events.";
pub const EMPTY_ON: &str = "This log has no events.";
pub const EMPTY_OFF: &str = "This log is turned off and has no events.";
pub const ALL_UNREADABLE: &str = "None of the events of this log could be read.";
pub const OFF_WITH_EVENTS: &str = "This log is turned off. These events were recorded before.";
pub const ACCESS_DENIED: &str = "Access denied. Windows shows this log only to administrators.";
pub const READ_MORE: &str = "Read more";

pub const PREVIOUS: &str = "Previous";
pub const PREVIOUS_HINT: &str = "Previous event (Alt+Up)";
pub const NEXT: &str = "Next";
pub const NEXT_HINT: &str = "Next event (Alt+Down)";
pub const COPY: &str = "Copy";
pub const COPY_TEXT: &str = "Copy as text";
pub const COPY_TABLE: &str = "Copy as table";
pub const COPY_XML: &str = "Copy XML";
pub const ONLINE_HELP: &str = "Online help";
pub const HELP_WINDOWS: &str = "Event Log Online Help";
pub const HELP_WINDOWS_DETAIL: &str =
    "Opens support.microsoft.com and sends the source, the event ID and the version of Windows";
pub const HELP_LEARN: &str = "Search on Microsoft Learn";
pub const HELP_LEARN_DETAIL: &str = "Opens learn.microsoft.com and searches for the source and the event ID";
pub const ENLARGE: &str = "Enlarge";
pub const CLOSE: &str = "Close";
pub const CLOSE_HINT: &str = "Close (Esc)";

pub const TAB_GENERAL: &str = "General";
pub const TAB_VALUES: &str = "Values";
pub const TAB_XML: &str = "XML";
pub const NO_VALUES: &str = "This event has no values.";
pub const REST_OF_BINARY: &str = "The rest is in the XML.";
pub const BINARY_DATA: &str = "Binary data";
pub const EVENT_GONE: &str = "This event is no longer in the log.";
pub const COPY_READING: &str = "Reading the events to copy…";

/// What is shown when there are no event lines in the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmptyState {
    NoLog,
    Reading,
    Paused,
    EmptyOn,
    EmptyOff,
    /// It has events, but none could be read.
    AllUnreadable,
    Denied,
    Failed(String),
}

impl EmptyState {
    pub fn message(&self) -> &str {
        match self {
            Self::NoLog => NO_LOG_CHOSEN,
            Self::Reading => READING,
            Self::Paused => READING_PAUSED,
            Self::EmptyOn => EMPTY_ON,
            Self::EmptyOff => EMPTY_OFF,
            Self::AllUnreadable => ALL_UNREADABLE,
            Self::Denied => ACCESS_DENIED,
            Self::Failed(message) => message,
        }
    }
}

/// Lines shown above the event table to qualify what is displayed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Banners {
    pub off_with_events: Option<String>,
    pub failed_halfway: Option<String>,
    pub reading_to_order: Option<String>,
    pub limit_reached: Option<String>,
    pub unreadable: Option<String>,
}

pub fn empty_state(
    has_log: bool,
    reading: &Reading,
    is_on: Option<bool>,
    unreadable_count: usize,
) -> EmptyState {
    if !has_log {
        return EmptyState::NoLog;
    }
    match reading {
        Reading::Going => EmptyState::Reading,
        Reading::UserPaused => EmptyState::Paused,
        Reading::Paused | Reading::Ended => {
            if unreadable_count > 0 {
                EmptyState::AllUnreadable
            } else if is_on == Some(false) {
                EmptyState::EmptyOff
            } else {
                EmptyState::EmptyOn
            }
        }
        Reading::Failed(SourceError::Denied) => EmptyState::Denied,
        Reading::Failed(error) => EmptyState::Failed(failed(&error.clone().into())),
    }
}

pub fn banners(
    read: usize,
    total: Option<u64>,
    reading: &Reading,
    is_on: Option<bool>,
    is_direct: bool,
    needs_whole_log: bool,
    unreadable_count: usize,
) -> Banners {
    let has_lines = read > 0;
    let off_with_events = (has_lines && is_on == Some(false)).then(|| OFF_WITH_EVENTS.into());
    let failed_halfway = match reading {
        Reading::Failed(error) if has_lines => Some(self::failed_halfway(&error.clone().into())),
        _ => None,
    };
    let reading_to_order =
        (needs_whole_log && *reading == Reading::Going).then(|| self::reading_to_order(read, total));
    let limit_reached = match reading {
        Reading::Paused if needs_whole_log => Some(ordered_among(read, total, is_direct)),
        Reading::Paused => Some(self::limit_reached(read, is_direct)),
        Reading::UserPaused if has_lines && needs_whole_log => Some(ordered_among(read, total, is_direct)),
        _ => None,
    };
    let unreadable = (unreadable_count > 0).then(|| self::unreadable(unreadable_count));
    Banners { off_with_events, failed_halfway, reading_to_order, limit_reached, unreadable }
}

/// Formats an integer with comma separators: `100,000`.
pub fn number(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (ix, ch) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// `2026-12-26 12:38:28`.
pub fn event_time(line: &EventLine) -> String {
    format!("{}:{:02}", line.time, line.second)
}

pub fn date(time: LocalTime) -> String {
    let LocalTime { year, month, day, .. } = time;
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn sentence(sentence: Option<&Sentence>) -> &str {
    match sentence {
        None => READING,
        Some(Sentence::Text(text)) => text,
        Some(Sentence::Missing(_)) => SENTENCE_MISSING,
        Some(Sentence::Gone) => SENTENCE_GONE,
    }
}

pub fn failed(problem: &Problem) -> String {
    format!("This log could not be read: {problem}")
}

pub fn failed_halfway(problem: &Problem) -> String {
    format!("The rest could not be read: {problem}")
}

pub fn limit_reached(read: usize, is_direct: bool) -> String {
    let count = number(read as u64);
    if is_direct {
        format!("Read the oldest {count} events.")
    } else {
        format!("Read the most recent {count} events.")
    }
}

pub fn reading_to_order(read: usize, total: Option<u64>) -> String {
    match total {
        Some(total) if total > 0 && total >= read as u64 => {
            format!("Reading the whole log to order it: {} of {} events.", number(read as u64), number(total),)
        }
        _ if read > 0 => format!("Reading the whole log to order it: {} events.", number(read as u64)),
        _ => "Reading the whole log to order it…".into(),
    }
}

pub fn ordered_among(read: usize, total: Option<u64>, is_direct: bool) -> String {
    let side = if is_direct { "oldest" } else { "newest" };
    match total {
        Some(total) if total > read as u64 => {
            format!("Ordered among the {side} {} of {} events.", number(read as u64), number(total))
        }
        _ => format!("Ordered among the {side} {} events.", number(read as u64)),
    }
}

pub fn sort_by_button(sort: Option<EventSort>) -> String {
    match sort {
        None => SORT_BY.into(),
        Some(sort) => {
            let way = if sort.descending { DESCENDING } else { ASCENDING };
            format!("{SORT_BY}: {}, {}", sort.column.label(), way.to_lowercase())
        }
    }
}

pub fn group_by_button(column: Option<EventColumn>) -> String {
    match column {
        None => GROUP_BY.into(),
        Some(col) => format!("{GROUP_BY}: {}", col.label()),
    }
}

/// Screen reader label for a group heading row: "Error, 12 events, open".
pub fn group_heading_a11y(label: &str, count: u32, open: bool) -> String {
    let events = if count == 1 { "1 event".into() } else { format!("{} events", number(u64::from(count))) };
    let state = if open { "open" } else { "closed" };
    format!("{label}, {events}, {state}")
}

pub fn unreadable(count: usize) -> String {
    if count == 1 {
        "1 event could not be read and was left out.".into()
    } else {
        format!("{} events could not be read and were left out.", number(count as u64))
    }
}

pub fn list_failed(problem: &Problem) -> String {
    format!("The list of logs could not be read: {problem}")
}

pub fn logs_count(count: usize) -> String {
    if count == 1 { "1 log".into() } else { format!("{} logs", number(count as u64)) }
}

pub fn status_events(read: usize, total: Option<u64>, since: Option<LocalTime>) -> String {
    let count = match total {
        Some(total) if total > read as u64 => {
            format!("{} of {} events", number(read as u64), number(total))
        }
        _ if read == 1 => "1 event".into(),
        _ => format!("{} events", number(read as u64)),
    };
    match since {
        Some(since) => format!("{count} since {}", date(since)),
        None => count,
    }
}

pub fn status_unreadable(count: usize) -> String {
    format!("{} unreadable", number(count as u64))
}

pub fn status_failed(problem: &Problem) -> String {
    format!("Cannot be read: {problem}")
}

pub fn event_failed(problem: &Problem) -> String {
    format!("This event could not be read: {problem}")
}

pub fn cannot_open(problem: &Problem) -> String {
    format!("Windows could not open the browser: {problem}")
}

pub fn event_id_badge(id: u32) -> String {
    format!("Event {id}")
}

pub fn selected_count(count: usize) -> String {
    format!("{} chosen", number(count as u64))
}

pub fn copy_too_many(selected: usize, limit: usize) -> String {
    format!(
        "Too many events chosen ({}). At most {} can be copied at once.",
        number(selected as u64),
        number(limit as u64),
    )
}

pub fn copy_result(copied: usize, unreadable: usize) -> String {
    if copied == 0 {
        return "None of the chosen events could be read.".into();
    }
    let copied_text = if copied == 1 {
        "Copied 1 event.".into()
    } else {
        format!("Copied {} events.", number(copied as u64))
    };
    match unreadable {
        0 => copied_text,
        1 => format!("{copied_text} 1 could not be read."),
        n => format!("{copied_text} {} could not be read.", number(n as u64)),
    }
}

/// Accessible name of a leaf in the tree of logs: includes "off", "access denied", or the event count.
pub fn tree_leaf_a11y(label: &str, info: Option<&Loadable<LogInfo>>) -> String {
    let mut parts = vec![label.to_owned()];
    match info {
        Some(Loadable::Denied) => parts.push("access denied".into()),
        Some(Loadable::Ready(info)) => {
            if !info.is_on {
                parts.push(OFF.into());
            }
            match info.events {
                Loadable::Denied => parts.push("access denied".into()),
                Loadable::Ready(1) => parts.push("1 event".into()),
                Loadable::Ready(count) => parts.push(format!("{} events", number(count))),
                Loadable::Failed(_) => parts.push("unknown".into()),
                Loadable::Pending => {}
            }
        }
        Some(Loadable::Failed(_)) => parts.push("unknown".into()),
        Some(Loadable::Pending) | None => {}
    }
    parts.join(", ")
}

/// Fields already known from the table line while the full event is being read.
pub fn line_fields(line: &EventLine, log: Option<&LogName>) -> Vec<(&'static str, String)> {
    let mut fields = Vec::with_capacity(6);
    if let Some(log) = log {
        fields.push((FIELD_LOG, log.0.to_string()));
    }
    if !line.source.is_empty() {
        fields.push((FIELD_SOURCE, line.source.to_string()));
    }
    fields.push((FIELD_ID, line.id.to_string()));
    fields.push((FIELD_LEVEL, line.level.label().into_owned()));
    fields.push((FIELD_TIME, event_time(line)));
    fields.push((FIELD_RECORD_NUMBER, line.number.to_string()));
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::logs::Level;

    #[test]
    fn numbers_and_times() {
        assert_eq!(number(0), "0");
        assert_eq!(number(999), "999");
        assert_eq!(number(1_000), "1,000");
        assert_eq!(number(100_000), "100,000");
        assert_eq!(number(12_345_678), "12,345,678");

        let line = EventLine {
            number: 1,
            time: LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 },
            second: 28,
            level: Level::Information,
            source: "Test".into(),
            id: 1,
            more: None,
        };
        assert_eq!(event_time(&line), "2026-12-26 12:38:28");
    }

    #[test]
    fn every_right_side_state_is_distinct() {
        let error = SourceError::Failed(Problem { code: 1722, message: "RPC unavailable.".into() });
        let states = [
            empty_state(false, &Reading::Ended, None, 0),
            empty_state(true, &Reading::Going, Some(true), 0),
            empty_state(true, &Reading::UserPaused, Some(true), 0),
            empty_state(true, &Reading::Ended, Some(true), 0),
            empty_state(true, &Reading::Ended, Some(false), 0),
            empty_state(true, &Reading::Ended, Some(true), 3),
            empty_state(true, &Reading::Failed(SourceError::Denied), Some(true), 0),
            empty_state(true, &Reading::Failed(error.clone()), Some(true), 0),
        ];
        let messages: Vec<&str> = states.iter().map(EmptyState::message).collect();
        for (i, a) in messages.iter().enumerate() {
            for (j, b) in messages.iter().enumerate() {
                if i != j {
                    assert_ne!(a, b, "states {i} and {j} share the same text");
                }
            }
        }
        assert_eq!(states[6].message(), ACCESS_DENIED);
        assert!(states[7].message().contains("RPC unavailable. (error 1722)"));

        let b = banners(100_000, None, &Reading::Paused, Some(false), false, false, 3);
        assert_eq!(b.off_with_events.as_deref(), Some(OFF_WITH_EVENTS));
        assert_eq!(b.limit_reached.as_deref(), Some("Read the most recent 100,000 events."));
        assert_eq!(b.unreadable.as_deref(), Some("3 events could not be read and were left out."));
        assert_eq!(b.failed_halfway, None);

        let direct = banners(100_000, None, &Reading::Paused, Some(true), true, false, 1);
        assert_eq!(direct.limit_reached.as_deref(), Some("Read the oldest 100,000 events."));
        assert_eq!(direct.unreadable.as_deref(), Some("1 event could not be read and was left out."));

        let ordering = banners(24_000, Some(98_000), &Reading::Going, Some(true), false, true, 0);
        assert_eq!(
            ordering.reading_to_order.as_deref(),
            Some("Reading the whole log to order it: 24,000 of 98,000 events.")
        );

        let partial = banners(100_000, Some(230_000), &Reading::Paused, Some(true), false, true, 0);
        assert_eq!(
            partial.limit_reached.as_deref(),
            Some("Ordered among the newest 100,000 of 230,000 events.")
        );

        let half = banners(200, None, &Reading::Failed(error), Some(true), false, false, 0);
        assert!(half.failed_halfway.unwrap().contains("RPC unavailable. (error 1722)"));
    }

    #[test]
    fn sentence_states_and_status_line() {
        let missing = Sentence::Missing(Problem { code: 15027, message: "".into() });
        assert_eq!(sentence(None), READING);
        assert_eq!(sentence(Some(&Sentence::Text("Started.".into()))), "Started.");
        assert_eq!(sentence(Some(&missing)), SENTENCE_MISSING);
        assert_eq!(sentence(Some(&Sentence::Gone)), SENTENCE_GONE);

        let since = LocalTime { year: 2026, month: 5, day: 26, hour: 8, minute: 0 };
        assert_eq!(status_events(200, Some(12_397), Some(since)), "200 of 12,397 events since 2026-05-26");
        assert_eq!(status_events(12_397, Some(12_397), Some(since)), "12,397 events since 2026-05-26");
        assert_eq!(status_events(1, None, None), "1 event");
        assert_eq!(status_events(0, Some(0), None), "0 events");
    }

    #[test]
    fn tree_leaf_accessible_names_and_copy_messages() {
        use rsvc_core::logs::LogKind;
        let ready = |is_on, events| Loadable::Ready(LogInfo { kind: LogKind::Admin, is_on, events });
        assert_eq!(tree_leaf_a11y("System", None), "System");
        assert_eq!(
            tree_leaf_a11y("System", Some(&ready(true, Loadable::Ready(12_397)))),
            "System, 12,397 events"
        );
        assert_eq!(tree_leaf_a11y("System", Some(&ready(true, Loadable::Ready(1)))), "System, 1 event");
        assert_eq!(
            tree_leaf_a11y("Security", Some(&ready(true, Loadable::Denied))),
            "Security, access denied"
        );
        assert_eq!(
            tree_leaf_a11y("Operational", Some(&ready(false, Loadable::Ready(0)))),
            "Operational, off, 0 events"
        );
        assert_eq!(
            tree_leaf_a11y("Analytic", Some(&ready(false, Loadable::Denied))),
            "Analytic, off, access denied"
        );

        assert_eq!(copy_result(1, 0), "Copied 1 event.");
        assert_eq!(copy_result(12, 0), "Copied 12 events.");
        assert_eq!(copy_result(10, 2), "Copied 10 events. 2 could not be read.");
        assert_eq!(copy_result(0, 3), "None of the chosen events could be read.");
        assert_eq!(
            copy_too_many(1_500, 1_000),
            "Too many events chosen (1,500). At most 1,000 can be copied at once."
        );
    }
}
