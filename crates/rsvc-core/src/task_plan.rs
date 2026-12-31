//! What creating, editing and deleting a task would do. Like [`crate::change`], of which it is a part: nothing here changes
//! anything, and the program with administrator rights applies the same rules again.

use crate::{
    change::{Change, Command, Effect, Plan, Refusal},
    command::{self, Host},
    history::Outcome,
    model::{Loadable, Origin, Snapshot, Task, TaskDefinition, TaskPath, TaskState},
    policy::{self, TaskClass},
    row::EntryId,
    task_draft::{Flaw, RunAs, TaskDraft, check_path},
    task_event::{EventQuestion, EventStart, LogWriters, usual_writers},
    words,
};
use std::sync::Arc;

/// Whether the change is one of those planned here.
pub(crate) fn is_definition(change: &Change) -> bool {
    matches!(
        change,
        Change::CreateTask(_) | Change::EditTask(_) | Change::DeleteTask | Change::RestoreTask(_)
    )
}

/// It stays alone in its request.
pub(crate) fn plan(snapshot: &Snapshot, entry: &EntryId, changes: &[Change]) -> Result<Plan, Refusal> {
    let ([change], EntryId::Task(path)) = (changes, entry) else { return Err(Refusal::Invalid) };
    if policy::task(path) == TaskClass::Windows {
        return Err(Refusal::TaskOfWindows);
    }
    let mut plan = Plan {
        entry: entry.clone(),
        name: path.name().into(),
        changes: changes.to_vec(),
        commands: Vec::new(),
        effects: Vec::new(),
        warnings: Vec::new(),
        notes: Vec::new(),
        also: None,
    };
    let command = match change {
        Change::CreateTask(draft) => create(&mut plan, snapshot, path, draft)?,
        Change::EditTask(to) => edit(&mut plan, snapshot, path, to)?,
        Change::DeleteTask => delete(&mut plan, snapshot, path)?,
        Change::RestoreTask(xml) => restore(&mut plan, snapshot, path, xml)?,
        _ => return Err(Refusal::Invalid),
    };
    plan.commands.push(command);
    Ok(plan)
}

/// What can be edited now, or why nothing can.
pub(crate) fn editable(snapshot: &Snapshot, path: &TaskPath) -> Result<TaskDraft, Refusal> {
    if policy::task(path) == TaskClass::Windows {
        return Err(Refusal::TaskOfWindows);
    }
    let (_, definition) = existing(snapshot, path)?;
    definition.draft.clone().map_err(Refusal::Uneditable)
}

/// `command` was executed. `Ok(None)`: it leaves nothing that can be undone.
pub(crate) fn undo(snapshot: &Snapshot, command: &Command) -> Result<Option<Plan>, Refusal> {
    let (path, change) = match command {
        Command::CreateTask { path, draft } => {
            let definition = match existing(snapshot, path) {
                Err(Refusal::Gone) if snapshot.tasks_progress.listed => return Err(Refusal::NothingToDo),
                Err(Refusal::Gone) => return Err(Refusal::StillReading),
                found => found?.1,
            };
            // What somebody wrote in it later is not thrown away.
            if !definition.draft.as_ref().is_ok_and(|now| now.is_same_but_enabled(draft)) {
                return Err(Refusal::ChangedSince);
            }
            (path, Change::DeleteTask)
        }
        Command::EditTask { path, from, to } => {
            let (_, definition) = existing(snapshot, path)?;
            let now = definition.draft.as_ref().map_err(|_| Refusal::ChangedSince)?;
            if now.is_same(from) {
                return Err(Refusal::NothingToDo);
            } else if !now.is_same(to) {
                return Err(Refusal::ChangedSince);
            }
            (path, Change::EditTask(from.clone()))
        }
        Command::DeleteTask { path, was, xml } => {
            if existing(snapshot, path).is_ok_and(|(_, definition)| definition.xml == *xml) {
                return Err(Refusal::NothingToDo);
            }
            (path, way_back(was.as_ref(), xml).ok_or(Refusal::CannotRestore)?)
        }
        _ => return Ok(None),
    };
    plan(snapshot, &EntryId::Task(path.clone()), &[change]).map(Some)
}

