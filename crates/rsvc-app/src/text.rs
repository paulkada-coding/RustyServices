//! Every text of the interface, in one place so that it can be translated later. The words for states and starts are in
//! `rsvc_core::row`.

use rsvc_core::{
    account::AccountKind,
    change::{Change, Refusal},
    history::Outcome,
    model::{Loadable, Own, Progress, SwitchProblem, TriggerKind, Usage},
    outline::{Branch, Section, View},
    row::{EntryKind, Load},
    source::{Problem, SourceError},
    startup::StartupPlace,
    task_draft::RunAs,
    time::LocalTime,
    update::Version,
    view::Filter,
    words,
};
use rsvc_engine::updates::Trouble;
use rsvc_platform::{console::Console, replacement::Replacement, update::installed_version};

pub const APP_NAME: &str = "RustyWinAdmin";
pub const SEARCH_SERVICES: &str = "Search services";
pub const SEARCH_TASKS: &str = "Search scheduled tasks";
pub const SEARCH_STARTUP: &str = "Search startup apps";

/// What the search box says in a tab: the same words are searched in all, but each says what it shows.
pub fn search_hint(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Service => SEARCH_SERVICES,
        EntryKind::Task => SEARCH_TASKS,
        EntryKind::Startup => SEARCH_STARTUP,
    }
}
pub const REFRESH: &str = "Refresh everything (F5)";
pub const HIDE_WINDOWS: &str = "Hide Windows";
pub const HIDE_WINDOWS_HINT: &str =
    "Hide Windows: leaves out what is certainly part of it, according to the signature of its files (Ctrl+H)";
pub const ENGLISH: &str = "Services in English";
pub const ENGLISH_ON: &str = "Services in English: go back to the language of Windows";
pub const ENGLISH_OFF: &str = "Services in English: names and descriptions, where Windows has them";
pub const ENGLISH_NONE: &str = "Services in English: on this PC there is no other text to show";
pub const CLOSE_DETAILS: &str = "Close the details (Esc)";
pub const OPEN_SERVICES: &str = "Open Windows Services";
pub const OPEN_TASKS: &str = "Open Windows Task Scheduler";
pub const OPEN_STARTUP: &str = "Open Startup apps in Windows Settings";
pub const REPLACE_SERVICES: &str = "Open in place of Windows Services";
pub const REPLACE_TASKS: &str = "Open in place of Windows Task Scheduler";
pub const REPLACE_EVENTS: &str = "Open in place of Windows Event Viewer";
pub const SERVICES_OPENS: &str = "services.msc opens this app";
pub const TASKS_OPENS: &str = "taskschd.msc opens this app";
pub const EVENTS_OPENS: &str = "eventvwr.msc opens this app";
pub const SETTINGS: &str = "Settings";
pub const WINDOWS_TOOLS: &str = "Windows tools";
pub const UPDATES: &str = "Updates";
pub const ONLY_INSTALLED: &str = "Only if installed";
/// In the bar on the left; `HISTORY` says what it is the history of.
pub const HISTORY_SHORT: &str = "History";

pub const COLUMN_NAME: &str = "Name";
pub const COLUMN_STATE: &str = "State";
pub const COLUMN_STARTS: &str = "Starts";
pub const COLUMN_MEMORY: &str = "Memory";
pub const COLUMN_CPU: &str = "CPU";
pub const COLUMN_LAST_RUN: &str = "Last run";
pub const COLUMN_NEXT_RUN: &str = "Next run";

pub const COLUMN_WHO: &str = "For";
pub const COLUMN_MADE_BY: &str = "Made by";

