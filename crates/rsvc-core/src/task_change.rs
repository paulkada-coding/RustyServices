//! Creates, edits and deletes tasks. The same code runs in the app, for the ordinary tasks of its user, and in the program
//! with administrator rights, for all the others: they check the same things.

use crate::{
    change::{self, Command, Refusal},
    model::{Loadable, Snapshot, Task, TaskDefinition, TaskPath},
    protocol::Answer,
    row::EntryId,
    source::{Problem, Safety, SourceError, TaskControl},
    task_draft::{MAX_SHOWN_TEXT, RunAs, TaskDraft, is_hidden},
    task_event::{EventQuestion, LogWriters, WatchedLog},
    task_plan, words,
};
use std::sync::Arc;

/// Who is making the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// With the rights of the user. It refuses whatever is not an ordinary task.
    App,
    /// With administrator rights. It asks the user in a window of its own.
    Helper,
}

/// Whether the command is one of those that are executed here.
pub fn is_definition(command: &Command) -> bool {
    matches!(
        command,
        Command::CreateTask { .. }
            | Command::EditTask { .. }
            | Command::DeleteTask { .. }
            | Command::RestoreTask { .. }
    )
}

/// Where a change has to be made. `None`: not one of these commands. It reads the task, because the command alone does not
/// say who owns it.
pub fn side(tasks: &mut dyn TaskControl, command: &Command) -> Option<Side> {
    let is_ordinary = match command {
        Command::CreateTask { draft, .. } => draft.run_as == RunAs::Me,
        Command::EditTask { path, .. } | Command::DeleteTask { path, .. } => {
            tasks.definition(path).is_ok_and(|definition| definition.is_ordinary)
        }
        Command::RestoreTask { .. } => true,
        _ => return None,
    };
    Some(if is_ordinary { Side::App } else { Side::Helper })
}

/// Reads the task again and applies all the rules, without asking the user nor changing anything.
pub fn check(
    tasks: &mut dyn TaskControl,
    side: Side,
    commands: &[Command],
) -> Result<Result<(), Refusal>, SourceError> {
    match examine(tasks, side, commands) {
        Ok(_) => Ok(Ok(())),
        Err(Halt::Refused(refusal)) => Ok(Err(refusal)),
        Err(Halt::Failed(error)) => Err(error),
    }
}

/// Checks, asks the user if it has to, makes the change and reads the task back. There is only one of these commands in a
/// change.
pub fn make(tasks: &mut dyn TaskControl, side: Side, commands: &[Command]) -> Answer {
    match try_make(tasks, side, commands) {
        Ok(()) => Answer::Done,
        Err(Halt::Refused(refusal)) => Answer::Refused(refusal),
        Err(Halt::Failed(error)) => Answer::Failed { done: 0, problem: error.into() },
    }
}

/// Why nothing was changed.
enum Halt {
    Refused(Refusal),
    Failed(SourceError),
}