/// Whether an undo has a chance. Something else can still prevent it, such as a later change.
pub(crate) fn is_undoable(command: &Command) -> bool {
    match command {
        Command::CreateTask { .. } => true,
        // The task could have had something that is refused now, such as `%windir%` with full rights.
        Command::EditTask { from, to, .. } => from.check().is_ok() && keeps_values(to, from),
        Command::DeleteTask { was, xml, .. } => way_back(was.as_ref(), xml).is_some(),
        // It can be deleted again like any other.
        _ => false,
    }
}

/// Whether what the command sets is there now. `None`: not known.
pub(crate) fn is_in_place(snapshot: &Snapshot, command: &Command) -> Option<bool> {
    let is_there = |path: &TaskPath| match find(snapshot, path) {
        Some(_) => Some(true),
        // Its folder could not be read, or not everything was listed yet.
        None => (is_free(snapshot, path) == Ok(())).then_some(false),
    };
    let now = |path: &TaskPath| find(snapshot, path)?.definition.ready()?.draft.as_ref().ok();
    match command {
        Command::CreateTask { path, draft } => {
            // If there is another one, it is not known whether it was already there.
            if is_there(path)? { now(path)?.is_same(draft).then_some(true) } else { Some(false) }
        }
        Command::EditTask { path, from, to } => {
            let now = now(path)?;
            if now.is_same(to) { Some(true) } else { now.is_same(from).then_some(false) }
        }
        Command::DeleteTask { path, .. } => is_there(path).map(|is_there| !is_there),
        Command::RestoreTask { path, .. } => is_there(path),
        _ => None,
    }
}

/// What the history can use to put back a deleted task. An ordinary one goes back exactly as it was, because the app writes it by
/// itself; the program with administrator rights accepts only a draft.
pub(crate) fn way_back(was: Option<&TaskDraft>, xml: &Arc<str>) -> Option<Change> {
    match was {
        Some(draft) if draft.run_as.has_full_rights() => Some(Change::CreateTask(draft.clone())),
        Some(_) => Some(Change::RestoreTask(xml.clone())),
        None => looks_ordinary(xml).then(|| Change::RestoreTask(xml.clone())),
    }
}

/// For a task that has no draft, long after it was deleted. In a definition the texts written by people cannot contain `<`, so
/// they cannot pretend. If it was of another user, Windows or `TaskControl::restore` says no.
fn looks_ordinary(xml: &str) -> bool {
    xml.contains("<LogonType>InteractiveToken</LogonType>")
        && !xml.contains("<RunLevel>HighestAvailable</RunLevel>")
        && !xml.contains("<GroupId>")
}

/// The draft from which the task could be made again, if it says everything about it.
fn whole(path: &TaskPath, definition: &TaskDefinition) -> Option<TaskDraft> {
    let draft = definition.draft.as_ref().ok()?;
    let is_whole = definition.kept.is_empty()
        && draft.check().is_ok()
        && draft.events().all(|event| event.values.is_empty())
        && check_path(path).is_ok();
    is_whole.then(|| draft.clone())
}

/// Why a deletion could not be undone from here. `None`: it can.
pub(crate) fn why_final(path: &TaskPath, definition: &TaskDefinition) -> Option<String> {
    let was = whole(path, definition);
    let has_full_rights = was.as_ref().is_some_and(|draft| draft.run_as.has_full_rights());
    if way_back(was.as_ref(), &definition.xml).is_some() && (definition.is_ordinary || has_full_rights) {
        return None;
    }
    Some(match &definition.draft {
        Err(reason) => reason.to_string(),
        Ok(_) if !definition.kept.is_empty() => {
            format!("It has settings that this app cannot write: {}.", definition.kept.join(", "))
        }
        Ok(draft) => match (draft.check(), check_path(path)) {
            (Err(flaw), _) | (_, Err(flaw)) => format!("This app would not accept it as it is now. {flaw}"),
            _ if draft.events().any(|event| !event.values.is_empty()) => Flaw::EventValues.to_string(),
            _ => "This app does not know everything that it has.".into(),
        },
    })
}

