//! Changes to the logs of Windows: what a change would do, what the program with administrator rights asks the user, and the
//! only way to make it. The reasons are in `docs/events.md`.

use crate::{
    change::{self, Change, Command, Effect, Plan, Refusal},
    log_event::EventTime,
    log_properties::WhenFull,
    logs::{LogKind, LogName, TASK_HISTORY},
    model::{Loadable, Snapshot},
    protocol::Answer,
    row::EntryId,
    source::{LogControl, LogStates, Problem, SourceError},
    task_draft::is_hidden,
    text::number,
    time::LocalTime,
};
use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc};

/// What the user can choose about a log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogSettings {
    pub is_on: bool,
    pub max_bytes: u64,
    pub when_full: WhenFull,
    /// As it is written in the settings: `%SystemRoot%` can be in it.
    pub path: Arc<str>,
}

/// The settings that an administrator decided with a policy: Windows would put them back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByPolicy {
    pub is_on: bool,
    pub max_bytes: bool,
    pub when_full: bool,
    pub path: bool,
}

/// What has to be known of a log to change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogState {
    pub kind: LogKind,
    pub settings: LogSettings,
    pub by_policy: ByPolicy,
    /// Windows can say the settings and refuse this, as for Security.
    pub contents: Loadable<Contents>,
    /// How large its file is. `None`: not known, or not there yet.
    pub file_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub events: u64,
    /// The number of the last event. `None`: there are none.
    pub newest: Option<u64>,
    /// When the first one was written, if it could be read.
    pub since: Option<EventTime>,
}

/// A log about which a change was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub name: LogName,
    /// `Ready(None)`: Windows has no log with this name.
    pub state: Loadable<Option<LogState>>,
}

/// A copy made by the program with administrator rights, in a folder where only administrators can write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogCopy {
    /// Its whole path.
    pub file: Arc<str>,
    /// Counted in the copy, not in the log.
    pub events: u64,
}

/// What the program with administrator rights can be asked to let the user read. Never a path.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToRead {
    Log(LogName),
    /// The name of a file among the copies of the cleared logs.
    Cleared(Arc<str>),
}

/// The answer to the last time that the user asked to read this with administrator rights.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadCopy {
    pub what: ToRead,
    /// `Denied`: the user did not give the permission.
    pub copy: Loadable<LogCopy>,
    /// When it was made: what was written later is not in it.
    pub time: Option<LocalTime>,
}

/// Why the file of a log cannot be put there. The text is a complete sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathFlaw {
    NotComplete,
    NotALog,
    /// On another computer, or on a disk that can be taken away.
    NotOnThisPc,
    /// Any program could put another file there.
    Replaceable,
    Taken,
    /// Neither it nor the folder above it is there.
    NoFolder,
    /// Windows keeps its own files there.
    OfWindows,
    /// The service of Windows that writes the logs has no permission.
    NotWritable,
}

impl fmt::Display for PathFlaw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotComplete => {
                "Write the whole path of the file, such as D:\\Logs\\System.evtx, without variables or strange characters."
            }
            Self::NotALog => "The name of the file has to end with .evtx.",
            Self::NotOnThisPc => "The file has to be on a disk of this PC that cannot be removed.",
            Self::Replaceable => {
                "Any program could change what is in this folder. Choose a folder that is not there yet: this app makes it, and only administrators can write in it."
            }
            Self::Taken => "There is already a file with this name: choose another one.",
            Self::NoFolder => "The folder is not there, and neither is the one that should contain it.",
            Self::OfWindows => "The file cannot be in the folder of Windows, except where Windows puts it.",
            Self::NotWritable => {
                "The service that writes the logs has no permission to write in this folder. Choose a folder that is not there yet: this app makes it with the right permissions."
            }
        })
    }
}