pub const BOX_STATUS: &str = "Status";
pub const BOX_DEPENDENCIES: &str = "Dependencies";
pub const BOX_PROGRAM: &str = "Program";
pub const BOX_SCHEDULE: &str = "Schedule";
pub const BOX_ACTION: &str = "Action";
pub const BOX_ABOUT: &str = "About";
pub const BOX_STARTUP: &str = "Startup";
pub const BOX_OTHER: &str = "Other";
pub const FIELD_STARTS: &str = "Starts";
pub const FIELD_STATE: &str = "Why";
pub const FIELD_OFF_SINCE: &str = "Off since";
pub const FIELD_WRITTEN_IN: &str = "Written in";
pub const FIELD_NAME_IN_WINDOWS: &str = "Name in Windows";
pub const STATE_NOT_CLEAR: &str =
    "What Windows wrote about it is missing, contradicts itself, or is not known to this app.";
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
pub const PROPERTIES: &str = "Properties";
pub const PROPERTIES_HINT: &str = "Properties (Alt+Enter)";
pub const NEW_TASK: &str = "New task";
pub const NEW_TASK_HINT: &str = "New task (Ctrl+N)";
pub const EDIT: &str = "Edit";
pub const EDIT_HINT: &str = "Edit (Alt+Enter)";
pub const COPY_SERVICE: &str = "Copy the name of the service";
pub const COPY_TASK: &str = "Copy the path of the task";
pub const COPY_LOG: &str = "Copy the name of the log";
pub const OPEN_COPY: &str = "Open the copy";
pub const COPY_STARTUP: &str = "Copy the name of the startup app";
pub const OPEN_FOLDER: &str = "Open the folder of the file";
pub const EXPAND: &str = "Expand";
pub const COLLAPSE: &str = "Collapse";
pub const CONTINUE: &str = "Continue";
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

pub const NEW_TASK_TITLE: &str = "New task";
pub const PAGE_STARTS: &str = "Starts";
pub const PAGE_PROGRAM: &str = "Program";
pub const PAGE_OPTIONS: &str = "Options";
pub const TASK_NAME: &str = "Name";
pub const TASK_NAME_EXAMPLE: &str = "Nightly copy";
pub const DESCRIPTION: &str = "Description";
pub const DESCRIPTION_EXAMPLE: &str = "What it is for";
pub const ACCOUNT_KEPT: &str = "The account cannot be changed: to have another one, make a new task.";
pub const NO_STARTS: &str = "It has no starts: it runs only when you ask for it.";
pub const ADD_START: &str = "Add a start";
pub const EDIT_START: &str = "Edit this start";
pub const REMOVE_START: &str = "Remove this start";
pub const UNCLEAR_START: &str = "A start that is not complete";
pub const WHEN: &str = "When";
pub const DATE: &str = "Date and time";
pub const FROM: &str = "From";
pub const DAY: &str = "Day";
pub const HOUR: &str = "Time";
pub const DAY_EXAMPLE: &str = "2026-12-31";
pub const HOUR_EXAMPLE: &str = "09:00";
pub const EVERY: &str = "Every";
pub const EVERY_DAYS: &str = "How many days";
pub const EVERY_WEEKS: &str = "How many weeks";
pub const ON_WEEKDAYS: &str = "On";
pub const ON_DAYS: &str = "On the days";
pub const ON_DAYS_EXAMPLE: &str = "1, 15";
pub const LAST_DAY: &str = "The last day of the month";
pub const IN_MONTHS: &str = "In";
pub const ALL_MONTHS: &str = "All the months";
pub const OF_WHOM: &str = "Of whom";
pub const DELAY: &str = "Wait";
pub const REPEAT: &str = "Then again";
pub const REPEAT_LASTING: &str = "For how long";
pub const ENDS: &str = "Until";
pub const ENDS_AT: &str = "It has an end";
pub const LAST_DATE: &str = "Last day";
pub const LAST_HOUR: &str = "Last time";
pub const PROGRAM: &str = "Program";
pub const PROGRAM_EXAMPLE: &str = r"C:\Program Files\Example\example.exe";
pub const ARGUMENTS: &str = "Arguments";
pub const ARGUMENTS_HINT: &str = "The history keeps the arguments: do not write passwords here.";
pub const START_FOLDER: &str = "Start folder";
pub const START_FOLDER_HINT: &str = "If it is empty, Windows chooses the folder.";
pub const FULL_RIGHTS_PROGRAM: &str = "With full rights, the program must be in a folder protected by Windows, such as Program Files: otherwise other programs could replace it.";
pub const FULL_RIGHTS_CONFIRM: &str = "After the preview, a separate window will ask for a yes.";
pub const RUN_IF_MISSED: &str = "If it could not start at its time, run it as soon as possible";
pub const START_ON_BATTERY: &str = "Start it also on battery";
pub const KEEP_ON_BATTERY: &str = "Let it go on when the PC is unplugged";
pub const TIME_LIMIT: &str = "Stop it if it runs for more than";
pub const IF_RUNNING: &str = "If it is already running";
pub const CLOSE: &str = "Close";
pub const HISTORY: &str = "History of changes";
pub const NO_CHANGES: &str = "Nothing has been changed with this app yet.";
pub const UNDO: &str = "Undo";
pub const NOTHING_TO_UNDO: &str = "There is nothing to put back: it is already as it was before this change.";
pub const UNDONE: &str = "Undone";
pub const IS_UNDO: &str = "undo";
pub const BUSY: &str = "Another change is being made. Wait for it to end.";
pub const NEEDS_PERMISSION: &str = "Windows will ask for administrator permission.";
pub const NO_PERMISSION: &str =
    "It is a task of yours, with normal rights: usually Windows does not ask for administrator permission.";