fn find<'a>(snapshot: &'a Snapshot, path: &TaskPath) -> Option<&'a Task> {
    snapshot.tasks.iter().find(|task| task.path == *path).map(|task| &**task)
}

fn existing<'a>(snapshot: &'a Snapshot, path: &TaskPath) -> Result<(&'a Task, &'a TaskDefinition), Refusal> {
    let task = find(snapshot, path).ok_or(Refusal::Gone)?;
    match &task.definition {
        Loadable::Ready(definition) => Ok((task, definition)),
        Loadable::Pending => Err(Refusal::StillReading),
        Loadable::Denied | Loadable::Failed(_) => Err(Refusal::NotKnown),
    }
}

/// Whether there is certainly no task with this name. Windows does not distinguish upper and lower case.
fn is_free(snapshot: &Snapshot, path: &TaskPath) -> Result<(), Refusal> {
    let key = path.0.to_lowercase();
    let progress = &snapshot.tasks_progress;
    if snapshot.tasks.iter().any(|task| task.path.0.to_lowercase() == key) {
        Err(Refusal::Exists)
    } else if !progress.listed {
        Err(Refusal::StillReading)
    } else if progress.unreadable_folders.iter().any(|folder| path.is_inside(&folder.path)) {
        Err(Refusal::NotKnown)
    } else {
        Ok(())
    }
}

fn create(
    plan: &mut Plan,
    snapshot: &Snapshot,
    path: &TaskPath,
    draft: &TaskDraft,
) -> Result<Command, Refusal> {
    check_path(path).map_err(Refusal::Flaw)?;
    draft.check().map_err(Refusal::Flaw)?;
    if draft.events().any(|event| !event.values.is_empty()) {
        return Err(Refusal::Flaw(Flaw::EventValues));
    }
    is_free(snapshot, path)?;
    let program = &draft.program;
    let mut runs: Vec<Arc<str>> = vec![program.command.as_str().into()];
    if !program.arguments.is_empty() {
        runs.push(format!("with these arguments: {}", program.arguments).into());
    }
    if !program.folder.is_empty() {
        runs.push(format!("starting in {}", program.folder).into());
    }
    plan.effects.push(Effect { text: "It will run this program:", names: runs });
    let mut starts: Vec<Arc<str>> = draft.starts.iter().map(|start| words::start(start).into()).collect();
    if starts.is_empty() {
        starts.push("Only when somebody asks".into());
    }
    plan.effects.push(Effect { text: "It will start:", names: starts });
    let account = vec![words::run_as(draft.run_as).into()];
    plan.effects.push(Effect { text: "It will run with this account:", names: account });
    // The usual ones say nothing new.
    let usual = TaskDraft { options: Default::default(), ..draft.clone() };
    let settings = words::draft(draft).into_iter().zip(words::draft(&usual));
    let settings = settings.filter(|(chosen, usual)| chosen != usual);
    let settings: Vec<Arc<str>> =
        settings.map(|((name, chosen), _)| format!("{name}: {chosen}").into()).collect();
    if !settings.is_empty() {
        plan.effects.push(Effect { text: "It will have these settings:", names: settings });
    }
    if !draft.run_as.is_service_account() {
        plan.notes.push("It runs only while you are signed in.".into());
    }
    warn_about_draft(plan, path, draft);
    if policy::task(path) == TaskClass::Microsoft {
        plan.warnings.push("It is in the folder of the programs of Microsoft.".into());
    }
    if !draft.enabled {
        plan.notes.push("It will be disabled: it does not run until it is enabled.".into());
    }
    Ok(Command::CreateTask { path: path.clone(), draft: draft.clone() })
}

