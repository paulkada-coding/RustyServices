//! Every word of the Event logs tab, and the rules that turn the state of a log into what the user reads.

use rsvc_core::{
    logs::{EventLine, Sentence},
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_engine::Reading;

pub const TAB: &str = "Event logs";
pub const LOGS_TREE: &str = "Event logs";
pub const EVENTS_TABLE: &str = "Events";

pub const COLUMN_LEVEL: &str = "Level";
pub const COLUMN_TIME: &str = "Date and time";
pub const COLUMN_SOURCE: &str = "Source";
pub const COLUMN_ID: &str = "Event ID";
pub const COLUMN_SENTENCE: &str = "Sentence";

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

/// What is shown when there are no event lines in the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmptyState {
    NoLog,
    Reading,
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
    has_lines: bool,
    read: usize,
    reading: &Reading,
    is_on: Option<bool>,
    is_direct: bool,
    unreadable_count: usize,
) -> Banners {
    let off_with_events = (has_lines && is_on == Some(false)).then(|| OFF_WITH_EVENTS.into());
    let failed_halfway = match reading {
        Reading::Failed(error) if has_lines => Some(self::failed_halfway(&error.clone().into())),
        _ => None,
    };
    let limit_reached = matches!(reading, Reading::Paused).then(|| self::limit_reached(read, is_direct));
    let unreadable = (unreadable_count > 0).then(|| self::unreadable(unreadable_count));
    Banners { off_with_events, failed_halfway, limit_reached, unreadable }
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
        };
        assert_eq!(event_time(&line), "2026-12-26 12:38:28");
    }

    #[test]
    fn every_right_side_state_is_distinct() {
        let error = SourceError::Failed(Problem { code: 1722, message: "RPC unavailable.".into() });
        let states = [
            empty_state(false, &Reading::Ended, None, 0),
            empty_state(true, &Reading::Going, Some(true), 0),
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
        assert_eq!(states[5].message(), ACCESS_DENIED);
        assert!(states[6].message().contains("RPC unavailable. (error 1722)"));

        let b = banners(true, 100_000, &Reading::Paused, Some(false), false, 3);
        assert_eq!(b.off_with_events.as_deref(), Some(OFF_WITH_EVENTS));
        assert_eq!(b.limit_reached.as_deref(), Some("Read the most recent 100,000 events."));
        assert_eq!(b.unreadable.as_deref(), Some("3 events could not be read and were left out."));
        assert_eq!(b.failed_halfway, None);

        let direct = banners(true, 100_000, &Reading::Paused, Some(true), true, 1);
        assert_eq!(direct.limit_reached.as_deref(), Some("Read the oldest 100,000 events."));
        assert_eq!(direct.unreadable.as_deref(), Some("1 event could not be read and was left out."));

        let half = banners(true, 200, &Reading::Failed(error), Some(true), false, 0);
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
}
