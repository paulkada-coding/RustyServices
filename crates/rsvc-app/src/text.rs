//! Every text of the interface, in one place so that it can be translated later. The words for states and starts are in
//! `rsvc_core::row`.

use rsvc_core::{
    model::{Loadable, Progress},
    row::EntryKind,
    source::{Problem, SourceError},
    time::LocalTime,
    view::Filter,
};

pub const APP_NAME: &str = "RustyServices";
pub const LIST_LABEL: &str = "Services and scheduled tasks";
pub const SEARCH: &str = "Search services and tasks...";
pub const REFRESH: &str = "Refresh everything (F5)";
pub const MORE: &str = "More";
pub const CLOSE_DETAILS: &str = "Close the details (Esc)";
pub const OPEN_SERVICES: &str = "Open Windows Services";
pub const OPEN_TASKS: &str = "Open Windows Task Scheduler";

pub const COLUMN_NAME: &str = "Name";
pub const COLUMN_KIND: &str = "Kind";
pub const COLUMN_STATE: &str = "State";
pub const COLUMN_STARTS: &str = "Starts";

pub const FIELD_STARTS: &str = "Starts";
pub const FIELD_SERVICE_NAME: &str = "Service name";
pub const FIELD_PATH: &str = "Path";
pub const FIELD_FAILURE: &str = "Stopped because of an error";
pub const FIELD_PID: &str = "Process";
pub const FIELD_ACCOUNT: &str = "Account";
pub const FIELD_COMMAND: &str = "Command";
pub const FIELD_DESCRIPTION: &str = "Description";
pub const FIELD_LAST_RUN: &str = "Last run";
pub const FIELD_LAST_RESULT: &str = "Last result";
pub const FIELD_NEXT_RUN: &str = "Next run";
pub const FIELD_AUTHOR: &str = "Declared author";
pub const FIELD_HIDDEN: &str = "Hidden";

pub const PENDING: &str = "…";
pub const DENIED: &str = "Access denied";
/// "Does not apply", or "Windows says that there is none".
pub const NOTHING: &str = "—";
pub const YES: &str = "Yes";
pub const NEVER: &str = "Never";
pub const SUCCESS: &str = "Success";
pub const READING: &str = "Reading…";
pub const NO_MATCH: &str = "Nothing matches the search and the filters";

pub fn kind(kind: Option<EntryKind>) -> &'static str {
    match kind {
        None => "All",
        Some(EntryKind::Service) => "Services",
        Some(EntryKind::Task) => "Tasks",
    }
}

pub fn filter(filter: Filter) -> &'static str {
    match filter {
        Filter::Running => "Running",
        Filter::Automatic => "Automatic",
        Filter::Failed => "Failed",
        Filter::Disabled => "Disabled",
    }
}

pub fn filter_hint(filter: Filter) -> &'static str {
    match filter {
        Filter::Running => "Running now",
        Filter::Automatic => "Starts by itself: with Windows, at a set time or when something happens",
        Filter::Failed => "The last run ended with an error",
        Filter::Disabled => "Cannot start until it is enabled",
    }
}

/// What a value looks like while it is not known.
pub fn loadable<T>(value: &Loadable<T>, show: impl FnOnce(&T) -> String) -> String {
    match value {
        Loadable::Pending => PENDING.into(),
        Loadable::Ready(value) => show(value),
        Loadable::Denied => DENIED.into(),
        Loadable::Failed(problem) => failed(problem),
    }
}

pub fn failed(problem: &Problem) -> String {
    format!("Cannot be read: {problem}")
}

fn entries(count: usize) -> String {
    if count == 1 { "1 entry".into() } else { format!("{count} entries") }
}

/// "12 of 473 entries", or just the total when nothing is left out.
pub fn shown(shown: usize, total: usize) -> String {
    if shown == total { entries(total) } else { format!("{shown} of {}", entries(total)) }
}

pub fn unreadable(count: usize) -> String {
    format!("{count} could not be read")
}

pub fn undecided(count: usize) -> String {
    format!("{count} not shown because their data are unknown")
}

pub fn unreadable_folders(count: usize) -> String {
    if count == 1 {
        "1 folder of tasks could not be read".into()
    } else {
        format!("{count} folders of tasks could not be read")
    }
}

/// `None` if reading this kind goes well.
pub fn trouble(kind: EntryKind, progress: &Progress) -> Option<String> {
    let what = self::kind(Some(kind));
    if let Some(error) = &progress.problem {
        let reason = match error {
            SourceError::Denied => DENIED.into(),
            SourceError::NotFound => "not found".into(),
            SourceError::Failed(problem) => problem.to_string(),
        };
        return Some(format!("{what} cannot be read: {reason}"));
    }
    progress.stalled.then(|| format!("{what}: Windows is taking long to answer"))
}

pub fn read_at(time: LocalTime) -> String {
    format!("Everything read at {:02}:{:02}", time.hour, time.minute)
}

pub fn cannot_open(problem: &Problem) -> String {
    format!("Windows could not open it: {problem}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        assert_eq!(shown(1, 1), "1 entry");
        assert_eq!(shown(473, 473), "473 entries");
        assert_eq!(shown(1, 473), "1 of 473 entries");
    }

    #[test]
    fn trouble_is_told_only_when_there_is() {
        let good = Progress { reading: true, ..Default::default() };
        assert_eq!(trouble(EntryKind::Task, &good), None);
        let denied = Progress { problem: Some(SourceError::Denied), ..Default::default() };
        assert_eq!(trouble(EntryKind::Task, &denied).unwrap(), "Tasks cannot be read: Access denied");
    }
}