/// The least that Windows accepts.
pub const SMALLEST: u64 = 1 << 20;
/// 16 TB: the largest file on a disk of Windows, with its usual blocks.
pub const LARGEST: u64 = 1 << 44;
/// Windows rounds to 64 KB, and counts also the 4 KB at the beginning of the file.
const ROUNDING: u64 = 68 * 1024;
/// Longer ones would not be read in a window.
const MAX_PATH: usize = 240;
/// Windows does not let anybody turn them off.
const ALWAYS_ON: [&str; 3] = ["Application", "Security", "System"];

/// The folder of the copies, inside `ProgramData`.
pub const CLEARED_FOLDER: &str = r"RustyWinAdmin\Cleared logs";

pub fn is_log(command: &Command) -> bool {
    matches!(command, Command::SetLog { .. } | Command::ClearLog { .. })
}

/// The file that Windows gives to a log when it installs it.
pub fn default_path(log: &LogName) -> String {
    format!(r"%SystemRoot%\System32\Winevt\Logs\{}.evtx", log.0.replace('/', "%4"))
}

/// Whether two sizes are the same for Windows, which rounds them.
fn is_same_size(a: u64, b: u64) -> bool {
    a.abs_diff(b) <= ROUNDING
}

fn is_same_path(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl LogSettings {
    /// Whether for Windows they are the same.
    pub fn is_same(&self, other: &Self) -> bool {
        self.is_on == other.is_on
            && is_same_size(self.max_bytes, other.max_bytes)
            && self.when_full == other.when_full
            && is_same_path(&self.path, &other.path)
    }
}

/// `NUL`, `COM1`…: names that for Windows are not files, in any folder and with any extension.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered.is_some_and(|number| {
            matches!(number, "¹" | "²" | "³") || number.len() == 1 && number.parse::<u8>().is_ok()
        })
}

/// Only what can be said from the text: the rest is for [`LogControl::place`].
pub fn check_path(log: &LogName, path: &str) -> Result<(), PathFlaw> {
    if is_same_path(path, &default_path(log)) {
        return Ok(());
    }
    let is_strange = |c: char| is_hidden(c) || c.is_control() || r#"%*?"<>|/:"#.contains(c);
    let mut letters = path.chars();
    let has_drive = letters.next().is_some_and(|c| c.is_ascii_alphabetic())
        && letters.next() == Some(':')
        && letters.next() == Some('\\');
    let rest = letters.as_str();
    // Windows takes away spaces and dots at the end of a name: what is written has to be what is made.
    let is_bad = |part: &str| {
        part.is_empty() || part.starts_with(' ') || part.ends_with([' ', '.']) || is_device(part)
    };
    if !has_drive || rest.contains(is_strange) || rest.split('\\').any(is_bad) || path.len() > MAX_PATH {
        return Err(PathFlaw::NotComplete);
    }
    let name = rest.rsplit('\\').next().unwrap_or_default();
    match name.to_lowercase().strip_suffix(".evtx") {
        Some(stem) if !stem.is_empty() => Ok(()),
        _ => Err(PathFlaw::NotALog),
    }
}

fn find<'a>(snapshot: &'a Snapshot, log: &LogName) -> Result<&'a LogState, Refusal> {
    let entry = snapshot.logs.iter().find(|entry| entry.name == *log).ok_or(Refusal::StillReading)?;
    match &entry.state {
        Loadable::Pending => Err(Refusal::StillReading),
        Loadable::Ready(None) => Err(Refusal::Gone),
        Loadable::Ready(Some(state)) => Ok(state),
        Loadable::Denied | Loadable::Failed(_) => Err(Refusal::NotKnown),
    }
}

/// Whether Windows refuses to turn off this log, whoever asks.
pub fn is_always_on(log: &LogName) -> bool {
    ALWAYS_ON.iter().any(|name| log.0.eq_ignore_ascii_case(name))
}

