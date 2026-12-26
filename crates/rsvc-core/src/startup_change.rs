//! Turning the startup apps on and off: what a change would do, and the only way to make it. The reasons are in
//! `docs/startup.md`.

use crate::{
    change::{self, Change, Command, Effect, Offers, Plan, Refusal},
    model::{Loadable, Origin, Snapshot},
    protocol::Answer,
    row::EntryId,
    source::{Problem, SourceError, StartupControl},
    startup::{StartupEntry, StartupId, StartupPlace, StartupState},
    task_change::Side,
};
use std::sync::Arc;

pub fn is_startup(command: &Command) -> bool {
    matches!(command, Command::SetStartup { .. })
}

/// An entry of the user is never sent to the program with administrator rights: on a standard account that one runs as
/// another user, whose entries are not these.
pub fn side(id: &StartupId) -> Side {
    if id.place.is_for_everyone() { Side::Helper } else { Side::App }
}

fn find<'a>(snapshot: &'a Snapshot, id: &StartupId) -> Result<&'a StartupEntry, Refusal> {
    let found = snapshot.startup.iter().find(|entry| entry.id == *id);
    let missing = if snapshot.startup_progress.listed { Refusal::Gone } else { Refusal::StillReading };
    found.map(Arc::as_ref).ok_or(missing)
}

/// Whether it is on. An error if it cannot be changed.
fn is_on(entry: &StartupEntry) -> Result<bool, Refusal> {
    if entry.id.place.is_once() {
        return Err(Refusal::OnlyOnce);
    } else if !entry.id.place.has_switch() {
        return Err(Refusal::ByPolicy);
    }
    match &entry.state {
        Loadable::Ready(StartupState::On) => Ok(true),
        Loadable::Ready(StartupState::Off { .. }) => Ok(false),
        Loadable::Ready(StartupState::OnByPolicy | StartupState::OffByPolicy) => Err(Refusal::ByPolicy),
        Loadable::Pending => Err(Refusal::StillReading),
        Loadable::Ready(StartupState::Unknown) | Loadable::Denied | Loadable::Failed(_) => {
            Err(Refusal::NotKnown)
        }
    }
}

pub(crate) fn offers(snapshot: &Snapshot, id: &StartupId) -> Offers {
    let mut offers = Offers::default();
    match find(snapshot, id).and_then(is_on) {
        Ok(true) => offers.possible.push(Change::TurnOff),
        Ok(false) => offers.possible.push(Change::TurnOn),
        Err(refusal) => offers.refused.push(refusal),
    }
    offers
}

pub(crate) fn plan(snapshot: &Snapshot, id: &StartupId, changes: &[Change]) -> Result<Plan, Refusal> {
    let [change] = changes else { return Err(Refusal::Invalid) };
    let to = match change {
        Change::TurnOn => true,
        Change::TurnOff => false,
        _ => return Err(Refusal::Invalid),
    };
    let entry = find(snapshot, id)?;
    let from = is_on(entry)?;
    if from == to {
        return Err(Refusal::NothingToDo);
    }
    let runs = entry.runs.ready().cloned();
    let command = Command::SetStartup { id: id.clone(), runs: runs.clone(), from, to };
    let mut plan = Plan {
        entry: EntryId::Startup(id.clone()),
        name: entry.title.clone(),
        changes: changes.to_vec(),
        commands: vec![command],
        effects: Vec::new(),
        warnings: Vec::new(),
        notes: Vec::new(),
        also: None,
    };
    if to {
        explain_on(&mut plan, entry, runs);
    } else {
        explain_off(&mut plan, entry);
    }
    if id.place.is_for_everyone() {
        plan.notes.push("It changes for everyone who uses this PC.".into());
    }
    Ok(plan)
}

