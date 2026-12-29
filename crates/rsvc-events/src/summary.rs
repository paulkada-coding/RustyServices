//! Counts the events of many logs for the page "Summary".

use rsvc_core::{
    event_summary::Summary,
    event_work::Progress,
    logs::LogName,
    source::{Problem, SourceError},
};

pub(crate) fn summary(_logs: &[LogName], _progress: Progress) -> Result<Option<Summary>, SourceError> {
    Err(SourceError::Failed(Problem { code: 0, message: "Not written yet.".into() }))
}
