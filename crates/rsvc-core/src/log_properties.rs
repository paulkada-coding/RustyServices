//! What Windows says of a log itself, and not of its events.

use crate::{log_event::EventTime, logs::LogKind, model::Loadable};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// What Windows does with a new event when the log has reached its largest size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhenFull {
    Overwrite,
    Archive,
    Stop,
}

impl WhenFull {
    /// As Windows keeps it: whether the old events stay, and whether a full log is put aside.
    pub fn from_flags(keeps: bool, archives: bool) -> Self {
        match (keeps, archives) {
            (false, _) => Self::Overwrite,
            (true, true) => Self::Archive,
            (true, false) => Self::Stop,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogProperties {
    pub kind: LogKind,
    pub is_on: bool,
    /// Of the kind of before Windows Vista.
    pub is_classic: bool,
    /// The source that installed it.
    pub publisher: Option<Arc<str>>,
    /// As it is written in the settings: `%SystemRoot%` can be in it.
    pub path: Option<Arc<str>>,
    pub max_bytes: u64,
    pub when_full: WhenFull,
    /// Windows can say the settings and refuse this, as for Security.
    pub file: Loadable<LogFile>,
}

/// `None`: Windows does not say it. If it says nothing, the file is not there yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogFile {
    pub bytes: Option<u64>,
    pub created: Option<EventTime>,
    pub written: Option<EventTime>,
    pub opened: Option<EventTime>,
    pub events: Option<u64>,
    pub is_full: Option<bool>,
}

impl LogFile {
    pub fn is_missing(&self) -> bool {
        self.bytes.is_none() && self.created.is_none() && self.written.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_a_log_is_full() {
        let of = |keeps, archives| WhenFull::from_flags(keeps, archives);
        assert_eq!([of(false, false), of(false, true)], [WhenFull::Overwrite; 2]);
        assert_eq!([of(true, true), of(true, false)], [WhenFull::Archive, WhenFull::Stop]);
    }

    #[test]
    fn a_file_without_size_and_dates_is_not_there() {
        assert!(LogFile::default().is_missing());
        assert!(!LogFile { bytes: Some(0), ..Default::default() }.is_missing());
    }
}