impl From<Refusal> for Halt {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<SourceError> for Halt {
    fn from(error: SourceError) -> Self {
        Self::Failed(error)
    }
}

/// The task as it is before the change, if there is one, and what is known about the files that it would run and about the logs
/// whose events would start it.
struct Found {
    definition: Option<TaskDefinition>,
    safety: Safety,
    logs: Vec<WatchedLog>,
}

fn examine(tasks: &mut dyn TaskControl, side: Side, commands: &[Command]) -> Result<Found, Halt> {
    let [command] = commands else { return Err(Refusal::Invalid.into()) };
    let definition = match (command, side) {
        // A definition can say anything: with more rights than those of the user, it is never accepted.
        (Command::RestoreTask { .. }, Side::Helper) => return Err(Refusal::Invalid.into()),
        (Command::CreateTask { draft, .. }, Side::App) if draft.run_as != RunAs::Me => {
            return Err(Refusal::Invalid.into());
        }
        (Command::CreateTask { path, .. } | Command::RestoreTask { path, .. }, _) => {
            match tasks.definition(path) {
                Err(SourceError::NotFound) => None,
                // It is there, although it cannot be read.
                Ok(_) | Err(SourceError::Denied) => return Err(Refusal::Exists.into()),
                Err(error) => return Err(error.into()),
            }
        }
        (Command::EditTask { path, .. } | Command::DeleteTask { path, .. }, _) => {
            match tasks.definition(path) {
                Err(SourceError::NotFound) => return Err(Refusal::Gone.into()),
                found => Some(found?),
            }
        }
        _ => return Err(Refusal::Invalid.into()),
    };
    let is_ordinary = definition.as_ref().is_none_or(|definition| definition.is_ordinary);
    if side == Side::App && !is_ordinary {
        // It was, when the change was sent here.
        return Err(Refusal::Different.into());
    }
    change::verify(&snapshot(command, definition.clone()), commands)?;
    let safety = match command {
        Command::CreateTask { draft, .. } | Command::EditTask { to: draft, .. }
            if side == Side::Helper && (draft.run_as.has_full_rights() || !is_ordinary) =>
        {
            tasks.safety(&draft.program)?
        }
        _ => Safety::Safe,
    };
    match safety {
        Safety::Replaceable(file) => Err(Refusal::Replaceable(file).into()),
        safety => {
            let logs = match command {
                Command::CreateTask { draft, .. } | Command::EditTask { to: draft, .. } => {
                    watched_logs(tasks, definition.as_ref(), draft)?
                }
                _ => Vec::new(),
            };
            Ok(Found { definition, safety, logs })
        }
    }
}

/// A question that was not there before has to be good for Windows: this is the last moment to say why it is not.
fn watched_logs(
    tasks: &mut dyn TaskControl,
    before: Option<&TaskDefinition>,
    draft: &TaskDraft,
) -> Result<Vec<WatchedLog>, SourceError> {
    let before = before.and_then(|definition| definition.draft.as_ref().ok());
    let mut logs: Vec<WatchedLog> = Vec::new();
    for question in draft.questions() {
        let is_new = !before.is_some_and(|before| before.questions().any(|old| old.is_same(question)));
        if !is_new && !draft.run_as.has_full_rights() {
            continue;
        }
        let found = match tasks.logs(question) {
            Err(error) if is_new => return Err(error),
            Err(_) => {
                let name = match question {
                    EventQuestion::Kind(kind) => kind.log.clone(),
                    EventQuestion::Written(_) => String::new(),
                };
                vec![WatchedLog { name, writers: LogWriters::Unknown }]
            }
            Ok(found) => found,
        };
        for log in found {
            if !logs.iter().any(|other| other.name.eq_ignore_ascii_case(&log.name)) {
                logs.push(log);
            }
        }
    }
    Ok(logs)
}

/// Only what matters for the rules: this task, or that there is none with its name.
fn snapshot(command: &Command, definition: Option<TaskDefinition>) -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.tasks_progress.listed = true;
    if let (EntryId::Task(path), Some(definition)) = (command.entry(), definition) {
        snapshot.tasks.push(Arc::new(Task {
            path,
            status: Loadable::Pending,
            definition: Loadable::Ready(definition),
            provenance: Loadable::Pending,
        }));
    }
    snapshot
}

fn try_make(tasks: &mut dyn TaskControl, side: Side, commands: &[Command]) -> Result<(), Halt> {
    let found = examine(tasks, side, commands)?;
    let [command] = commands else { return Err(Refusal::Invalid.into()) };
    if side == Side::Helper && must_ask(command, &found) {
        let user = tasks.user_name();
        if !tasks.confirm(&question(command, &found, &user)) {
            return Err(Refusal::Declined.into());
        }
        // The answer can take a long time, and it was about the PC as it was before.
        examine(tasks, side, commands)?;
    }
    execute(tasks, command)
}

/// What can be put back does not need a second yes; what is written by a program with administrator rights always does.
fn must_ask(command: &Command, found: &Found) -> bool {
    match (command, &found.definition) {
        (Command::DeleteTask { path, .. }, Some(definition)) => {
            task_plan::why_final(path, definition).is_some()
        }
        _ => true,
    }
}