fn edit(plan: &mut Plan, snapshot: &Snapshot, path: &TaskPath, to: &TaskDraft) -> Result<Command, Refusal> {
    let (task, definition) = existing(snapshot, path)?;
    let from = definition.draft.clone().map_err(Refusal::Uneditable)?;
    // An ordinary task never gets more rights in this way: it would keep whatever else a program wrote in it.
    if from.run_as != to.run_as {
        return Err(Refusal::Invalid);
    } else if from.is_same(to) {
        return Err(Refusal::NothingToDo);
    }
    to.check().map_err(Refusal::Flaw)?;
    if !keeps_values(&from, to) {
        return Err(Refusal::Flaw(Flaw::EventValues));
    }
    let before = words::draft(&from).into_iter().zip(words::draft(to));
    let differences = before.filter(|(before, after)| before != after);
    let differences: Vec<Arc<str>> = differences
        .map(|((name, before), (_, after))| format!("{name}: from {before} to {after}").into())
        .collect();
    plan.effects.push(Effect { text: "This will change:", names: differences });
    if !definition.kept.is_empty() {
        let kept = definition.kept.iter().map(|name| name.as_str().into()).collect();
        plan.effects.push(Effect { text: "It has other settings, which stay as they are:", names: kept });
    }
    warn_about_draft(plan, path, to);
    warn_about_maker(plan, snapshot, task, definition, "or write the task again as it was");
    if let Err(flaw) = from.check() {
        plan.notes.push(format!(
            "This cannot be undone from here, because this app would not accept the task as it is now. {flaw}"
        ));
    } else if !keeps_values(to, &from) {
        plan.notes.push(format!("This cannot be undone from here. {}", Flaw::EventValues));
    }
    note_running(plan, task);
    Ok(Command::EditTask { path: path.clone(), from, to: to.clone() })
}

fn delete(plan: &mut Plan, snapshot: &Snapshot, path: &TaskPath) -> Result<Command, Refusal> {
    let (task, definition) = existing(snapshot, path)?;
    let actions = definition.actions.iter().map(|action| words::action(action).into()).collect();
    plan.effects.push(Effect { text: "It will not do this any more:", names: actions });
    if !definition.triggers.is_empty() {
        let starts = definition.triggers.iter().map(|trigger| words::trigger(trigger).into()).collect();
        plan.effects.push(Effect { text: "This is when it started:", names: starts });
    }
    warn_about_maker(plan, snapshot, task, definition, "or make the task again");
    match why_final(path, definition) {
        None => plan.notes.push("It can be undone from the history.".into()),
        Some(reason) => plan.warnings.push(format!("It cannot be undone from here. {reason}")),
    }
    plan.notes.push("A copy of its definition is kept in a file, which Windows can import.".into());
    plan.notes.push("What is known about its past runs is lost, also after an undo.".into());
    note_running(plan, task);
    let was = whole(path, definition);
    Ok(Command::DeleteTask { path: path.clone(), was, xml: definition.xml.clone() })
}

fn restore(
    plan: &mut Plan,
    snapshot: &Snapshot,
    path: &TaskPath,
    xml: &Arc<str>,
) -> Result<Command, Refusal> {
    is_free(snapshot, path)?;
    plan.notes
        .push("It will be as it was when it was deleted, without what was known about its runs.".into());
    Ok(Command::RestoreTask { path: path.clone(), xml: xml.clone() })
}

/// Whether the values of the events that `to` gives to its program are already there, in the same order: only so they can stay
/// as they are.
fn keeps_values(from: &TaskDraft, to: &TaskDraft) -> bool {
    let mut present = from.events().map(|event| &event.values);
    let mut wanted = to.events().map(|event| &event.values).filter(|values| !values.is_empty());
    wanted.all(|values| present.any(|others| others == values))
}

/// Who can start it, and how often: an event is not chosen by the user.
fn warn_about_events(plan: &mut Plan, path: &TaskPath, draft: &TaskDraft) {
    let mut add = |warning: String| {
        if !plan.warnings.contains(&warning) {
            plan.warnings.push(warning);
        }
    };
    for EventStart { question, .. } in draft.events() {
        let (log, writers) = match question {
            EventQuestion::Kind(kind) => (format!("the log “{}”", kind.log), usual_writers(&kind.log)),
            EventQuestion::Written(_) => ("one of the logs of its question".into(), LogWriters::Unknown),
        };
        if draft.run_as.has_full_rights() {
            match writers {
                LogWriters::Protected => {}
                LogWriters::Everybody => add(format!(
                    "Every program can write in {log}: every program will be able to start this task, with the rights chosen here."
                )),
                LogWriters::Unknown => add(format!(
                    "If every program can write in {log}, every program will be able to start this task, with the rights chosen here. The window that asks you to confirm says whether it is so."
                )),
            }
        }
        if matches!(question, EventQuestion::Kind(kind) if kind.is_any()) {
            add(format!(
                "Everything that is written in {log} starts it: it can be thousands of times a day."
            ));
        }
        if question.finds_task(path) {
            add("Windows writes there also the runs of this task: it could start itself again and again."
                .into());
        }
    }
    for event in draft.events().filter(|event| !event.values.is_empty()) {
        let text = format!(
            "It gives to its program these values of the event, chosen by whoever writes it: {}. This app leaves them as they are.",
            event.value_names()
        );
        if draft.run_as.has_full_rights() { plan.warnings.push(text) } else { plan.notes.push(text) }
    }
}