pub const NO_PERMISSION_STARTUP: &str =
    "It is only yours: Windows does not ask for administrator permission.";
pub const PERMISSION_GIVEN: &str = "You already gave administrator permission: Windows will not ask again.";
pub const STANDARD: &str = "Standard";
pub const STANDARD_HINT: &str = "Windows asks for permission when a change needs it. Press to give it once for all, until you lock or close the app.";
pub const UNLOCKING: &str = "Asking…";
pub const UNLOCKING_HINT: &str = "Windows is asking for administrator permission.";
pub const ADMINISTRATOR: &str = "Administrator";
pub const ADMINISTRATOR_HINT: &str =
    "Changes need no other permission from Windows, until you press here or close the app.";
pub const FOR_A_WHILE_HINT: &str = "The permission given for a change is still valid. It ends after 5 minutes without changes, or if you press here.";
pub const LOCKING_HINT: &str = "It will be locked as soon as the change in progress ends.";
pub const NO_RIGHTS_NEEDED: &str =
    "This version only shows what would happen: it needs no administrator rights.";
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
        EntryKind::Startup => "Startup apps",
    }
}

/// Where Windows itself shows this kind.
pub fn open_windows(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Service => OPEN_SERVICES,
        EntryKind::Task => OPEN_TASKS,
        EntryKind::Startup => OPEN_STARTUP,
    }
}

pub fn startup_starts(place: StartupPlace) -> &'static str {
    match (place.is_once(), place.is_for_everyone()) {
        (false, false) => "When you sign in",
        (false, true) => "When anybody signs in",
        (true, false) => "Only once, the next time you sign in",
        (true, true) => "Only once, the next time somebody signs in",
    }
}

/// For a screen reader: "Services, 289 entries".
pub fn kind_in_words(kind: EntryKind, count: usize) -> String {
    format!("{}, {}", self::kind(kind), entries(count))
}

/// The search found nothing in this tab, but `count` in another one.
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
        View::Tree => {
            "Tasks in their folders, services under the one they depend on, startup apps where they are written"
        }
    }
}

/// The name of a heading or of a folder.
pub fn branch(branch: &Branch) -> &str {
    match branch {
        Branch::Section(Section::Services) => "Services",
        Branch::Section(Section::Tasks) => "Scheduled tasks",
        Branch::Section(Section::Startup) => "Startup apps",
        Branch::Section(Section::WindowsStartup) => "Windows startup apps",
        Branch::Place(place) => place.label(),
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
        Filter::Missing => "File missing",
    }
}

pub fn filter_hint(filter: Filter) -> &'static str {
    match filter {
        Filter::Running => "Running now",
        Filter::Automatic => "Starts by itself: with Windows, at a set time or when something happens",
        Filter::Failed => "The last run ended with an error",
        Filter::Disabled => "Cannot start until it is enabled",
        Filter::Missing => "Its program does not exist any more",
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
        AccountKind::User => "A user",
    }
}

pub fn properties_of(name: &str) -> String {
    format!("Properties of “{name}”")
}

pub fn edit_task(name: &str) -> String {
    format!("Edit “{name}”")
}