fn execute(tasks: &mut dyn TaskControl, command: &Command) -> Result<(), Halt> {
    match command {
        Command::CreateTask { path, draft } => {
            tasks.create(path, draft)?;
            if !is_now(tasks, path, draft) {
                // It is ours, and it is not what the user accepted.
                let _ = tasks.delete(path);
                return Err(not_kept());
            }
        }
        Command::EditTask { path, to, .. } => {
            tasks.edit(path, to)?;
            if !is_now(tasks, path, to) {
                return Err(not_kept());
            }
        }
        Command::DeleteTask { path, .. } => {
            tasks.delete(path)?;
            match tasks.definition(path) {
                Err(SourceError::NotFound) => {}
                // "Access denied" as an answer means that nothing was changed: here it is not so sure.
                Ok(_) | Err(SourceError::Denied) => return Err(not_kept()),
                Err(error) => return Err(error.into()),
            }
        }
        Command::RestoreTask { path, xml } => {
            tasks.restore(path, xml)?;
            if !tasks.definition(path).is_ok_and(|definition| definition.is_ordinary) {
                let _ = tasks.delete(path);
                return Err(not_kept());
            }
        }
        _ => return Err(Refusal::Invalid.into()),
    }
    Ok(())
}

fn is_now(tasks: &mut dyn TaskControl, path: &TaskPath, draft: &TaskDraft) -> bool {
    tasks.definition(path).is_ok_and(|definition| definition.draft.is_ok_and(|now| now.is_same(draft)))
}

/// Our own explanation, not an error of Windows.
fn not_kept() -> Halt {
    Halt::Failed(SourceError::Failed(Problem { code: 0, message: "Windows did not keep the change.".into() }))
}

/// What the user reads in the window of the program with administrator rights. Everything that decides what will run is there,
/// each thing on its own line, and nothing can look like another line.
fn question(command: &Command, found: &Found, user: &str) -> String {
    let mut lines = Vec::new();
    let end = match (command, &found.definition) {
        (Command::CreateTask { path, draft }, _) => {
            lines.push(format!("New task: {}", shown(&path.0)));
            describe(&mut lines, draft, user, found);
            "Create this task?"
        }
        (Command::EditTask { path, from, to }, definition) => {
            lines.push(format!("Task to change: {}", shown(&path.0)));
            let settings = words::draft(from).into_iter().zip(words::draft(to));
            let changed: Vec<&str> =
                settings.filter(|(from, to)| from != to).map(|((name, _), _)| name).collect();
            lines.push(format!("What changes: {}", changed.join(", ").to_lowercase().replace("pc", "PC")));
            lines.push(String::new());
            lines.push("As it will be:".into());
            describe(&mut lines, to, user, found);
            let kept = definition.as_ref().map_or(&[][..], |definition| &definition.kept);
            if !kept.is_empty() {
                lines.push(format!("Other settings, which stay: {}", shown(&kept.join(", "))));
            }
            "Save these changes?"
        }
        (Command::DeleteTask { path, .. }, Some(definition)) => {
            lines.push(format!("Task to delete: {}", shown(&path.0)));
            let actions = definition.actions.iter().map(words::action);
            list(&mut lines, "What it does", actions.collect(), "nothing", MAX_SHOWN_TEXT);
            lines.push(format!("Account: {}", shown(&definition.account)));
            let starts = definition.triggers.iter().map(words::trigger);
            list(&mut lines, "Starts", starts.collect(), "only when somebody asks", MAX_SHOWN_TEXT);
            lines.push(String::new());
            let reason = task_plan::why_final(path, definition).unwrap_or_default();
            lines.push(format!("It cannot be undone. {}", shown(&reason)));
            "Delete this task?"
        }
        _ => "Continue?",
    };
    lines.push(String::new());
    lines.push(end.into());
    lines.join("\n")
}

