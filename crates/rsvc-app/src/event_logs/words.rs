//! Every word of the Event logs tab, and the rules that turn the state of a log into what the user reads.

pub use rsvc_core::text::number;
use rsvc_core::{
    event_about::About,
    event_filter::{Query, SourceDetails},
    event_view::{EventColumn, EventSort},
    log_change::when_full,
    log_event::{EventTime, FIELD_ID, FIELD_LEVEL, FIELD_LOG, FIELD_RECORD_NUMBER, FIELD_SOURCE, FIELD_TIME},
    log_properties::LogProperties,
    logs::{EventLine, LogInfo, LogKind, LogName, Place, Sentence},
    model::Loadable,
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_engine::Reading;

use crate::window::panel::Field;

pub const TAB: &str = "Event logs";
pub const LOGS_TREE: &str = "Event logs";
pub const EVENTS_TABLE: &str = "Events";

pub const COLUMNS: &str = "Columns";
pub const COLUMNS_HINT: &str = "Columns and order";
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

pub const FIND_LOG: &str = "Search logs";
pub const ANALYTIC_AND_DEBUG: &str = "Analytic and debug logs";
pub const DIRECT_ORDER_NOTE: &str = "Analytic and debug logs are read from the oldest event.";
pub const OFF: &str = "off";
/// In place of the number of events, when it could not be read.
pub const UNKNOWN: &str = "?";
pub const DENIED_SHORT: &str = "Access denied";
pub const READING: &str = "Reading…";
pub const READING_LOGS: &str = "Reading the list of logs…";
pub const NO_MATCHING_ITEMS: &str = "Nothing in the list matches the search.";

pub const SENTENCE_MISSING: &str =
    "No text for this event: its source is not installed, or does not have it.";
pub const SENTENCE_GONE: &str = "No longer in the log.";

pub const NO_LOG_CHOSEN: &str = "Choose a log on the left to read its events.";
pub const EMPTY_ON: &str = "This log has no events.";
pub const EMPTY_OFF: &str = "This log is turned off and has no events.";
pub const ALL_UNREADABLE: &str = "None of the events of this log could be read.";
pub const NO_MATCH_OFF: &str =
    "No event matches the filter. This log is turned off: Windows is not writing in it.";
pub const NO_HISTORY: &str = "Nothing is known of this task: Windows is not keeping the history of the tasks, because this log is off.";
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
pub const TASK_ON_EVENT: &str = "Do something when it happens again";
pub const TASK_ON_EVENT_HINT: &str =
    "Do something when it happens again: make a task that starts when Windows records an event like this one";
pub const TASK_AFTER_READING: &str = "The event has not been read";
pub const TASK_NOT_OF_FILE: &str = "The events of a saved log can be of another PC";
pub const TASK_NOT_OF_DIRECT: &str = "Windows starts no task from an analytic or debug log";
pub const TASK_NOT_POSSIBLE: &str = "Windows cannot look for events like this one";
pub const ENLARGE: &str = "Enlarge";
pub const CLOSE: &str = "Close";
pub const CLOSE_HINT: &str = "Close (Esc)";

pub const SHOW_DIRECT: &str = "Show the analytic and debug logs";
pub const HIDE_DIRECT: &str = "Hide the analytic and debug logs";
pub const APP_LOGS: &str = "Applications and services";
pub const HIDE_TREE: &str = "Hide the list of the logs";
pub const SHOW_TREE: &str = "Show the list of the logs";
/// What who wrote the event decides, and what changes in length.
pub const BOX_ABOUT: &str = "About this event";
/// What every event has.
pub const BOX_STANDARD: &str = "Standard fields";
pub const BOX_MESSAGE: &str = "Message";
pub const BOX_VALUES: &str = "Values";
pub const TAB_GENERAL: &str = "General";
pub const TAB_VALUES: &str = "Values";
pub const TAB_XML: &str = "XML";
pub const NO_VALUES: &str = "This event has no values.";
pub const REST_OF_BINARY: &str = "The rest is in the XML.";
pub const BINARY_DATA: &str = "Binary data";
pub const EVENT_GONE: &str = "This event is no longer in the log.";
pub const COPY_READING: &str = "Reading the events to copy…";

pub const FILTER: &str = "Filter";
pub const FILTER_TAB: &str = "Filter";
pub const XML_TAB: &str = "XML";
pub const APPLY: &str = "Apply";
pub const CANCEL: &str = "Cancel";
pub const CLEAR: &str = "Clear";
pub const EDIT: &str = "Edit";
pub const CLEAR_FILTER: &str = "Clear filter";

pub const LOGGED: &str = "Logged";
pub const LOGGED_ANY: &str = "Any time";
pub const LOGGED_HOUR: &str = "Last hour";
pub const LOGGED_12H: &str = "Last 12 hours";
pub const LOGGED_24H: &str = "Last 24 hours";
pub const LOGGED_7D: &str = "Last 7 days";
pub const LOGGED_30D: &str = "Last 30 days";
pub const LOGGED_CUSTOM: &str = "Custom range";
pub const FROM: &str = "From";
pub const TO: &str = "To";
pub const FIRST_EVENT: &str = "First event";
pub const LAST_EVENT: &str = "Last event";
pub const DATE_EXAMPLE: &str = "2026-12-27";
pub const TIME_EXAMPLE: &str = "00:00:00";
pub const FROM_DATE_A11Y: &str = "From date";
pub const FROM_TIME_A11Y: &str = "From time";
pub const TO_DATE_A11Y: &str = "To date";
pub const TO_TIME_A11Y: &str = "To time";

pub const SOURCES: &str = "Sources";
pub const FIND_OR_TYPE_SOURCE: &str = "Find or type a source…";
pub const ADD_SOURCE: &str = "Add";
pub const NO_MATCHING_SOURCES: &str = "No source matches the search.";
pub const SOURCES_UNREADABLE: &str =
    "The list of sources could not be read. You can still type a source name.";
pub const EVENT_IDS: &str = "Event IDs";
pub const EVENT_IDS_EXAMPLE: &str = "1, 3, 5-99, -76";
pub const TASK_CATEGORIES: &str = "Task categories";
pub const TASKS_NEED_ONE_SOURCE: &str = "Choose one source to filter by task category.";
pub const NO_TASKS: &str = "This source declares no task categories.";
pub const DETAILS_UNREADABLE: &str = "Task categories and keywords of this source could not be read.";
pub const KEYWORDS: &str = "Keywords";
pub const KEYWORDS_HINT: &str = "One matching keyword is enough for an event to pass.";
pub const USER: &str = "User";
pub const USERS_EXAMPLE: &str = "Names or SIDs, separated by commas";
pub const COMPUTERS: &str = "Computers";
pub const COMPUTERS_EXAMPLE: &str = "Computer names, separated by commas";

pub const EDIT_BY_HAND: &str = "Edit by hand";
pub const BACK_TO_FIELDS: &str = "Back to the fields";
pub const CONFIRM_EDIT_XML: &str =
    "Editing the XML by hand stops using the Filter tab. Changes to the fields will no longer be used.";
pub const EDIT_XML_ACTION: &str = "Edit XML";
pub const CONFIRM_BACK_TO_FIELDS: &str = "Going back to the fields will lose what you wrote in the XML.";
pub const DISCARD_XML_ACTION: &str = "Discard XML";
pub const XML_MANUAL_NOTICE: &str = concat!(
    "This filter is edited in XML. ",
    "Switch to the XML tab and choose “Back to the fields” to use these fields again.",
);
pub const XML_USER_SID_NOTE: &str = "User names become their SID when the filter is applied.";
pub const XML_TIME_UTC_NOTE: &str = "Here dates and times are in UTC, as Windows wants them.";
pub const XML_NAMES_NOTE: &str =
    "In XML a user has to be written as a SID, such as S-1-5-18: with a name nothing is found.";
pub const XML_QUERY_A11Y: &str = "Filter query in XML";

pub const FILTERED_XML: &str = "Filtered by a query in XML";
pub const NO_EVENT_MATCHES: &str = "No event matches the filter.";
pub const FILTERED_A11Y: &str = "filtered";

pub const FIND_TEXT: &str = "Search events";
pub const FIND_NEXT: &str = "Next match (F3)";
pub const FIND_PREVIOUS: &str = "Previous match (Shift+F3)";
pub const NO_MATCHING_EVENTS: &str = "No events match the search.";
pub const STOP: &str = "Stop";
pub const STOP_FINDING: &str = "Stop looking (Esc)";
pub const FIND_WAITS: &str = "It starts when the log has been read…";
pub const FINDING: &str = "Looking…";
pub const FIND_STOPPED: &str = "Stopped.";

pub const PROPERTIES: &str = "Properties";
pub const SAVE_EVENTS: &str = "Save events";
pub const PROPERTIES_HINT: &str = "Log properties: file, size and limits (Alt+Enter)";
pub const SETTINGS: &str = "Settings";
pub const STATE_ON: &str = "On";
pub const STATE_OF_LOG: &str = "State";
pub const LARGEST_SIZE: &str = "Largest size";
pub const MEGABYTES: &str = "MB";
pub const WHEN_FULL: &str = "When it is full";
pub const FILE_OF_LOG: &str = "File";
pub const USUAL_FILE: &str = "Put it back where Windows keeps it";
pub const NOT_A_SIZE: &str = "Write the size in MB, such as 64 or 1.5.";
pub const BY_POLICY: &str =
    "An administrator decided some of these with a policy: they cannot be changed here.";
pub const DIRECT_FIRST_OFF: &str =
    "While this log is on it can only be turned off. After that, the rest can be changed too.";
pub const LOG_GONE: &str = "Windows does not have this log any more.";
pub const TURN_ON: &str = "Turn on";
pub const TURN_OFF: &str = "Turn off";
pub const CLEAR_LOG: &str = "Clear the log";
pub const SHOW_AS_ADMINISTRATOR: &str = "Show with administrator rights";
pub const ABOUT_COPY: &str = "Windows may ask for permission. A copy of the log is made for you and shown here: until this app closes, every program that you run could read it.";
pub const WAITING_FOR_COPY: &str = "Making a copy of the log… Windows may ask for permission.";
pub const NO_PERMISSION_GIVEN: &str = "The permission was not given.";
pub const NO_NEW_COPY: &str = "There is no newer copy: the permission was not given.";
pub const COPY_AGAIN: &str = "Read it again";
pub const MAKING_COPY: &str = "Reading…";
pub const NO_FILE: &str = "There is no file: Windows has not written in this log yet.";
pub const NOT_SAID: &str = "Windows does not say it";
pub const DIRECT_ON: &str = "This log is on. Its latest events may be missing until it is turned off.";
pub const ABOUT: &str = "About";

pub const REFRESH: &str = "Refresh (F5)";
pub const OPEN_EVENT_VIEWER: &str = "Open Windows Event Viewer";

/// What is shown when there are no event lines in the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmptyState {
    NoLog,
    Reading,
    Paused,
    EmptyOn,
    EmptyOff,
    NoMatch,
    /// The same, but the log is off: what happens now is not known.
    NoMatchOff,
    /// The same, for the history of a task.
    NoHistory,
    /// It has events, but none could be read.
    AllUnreadable,
    Denied,
    Failed(String),
}

