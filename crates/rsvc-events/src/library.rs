//! The files where the Event Viewer keeps the views and the saved logs, read and written here too, so that the two
//! programs show the same list (`docs/events.md`).

use rsvc_core::{
    event_library::{Library, LibraryChange, ViewDraft},
    source::{Problem, SourceError},
};
use std::path::{Path, PathBuf};

/// The folders of the Event Viewer, and that of the app for the places seen last.
#[derive(Clone, Debug)]
pub struct Shelves {
    /// `%LOCALAPPDATA%\Microsoft\Event Viewer`.
    pub user: PathBuf,
    /// `%ProgramData%\Microsoft\Event Viewer`. Never written.
    pub shared: PathBuf,
    /// `%LOCALAPPDATA%\RustyWinAdmin`.
    pub app: PathBuf,
}

pub(crate) fn read(_shelves: &Shelves) -> Result<Library, SourceError> {
    Err(not_written())
}

pub(crate) fn change(_shelves: &Shelves, _change: &LibraryChange) -> Result<(), SourceError> {
    Err(not_written())
}

pub(crate) fn read_view(_file: &Path) -> Result<ViewDraft, SourceError> {
    Err(not_written())
}

pub(crate) fn write_view(_view: &ViewDraft, _file: &Path) -> Result<(), SourceError> {
    Err(not_written())
}

fn not_written() -> SourceError {
    SourceError::Failed(Problem { code: 0, message: "Not written yet.".into() })
}