fn explain_on(plan: &mut Plan, entry: &StartupEntry, runs: Option<Arc<str>>) {
    match runs {
        Some(runs) => {
            let text = if entry.id.place.is_for_everyone() {
                "Windows will run this when anybody signs in:"
            } else {
                "Windows will run this when you sign in:"
            };
            plan.effects.push(Effect { text, names: vec![runs] });
        }
        None => plan.warnings.push("What it runs is not known, because it could not be read.".into()),
    }
    if entry.is_missing() == Some(true) {
        plan.warnings.push("Its program does not exist any more, so nothing will start.".into());
    } else if entry.provenance.ready().is_some_and(|found| found.origin == Origin::Unsigned) {
        plan.warnings.push("Its program has no valid signature, so nobody knows who made it.".into());
    }
    plan.notes.push("It starts from the next sign-in, not now.".into());
}

fn explain_off(plan: &mut Plan, entry: &StartupEntry) {
    if entry.provenance.ready().is_some_and(|found| found.origin == Origin::Windows) {
        plan.warnings.push(
            "It is part of Windows: something may not appear any more, such as the icon of Windows Security."
                .into(),
        );
    }
    plan.notes
        .push("It will not start from the next sign-in. If its program is open now, it stays open.".into());
    plan.notes.push("The program can turn itself on again, from its own settings or with an update.".into());
}

pub(crate) fn undo(snapshot: &Snapshot, command: &Command) -> Result<Option<Plan>, Refusal> {
    let Command::SetStartup { id, from, to, .. } = command else { return Ok(None) };
    let now = is_on(find(snapshot, id)?)?;
    if now == *from {
        return Err(Refusal::NothingToDo);
    } else if now != *to {
        return Err(Refusal::ChangedSince);
    }
    let change = if *from { Change::TurnOn } else { Change::TurnOff };
    plan(snapshot, id, &[change]).map(Some)
}

/// Whether the entry is as the command wants. `None`: not known.
pub(crate) fn is_in_place(snapshot: &Snapshot, command: &Command) -> Option<bool> {
    let Command::SetStartup { id, to, .. } = command else { return None };
    let entry = snapshot.startup.iter().find(|entry| entry.id == *id)?;
    entry.state.ready()?.is_on().map(|is_on| is_on == *to)
}

/// Reads the entry again and applies all the rules. Nothing is changed.
pub fn check(
    source: &mut dyn StartupControl,
    here: Side,
    commands: &[Command],
) -> Result<Result<(), Refusal>, SourceError> {
    let [Command::SetStartup { id, .. }] = commands else { return Ok(Err(Refusal::Invalid)) };
    if here == Side::Helper && side(id) != Side::Helper {
        return Ok(Err(Refusal::Invalid));
    }
    let entry = match source.entry(id) {
        Ok(entry) => entry,
        Err(SourceError::NotFound) => return Ok(Err(Refusal::Gone)),
        Err(error) => return Err(error),
    };
    let snapshot = Snapshot { startup: vec![Arc::new(entry)], ..Default::default() };
    Ok(change::verify(&snapshot, commands))
}

pub fn make(source: &mut dyn StartupControl, here: Side, commands: &[Command]) -> Answer {
    match check(source, here, commands) {
        Ok(Ok(())) => {}
        Ok(Err(refusal)) => return Answer::Refused(refusal),
        Err(error) => return Answer::Failed { done: 0, problem: error.into() },
    }
    let [Command::SetStartup { id, to, .. }] = commands else { return Answer::Refused(Refusal::Invalid) };
    let entry = source.set(id, *to).and_then(|()| source.entry(id));
    let problem = match entry {
        Ok(entry) if is_on(&entry) == Ok(*to) => return Answer::Done,
        Ok(_) => Problem { code: 0, message: "Windows did not keep the change.".into() },
        Err(error) => error.into(),
    };
    Answer::Failed { done: 0, problem }
}

/// The list of Windows with the entries of this place that are off. The same for the user and for the PC.
pub fn switches(place: StartupPlace) -> Option<&'static str> {
    match place {
        StartupPlace::UserRun | StartupPlace::PcRun => Some("Run"),
        StartupPlace::PcRun32 => Some("Run32"),
        StartupPlace::UserFolder | StartupPlace::PcFolder => Some("StartupFolder"),
        // A packaged app has a place of its own, and the others have none.
        _ => None,
    }
}

#[cfg(test)]
#[path = "startup_change_tests.rs"]
mod tests;