/// Whether these settings can be given to this log.
pub fn check_settings(log: &LogName, state: &LogState, to: &LogSettings) -> Result<(), Refusal> {
    let from = &state.settings;
    if from.is_same(to) {
        return Err(Refusal::NothingToDo);
    }
    let has_size = !is_same_size(from.max_bytes, to.max_bytes);
    let has_when = from.when_full != to.when_full;
    let has_path = !is_same_path(&from.path, &to.path);
    if from.is_on && !to.is_on && is_always_on(log) {
        return Err(Refusal::AlwaysOn);
    }
    let policy = state.by_policy;
    if from.is_on != to.is_on && policy.is_on
        || has_size && policy.max_bytes
        || has_when && policy.when_full
        || has_path && policy.path
    {
        return Err(Refusal::ByPolicy);
    }
    if has_size && !(SMALLEST..=LARGEST).contains(&to.max_bytes) {
        return Err(Refusal::LogSize);
    }
    if has_path {
        check_path(log, &to.path).map_err(Refusal::LogPath)?;
    }
    // Windows changes nothing else in an analytic or debug log while it is on.
    if state.kind.is_direct() && from.is_on && (has_size || has_when || has_path) {
        return Err(Refusal::TurnOffFirst);
    }
    Ok(())
}

pub(crate) fn plan(snapshot: &Snapshot, log: &LogName, changes: &[Change]) -> Result<Plan, Refusal> {
    let [change] = changes else { return Err(Refusal::Invalid) };
    // A file or a view is never a log, whatever Windows would make of its name.
    if !log.is_log() {
        return Err(Refusal::Invalid);
    }
    let state = find(snapshot, log)?;
    let switched = |is_on| Change::SetLog(LogSettings { is_on, ..state.settings.clone() });
    let change = match change {
        Change::TurnOn => &switched(true),
        Change::TurnOff => &switched(false),
        change => change,
    };
    let mut plan = Plan {
        entry: EntryId::Log(log.clone()),
        name: log.0.clone(),
        changes: vec![change.clone()],
        commands: Vec::new(),
        effects: Vec::new(),
        warnings: Vec::new(),
        notes: Vec::new(),
        also: None,
    };
    match change {
        Change::SetLog(to) => {
            check_settings(log, state, to)?;
            explain_settings(&mut plan, log, state, to);
            // What differs only because Windows rounds it is not a change.
            let from = state.settings.clone();
            plan.commands.push(Command::SetLog { log: log.clone(), from, to: to.clone() });
        }
        Change::ClearLog => {
            let last = explain_clear(&mut plan, state)?;
            plan.commands.push(Command::ClearLog { log: log.clone(), last });
        }
        _ => return Err(Refusal::Invalid),
    }
    Ok(plan)
}

/// What it is called when it does only this.
pub(crate) fn verb(from: &LogSettings, to: &LogSettings) -> Option<&'static str> {
    let is_only_this = from.is_on != to.is_on && LogSettings { is_on: to.is_on, ..from.clone() }.is_same(to);
    is_only_this.then_some(if to.is_on { "Turn on" } else { "Turn off" })
}

/// For the history.
pub(crate) fn describe(from: &LogSettings, to: &LogSettings) -> String {
    match verb(from, to) {
        Some("Turn on") => "Turned on".into(),
        Some(_) => "Turned off".into(),
        None => differences(from, to).join("; "),
    }
}

/// What differs, one line for each setting: "Largest size: from 20 MB to 64 MB".
pub fn differences(from: &LogSettings, to: &LogSettings) -> Vec<String> {
    let mut lines = Vec::new();
    let mut add = |name: &str, from: String, to: String| lines.push(format!("{name}: from {from} to {to}"));
    let on = |is_on| String::from(if is_on { "on" } else { "off" });
    if from.is_on != to.is_on {
        add("State", on(from.is_on), on(to.is_on));
    }
    if !is_same_size(from.max_bytes, to.max_bytes) {
        add("Largest size", size(from.max_bytes), size(to.max_bytes));
    }
    if from.when_full != to.when_full {
        let words = |when| format!("“{}”", when_full(when));
        add("When it is full", words(from.when_full), words(to.when_full));
    }
    if !is_same_path(&from.path, &to.path) {
        add("File", from.path.to_string(), to.path.to_string());
    }
    lines
}

