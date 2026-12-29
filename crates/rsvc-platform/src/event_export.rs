//! Has Windows write events in a new `.evtx` file. The logs are only read.

use crate::error::source_error;
use rsvc_core::source::{Problem, SourceError};
use std::path::Path;
use windows::{
    Win32::{
        Globalization::GetUserDefaultUILanguage,
        System::EventLog::{
            EvtArchiveExportedLog, EvtExportLog, EvtExportLogChannelPath, EvtExportLogFilePath,
            EvtExportLogTolerateQueryErrors,
        },
    },
    core::{HSTRING, PCWSTR},
};

/// Where the events are taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFrom<'a> {
    /// One log. The question, if there is one, names it.
    Log(&'a str),
    /// A saved log. The question must not name it, as in [`crate::event_lines::Channel::open_file`].
    File(&'a str),
    /// Those that the question names. What Windows refuses to read is left out.
    View,
    /// The same, but if Windows refuses one of them nothing is written.
    Exactly,
}

/// Writes in `target`, a whole path of a file that does not exist, the events that satisfy `query`: a `<QueryList>`, or all of
/// them. It cannot be stopped, and Windows says nothing until the end: who wants to stop has to ask for less at a time.
pub fn export(from: ExportFrom, query: Option<&str>, target: &Path) -> Result<(), SourceError> {
    let (path, flags) = match from {
        // The question already names the log.
        ExportFrom::Log(name) => (query.is_none().then_some(name), EvtExportLogChannelPath.0),
        ExportFrom::File(path) => (Some(path), EvtExportLogFilePath.0),
        ExportFrom::View => (None, EvtExportLogChannelPath.0 | EvtExportLogTolerateQueryErrors.0),
        ExportFrom::Exactly => (None, EvtExportLogChannelPath.0),
    };
    if path.is_none() && query.is_none() {
        let message = "There is nothing to ask to Windows.".into();
        return Err(SourceError::Failed(Problem { code: 0, message }));
    }
    let path = path.map(HSTRING::from);
    let path = path.as_ref().map_or(PCWSTR::null(), |path| PCWSTR(path.as_ptr()));
    let query = HSTRING::from(query.unwrap_or("*"));
    let target = HSTRING::from(target);
    // SAFETY: `path` borrows a text that, as the other two, lives until the end of the call.
    unsafe { EvtExportLog(None, path, &query, &target, flags) }.map_err(source_error)
}

/// Adds the sentences of its events, in the language of the user, for a PC without the same programs. Windows writes them in
/// `LocaleMetaData\<name>_<language>.MTA`, next to the file, and looks for them there by that name.
pub fn add_sentences(file: &Path) -> Result<(), SourceError> {
    let file = HSTRING::from(file);
    // SAFETY: no input. The language alone is also the identifier of its usual form, which is what is wanted here.
    let language = u32::from(unsafe { GetUserDefaultUILanguage() });
    // SAFETY: the path lives until the end of the call.
    unsafe { EvtArchiveExportedLog(None, &file, language, 0) }.map_err(source_error)
}

/// They write only in the temporary folder, and work on any PC.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_lines::file_events;
    use std::path::PathBuf;

    fn target(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rsvc-export-{name}-{}.evtx", std::process::id()))
    }

    const FEW: &str = "<QueryList><Query Id=\"0\"><Select Path=\"System\">\
        *[System[EventID=1 and EventID=2]]</Select></Query></QueryList>";

    #[test]
    fn a_file_that_windows_opens_again() {
        let file = target("few");
        export(ExportFrom::Log("System"), Some(FEW), &file).unwrap();
        let events = file_events(&file.to_string_lossy());
        // It is never written over.
        let again = export(ExportFrom::View, Some(FEW), &file);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(events, Ok(0));
        assert!(matches!(&again, Err(SourceError::Failed(problem)) if problem.code == 80), "{again:?}");
    }

    #[test]
    fn what_cannot_be_read_leaves_no_file() {
        let file = target("none");
        assert!(export(ExportFrom::Log("No-Such-Log-Of-RustyWinAdmin"), None, &file).is_err());
        assert!(export(ExportFrom::Exactly, Some("not a question"), &file).is_err());
        assert!(export(ExportFrom::View, None, &file).is_err());
        assert!(!file.exists());
    }
}
