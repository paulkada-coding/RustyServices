//! Every text of the interface, in one place so that it can be translated later. The words for states and starts are in
//! `rsvc_core::row`.

use rsvc_core::{
    account::AccountKind,
    change::{Change, Refusal},
    history::Outcome,
    model::{Loadable, Progress},
    outline::{Branch, Section, View},
    row::{EntryKind, Load},
    source::{Problem, SourceError},
    time::LocalTime,
    view::Filter,
    words,
};
use rsvc_platform::{console::Console, replacement::Replacement};

pub const APP_NAME: &str = "RustyServices";
pub const SEARCH: &str = "Search services and tasks...";
pub const REFRESH: &str = "Refresh everything (F5)";
pub const HIDE_WINDOWS: &str = "Hide Windows";
pub const HIDE_WINDOWS_HINT: &str =
    "Leaves out what is certainly part of Windows, according to the signature of its files (Ctrl+H)";
pub const MORE: &str = "More";
pub const CLOSE_DETAILS: &str = "Close the details (Esc)";
pub const OPEN_SERVICES: &str = "Open Windows Services";
pub const OPEN_TASKS: &str = "Open Windows Task Scheduler";
pub const REPLACE_SERVICES: &str = "Open in place of Windows Services";
pub const REPLACE_TASKS: &str = "Open in place of Windows Task Scheduler";

pub const COLUMN_NAME: &str = "Name";
pub const COLUMN_STATE: &str = "State";
pub const COLUMN_STARTS: &str = "Starts";
pub const COLUMN_MEMORY: &str = "Memory";
pub const COLUMN_CPU: &str = "CPU";
pub const COLUMN_LAST_RUN: &str = "Last run";
pub const COLUMN_NEXT_RUN: &str = "Next run";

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
pub const FIELD_MADE_BY: &str = "Made by";
pub const FIELD_FILE: &str = "File checked";
pub const FIELD_MEMORY: &str = "Memory";
pub const FIELD_CPU: &str = "CPU";
pub const FIELD_SHARED: &str = "Same process as";
pub const FIELD_TRIGGERS: &str = "Triggers";
pub const FIELD_NEEDS: &str = "Needs";
pub const FIELD_USED_BY: &str = "Used by";
pub const FIELD_RECOVERY: &str = "If it fails";
pub const FIELD_DOES: &str = "What it does";

pub const START_TYPE: &str = "Start type";
pub const PROPERTIES: &str = "Properties…";
pub const PROPERTIES_HINT: &str = "Properties (Alt+Enter)";
pub const COPY_SERVICE: &str = "Copy the name of the service";
pub const COPY_TASK: &str = "Copy the path of the task";
pub const EXPAND: &str = "Expand";
pub const COLLAPSE: &str = "Collapse";
pub const CONTINUE: &str = "Continue…";
pub const GENERAL: &str = "General";
pub const IF_IT_FAILS: &str = "If it fails";
pub const FAILURES: [&str; 3] = ["The first time", "The second time", "After that"];
/// For a screen reader, next to the action of each failure.
pub const FAILURE_DELAYS: [&str; 3] = ["Wait the first time", "Wait the second time", "Wait after that"];
pub const START_OVER: &str = "Count again from one";
pub const ON_ERRORS: &str = "Also when it stops by itself and reports an error";
pub const FAILURE_NOT_KNOWN: &str = "This cannot be changed for this service.";
pub const RUNS_AS: &str = "Runs as";
pub const USER_NAME: &str = "Name of the user";
pub const USER_EXAMPLE: &str = r".\name";
pub const USER_HINT: &str = r"Write .\name for a user of this PC, or domain\name.";
pub const PASSWORD_HINT: &str =
    "Windows will ask for the password after the confirmation. This app does not keep it.";