pub fn when_full(when: WhenFull) -> &'static str {
    match when {
        WhenFull::Overwrite => "New events take the place of the oldest",
        WhenFull::Archive => "Keeps the full log in a file, and starts a new one",
        WhenFull::Stop => "New events are lost, until the log is cleared",
    }
}

/// "20 MB". Without the 4 KB that Windows adds.
pub fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_048_576.;
    let (value, unit) = if megabytes < 1023.5 { (megabytes, "MB") } else { (megabytes / 1024., "GB") };
    let text = format!("{value:.1}");
    format!("{} {unit}", text.strip_suffix(".0").unwrap_or(&text))
}

/// "12,397 events, since 2026-11-03 10:00:00".
fn events(contents: &Contents) -> String {
    let count =
        if contents.events == 1 { "1 event".into() } else { format!("{} events", number(contents.events)) };
    match contents.since {
        Some(since) => format!("{count}, since {}", since.format()),
        None => count,
    }
}

/// What will not be known any more.
fn consequence(log: &LogName) -> &'static str {
    if log.0.eq_ignore_ascii_case(TASK_HISTORY) {
        "It is the history of the tasks: when they run, and why they fail, will not be known any more."
    } else {
        "What happens from now on will not be written in it, until it is turned on again."
    }
}

/// What is said of a smaller size, and whether it is a warning.
///
/// When Windows deletes the events that do not fit any more is not known: that they can be lost is all that can be said.
fn about_smaller(state: &LogState, to: u64) -> (String, bool) {
    match state.file_bytes {
        Some(now) if now > to.saturating_add(ROUNDING) => {
            let (now, to) = (size(now), size(to));
            (format!("This log already takes {now}, more than {to}: its oldest events can be lost."), true)
        }
        Some(now) if now <= to => {
            (format!("This log takes {} now: all its events fit in the new size.", size(now)), false)
        }
        // So close to the new size that only Windows knows, or not known.
        _ => ("The oldest events can be lost, if the log is already larger than this.".into(), true),
    }
}

const STOPS_WRITING: &str = "When the log is full, new events will be lost until somebody clears it.";
const DELETES_ON_START: &str = "Turning on an analytic or debug log deletes the events that it holds.";

fn explain_settings(plan: &mut Plan, log: &LogName, state: &LogState, to: &LogSettings) {
    let from = &state.settings;
    let names = differences(from, to).into_iter().map(Into::into).collect();
    plan.effects.push(Effect { text: "This is what changes:", names });
    if from.is_on != to.is_on {
        if to.is_on {
            plan.notes.push(format!("Windows will write in it up to {}.", size(to.max_bytes)));
            if state.kind.is_direct() {
                plan.warnings.push("It can write very many events, and slow the PC down.".into());
                if holds_events(state) {
                    plan.warnings.push(DELETES_ON_START.into());
                }
            }
        } else {
            plan.warnings.push(consequence(log).into());
            plan.notes.push("The events that it holds stay.".into());
        }
    }
    if !is_same_size(from.max_bytes, to.max_bytes) {
        if to.max_bytes < from.max_bytes {
            let (text, is_warning) = about_smaller(state, to.max_bytes);
            if is_warning { &mut plan.warnings } else { &mut plan.notes }.push(text);
            plan.notes.push("Undoing it puts back the size, not the events.".into());
        } else {
            plan.notes.push(format!("Its file can take up to {} of the disk.", size(to.max_bytes)));
        }
    }
    if from.when_full != to.when_full {
        match to.when_full {
            WhenFull::Overwrite => {}
            WhenFull::Archive => plan.notes.push(
                "The full logs pile up next to its file, and nobody deletes them: they can fill the disk."
                    .into(),
            ),
            WhenFull::Stop => plan.warnings.push(STOPS_WRITING.into()),
        }
    }
    if !is_same_path(&from.path, &to.path) {
        plan.warnings.push(format!(
            "The events written until now stay in the old file, {}, and are not in the log any more.",
            from.path
        ));
    }
    if must_confirm(state, to) {
        plan.notes.push(ASKED_AGAIN.into());
    }
}