/// 0 is Sunday.
pub fn weekday(day: u8) -> &'static str {
    const NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    NAMES[usize::from(day) % NAMES.len()]
}

/// 1 is January.
pub fn month(month: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    NAMES[(usize::from(month) + NAMES.len() - 1) % NAMES.len()]
}

/// "Mon", "Jan": the full name is for a screen reader.
pub fn short(name: &'static str) -> &'static str {
    &name[..3]
}

/// Who a task runs as says more than a name: a whole sentence.
pub fn run_as_hint(run_as: RunAs) -> &'static str {
    match run_as {
        RunAs::Me => "It runs only while you are signed in, with the rights that any program has.",
        RunAs::MeWithFullRights => {
            "It runs only while you are signed in, with administrator rights if your account has them."
        }
        RunAs::System => {
            "It can do anything on this PC, also when nobody is signed in. Its windows are not seen."
        }
        RunAs::LocalService => {
            "It has few rights, and runs also when nobody is signed in. Its windows are not seen."
        }
        RunAs::NetworkService => {
            "It has few rights but uses the network as this PC, and runs also when nobody is signed in. Its windows are not seen."
        }
    }
}

/// The kinds that are offered have the same names as in the details.
pub fn start_kind(kind: TriggerKind) -> &'static str {
    words::trigger_kind(kind)
}

/// A choice that is switched off: the reason is under it.
pub fn not_with_account(label: &str) -> String {
    format!("{label} (not with this account)")
}

pub const WHICH_EVENTS: &str = "Which events";
pub const EVENT_LOG: &str = "Log";
pub const EVENT_SOURCE: &str = "Source";
pub const EVENT_NUMBER: &str = "Number (event ID)";
/// In an empty box.
pub const ANY: &str = "Any";
pub const EVENT_QUESTION: &str = "Question in XML";
pub const EVENT_QUESTION_HINT: &str = "As in the tab “XML” of a filter of the event logs: it can name several logs, and it has to begin with <QueryList>.";
pub const EVENT_VALUES_KEPT: &str = "This start gives to the program some values of the event, as $(Name) in the arguments. This app does not write them: they stay as they are.";
pub const ANY_EVENT: &str =
    "Without a source and a number, everything that is written in the log starts the task.";
pub const NAMES_UNKNOWN: &str =
    "The names of the logs and of the sources of this PC could not be read: they have to be written whole.";
pub const DIRECT_LOG: &str = "Windows starts no task from an analytic or debug log.";
pub const NO_SUCH_LOG: &str = "There is no log with this name on this PC.";

pub fn events_by(question: bool) -> &'static str {
    if question { "Chosen by a question in XML" } else { "Those of one kind" }
}

/// `what` is such as "about the service “Spooler”".
pub fn only(what: &str) -> String {
    format!("Only {what}")
}

/// What `start` says is under the box of the account, in the first page.
pub fn start_chosen(start: &str) -> String {
    format!("When it starts is already chosen: {}", start.replacen("On ", "on ", 1))
}

pub fn sign_in_of(anyone: bool) -> &'static str {
    if anyone { "Anybody" } else { "Me" }
}

/// Seconds.
pub fn repeat(every: Option<u64>) -> String {
    every.map_or_else(|| "Never".into(), |every| format!("Every {}", words::duration(every)))
}

pub fn repeat_lasting(lasting: Option<u64>) -> String {
    lasting.map_or_else(|| "without an end".into(), |time| format!("for {}", words::duration(time)))
}

pub fn start_delay(delay: Option<u64>) -> String {
    delay.map_or_else(|| "Not at all".into(), words::duration)
}

pub fn time_limit(limit: Option<u64>) -> String {
    limit.map_or_else(|| "Never stop it".into(), words::duration)
}

/// Minutes ahead of UTC.
pub fn time_zone(zone: i32) -> String {
    let sign = if zone < 0 { '-' } else { '+' };
    let (hours, minutes) = (zone.abs() / 60, zone.abs() % 60);
    format!("Its times are those of UTC{sign}{hours:02}:{minutes:02}, not of this PC. They stay so.")
}