pub const CLOSE: &str = "Close";
pub const HISTORY: &str = "History of changes";
pub const NO_CHANGES: &str = "Nothing has been changed with this app yet.";
pub const UNDO: &str = "Undo";
pub const NOTHING_TO_UNDO: &str = "There is nothing to put back: it is already as it was before this change.";
pub const UNDONE: &str = "Undone";
pub const IS_UNDO: &str = "undo";
pub const BUSY: &str = "Another change is being made. Wait for it to end.";
pub const NEEDS_PERMISSION: &str = "Windows will ask for administrator permission.";
pub const ONLY_PREVIEW: &str = "This version only shows what would happen: it cannot change anything yet.";

pub const PENDING: &str = "…";
pub const DENIED: &str = "Access denied";
/// "Does not apply", or "Windows says that there is none".
pub const NOTHING: &str = "—";
pub const YES: &str = "Yes";
pub const NEVER: &str = "Never";
pub const SUCCESS: &str = "Success";
pub const READING: &str = "Reading…";
pub const CHECKING: &str = "Checking who made each entry…";
pub const CHECKING_SLOW: &str = "Checking a file is taking long";
pub const NO_MATCH: &str = "Nothing matches the search and the filters";

/// The name of a tab.
pub fn kind(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Service => "Services",
        EntryKind::Task => "Scheduled tasks",
    }
}

/// For a screen reader: "Services, 289 entries".
pub fn kind_in_words(kind: EntryKind, count: usize) -> String {
    format!("{}, {}", self::kind(kind), entries(count))
}

/// The search found nothing in this tab, but `count` in the other one.
pub fn found_elsewhere(other: EntryKind, count: usize) -> String {
    format!("Nothing here. In “{}”: {}", kind(other), entries(count))
}

pub fn time_or(time: Option<LocalTime>, otherwise: &str) -> String {
    time.map_or_else(|| otherwise.into(), |time| time.to_string())
}

pub fn view(view: View) -> &'static str {
    match view {
        View::Sections => "Groups",
        View::List => "List",
        View::Tree => "Tree",
    }
}

pub fn view_hint(view: View) -> &'static str {
    match view {
        View::Sections => "What is part of Windows apart, at the end",
        View::List => "One list, without groups",
        View::Tree => "Tasks in their folders, services under the one they depend on",
    }
}

/// The name of a heading or of a folder.
pub fn branch(branch: &Branch) -> &str {
    match branch {
        Branch::Section(Section::Services) => "Services",
        Branch::Section(Section::Tasks) => "Scheduled tasks",
        Branch::Section(Section::WindowsServices) => "Windows services",
        Branch::Section(Section::WindowsTasks) => "Windows tasks",
        Branch::Folder(path) => path.rsplit('\\').next().unwrap_or(path),
        // It has the name of its entry.
        Branch::Entry(_) => "",
    }
}

fn open_or_closed(open: bool) -> &'static str {
    if open { "open" } else { "closed" }
}

/// For a screen reader: "Services, 289 entries, open".
pub fn heading_in_words(branch: &Branch, count: usize, open: bool) -> String {
    let folder = if matches!(branch, Branch::Folder(_)) { "folder, " } else { "" };
    format!("{}, {folder}{}, {}", self::branch(branch), entries(count), open_or_closed(open))
}

/// For a screen reader: a service with others under it.
pub fn parent_in_words(name: &str, open: bool) -> String {
    format!("{name}, {}", open_or_closed(open))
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

pub fn not_possible(refusal: &Refusal) -> String {
    format!("This is not possible. {refusal}")
}

pub fn undo(name: &str) -> String {
    format!("{UNDO} the change to {name}")
}

pub fn account_kind(kind: AccountKind) -> &'static str {
    match kind {
        AccountKind::System => "Local System (full control)",
        AccountKind::LocalService => "Local Service (few rights)",
        AccountKind::NetworkService => "Network Service (few rights, uses the network)",
        AccountKind::Own => "Its own account, made by Windows",
        AccountKind::User => "A user…",
    }
}

pub fn properties_of(name: &str) -> String {
    format!("Properties of “{name}”")
}

pub fn its_command(command: &str) -> String {
    format!("Its command, which can be changed only in Windows Services: {command}")
}