impl EmptyState {
    pub fn is_for_the_filter(&self) -> bool {
        matches!(self, Self::NoMatch | Self::NoMatchOff | Self::NoHistory)
    }

    pub fn message(&self) -> &str {
        match self {
            Self::NoLog => NO_LOG_CHOSEN,
            Self::Reading => READING,
            Self::Paused => READING_PAUSED,
            Self::EmptyOn => EMPTY_ON,
            Self::EmptyOff => EMPTY_OFF,
            Self::NoMatch => NO_EVENT_MATCHES,
            Self::NoMatchOff => NO_MATCH_OFF,
            Self::NoHistory => NO_HISTORY,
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
    pub direct_on: Option<String>,
    pub failed_halfway: Option<String>,
    pub limit_reached: Option<String>,
    pub unreadable: Option<String>,
}

pub fn empty_state(
    has_log: bool,
    reading: &Reading,
    is_on: Option<bool>,
    unreadable_count: usize,
    is_filtered: bool,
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
            } else if is_filtered && is_on == Some(false) {
                EmptyState::NoMatchOff
            } else if is_filtered {
                EmptyState::NoMatch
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
    let direct_on = (has_lines && is_direct && is_on == Some(true)).then(|| DIRECT_ON.into());
    let failed_halfway = match reading {
        Reading::Failed(error) if has_lines => Some(self::failed_halfway(&error.clone().into())),
        _ => None,
    };
    let limit_reached = match reading {
        Reading::Paused if needs_whole_log => Some(ordered_among(read, total, is_direct)),
        Reading::Paused => Some(self::limit_reached(read, is_direct)),
        Reading::UserPaused if has_lines && needs_whole_log => Some(ordered_among(read, total, is_direct)),
        _ => None,
    };
    let unreadable = (unreadable_count > 0).then(|| self::unreadable(unreadable_count));
    Banners { off_with_events, direct_on, failed_halfway, limit_reached, unreadable }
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

pub fn level_hint(level: &str, by_hand: bool) -> String {
    if by_hand {
        format!("{level}: the filter is written as XML")
    } else {
        format!("Show only {level} events, with the other levels chosen")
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

pub fn status_matching(read: usize, since: Option<LocalTime>) -> String {
    let count =
        if read == 1 { "1 event matches".into() } else { format!("{} events match", number(read as u64)) };
    match since {
        Some(since) => format!("{count} since {}", date(since)),
        None => count,
    }
}

pub fn finding(looked: usize, total: usize) -> String {
    format!("Looked in {} of {} events…", number(looked as u64), number(total as u64))
}

/// How the search ended. `read`: how many events were looked at, when the log was not read whole.
pub fn found_events(shown: usize, unreadable: usize, read: Option<usize>) -> String {
    let events =
        |n: usize| if n == 1 { "1 event".to_owned() } else { format!("{} events", number(n as u64)) };
    let mut text = match shown {
        0 => "Not found".to_owned(),
        1 => "1 event matches".to_owned(),
        n => format!("{} events match", number(n as u64)),
    };
    if let Some(read) = read {
        text.push_str(&format!(" in the {} read so far", events(read)));
    }
    text.push('.');
    if unreadable > 0 {
        text.push_str(&format!(" {} could not be read.", events(unreadable)));
    }
    text
}

pub fn find_failed(problem: &Problem) -> String {
    format!("The search could not go on: {problem}")
}

pub fn new_events(count: usize, is_filtered: bool) -> String {
    let (events, verb) = if count == 1 { ("event", "matches") } else { ("events", "match") };
    let count = number(count as u64);
    if is_filtered {
        format!("{count} new {events} {verb} the filter.")
    } else {
        format!("{count} new {events}.")
    }
}

pub fn not_watched(problem: &Problem) -> String {
    format!("New events are only seen with F5: {problem}")
}

/// "20 MB (20,971,520 bytes)".
pub fn size(bytes: u64) -> String {
    let exact = format!("{} bytes", number(bytes));
    if bytes < 1024 {
        exact
    } else if bytes < 1 << 20 {
        format!("{} KB ({exact})", bytes.div_ceil(1024))
    } else {
        format!("{} ({exact})", crate::text::memory(bytes))
    }
}

/// Above the events of a copy made by the program with administrator rights.
pub fn copy_note(events: u64, time: Option<LocalTime>) -> String {
    let events = if events == 1 { "1 event".to_owned() } else { format!("{} events", number(events)) };
    let when = time.map_or_else(String::new, |time| format!(" at {:02}:{:02}", time.hour, time.minute));
    format!("Copy with {events}, made with administrator rights{when}. What was written later is not in it.")
}

pub fn copy_failed(problem: &Problem) -> String {
    format!("The copy could not be made: {problem}")
}

/// The boxes of the properties of a log.
pub fn properties(log: &LogName, properties: &LogProperties) -> Vec<(&'static str, Vec<Field>)> {
    let kind = match properties.kind {
        LogKind::Admin => "Administrative",
        LogKind::Operational => "Operational",
        LogKind::Analytic => "Analytic",
        LogKind::Debug => "Debug",
    };
    let kind = if properties.is_classic { format!("{kind}, classic") } else { kind.into() };
    let name = match log.place() {
        Place::File(path) => path.to_owned(),
        Place::Log(_) | Place::View(_) => log.0.to_string(),
    };
    let mut about = vec![("Full name", name), ("Kind", kind)];
    about.extend(properties.publisher.as_ref().map(|name| ("Belongs to", name.to_string())));
    let state = if properties.is_on { "On" } else { "Off" };
    let settings = vec![
        ("State", state.into()),
        ("Largest size", size(properties.max_bytes)),
        ("When it is full", when_full(properties.when_full).into()),
    ];
    let mut file: Vec<Field> = properties.path.iter().map(|path| ("File", path.to_string())).collect();
    match &properties.file {
        Loadable::Ready(found) if found.is_missing() => file.push(("Contents", NO_FILE.into())),
        Loadable::Ready(found) => {
            let said = |value: Option<String>| value.unwrap_or_else(|| NOT_SAID.into());
            let time = |time: Option<EventTime>| said(time.map(EventTime::format));
            file.push(("Size", said(found.bytes.map(size))));
            file.push(("Events", said(found.events.map(number))));
            file.push(("Is it full", said(found.is_full.map(|full| if full { "Yes" } else { "No" }.into()))));
            file.push(("Created", time(found.created)));
            file.push(("Last written", time(found.written)));
            file.push(("Last opened", time(found.opened)));
        }
        unreadable => file.push(("Contents", crate::text::loadable(unreadable, |_| String::new()))),
    }
    let mut boxes = vec![("Log", about)];
    // A saved log has no settings: it is only a file.
    if log.is_log() {
        boxes.push((SETTINGS, settings));
    }
    boxes.push(("File", file));
    boxes
}

pub fn only_about(about: &About) -> String {
    format!("Only the events about the {}", about.words())
}

pub fn filter_dialog_title(name: &str) -> String {
    format!("Filter {name}")
}

pub fn filter_strip_summary(query: &Query, details: Option<&SourceDetails>) -> String {
    match query {
        Query::Fields(filter) => format!("Filtered: {}", filter.summary_with(details)),
        Query::Xml(_) => FILTERED_XML.into(),
    }
}

pub fn filter_refused(reason: &str) -> String {
    format!("Every event is shown, because this filter cannot be used. {reason}")
}

pub fn remove_source_a11y(name: &str) -> String {
    format!("Remove source {name}")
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

/// Accessible name of a leaf in the tree of logs: includes "filtered", "off", "access denied", or the event
/// count.
pub fn tree_leaf_a11y(label: &str, info: Option<&Loadable<LogInfo>>, is_filtered: bool) -> String {
    let mut parts = vec![label.to_owned()];
    if is_filtered {
        parts.push(FILTERED_A11Y.into());
    }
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
            empty_state(false, &Reading::Ended, None, 0, false),
            empty_state(true, &Reading::Going, Some(true), 0, false),
            empty_state(true, &Reading::UserPaused, Some(true), 0, false),
            empty_state(true, &Reading::Ended, Some(true), 0, false),
            empty_state(true, &Reading::Ended, Some(false), 0, false),
            empty_state(true, &Reading::Ended, Some(true), 0, true),
            empty_state(true, &Reading::Ended, Some(true), 3, false),
            empty_state(true, &Reading::Failed(SourceError::Denied), Some(true), 0, false),
            empty_state(true, &Reading::Failed(error.clone()), Some(true), 0, false),
            empty_state(true, &Reading::Ended, Some(false), 0, true),
            EmptyState::NoHistory,
        ];
        let messages: Vec<&str> = states.iter().map(EmptyState::message).collect();
        for (i, a) in messages.iter().enumerate() {
            for (j, b) in messages.iter().enumerate() {
                if i != j {
                    assert_ne!(a, b, "states {i} and {j} share the same text");
                }
            }
        }
        assert_eq!(states[5].message(), NO_EVENT_MATCHES);
        assert_eq!(states[9].message(), NO_MATCH_OFF);
        assert_eq!(states[7].message(), ACCESS_DENIED);
        assert!(states[8].message().contains("RPC unavailable. (error 1722)"));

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
            reading_to_order(24_000, Some(98_000)),
            "Reading the whole log to order it: 24,000 of 98,000 events."
        );
        assert_eq!(ordering.limit_reached, None);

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
        assert_eq!(status_matching(320, Some(since)), "320 events match since 2026-05-26");
        assert_eq!(status_matching(1, None), "1 event matches");
        assert_eq!(status_matching(0, None), "0 events match");
    }

    #[test]
    fn tree_leaf_accessible_names_and_copy_messages() {
        use rsvc_core::logs::LogKind;
        let ready = |is_on, events| Loadable::Ready(LogInfo { kind: LogKind::Admin, is_on, events });
        assert_eq!(tree_leaf_a11y("System", None, false), "System");
        assert_eq!(tree_leaf_a11y("System", None, true), "System, filtered");
        assert_eq!(
            tree_leaf_a11y("System", Some(&ready(true, Loadable::Ready(12_397))), false),
            "System, 12,397 events"
        );
        assert_eq!(
            tree_leaf_a11y("System", Some(&ready(true, Loadable::Ready(12_397))), true),
            "System, filtered, 12,397 events"
        );
        assert_eq!(
            tree_leaf_a11y("System", Some(&ready(true, Loadable::Ready(1))), false),
            "System, 1 event"
        );
        assert_eq!(
            tree_leaf_a11y("Security", Some(&ready(true, Loadable::Denied)), false),
            "Security, access denied"
        );
        assert_eq!(
            tree_leaf_a11y("Operational", Some(&ready(false, Loadable::Ready(0))), false),
            "Operational, off, 0 events"
        );
        assert_eq!(
            tree_leaf_a11y("Analytic", Some(&ready(false, Loadable::Denied)), false),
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
