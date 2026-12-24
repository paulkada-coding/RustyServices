//! One change, from the history to Windows and back.

use crate::ChangeRequest;
use rsvc_core::{
    history::{Outcome, Record},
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
    record.outcome = match source.execute(&record.commands) {
        Ok(Answer::Done) => Outcome::Done,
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