const ASKED_AGAIN: &str = "You will be asked to confirm it again, in a separate window.";

/// What was not read could be there.
fn holds_events(state: &LogState) -> bool {
    state.contents.ready().is_none_or(|contents| contents.events > 0)
}

/// The number of the last event, if it is known.
fn explain_clear(plan: &mut Plan, state: &LogState) -> Result<Option<u64>, Refusal> {
    if state.kind.is_direct() && state.settings.is_on {
        return Err(Refusal::TurnOffFirst);
    }
    let last = match &state.contents {
        Loadable::Pending => return Err(Refusal::StillReading),
        Loadable::Failed(_) => return Err(Refusal::NotKnown),
        Loadable::Ready(contents) if contents.events == 0 => return Err(Refusal::NothingToDo),
        Loadable::Ready(contents) => {
            plan.effects.push(Effect {
                text: "All the events of this log will be deleted from it:",
                names: vec![events(contents).into()],
            });
            contents.newest
        }
        Loadable::Denied => {
            plan.notes.push(
                "How many events it has is not known, because only administrators can read it: the window that asks to confirm will say it.".into(),
            );
            None
        }
    };
    plan.warnings.push("This cannot be undone: Windows cannot put events back in a log.".into());
    plan.notes.push(format!(
        r"A copy is made first, in ProgramData\{CLEARED_FOLDER}, where only administrators can write. Without the copy nothing is deleted."
    ));
    if state.kind.is_direct() {
        plan.warnings.push(
            "Windows may not allow a copy of an analytic or debug log. If so, the window that asks to confirm will say it.".into(),
        );
    }
    plan.notes.push("Windows records that the log was cleared, and by whom.".into());
    plan.notes.push(ASKED_AGAIN.into());
    Ok(last)
}

/// Whether the program with administrator rights has to ask: what loses events, or stops recording them, or moves the file.
fn must_confirm(state: &LogState, to: &LogSettings) -> bool {
    let from = &state.settings;
    from.is_on && !to.is_on
        || !from.is_on && to.is_on && state.kind.is_direct() && holds_events(state)
        || !is_same_size(from.max_bytes, to.max_bytes) && to.max_bytes < from.max_bytes
        || from.when_full != to.when_full && to.when_full == WhenFull::Stop
        || !is_same_path(&from.path, &to.path)
}

/// The same, from the command alone: yes also when it is not known.
pub(crate) fn may_ask(command: &Command) -> bool {
    match command {
        Command::ClearLog { .. } => true,
        Command::SetLog { from, to, .. } => {
            // The kind of the log is not in the command.
            let state = LogState {
                kind: LogKind::Debug,
                settings: from.clone(),
                by_policy: ByPolicy::default(),
                contents: Loadable::Pending,
                file_bytes: None,
            };
            must_confirm(&state, to)
        }
        _ => false,
    }
}

/// The question of the program with administrator rights, written from what it read and not from what it was told.
fn question_about_settings(log: &LogName, state: &LogState, to: &LogSettings) -> String {
    let from = &state.settings;
    let mut text = format!("Change this log of Windows?\n\n{}\n\n", log.0);
    text.push_str(&differences(from, to).join("\n"));
    text.push('\n');
    let mut warn = |warning: &str| text.push_str(&format!("\n{warning}"));
    if from.is_on && !to.is_on {
        warn(consequence(log));
    }
    if !from.is_on && to.is_on && state.kind.is_direct() && holds_events(state) {
        warn(DELETES_ON_START);
    }
    if !is_same_size(from.max_bytes, to.max_bytes) && to.max_bytes < from.max_bytes {
        warn(&about_smaller(state, to.max_bytes).0);
    }
    if from.when_full != to.when_full && to.when_full == WhenFull::Stop {
        warn(STOPS_WRITING);
    }
    if !is_same_path(&from.path, &to.path) {
        warn("The events written until now stay in the old file.");
    }
    text
}

