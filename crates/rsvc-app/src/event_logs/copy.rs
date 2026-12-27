//! Copying one or several chosen events (up to 1,000) as text, table or XML, tracking in-flight batches and
//! discarding stale ones when a newer copy starts.

use crate::event_logs::words;
use rsvc_core::{
    log_event::{self, EventRead, FullEvent},
    logs::Sentence,
};

/// Maximum number of events that can be copied at once.
pub const MAX_COPY: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyFormat {
    Text,
    Table,
    Xml,
}

/// Action returned by [`CopyState::start`] for the caller to run.
#[derive(Debug, PartialEq, Eq)]
pub enum StartCopy {
    Nothing,
    TooMany { cancel_old: bool },
    Ready { text: String, cancel_old: bool },
    Request { copy: u64, numbers: Vec<u64> },
}

struct InFlight {
    id: u64,
    format: CopyFormat,
    ready: Vec<FullEvent>,
    unreadable: usize,
}

/// Pure state of the copy flow for the Event logs tab.
#[derive(Default)]
pub struct CopyState {
    next_id: u64,
    active: Option<InFlight>,
    /// Status message and whether it is a warning/error.
    feedback: Option<(String, bool)>,
}

impl CopyState {
    pub fn start(
        &mut self,
        format: CopyFormat,
        numbers: Vec<u64>,
        cached_single: Option<&FullEvent>,
    ) -> StartCopy {
        if numbers.is_empty() {
            return StartCopy::Nothing;
        }
        if numbers.len() > MAX_COPY {
            let cancel_old = self.active.take().is_some();
            self.feedback = Some((words::copy_too_many(numbers.len(), MAX_COPY), true));
            return StartCopy::TooMany { cancel_old };
        }
        if numbers.len() == 1
            && let Some(event) = cached_single
        {
            let cancel_old = self.active.take().is_some();
            let text = format_events(format, std::slice::from_ref(event));
            self.feedback = Some((words::copy_result(1, 0), false));
            return StartCopy::Ready { text, cancel_old };
        }
        self.next_id += 1;
        let id = self.next_id;
        self.active = Some(InFlight { id, format, ready: Vec::with_capacity(numbers.len()), unreadable: 0 });
        self.feedback = Some((words::COPY_READING.into(), false));
        StartCopy::Request { copy: id, numbers }
    }

    /// Processes a batch from `LogUpdate::Copied`. Returns `Some(clipboard_text)` when the copy finishes with
    /// at least one readable event.
    pub fn receive(&mut self, copy: u64, events: Vec<(u64, EventRead)>, is_end: bool) -> Option<String> {
        let active = self.active.as_mut().filter(|job| job.id == copy)?;
        for (_, read) in events {
            match read {
                EventRead::Ready(full) => active.ready.push(*full),
                EventRead::Gone | EventRead::Failed(_) => active.unreadable += 1,
            }
        }
        if !is_end {
            return None;
        }
        let finished = self.active.take()?;
        let copied = finished.ready.len();
        let unreadable = finished.unreadable;
        self.feedback = Some((words::copy_result(copied, unreadable), copied == 0));
        (copied > 0).then(|| format_events(finished.format, &finished.ready))
    }

    /// Aborts any copy in progress (for example when opening another log). Returns whether one was running.
    pub fn cancel(&mut self) -> bool {
        let had = self.active.take().is_some();
        if had {
            self.feedback = None;
        }
        had
    }

    /// What was said about the last copy is no longer of interest. One still going keeps its message.
    pub fn forget(&mut self) {
        if self.active.is_none() {
            self.feedback = None;
        }
    }

    pub fn status(&self) -> Option<&(String, bool)> {
        self.feedback.as_ref()
    }
}

