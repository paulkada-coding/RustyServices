//! The long or occasional work of the tab "Event logs", apart from the reading of the open log.

use crate::{
    event_library::{Library, LibraryChange, ViewDraft},
    event_save::{SaveRequest, Saved},
    event_summary::Summary,
    log_properties::LogProperties,
    logs::LogName,
    source::SourceError,
};
use std::{ops::ControlFlow, path::Path};

/// Told how many events are done; it answers whether to go on.
pub type Progress<'a> = &'a mut dyn FnMut(u64) -> ControlFlow<()>;

/// Used by one worker thread for each job.
pub trait LogWork {
    /// Fails only as a whole: a single file that cannot be read is in [`Library::unreadable`].
    fn library(&mut self) -> Result<Library, SourceError>;
    fn change(&mut self, change: &LibraryChange) -> Result<(), SourceError>;
    /// A view exported by the app or by the Event Viewer, or a bare `<QueryList>`.
    fn read_view(&mut self, file: &Path) -> Result<ViewDraft, SourceError>;
    fn write_view(&mut self, view: &ViewDraft, file: &Path) -> Result<(), SourceError>;
    /// `Ok(None)`: stopped by the user. What was at the target is replaced only by a complete file.
    fn save(&mut self, request: &SaveRequest, progress: Progress) -> Result<Option<Saved>, SourceError>;
    /// `Ok(None)`: stopped.
    fn summary(&mut self, logs: &[LogName], progress: Progress) -> Result<Option<Summary>, SourceError>;
    /// For the sizes in the summary.
    fn properties(&mut self, log: &LogName) -> Result<LogProperties, SourceError>;
}