/// `copy`: where it will be, or why there is none.
fn question_about_clearing(log: &LogName, contents: &Contents, copy: &Result<Arc<str>, Problem>) -> String {
    let about_copy = match copy {
        Ok(file) => format!("A copy is kept in this file, which only administrators can change:\n{file}"),
        Err(problem) => format!(
            "THERE IS NO COPY: Windows could not make one of this log. {problem}\nThe events will be lost for good."
        ),
    };
    format!(
        "Delete all the events of this log of Windows?\n\n{}\n{}\n\n{about_copy}\n\nThis cannot be undone.",
        log.0,
        events(contents)
    )
}

pub(crate) fn undo(snapshot: &Snapshot, command: &Command) -> Result<Option<Plan>, Refusal> {
    let Command::SetLog { log, from, to } = command else { return Ok(None) };
    let now = &find(snapshot, log)?.settings;
    if now.is_same(from) {
        return Err(Refusal::NothingToDo);
    } else if !now.is_same(to) {
        return Err(Refusal::ChangedSince);
    }
    plan(snapshot, log, &[Change::SetLog(from.clone())]).map(Some)
}

/// Whether the log is as the command wants. `None`: not known, or nothing to look at: an empty log can have been emptied by
/// somebody else.
pub(crate) fn is_in_place(snapshot: &Snapshot, command: &Command) -> Option<bool> {
    let Command::SetLog { log, to, .. } = command else { return None };
    find(snapshot, log).ok().map(|state| state.settings.is_same(to))
}

/// Whether the log of a command of before is still being read.
pub(crate) fn is_pending(snapshot: &Snapshot, log: &LogName) -> bool {
    matches!(find(snapshot, log), Err(Refusal::StillReading))
}

/// Compares a request with what the same rules say now.
pub(crate) fn verify(snapshot: &Snapshot, commands: &[Command]) -> Result<(), Refusal> {
    match commands {
        [command @ Command::SetLog { log, to, .. }] => {
            let expected = plan(snapshot, log, &[Change::SetLog(to.clone())])?;
            if expected.commands == [command.clone()] { Ok(()) } else { Err(Refusal::Different) }
        }
        [Command::ClearLog { log, last }] => {
            let expected = plan(snapshot, log, &[Change::ClearLog])?;
            let [Command::ClearLog { last: now, .. }] = expected.commands[..] else {
                return Err(Refusal::Invalid);
            };
            // Others can be written in the meantime, and go in the copy. A lower number says that somebody cleared the log
            // after the user looked at it. Who cannot read the log does not know the number.
            let is_same_log = match (last, now) {
                (Some(seen), Some(now)) => *seen <= now,
                (None, _) => true,
                (Some(_), None) => false,
            };
            if is_same_log { Ok(()) } else { Err(Refusal::Different) }
        }
        _ => Err(Refusal::Invalid),
    }
}

/// Why nothing was changed.
enum Halt {
    Refused(Refusal),
    Failed(Problem),
}