/// Milliseconds.
pub fn delay(delay: u32) -> String {
    match delay {
        0 => "at once".into(),
        1..1000 => format!("after {delay} ms"),
        _ => format!("after {}", words::duration(u64::from(delay / 1000))),
    }
}

/// Seconds without failures.
pub fn forget_after(time: Option<u32>) -> String {
    match time {
        None => "never".into(),
        Some(0) => "every time".into(),
        Some(time) => format!("after {} without failures", words::duration(time.into())),
    }
}

pub fn changing(name: &str) -> String {
    format!("Changing “{name}”… Windows may ask for permission.")
}

pub fn outcome(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Pending => "In progress".into(),
        Outcome::Done => "Done".into(),
        Outcome::Failed { done: 0, problem } => format!("It did not work: {problem}"),
        Outcome::Failed { problem, .. } => format!("Only the first part was done: {problem}"),
        Outcome::Refused(refusal) => format!("Nothing was changed. {refusal}"),
        Outcome::Unfinished => "Windows accepted it, but a service is still starting or stopping".into(),
        Outcome::NotDone => "Nothing was changed: permission was not given, or the app closed first".into(),
        Outcome::Interrupted => "The result is not known: look at the present state".into(),
    }
}

pub fn not_started(problem: &Problem) -> String {
    format!("Nothing was changed, because the history could not be written: {problem}")
}

pub fn history_problem(problem: &Problem) -> String {
    format!("The history could not be read or written: {problem}")
}

pub fn older_changes(count: usize) -> String {
    format!("Older changes, not shown: {count}")
}

pub fn unreadable_changes(count: usize) -> String {
    format!("Lines of the history that could not be read: {count}")
}