fn describe(lines: &mut Vec<String>, draft: &TaskDraft, user: &str, found: &Found) {
    let or = |text: &str, empty: &str| if text.is_empty() { empty.to_owned() } else { shown(text) };
    let program = &draft.program;
    lines.push(format!("Program: {}", shown(&program.command)));
    lines.push(format!("Arguments: {}", or(&program.arguments, "none")));
    lines.push(format!("Start folder: {}", or(&program.folder, "chosen by Windows")));
    let (account, rights) = match draft.run_as {
        RunAs::Me => (or(user, "the user of the app"), "those of any program"),
        RunAs::MeWithFullRights => (or(user, "the user of the app"), "administrator, if the user has them"),
        RunAs::System => (words::run_as(draft.run_as).into(), "everything on this PC"),
        RunAs::LocalService | RunAs::NetworkService => {
            (words::run_as(draft.run_as).into(), "those of a service of Windows")
        }
    };
    lines.push(format!("Account: {account}"));
    lines.push(format!("Rights: {rights}"));
    let has_full_rights = draft.run_as.has_full_rights();
    // The question about an event can be long, and what is at its end counts as much as the rest: the draft was already checked,
    // so all of it fits in a few pages.
    let max = if has_full_rights { usize::MAX } else { MAX_SHOWN_TEXT };
    list(lines, "Starts", draft.starts.iter().map(words::start).collect(), "only when somebody asks", max);
    let values: Vec<String> =
        draft.events().flat_map(|event| &event.values).map(|value| value.words()).collect();
    if !values.is_empty() {
        let values = cut(&values.join("; "), max);
        lines.push(format!("Values for the program, chosen by whoever writes the event: {values}"));
    }
    if !draft.enabled {
        lines.push("It is disabled: it does not run until it is enabled.".into());
    }
    for log in found.logs.iter().filter(|_| has_full_rights) {
        let name = match log.name.as_str() {
            "" => "one of the logs of its question".into(),
            name => format!("the log “{}”", shown(name)),
        };
        let text = match log.writers {
            LogWriters::Protected => continue,
            LogWriters::Everybody => format!(
                "Every program can write in {name}: every program will be able to start this task, with these rights."
            ),
            LogWriters::Unknown => format!(
                "It is not known who can write in {name}: maybe every program, which could then start this task with these rights."
            ),
        };
        lines.push(String::new());
        lines.push(text);
    }
    if found.safety == Safety::Commands {
        lines.push(String::new());
        lines.push(
            "This program does whatever the arguments say, also with files that are not named here. Go on only if you understand them."
                .into(),
        );
    }
    if draft.run_as == RunAs::System {
        lines.push(String::new());
        lines.push("This program will be able to do anything on this PC.".into());
    }
}

/// A window has no room for more.
const MAX_LINES: usize = 8;

fn list(lines: &mut Vec<String>, name: &str, texts: Vec<String>, empty: &str, max: usize) {
    match &texts[..] {
        [] => lines.push(format!("{name}: {empty}")),
        [text] => lines.push(format!("{name}: {}", cut(text, max))),
        _ => {
            lines.push(format!("{name}:"));
            lines.extend(texts.iter().take(MAX_LINES).map(|text| format!("- {}", cut(text, max))));
            if texts.len() > MAX_LINES {
                lines.push(format!("- and {} more", texts.len() - MAX_LINES));
            }
        }
    }
}

/// Texts of tasks made by others can have anything: what cannot be seen becomes a question mark, and the rest is cut. Those of a
/// draft with full rights were already checked, and stay as they are.
fn shown(text: &str) -> String {
    cut(text, MAX_SHOWN_TEXT)
}

fn cut(text: &str, max: usize) -> String {
    let visible = |c| if is_hidden(c) { '?' } else { c };
    let mut shown: String = text.chars().take(max).map(visible).collect();
    if text.chars().count() > max {
        shown.push_str("...");
    }
    shown
}

#[cfg(test)]
#[path = "task_change_tests.rs"]
mod tests;