fn warn_about_draft(plan: &mut Plan, path: &TaskPath, draft: &TaskDraft) {
    let program = &draft.program;
    if command::target(&program.command, &program.arguments).host == Host::Shell {
        plan.warnings.push(format!(
            "“{}” does whatever it is told: be sure of the commands in the arguments, and of the files that they use.",
            command::file_name(&program.command)
        ));
    }
    match draft.run_as {
        RunAs::System => plan
            .warnings
            .push("Local System can do anything on this PC: choose it only for a program you trust.".into()),
        RunAs::MeWithFullRights => plan.warnings.push(
            "It will have administrator rights, if you have them, without asking for permission each time."
                .into(),
        ),
        RunAs::Me | RunAs::LocalService | RunAs::NetworkService => {}
    }
    warn_about_events(plan, path, draft);
    if draft.run_as.has_full_rights() {
        plan.notes.push("You will be asked to confirm it again, in a separate window.".into());
    }
    if !program.arguments.is_empty() {
        plan.notes.push(
            "The arguments can be read in Windows and in the history: do not write passwords there.".into(),
        );
    }
}

/// `consequence` completes "it may stop updating, ...".
fn warn_about_maker(
    plan: &mut Plan,
    snapshot: &Snapshot,
    task: &Task,
    definition: &TaskDefinition,
    consequence: &str,
) {
    if policy::task(&task.path) == TaskClass::Microsoft {
        plan.warnings.push(format!(
            "It is in the folder of the programs of Microsoft: one of them may stop updating, {consequence}."
        ));
        return;
    }
    if was_made_here(snapshot, &task.path) {
        return;
    }
    let maker = match task.provenance.ready().map(|found| &found.origin) {
        Some(Origin::ThirdParty(name)) => &**name,
        Some(Origin::Microsoft | Origin::Windows) => "Microsoft",
        Some(Origin::Unsigned | Origin::Through(_)) | None => {
            let author = match definition.author.as_str() {
                "" => String::new(),
                author => format!("Its declared author is “{author}”. "),
            };
            plan.notes.push(format!(
                "{author}If a program made this task, that program may stop updating, {consequence}."
            ));
            return;
        }
    };
    plan.warnings.push(format!(
        "It runs a program of “{maker}”. If that program made this task, it may stop updating, {consequence}."
    ));
}

/// According to the history. A deleted task that was put back is still of who made it first.
fn was_made_here(snapshot: &Snapshot, path: &TaskPath) -> bool {
    let entry = EntryId::Task(path.clone());
    let mut was_put_back = false;
    for record in snapshot.changes.history.records.iter().rev() {
        if record.outcome != Outcome::Done {
            continue;
        }
        for command in record.commands.iter().filter(|command| command.entry() == entry) {
            match command {
                Command::CreateTask { .. } if record.undoes.is_none() => return true,
                Command::CreateTask { .. } | Command::RestoreTask { .. } => was_put_back = true,
                Command::DeleteTask { .. } if was_put_back => was_put_back = false,
                Command::DeleteTask { .. } => return false,
                _ => {}
            }
        }
    }
    false
}

fn note_running(plan: &mut Plan, task: &Task) {
    let state = task.status.ready().map(|status| status.state);
    if matches!(state, Some(TaskState::Running | TaskState::Queued)) {
        plan.notes.push("The run in progress goes on.".into());
    }
}

#[cfg(test)]
#[path = "task_plan_tests.rs"]
pub(crate) mod tests;
