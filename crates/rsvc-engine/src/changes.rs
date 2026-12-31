//! One change, from the history to Windows and back.

use crate::ChangeRequest;
use rsvc_core::{
    change::Command,
    history::{Outcome, Record},
    log_change::{LogCopy, ReadCopy, ToRead},
    model::Loadable,
    protocol::Answer,
    source::{ChangeError, ChangeSource, HistoryStore, Problem},
    time::LocalTime,
};

/// Nothing is changed unless it can be written in the history first.
pub fn make(
    source: &mut dyn ChangeSource,
    store: &mut dyn HistoryStore,
    request: ChangeRequest,
    time: LocalTime,
    started: impl FnOnce(&Record),
) -> Result<Record, Problem> {
    // Read again: another window of the app can have added something.
    let id = store.read()?.next_id();
    let ChangeRequest { name, commands, undoes } = request;
    let mut record = Record { id, time, name, commands, outcome: Outcome::Pending, undoes };
    store.add(&record)?;
    started(&record);
    let answer = match keep_definitions(store, id, &record.commands) {
        Ok(()) => source.execute(&record.commands),
        Err(problem) => Err(ChangeError::NotSent(problem)),
    };
    record.outcome = match answer {
        Ok(Answer::Done) => Outcome::Done,
        Ok(Answer::Copied(copy)) => Outcome::Copied(copy),
        Ok(Answer::Refused(refusal)) => Outcome::Refused(refusal),
        Ok(Answer::Failed { done, problem }) => Outcome::Failed { done, problem },
        Ok(Answer::Unfinished) => Outcome::Unfinished,
        Err(ChangeError::Declined) => Outcome::NotDone,
        Err(ChangeError::NotSent(problem)) => Outcome::Failed { done: 0, problem },
        Err(ChangeError::Lost) => Outcome::Interrupted,
    };
    // The change was made: if this line cannot be written, the next start will look at the PC, as after a crash.
    let _ = store.add(&record);
    Ok(record)
}

/// The time is of before the copy: what is written meanwhile could be missing.
pub fn read_log(
    source: &mut dyn ChangeSource,
    what: ToRead,
    old: Option<LogCopy>,
    time: LocalTime,
) -> ReadCopy {
    let explain = |message: String| Loadable::Failed(Problem { code: 0, message: message.into() });
    let copy = match source.read_log(&what) {
        Ok(Answer::Copied(copy)) => Loadable::Ready(copy),
        Ok(Answer::Refused(refusal)) => explain(refusal.to_string()),
        Ok(Answer::Failed { problem, .. }) | Err(ChangeError::NotSent(problem)) => Loadable::Failed(problem),
        Err(ChangeError::Declined) => Loadable::Denied,
        Ok(Answer::Done | Answer::Unfinished) | Err(ChangeError::Lost) => {
            explain("The program with administrator rights did not answer.".into())
        }
    };
    if copy.ready().is_some()
        && let Some(old) = old
    {
        source.forget_log(&old);
    }
    ReadCopy { what, copy, time: Some(time) }
}

/// A copy of what is going to be deleted, in a file that Windows can import: also when it cannot be undone from here.
fn keep_definitions(store: &mut dyn HistoryStore, id: u64, commands: &[Command]) -> Result<(), Problem> {
    for command in commands {
        if let Command::DeleteTask { path, xml, .. } = command {
            store.keep_definition(id, path.name(), xml).map_err(|Problem { code, message }| Problem {
                code,
                message: format!("It was not deleted, because a copy could not be kept first: {message}")
                    .into(),
            })?;
        }
    }
    Ok(())
}