/// What is missing or wrong in a page of the form.
pub fn in_page(page: Option<&str>, flaw: &impl std::fmt::Display) -> String {
    page.map_or_else(|| flaw.to_string(), |page| format!("{page}: {flaw}"))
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
        Outcome::Copied(copy) => {
            let events = if copy.events == 1 {
                "1 event".into()
            } else {
                format!("{} events", rsvc_core::text::number(copy.events))
            };
            format!("Done. A copy with {events} is in {}", copy.file)
        }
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

/// For the status bar: "CPU 0.1% · 48 MB".
pub fn own_usage(usage: &Loadable<Usage>) -> String {
    match usage {
        Loadable::Pending => format!("CPU {PENDING} · {PENDING}"),
        Loadable::Ready(usage) => format!("CPU {} · {}", cpu(usage.cpu), memory(usage.memory)),
        Loadable::Denied | Loadable::Failed(_) => "CPU and memory not known".into(),
    }
}

/// The two programs are never added together: the other one is there only at times.
pub fn own_usage_in_words(own: &Own) -> String {
    let uses = |usage: &Loadable<Usage>| match usage {
        Loadable::Pending => "not known yet".into(),
        Loadable::Ready(Usage { memory, cpu: None }) => {
            format!("{} of memory, CPU not known yet", self::memory(*memory))
        }
        Loadable::Ready(Usage { memory, cpu }) => {
            format!("{} of memory, {} of the CPU of this PC", self::memory(*memory), self::cpu(*cpu))
        }
        Loadable::Denied => DENIED.into(),
        Loadable::Failed(problem) => failed(problem),
    };
    let app = format!("Used by {APP_NAME} itself: {}.", uses(&own.usage));
    if own.helper.is_none() {
        return app;
    }
    format!("{app} Apart, its program with administrator rights: {}.", uses(&own.helper_usage))
}

pub fn switch_problem(problem: &SwitchProblem) -> String {
    match problem {
        SwitchProblem::NotUnlocked(problem) => format!("Administrator rights were not obtained: {problem}"),
        SwitchProblem::NotLocked => {
            "The program with administrator rights has not ended yet. Try again, or close the app".into()
        }
        SwitchProblem::Ended => {
            "The program with administrator rights has ended: the next change will ask for permission".into()
        }
    }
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

pub fn without_english(count: usize) -> String {
    match count {
        1 => "1 service lacks an English text".into(),
        _ => format!("{count} services lack an English text"),
    }
}

pub fn tasks_at_sign_in(count: usize) -> String {
    if count == 1 {
        "1 scheduled task starts at sign-in too".into()
    } else {
        format!("{count} scheduled tasks start at sign-in too")
    }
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

pub fn unreadable_places(count: usize) -> String {
    if count == 1 {
        "1 place of startup apps could not be read".into()
    } else {
        format!("{count} places of startup apps could not be read")
    }
}

/// `None` if reading this kind goes well.
pub fn trouble(kind: EntryKind, progress: &Progress) -> Option<String> {
    let what = self::kind(kind);
    if let Some(error) = &progress.problem {
        let reason = match error {
            SourceError::Denied => DENIED.into(),
            SourceError::NotFound => "not found".into(),
            SourceError::InvalidQuery(reason) => reason.to_string(),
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

pub const CHECK_NOW: &str = "Check for updates now";
pub const CHECK_ALWAYS: &str = "Check for updates automatically";
pub const LOOKING_FOR_UPDATES: &str = "Looking for a new version…";
pub const UPDATE_HINT: &str = "The new version is downloaded and checked. Windows asks for the administrator permission, \
                               then the app closes and opens again.";
pub const UPDATING: &str = "Windows asks for the administrator permission. Then the app closes and opens again by itself: \
                            it usually takes less than a minute.";
pub const NOT_UPDATED: &str = "Nothing was installed. The new version is still ready, for when you want it.";

pub fn version() -> String {
    format!("{APP_NAME} {}", installed_version())
}

pub fn update_to(version: Version) -> String {
    format!("Update to {version}")
}

pub fn updated() -> String {
    format!("Updated to version {}", installed_version())
}

pub fn up_to_date() -> String {
    format!("{} is the latest version", version())
}

pub fn cannot_check(trouble: &Trouble) -> String {
    format!("Could not look for a new version: {trouble}")
}

pub fn cannot_update(trouble: &Trouble) -> String {
    format!("The new version was not installed: {trouble}")
}

pub fn cannot_save_updates(problem: &Problem) -> String {
    format!("The choice about the updates could not be saved: {problem}")
}

pub fn cannot_open_new(problem: &Problem) -> String {
    format!(
        "The new version is installed, but it could not be opened. Close the app and open it again: {problem}"
    )
}

/// Another copy has nobody who could replace it.
pub fn with_reason(name: &str, is_installed: bool) -> String {
    if is_installed { name.into() } else { format!("{name} (only if installed)") }
}

/// With the reason, when it cannot be chosen. `None`: not read, or not yet.
pub fn replace_console(console: Console, state: Option<Replacement>, can_change: bool) -> String {
    let name = match console {
        Console::Services => REPLACE_SERVICES,
        Console::TaskScheduler => REPLACE_TASKS,
        Console::EventViewer => REPLACE_EVENTS,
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

// Several tasks at once.
pub const CLEAR_SELECTION: &str = "Clear the selection (Esc)";
pub const BULK_ONE_BY_ONE: &str = "They are changed one after the other, and each can be undone from History if it can \
                                   be undone at all. It stops at the first that does not go through.";

pub fn bulk_verb(change: &Change) -> &'static str {
    match change {
        Change::RunTask => "Run",
        Change::StopTask => "Stop",
        Change::EnableTask => "Enable",
        Change::DisableTask => "Disable",
        Change::DeleteTask => "Delete",
        _ => change.label(),
    }
}

pub fn bulk_button(change: &Change, count: usize) -> String {
    format!("{} {count}", bulk_verb(change))
}

pub fn bulk_confirm(change: &Change, count: usize) -> String {
    let tasks = if count == 1 { "task" } else { "tasks" };
    format!("{} {count} {tasks}", bulk_verb(change))
}

pub fn bulk_selected(count: usize) -> String {
    format!("{count} tasks selected")
}

pub fn bulk_skipped(count: usize) -> String {
    let tasks = if count == 1 { "task is" } else { "tasks are" };
    format!("{count} selected {tasks} left as they are: it is not possible for them now.")
}

pub fn bulk_progress(number: usize, total: usize) -> String {
    format!("Changing {number} of {total}…")
}

pub fn bulk_stopped(done: usize, total: usize) -> String {
    format!("Stopped after {done} of {total} changes: see History. The others were not made.")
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
    fn days_and_months() {
        assert_eq!([0, 1, 6].map(weekday).map(short), ["Sun", "Mon", "Sat"]);
        assert_eq!([1, 9, 12].map(month).map(short), ["Jan", "Sep", "Dec"]);
        // Numbers that make no sense do not stop the app.
        let _ = (weekday(255), month(0), month(255));
        assert!(time_zone(-90).contains("UTC-01:30"));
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
    fn what_the_app_uses() {
        use rsvc_core::model::Helper;
        let usage = |cpu| Loadable::Ready(Usage { memory: 48 << 20, cpu });
        assert_eq!(own_usage(&usage(Some(0.14))), "CPU 0.1% · 48 MB");
        assert_eq!(own_usage(&usage(None)), "CPU … · 48 MB");
        for unknown in [Loadable::Pending, Loadable::Denied] {
            let text = own_usage(&unknown);
            assert!(!text.contains('0'), "never a zero: {text}");
        }
        let mut own = Own { usage: usage(Some(0.14)), ..Default::default() };
        let alone = own_usage_in_words(&own);
        assert_eq!(alone, "Used by RustyWinAdmin itself: 48 MB of memory, 0.1% of the CPU of this PC.");
        own.helper = Some(Helper { process: 7, until_locked: true });
        own.helper_usage = Loadable::Ready(Usage { memory: 3 << 20, cpu: Some(0.) });
        let both = own_usage_in_words(&own);
        assert!(both.starts_with(&alone), "its numbers are not added: {both}");
        assert!(both.ends_with("3.0 MB of memory, 0.0% of the CPU of this PC."), "{both}");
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