/// The choice next to a suggested change: "Also set it to manual".
pub fn also(change: &Change) -> String {
    let label = change.label().to_lowercase();
    match label.strip_prefix("set to ") {
        Some(start_type) => format!("Also set it to {start_type}"),
        None => format!("Also {label} it"),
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

/// "48 MB". Like Windows, 1 MB is 1024 KB.
pub fn memory(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_048_576.;
    // Some idle services really use almost nothing: a zero would look like a failed read.
    if megabytes < 0.05 {
        "<0.1 MB".into()
    } else if megabytes < 9.95 {
        format!("{megabytes:.1} MB")
    } else if megabytes < 1023.5 {
        format!("{megabytes:.0} MB")
    } else {
        format!("{:.1} GB", megabytes / 1024.)
    }
}

pub fn cpu(percentage: Option<f32>) -> String {
    match percentage {
        None => PENDING.into(),
        Some(percentage) => format!("{percentage:.1}%"),
    }
}

/// For the list. The star says that the number belongs to several services together.
pub fn load(load: &Loadable<Option<Load>>, show: impl FnOnce(&Load) -> String) -> String {
    loadable(load, |load| match load {
        None => NOTHING.into(),
        Some(load) if load.shared_with > 0 => format!("{}*", show(load)),
        Some(load) => show(load),
    })
}

/// For the details, and for a screen reader, which would say "star".
pub fn load_in_words(load: &Loadable<Option<Load>>, show: impl FnOnce(&Load) -> String) -> String {
    loadable(load, |load| match load {
        None => NOTHING.into(),
        Some(load) => match load.shared_with {
            0 => show(load),
            1 => format!("{}, together with another service", show(load)),
            others => format!("{}, together with {others} other services", show(load)),
        },
    })
}

pub fn hidden(count: usize) -> String {
    format!("{count} of Windows hidden")
}

pub fn unreadable_services(count: usize) -> String {
    if count == 1 {
        "Not known for 1 service that could not be read".into()
    } else {
        format!("Not known for {count} services that could not be read")
    }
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
    let what = self::kind(kind);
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

pub fn cannot_replace(problem: &Problem) -> String {
    format!("What opens in place of the Windows consoles was not changed: {problem}")
}

/// With the reason, when it cannot be chosen. `None`: not read, or not yet.
pub fn replace_console(console: Console, state: Option<Replacement>, can_change: bool) -> String {
    let name = match console {
        Console::Services => REPLACE_SERVICES,
        Console::TaskScheduler => REPLACE_TASKS,
    };
    let reason = match state {
        Some(Replacement::On(now)) if now.has(console) => return name.into(),
        None => "not known",
        Some(Replacement::Other) => "another program does",
        _ if !can_change => "not in this version",
        Some(Replacement::NotInstalled) => "only if installed",
        Some(Replacement::Off | Replacement::On(_)) => return name.into(),
    };
    format!("{name} ({reason})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_platform::replacement::Consoles;

    #[test]
    fn suggested_changes() {
        use rsvc_core::model::StartType;
        assert_eq!(also(&Change::SetStartType(StartType::Manual)), "Also set it to manual");
        assert_eq!(also(&Change::Stop), "Also stop it");
    }

    #[test]
    fn headings_in_words() {
        let tasks = Branch::Section(Section::Tasks);
        assert_eq!(heading_in_words(&tasks, 184, true), "Scheduled tasks, 184 entries, open");
        let folder = Branch::Folder(r"\Microsoft\Windows".into());
        assert_eq!(heading_in_words(&folder, 1, false), "Windows, folder, 1 entry, closed");
    }

    #[test]
    fn counts() {
        assert_eq!(shown(1, 1), "1 entry");
        assert_eq!(shown(473, 473), "473 entries");
        assert_eq!(shown(1, 473), "1 of 473 entries");
    }

    #[test]
    fn numbers_of_the_processes() {
        assert_eq!(memory(20_000), "<0.1 MB");
        assert_eq!(memory(3_565_158), "3.4 MB");
        assert_eq!(memory(10_433_332), "10 MB");
        assert_eq!(memory(48 << 20), "48 MB");
        assert_eq!(memory(1536 << 20), "1.5 GB");
        let load =
            |shared_with| Loadable::Ready(Some(Load { memory: 48 << 20, cpu: Some(1.26), shared_with }));
        let show = |load: &Load| memory(load.memory);
        assert_eq!(super::load(&load(0), show), "48 MB");
        assert_eq!(super::load(&load(2), show), "48 MB*");
        assert_eq!(load_in_words(&load(2), show), "48 MB, together with 2 other services");
        assert_eq!(super::load(&load(0), |load| cpu(load.cpu)), "1.3%");
        assert_eq!(super::load(&Loadable::Ready(None), show), NOTHING);
        assert_eq!(super::load(&Loadable::Denied, show), DENIED);
    }

    #[test]
    fn why_the_consoles_cannot_be_replaced() {
        let state = |state, can_change| {
            replace_console(Console::Services, state, can_change)
                .strip_prefix(REPLACE_SERVICES)
                .unwrap()
                .to_owned()
        };
        assert_eq!(state(Some(Replacement::Off), true), "");
        let on = |console| Some(Replacement::On(Consoles::NONE.with(console, true)));
        assert_eq!(state(on(Console::Services), false), "", "it can be turned off");
        assert_eq!(state(on(Console::TaskScheduler), true), "");
        assert_eq!(state(on(Console::TaskScheduler), false), " (not in this version)");
        assert_eq!(state(Some(Replacement::Off), false), " (not in this version)");
        assert_eq!(state(Some(Replacement::NotInstalled), true), " (only if installed)");
        assert_eq!(state(Some(Replacement::Other), true), " (another program does)");
        assert_eq!(state(None, true), " (not known)");
    }

    #[test]
    fn trouble_is_told_only_when_there_is() {
        let good = Progress { reading: true, ..Default::default() };
        assert_eq!(trouble(EntryKind::Task, &good), None);
        let denied = Progress { problem: Some(SourceError::Denied), ..Default::default() };
        assert_eq!(
            trouble(EntryKind::Task, &denied).unwrap(),
            "Scheduled tasks cannot be read: Access denied"
        );
    }
}
