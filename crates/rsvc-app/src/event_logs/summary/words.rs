//! Words of the page "Summary", and what is shown of a log.

use crate::event_logs::words::number;
use rsvc_core::{
    event_library::Seen,
    event_summary::{Counts, SummaryKind},
    log_properties::{LogProperties, WhenFull},
    logs::{Level, Log},
    model::Loadable,
    source::{Problem, SourceError},
};

pub const TITLE_LEVELS: &str = "Events by level";
pub const TITLE_NOT_COUNTED: &str = "Not counted";
pub const TITLE_LOGS: &str = "Logs";
pub const TITLE_SEEN: &str = "Seen last";
pub const LEVEL_COLUMNS: [&str; 5] =
    ["Level, source and number", "Last hour", "Last day", "Last week", "Total"];
pub const LOG_COLUMNS: [&str; 6] = ["Log", "State", "Size", "Largest", "Last write", "When full"];
pub const PAGE: &str = "Summary";
pub const REFRESH: &str = "Refresh";
pub const REFRESH_HINT: &str = "Count again (F5)";
pub const STOP: &str = "Stop";
pub const STOP_HINT: &str = "Stop counting";
pub const WAITING: &str = "Waiting for the list of the logs…";
pub const STOPPED: &str = "Counting stopped.";
pub const NOTHING_TO_COUNT: &str = "No administrative log is on, so there is nothing to count.";
pub const NO_LOGS: &str = "No log to show.";
pub const NOTHING_SEEN: &str = "No place seen last is known.";
pub const SECURITY_NEEDS_RIGHTS: &str = "Reading the Security log needs the administrator rights.";
pub const NOT_DESCRIBED: &str =
    "Windows could not describe this log, so it is not known whether to count it.";
pub const DENIED: &str = "denied";
pub const UNKNOWN: &str = "unknown";
pub const NOT_KNOWN: &str = "?";
pub const READING: &str = "…";
pub const NOT_READ: &str = "not read";

pub fn counting(events: u64) -> String {
    // Zero is not a result yet: Windows has said nothing.
    match events {
        0 => "Counting…".into(),
        1 => "Counting… 1 event".into(),
        n => format!("Counting… {} events", number(n)),
    }
}

pub fn counted_at(when: &str, logs: usize) -> String {
    let logs = if logs == 1 { "1 log".into() } else { format!("{} logs", number(logs as u64)) };
    format!("Counted at {when} in {logs}")
}

pub fn failed(problem: &Problem) -> String {
    format!("The events could not be counted: {problem}")
}

pub fn not_counted(logs: usize) -> String {
    if logs == 1 {
        "1 log was not counted.".into()
    } else {
        format!("{} logs were not counted.", number(logs as u64))
    }
}

pub fn unreadable(events: u64) -> String {
    if events == 1 {
        "1 event could not be read and is not counted.".into()
    } else {
        format!("{} events could not be read and are not counted.", number(events))
    }
}

pub fn level(level: Level) -> String {
    format!("{} {}", level.symbol(), level.label())
}

pub fn kind(kind: &SummaryKind) -> String {
    format!("{} · Event {} · {}", kind.source, kind.id, kind.log)
}

/// The four numbers of a line. `known`: whether a zero means that there was nothing.
pub fn counts(counts: Counts, known: bool) -> [String; 4] {
    if !known && counts.total == 0 {
        return std::array::from_fn(|_| NOT_KNOWN.into());
    }
    [counts.hour, counts.day, counts.week, counts.total].map(number)
}

pub fn counts_spoken(name: &str, cells: &[String; 4]) -> String {
    let [hour, day, week, total] = cells;
    format!("{name}: last hour {hour}, last day {day}, last week {week}, total {total}")
}

pub fn seen(seen: &Seen) -> String {
    format!("{} · {}", seen.name, seen.when.format())
}

fn short_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else if bytes < 1 << 20 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        crate::text::memory(bytes)
    }
}

fn when_full(when: WhenFull) -> &'static str {
    match when {
        WhenFull::Overwrite => "Overwrites oldest",
        WhenFull::Archive => "Archives",
        WhenFull::Stop => "Stops writing",
    }
}

/// State, size, largest size, last write and what happens when full, as they can be said of a log.
pub fn log_cells(
    log: &Log,
    properties: Option<&Result<LogProperties, SourceError>>,
    is_reading: bool,
) -> [String; 5] {
    let state = |is_on| if is_on { "On" } else { "Off" }.to_owned();
    let known_state = match &log.info {
        Loadable::Ready(info) => state(info.is_on),
        Loadable::Denied => DENIED.into(),
        Loadable::Failed(_) => UNKNOWN.into(),
        Loadable::Pending => READING.into(),
    };
    let all = |word: &str| [word.into(), word.into(), word.into(), word.into()];
    let [size, largest, written, full] = match properties {
        None => all(if is_reading { READING } else { NOT_READ }),
        Some(Err(SourceError::Denied)) => all(DENIED),
        Some(Err(_)) => all(UNKNOWN),
        Some(Ok(found)) => {
            let (size, written) = match &found.file {
                Loadable::Ready(file) if file.is_missing() => ("no file yet".into(), "never".into()),
                Loadable::Ready(file) => (
                    file.bytes.map_or_else(|| UNKNOWN.into(), short_size),
                    file.written.map_or_else(|| UNKNOWN.into(), |when| when.format()),
                ),
                Loadable::Denied => (DENIED.into(), DENIED.into()),
                Loadable::Failed(_) => (UNKNOWN.into(), UNKNOWN.into()),
                Loadable::Pending => (READING.into(), READING.into()),
            };
            [size, short_size(found.max_bytes), written, when_full(found.when_full).into()]
        }
    };
    let state = match properties {
        Some(Ok(found)) => state(found.is_on),
        _ => known_state,
    };
    [state, size, largest, written, full]
}

pub fn log_spoken(name: &str, cells: &[String; 5]) -> String {
    let [state, size, largest, written, full] = cells;
    format!("{name}: state {state}, size {size}, largest {largest}, last write {written}, when full {full}")
}
