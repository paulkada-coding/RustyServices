//! The long or occasional work of the tab "Event logs", on this PC.

use crate::{
    library::{self, Shelves},
    logs::WindowsLogs,
    save, summary,
};
use rsvc_core::{
    event_library::{Library, LibraryChange, ViewDraft},
    event_save::{SaveRequest, Saved},
    event_summary::Summary,
    event_work::{LogWork, Progress},
    log_properties::LogProperties,
    logs::{LogName, LogSource as _},
    source::SourceError,
};
use std::path::Path;

pub struct WindowsLogWork {
    shelves: Shelves,
}

impl WindowsLogWork {
    pub fn new(shelves: Shelves) -> Self {
        Self { shelves }
    }
}

impl LogWork for WindowsLogWork {
    fn library(&mut self) -> Result<Library, SourceError> {
        library::read(&self.shelves)
    }

    fn change(&mut self, change: &LibraryChange) -> Result<(), SourceError> {
        library::change(&self.shelves, change)
    }

    fn read_view(&mut self, file: &Path) -> Result<ViewDraft, SourceError> {
        library::read_view(file)
    }

    fn write_view(&mut self, view: &ViewDraft, file: &Path) -> Result<(), SourceError> {
        library::write_view(view, file)
    }

    fn save(&mut self, request: &SaveRequest, progress: Progress) -> Result<Option<Saved>, SourceError> {
        save::save(request, progress)
    }

    fn summary(&mut self, logs: &[LogName], progress: Progress) -> Result<Option<Summary>, SourceError> {
        summary::summary(logs, progress)
    }

    fn properties(&mut self, log: &LogName) -> Result<LogProperties, SourceError> {
        WindowsLogs::default().properties(log)
    }
}
