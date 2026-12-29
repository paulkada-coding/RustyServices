//! What the user keeps in the tab "Event logs": views, saved logs and their folders, and the places seen last. It is
//! the same list as that of the Event Viewer, kept in its files (`docs/events.md`). No Windows code.

use crate::{
    event_filter::{Filter, FilterLevel},
    log_event::EventTime,
    logs::{Log, LogKind, LogName},
    source::Problem,
};
use std::{path::PathBuf, sync::Arc};

/// The view ready made by the app. It has no file, so its identifier is not a path.
pub const PROBLEMS_VIEW: &str = "problems";

/// The full path of the file that keeps a view or a saved log. Of the saved log it is not the log itself.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(pub Arc<str>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shelf {
    Views,
    SavedLogs,
}

/// Where an item is in the tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Folder {
    /// For every user of the PC: only an administrator can change it, so the app only reads it.
    pub is_shared: bool,
    /// From the outermost. Empty: directly on the shelf.
    pub path: Vec<Arc<str>>,
}

/// The content of a view, as the user writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewDraft {
    pub name: String,
    pub description: String,
    /// The whole `<QueryList>`. It is what is asked to Windows, also when there are `fields`.
    pub xml: String,
    /// The same question as fields, with the logs in [`Filter::logs`]. `None`: written by hand, or with something
    /// that the fields cannot say.
    pub fields: Option<Filter>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub id: ItemId,
    pub folder: Folder,
    pub draft: ViewDraft,
}

impl View {
    pub fn log_name(&self) -> LogName {
        LogName::view(&self.id.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedLogDraft {
    pub name: String,
    pub description: String,
    /// The log: `.evtx`, `.evt` or `.etl`.
    pub file: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedLog {
    pub id: ItemId,
    pub folder: Folder,
    pub draft: SavedLogDraft,
}

impl SavedLog {
    pub fn log_name(&self) -> LogName {
        LogName::file(&self.draft.file.to_string_lossy())
    }
}

/// A log, a view or a saved log that was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub log: LogName,
    /// As it is called in the tree.
    pub name: Arc<str>,
    pub when: EventTime,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    pub views: Vec<View>,
    pub saved: Vec<SavedLog>,
    /// Every folder, also the empty ones.
    pub view_folders: Vec<Folder>,
    pub saved_folders: Vec<Folder>,
    /// Newest first.
    pub seen: Vec<Seen>,
    /// Files and folders that could not be read, never left out in silence.
    pub unreadable: Vec<(Arc<str>, Problem)>,
}

/// A change to the files of the user, never to Windows nor to a log. After each one the whole [`Library`] is read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryChange {
    /// With an `id` it replaces that view, also moving it to another folder; without, it makes a new one.
    SaveView {
        id: Option<ItemId>,
        folder: Folder,
        view: Box<ViewDraft>,
    },
    SaveLog {
        id: Option<ItemId>,
        folder: Folder,
        log: SavedLogDraft,
    },
    /// Forgets a view or a saved log. The file with the events is never deleted.
    Remove(ItemId),
    NewFolder(Shelf, Folder),
    RenameFolder(Shelf, Folder, Arc<str>),
    /// With everything inside it. The files with the events are never deleted.
    RemoveFolder(Shelf, Folder),
    Seen(Seen),
}

/// "Problems of this PC": critical, error and warning of every administrative log that is on. The logs still to be read
/// are left out: call it again when they are known.
pub fn problems(logs: &[Log]) -> Filter {
    Filter {
        logs: administrative(logs),
        levels: vec![FilterLevel::Critical, FilterLevel::Error, FilterLevel::Warning],
        ..Default::default()
    }
}

pub fn administrative(logs: &[Log]) -> Vec<LogName> {
    logs.iter()
        .filter(|log| log.info.ready().is_some_and(|info| info.kind == LogKind::Admin && info.is_on))
        .map(|log| log.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{logs::LogInfo, model::Loadable};

    #[test]
    fn the_problems_are_those_of_the_administrative_logs_that_are_on() {
        let log = |name: &str, kind, is_on| Log {
            name: LogName(name.into()),
            info: Loadable::Ready(LogInfo { kind, is_on, events: Loadable::Ready(1) }),
        };
        let logs = [
            log("System", LogKind::Admin, true),
            log("Off", LogKind::Admin, false),
            log("A/Operational", LogKind::Operational, true),
            Log { name: LogName("Unknown".into()), info: Loadable::Pending },
            log("B & C", LogKind::Admin, true),
        ];
        let filter = problems(&logs);
        assert_eq!(filter.logs, [LogName("System".into()), LogName("B & C".into())]);
        let xml = filter.to_xml(&LogName::view(PROBLEMS_VIEW));
        assert!(xml.contains("<Select Path=\"System\">*[System[(Level=1 or Level=2 or Level=3)]]</Select>"));
        assert!(xml.contains("<Select Path=\"B &amp; C\">"));
        assert!(!xml.contains("view:"), "{xml}");
    }
}