pub fn format_events(format: CopyFormat, events: &[FullEvent]) -> String {
    fn sentence(sentence: &Sentence) -> &str {
        words::sentence(Some(sentence))
    }
    match format {
        CopyFormat::Text => log_event::copy_as_text(events, sentence),
        CopyFormat::Table => log_event::copy_as_table(events, sentence),
        CopyFormat::Xml => log_event::copy_as_xml(events),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{
        log_event::{EventTime, Field},
        logs::Level,
        source::Problem,
        time::LocalTime,
    };

    fn full(number: u64) -> FullEvent {
        FullEvent {
            log: "System".into(),
            source: "SCM".into(),
            id: 7034,
            level: Level::Error,
            level_raw: 2,
            level_name: Some("Error".into()),
            task: Field::Absent,
            task_name: None,
            opcode: Field::Absent,
            opcode_name: None,
            keywords: Field::Absent,
            keyword_names: Vec::new(),
            user: Field::Absent,
            computer: Field::Value("PC1".into()),
            time: Field::Value(EventTime {
                time: LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 },
                second: 0,
            }),
            record_number: Field::Value(number),
            process_id: Field::Absent,
            thread_id: Field::Absent,
            processor_id: Field::Absent,
            session_id: Field::Absent,
            kernel_time: Field::Absent,
            user_time: Field::Absent,
            processor_time: Field::Absent,
            activity_id: Field::Absent,
            related_activity_id: Field::Absent,
            event_source_name: Field::Absent,
            version: Field::Absent,
            qualifiers: Field::Absent,
            sentence: Sentence::Text(format!("Event {number}.").into()),
            values: Vec::new(),
            binary: Vec::new(),
            xml: format!("<Event><System><EventRecordID>{number}</EventRecordID></System></Event>").into(),
        }
    }

    #[test]
    fn rejects_more_than_1000_events_and_cancels_old_copy() {
        let mut copy = CopyState::default();
        assert!(matches!(copy.start(CopyFormat::Text, vec![1, 2], None), StartCopy::Request { copy: 1, .. }));
        assert_eq!(copy.status().unwrap().0, words::COPY_READING);

        let too_many: Vec<u64> = (1..=1_001).collect();
        assert_eq!(copy.start(CopyFormat::Text, too_many, None), StartCopy::TooMany { cancel_old: true });
        let (msg, is_err) = copy.status().unwrap();
        assert!(*is_err && msg.contains("1,001") && msg.contains("1,000"), "{msg}");
    }

    #[test]
    fn collects_batches_counts_unreadable_and_ignores_stale_copy() {
        let mut copy = CopyState::default();
        let StartCopy::Request { copy: first_id, .. } = copy.start(CopyFormat::Table, vec![1, 2, 3], None)
        else {
            panic!();
        };
        let StartCopy::Request { copy: second_id, .. } = copy.start(CopyFormat::Text, vec![10, 20, 30], None)
        else {
            panic!();
        };
        // Stale reply for first_id is ignored.
        assert_eq!(copy.receive(first_id, vec![(1, EventRead::Ready(Box::new(full(1))))], true), None);

        // Two batches for second_id, one event gone, one failed.
        assert_eq!(copy.receive(second_id, vec![(10, EventRead::Ready(Box::new(full(10))))], false), None);
        let text = copy
            .receive(
                second_id,
                vec![
                    (20, EventRead::Gone),
                    (30, EventRead::Failed(Problem { code: 5, message: "Denied.".into() })),
                ],
                true,
            )
            .unwrap();
        assert!(text.contains("Event 10."));
        assert_eq!(copy.status().unwrap(), &("Copied 1 event. 2 could not be read.".into(), false));
    }

    #[test]
    fn single_cached_event_copies_immediately() {
        let mut copy = CopyState::default();
        let event = full(5);
        let StartCopy::Ready { text, cancel_old } = copy.start(CopyFormat::Xml, vec![5], Some(&event)) else {
            panic!();
        };
        assert!(!cancel_old);
        assert!(text.contains("<EventRecordID>5</EventRecordID>"));
        assert_eq!(copy.status().unwrap().0, "Copied 1 event.");
    }
}
