//! The events of a log written in a file: the formats of the Event Viewer (`docs/events.md`). No Windows code: `.evtx` is
//! written by Windows, the other three here.

use crate::{
    event_filter::Query,
    event_view::EventColumn,
    log_event::FullEvent,
    logs::{LogKind, LogName},
};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SaveFormat {
    Evtx,
    Xml,
    /// Columns divided by tabs.
    Text,
    Csv,
}

impl SaveFormat {
    pub const ALL: [Self; 4] = [Self::Evtx, Self::Xml, Self::Text, Self::Csv];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Evtx => "evtx",
            Self::Xml => "xml",
            Self::Text => "txt",
            Self::Csv => "csv",
        }
    }
}

/// What to save, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveRequest {
    /// A log, a view or a file.
    pub log: LogName,
    pub kind: LogKind,
    /// The filter in use, or the question of the view.
    pub query: Option<Arc<Query>>,
    /// Only these events, by [`crate::logs::EventLine::number`]. `None`: all of them.
    pub numbers: Option<Vec<u64>>,
    pub format: SaveFormat,
    /// For [`SaveFormat::Text`] and [`SaveFormat::Csv`].
    pub columns: Vec<EventColumn>,
    /// For [`SaveFormat::Evtx`]: also the sentences, for a PC without the same programs.
    pub with_sentences: bool,
    pub target: PathBuf,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// `None`: Windows wrote the file and does not say it.
    pub events: Option<u64>,
    /// Events that could not be read, so are not in the file.
    pub unreadable: u64,
    pub bytes: u64,
}

/// What goes before the first event.
pub fn start(_format: SaveFormat, _columns: &[EventColumn]) -> String {
    String::new()
}

/// One event, with its line ending.
pub fn event(_format: SaveFormat, _columns: &[EventColumn], _event: &FullEvent) -> String {
    String::new()
}

/// What goes after the last event.
pub fn end(_format: SaveFormat) -> String {
    String::new()
}
