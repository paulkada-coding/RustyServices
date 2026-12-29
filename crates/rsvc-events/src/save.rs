//! Saves the events of a log, a view or a file in one of the four formats of the Event Viewer.

use rsvc_core::{
    event_save::{SaveRequest, Saved},
    event_work::Progress,
    source::{Problem, SourceError},
};

pub(crate) fn save(_request: &SaveRequest, _progress: Progress) -> Result<Option<Saved>, SourceError> {
    Err(SourceError::Failed(Problem { code: 0, message: "Not written yet.".into() }))
}
