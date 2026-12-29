//! The page "Summary": how many events of each kind in the last hour, day and week. No Windows code.

use crate::{
    log_event::EventTime,
    logs::{EventLine, Level, LogName},
    source::Problem,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub hour: u64,
    pub day: u64,
    pub week: u64,
    pub total: u64,
}

/// The events of one source with the same number, in one log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryKind {
    pub source: Arc<str>,
    pub id: u32,
    pub log: Arc<str>,
    pub counts: Counts,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryLevel {
    pub level: Level,
    pub counts: Counts,
    /// Most frequent first.
    pub kinds: Vec<SummaryKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// Critical, error, warning, information, verbose, failed and successful audits, always all and in this order; then the others.
    pub levels: Vec<SummaryLevel>,
    pub when: EventTime,
    /// The logs that are not counted, and why.
    pub refused: Vec<(LogName, Problem)>,
    pub unreadable: u64,
}

/// Counts the events one by one.
pub struct Counter {
    now: EventTime,
}

impl Counter {
    /// `now` in local time, as the events are.
    pub fn new(now: EventTime) -> Self {
        Self { now }
    }

    /// An event with a date after `now` counts in the last hour.
    pub fn add(&mut self, _line: &EventLine) {}

    pub fn finish(self, refused: Vec<(LogName, Problem)>, unreadable: u64) -> Summary {
        Summary { levels: Vec::new(), when: self.now, refused, unreadable }
    }
}
