//! The long or occasional work of the tab "Event logs", on threads of its own: the views and the saved logs, saving, the
//! summary. The reading of the open log stays in [`crate::logs`], and never waits for these.

use rsvc_core::{
    event_library::{Library, LibraryChange, ViewDraft},
    event_save::{SaveRequest, Saved},
    event_summary::Summary,
    event_work::LogWork,
    log_properties::LogProperties,
    logs::LogName,
    source::SourceError,
};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogJob {
    /// Reads the views and the saved logs.
    Library,
    /// Answered by [`LogAnswer::Changed`], then by a whole [`LogAnswer::Library`].
    Change {
        change: u64,
        what: LibraryChange,
    },
    ReadView {
        read: u64,
        file: PathBuf,
    },
    WriteView {
        write: u64,
        view: Box<ViewDraft>,
        file: PathBuf,
    },
    /// One at a time: a second one waits for the first.
    Save {
        save: u64,
        request: SaveRequest,
    },
    CancelSave {
        save: u64,
    },
    /// Replaces the one before.
    Summary {
        summary: u64,
        logs: Vec<LogName>,
    },
    CancelSummary,
    /// The size of these logs, in groups.
    Sizes {
        sizes: u64,
        logs: Vec<LogName>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogAnswer {
    Library(Result<Library, SourceError>),
    Changed {
        change: u64,
        result: Result<(), SourceError>,
    },
    ViewRead {
        read: u64,
        result: Result<Box<ViewDraft>, SourceError>,
    },
    ViewWritten {
        write: u64,
        result: Result<(), SourceError>,
    },
    /// At most ten times each second.
    Saving {
        save: u64,
        events: u64,
    },
    /// `Ok(None)`: stopped by the user, and nothing was left on the disk.
    SaveDone {
        save: u64,
        result: Result<Option<Saved>, SourceError>,
    },
    /// At most ten times each second.
    Summing {
        summary: u64,
        events: u64,
    },
    /// Never sent for one that was stopped or replaced.
    SummaryDone {
        summary: u64,
        result: Result<Summary, SourceError>,
    },
    Sizes {
        sizes: u64,
        sizes_of: Vec<(LogName, Result<LogProperties, SourceError>)>,
        is_end: bool,
    },
}

/// Makes a new [`LogWork`] in the thread that uses it.
pub type WorkFactory = Arc<dyn Fn() -> Box<dyn LogWork> + Send + Sync>;

/// Runs the jobs until dropped. Dropping it stops the one that is running.
pub struct LogWorker {}

impl LogWorker {
    /// `publish` is called from the threads of the worker, and must not block.
    pub fn start(_factory: WorkFactory, _publish: impl Fn(LogAnswer) + Send + Sync + 'static) -> Self {
        Self {}
    }

    /// Never waits.
    pub fn ask(&self, _job: LogJob) {}
}