impl From<Refusal> for Halt {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<SourceError> for Halt {
    fn from(error: SourceError) -> Self {
        Self::Failed(error.into())
    }
}

/// `NotFound` unless it is, letter by letter, one of the names that Windows lists now.
pub fn check_name(logs: &mut dyn LogStates, log: &LogName) -> Result<(), SourceError> {
    if log.is_log() && logs.names()?.contains(log) { Ok(()) } else { Err(SourceError::NotFound) }
}

/// Reads the log again and applies all the rules. Nothing is changed.
fn examine(logs: &mut dyn LogStates, commands: &[Command]) -> Result<LogState, Halt> {
    let [Command::SetLog { log, .. } | Command::ClearLog { log, .. }] = commands else {
        return Err(Refusal::Invalid.into());
    };
    let gone = |error| match error {
        SourceError::NotFound => Halt::Refused(Refusal::Gone),
        error => error.into(),
    };
    check_name(logs, log).map_err(gone)?;
    let state = logs.state(log).map_err(gone)?;
    let entry = LogEntry { name: log.clone(), state: Loadable::Ready(Some(state.clone())) };
    let snapshot = Snapshot { logs: vec![Arc::new(entry)], ..Default::default() };
    change::verify(&snapshot, commands)?;
    if let [Command::SetLog { from, to, .. }] = commands
        && !is_same_path(&from.path, &to.path)
        // Its file is already there when the log goes back to where Windows put it.
        && !is_same_path(&to.path, &default_path(log))
    {
        logs.place(&to.path)?.map_err(Refusal::LogPath)?;
    }
    Ok(state)
}

/// For the app, before the permission prompt.
pub fn check(logs: &mut dyn LogStates, commands: &[Command]) -> Result<Result<(), Refusal>, SourceError> {
    match examine(logs, commands) {
        Ok(_) => Ok(Ok(())),
        Err(Halt::Refused(refusal)) => Ok(Err(refusal)),
        Err(Halt::Failed(problem)) => Err(SourceError::Failed(problem)),
    }
}

/// For the program with administrator rights: checks, asks if it has to, checks again, makes the change and reads it back.
pub fn make(logs: &mut dyn LogControl, commands: &[Command]) -> Answer {
    let result = match commands {
        [Command::SetLog { log, to, .. }] => set(logs, commands, log, to),
        [Command::ClearLog { log, .. }] => clear(logs, commands, log),
        _ => Err(Refusal::Invalid.into()),
    };
    match result {
        Ok(answer) => answer,
        Err(Halt::Refused(refusal)) => Answer::Refused(refusal),
        Err(Halt::Failed(problem)) => Answer::Failed { done: 0, problem },
    }
}

fn explain(message: String) -> Problem {
    Problem { code: 0, message: message.into() }
}

fn set(
    logs: &mut dyn LogControl,
    commands: &[Command],
    log: &LogName,
    to: &LogSettings,
) -> Result<Answer, Halt> {
    let state = examine(logs, commands)?;
    if must_confirm(&state, to) {
        if !logs.confirm(&question_about_settings(log, &state, to)) {
            return Err(Refusal::Declined.into());
        }
        // The window can stay open for hours.
        examine(logs, commands)?;
    }
    logs.set(log, &state.settings, to)?;
    if logs.state(log)?.settings.is_same(to) {
        Ok(Answer::Done)
    } else {
        Err(Halt::Failed(explain("Windows did not keep the change.".into())))
    }
}

fn clear(logs: &mut dyn LogControl, commands: &[Command], log: &LogName) -> Result<Answer, Halt> {
    let state = examine(logs, commands)?;
    let nothing =
        |error: SourceError| Halt::Failed(explain(format!("Nothing was deleted. {}", Problem::from(error))));
    let file = logs.new_copy(log).map_err(nothing)?;
    if state.kind.is_direct() {
        return clear_direct(logs, commands, log, &file);
    }
    let contents = state.contents.ready().cloned().unwrap_or_default();
    if !logs.confirm(&question_about_clearing(log, &contents, &Ok(file.clone()))) {
        return Err(Refusal::Declined.into());
    }
    examine(logs, commands)?;
    // One call for both: no event is lost in between, and without the copy Windows deletes nothing.
    logs.clear(log, Some(&file)).map_err(nothing)?;
    match logs.finish_copy(log, &file) {
        Ok(events) => Ok(Answer::Copied(LogCopy { file, events })),
        Err(error) => {
            let problem = Problem::from(error);
            let message =
                format!("The log was cleared, but its copy, {file}, could not be checked: {problem}");
            Ok(Answer::Failed { done: 1, problem: explain(message) })
        }
    }
}

/// Windows may not allow the copy of an analytic or debug log. Nothing is written in it while it is off, so the copy can be
/// made before asking, and the question says how it went.
fn clear_direct(
    logs: &mut dyn LogControl,
    commands: &[Command],
    log: &LogName,
    file: &Arc<str>,
) -> Result<Answer, Halt> {
    let copied = logs.export(log, file).and_then(|()| logs.finish_copy(log, file)).map_err(Problem::from);
    if copied.is_err() {
        // What there may be is only a part.
        logs.discard_copy(file);
    }
    let mut finish = || {
        let state = examine(logs, commands)?;
        let contents = state.contents.ready().cloned().unwrap_or_default();
        let copy = match &copied {
            Ok(events) if *events < contents.events => {
                let message = "Nothing was deleted, because the copy does not have all the events.";
                return Err(Halt::Failed(explain(message.into())));
            }
            Ok(_) => Ok(file.clone()),
            Err(problem) => Err(problem.clone()),
        };
        if !logs.confirm(&question_about_clearing(log, &contents, &copy)) {
            return Err(Refusal::Declined.into());
        }
        // Somebody may have turned it on and off again: the copy would not be of these events.
        if examine(logs, commands)?.contents.ready() != Some(&contents) {
            return Err(Refusal::Different.into());
        }
        Ok(logs.clear(log, None)?)
    };
    match finish() {
        Ok(()) => Ok(match copied {
            Ok(events) => Answer::Copied(LogCopy { file: file.clone(), events }),
            Err(_) => Answer::Done,
        }),
        Err(halt) => {
            logs.discard_copy(file);
            Err(halt)
        }
    }
}

/// For the program with administrator rights: a copy that only this user can read, of a log or of the copy of a cleared one.
pub fn read(logs: &mut dyn LogControl, what: &ToRead) -> Answer {
    let result = match what {
        ToRead::Log(log) => check_name(logs, log),
        ToRead::Cleared(name) => match logs.cleared() {
            Ok(names) if names.contains(name) => Ok(()),
            Ok(_) => Err(SourceError::NotFound),
            Err(error) => Err(error),
        },
    };
    match result.and_then(|()| logs.copy_to_read(what)) {
        Ok(copy) => Answer::Copied(copy),
        Err(SourceError::NotFound) => Answer::Refused(Refusal::Gone),
        Err(error) => Answer::Failed { done: 0, problem: error.into() },
    }
}

/// Who can read the copy of a log, from who can read the log: the permissions of a file, in the language of Windows (SDDL).
/// Administrators can always, and only they can write. What is not understood, or takes away a right, gives nothing to
/// anybody.
pub fn copy_permissions(log: &str) -> String {
    const ONLY_ADMINISTRATORS: &str = "O:BAG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)";
    /// The right to read a log, in its permissions.
    const READ: u32 = 1;
    let everything = log.split_once("D:").map_or("", |(_, list)| list);
    let everything = everything.split_once("S:").map_or(everything, |(list, _)| list);
    let mut allowed = String::new();
    for entry in everything.split('(').skip(1) {
        let Some((entry, _)) = entry.split_once(')') else { return ONLY_ADMINISTRATORS.into() };
        let parts: Vec<&str> = entry.split(';').collect();
        let [kind, flags, rights, "", "", who] = parts[..] else { return ONLY_ADMINISTRATORS.into() };
        let is_name = !who.is_empty() && who.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !is_name || !flags.is_empty() {
            return ONLY_ADMINISTRATORS.into();
        }
        let mask = match rights.strip_prefix("0x") {
            Some(digits) => u32::from_str_radix(digits, 16).ok(),
            None if rights == "GA" || rights == "GR" => Some(READ),
            None => rights.parse().ok(),
        };
        match (kind, mask) {
            ("A", Some(mask)) if mask & READ != 0 => allowed.push_str(&format!("(A;;FR;;;{who})")),
            ("A", _) => {}
            _ => return ONLY_ADMINISTRATORS.into(),
        }
    }
    format!("{ONLY_ADMINISTRATORS}{allowed}")
}

#[cfg(test)]
#[path = "log_change_tests.rs"]
mod tests;
