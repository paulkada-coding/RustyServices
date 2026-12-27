//! Reader thread and pure scheduler for the Event logs tab. Apart from `Plan` and `Snapshot` so thousands of
//! event lines are never copied on service refreshes, and with no timers.

use rsvc_core::{
    event_filter::{Query, SourceDetails},
    log_event::EventRead,
    logs::{EventLine, LogInfo, LogKind, LogName, LogSource, Sentence},
    source::SourceError,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
};

const FIRST_BLOCK: usize = 200;
const BLOCK: usize = 2_000;
const LIMIT: usize = 100_000;
const INFO_GROUP: usize = 50;
const COPY_GROUP: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogRequest {
    List,
    Open { opened: u64, log: LogName, kind: LogKind, more: bool, query: Option<Arc<Query>> },
    Close,
    Pause,
    More,
    Sentences(Vec<u64>),
    Event { number: u64 },
    Copy { number_of_copy: u64, numbers: Vec<u64> },
    CancelCopy,
    Publishers,
    PublisherDetails(Arc<str>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogUpdate {
    Names(Result<Vec<LogName>, SourceError>),
    /// In groups of 50.
    Infos(Vec<(LogName, Result<LogInfo, SourceError>)>),
    Lines {
        opened: u64,
        lines: Vec<EventLine>,
        unreadable: usize,
        state: Reading,
    },
    Sentences {
        opened: u64,
        sentences: Vec<(u64, Sentence)>,
    },
    Event {
        opened: u64,
        number: u64,
        read: EventRead,
    },
    Copied {
        opened: u64,
        copy: u64,
        events: Vec<(u64, EventRead)>,
        is_end: bool,
    },
    Publishers(Result<Vec<Arc<str>>, SourceError>),
    PublisherDetails {
        source: Arc<str>,
        details: Result<SourceDetails, SourceError>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    Going,
    /// The limit was reached; [`LogRequest::More`] reads the next 100,000.
    Paused,
    /// Paused by the user; [`LogRequest::More`] resumes without raising the limit.
    UserPaused,
    Ended,
    Failed(SourceError),
}

enum Message {
    Request(LogRequest),
    Stop,
}

/// Runs the log reader on a thread of its own until dropped.
pub struct LogReader {
    messages: Sender<Message>,
}

impl LogReader {
    /// `publish` is called from the reader thread and must not block.
    pub fn start(
        source: Box<dyn FnOnce() -> Box<dyn LogSource> + Send>,
        publish: impl FnMut(LogUpdate) + Send + 'static,
    ) -> Self {
        let (messages, inbox) = channel();
        crate::spawn("event-logs", move || run(source, publish, inbox));
        Self { messages }
    }

    pub fn send(&self, request: LogRequest) {
        // It fails only if the reader thread is gone, and then nobody can answer.
        let _ = self.messages.send(Message::Request(request));
    }
}

impl Drop for LogReader {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::Stop);
    }
}

fn run(
    source: Box<dyn FnOnce() -> Box<dyn LogSource> + Send>,
    mut publish: impl FnMut(LogUpdate),
    inbox: Receiver<Message>,
) {
    let mut source = source();
    let mut schedule = Schedule::default();
    loop {
        if !schedule.has_work() {
            match inbox.recv() {
                Ok(Message::Request(request)) => schedule.receive(request),
                Ok(Message::Stop) | Err(_) => return,
            }
        }
        while let Ok(message) = inbox.try_recv() {
            match message {
                Message::Request(request) => schedule.receive(request),
                Message::Stop => return,
            }
        }
        if let Some(update) = schedule.step(&mut *source) {
            publish(update);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenState {
    Reading,
    LimitReached,
    UserPaused,
    Done,
}

struct OpenLog {
    opened: u64,
    read: usize,
    limit: usize,
    state: OpenState,
}

struct PendingCopy {
    copy: u64,
    remaining: VecDeque<u64>,
}

struct PendingOpen {
    opened: u64,
    log: LogName,
    kind: LogKind,
    more: bool,
    query: Option<Arc<Query>>,
}

/// Pure scheduling of the log reader, without threads.
struct Schedule {
    first_block: usize,
    block: usize,
    limit_step: usize,
    info_group: usize,
    copy_group: usize,
    list_wanted: bool,
    pending_infos: VecDeque<LogName>,
    pending_open: Option<PendingOpen>,
    pending_open_paused: bool,
    notify_paused: bool,
    open: Option<OpenLog>,
    pending_event: Option<u64>,
    pending_sentences: Option<Vec<u64>>,
    pending_copy: Option<PendingCopy>,
    pending_publishers: bool,
    pending_publisher_details: Option<Arc<str>>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            first_block: FIRST_BLOCK,
            block: BLOCK,
            limit_step: LIMIT,
            info_group: INFO_GROUP,
            copy_group: COPY_GROUP,
            list_wanted: false,
            pending_infos: VecDeque::new(),
            pending_open: None,
            pending_open_paused: false,
            notify_paused: false,
            open: None,
            pending_event: None,
            pending_sentences: None,
            pending_copy: None,
            pending_publishers: false,
            pending_publisher_details: None,
        }
    }
}

impl Schedule {
    fn has_work(&self) -> bool {
        self.list_wanted
            || self.pending_open.is_some()
            || self.notify_paused
            || (self.open.is_some()
                && (self.pending_event.is_some()
                    || self.pending_sentences.is_some()
                    || self.pending_copy.is_some()))
            || self.pending_publishers
            || self.pending_publisher_details.is_some()
            || self.open.as_ref().is_some_and(|open| open.state == OpenState::Reading)
            || !self.pending_infos.is_empty()
    }

    fn receive(&mut self, request: LogRequest) {
        match request {
            LogRequest::List => {
                self.list_wanted = true;
                self.pending_infos.clear();
            }
            LogRequest::Open { opened, log, kind, more, query } => {
                self.pending_open = Some(PendingOpen { opened, log, kind, more, query });
                self.pending_open_paused = false;
                self.notify_paused = false;
                self.open = None;
                self.pending_event = None;
                self.pending_sentences = None;
                self.pending_copy = None;
            }
            LogRequest::Close => {
                self.pending_open = None;
                self.pending_open_paused = false;
                self.notify_paused = false;
                self.open = None;
                self.pending_event = None;
                self.pending_sentences = None;
                self.pending_copy = None;
            }
            LogRequest::Pause => {
                if self.pending_open.is_some() {
                    self.pending_open_paused = true;
                } else if let Some(open) = &mut self.open
                    && open.state == OpenState::Reading
                {
                    open.state = OpenState::UserPaused;
                    self.notify_paused = true;
                }
            }
            LogRequest::More => {
                if self.pending_open.is_some() {
                    self.pending_open_paused = false;
                } else if let Some(open) = &mut self.open {
                    match open.state {
                        OpenState::LimitReached => {
                            open.limit = open.limit.saturating_add(self.limit_step);
                            open.state = OpenState::Reading;
                        }
                        OpenState::UserPaused => {
                            open.state = OpenState::Reading;
                            self.notify_paused = false;
                        }
                        OpenState::Reading | OpenState::Done => {}
                    }
                }
            }
            LogRequest::Sentences(numbers) => {
                if self.open.is_none() && self.pending_open.is_none() {
                    return;
                }
                self.pending_sentences = (!numbers.is_empty()).then_some(numbers);
            }
            LogRequest::Event { number } => {
                if self.open.is_none() && self.pending_open.is_none() {
                    return;
                }
                self.pending_event = Some(number);
            }
            LogRequest::Copy { number_of_copy, numbers } => {
                if self.open.is_none() && self.pending_open.is_none() {
                    return;
                }
                self.pending_copy = Some(PendingCopy { copy: number_of_copy, remaining: numbers.into() });
            }
            LogRequest::CancelCopy => {
                self.pending_copy = None;
            }
            LogRequest::Publishers => {
                self.pending_publishers = true;
            }
            LogRequest::PublisherDetails(source) => {
                self.pending_publisher_details = Some(source);
            }
        }
    }

    /// Runs the single highest-priority piece of work: names, open, full event, sentences, copy batch,
    /// filter source lists, next block of lines, infos.
    fn step(&mut self, source: &mut dyn LogSource) -> Option<LogUpdate> {
        if self.list_wanted {
            self.list_wanted = false;
            let result = source.names();
            if let Ok(names) = &result {
                self.pending_infos = names.iter().cloned().collect();
            }
            return Some(LogUpdate::Names(result));
        }

        if let Some(PendingOpen { opened, log, kind, more, query }) = self.pending_open.take() {
            let start_paused = std::mem::take(&mut self.pending_open_paused);
            return match source.open_query(&log, kind, more, query.as_deref()) {
                Ok(()) => {
                    let state = if start_paused {
                        self.notify_paused = true;
                        OpenState::UserPaused
                    } else {
                        OpenState::Reading
                    };
                    self.open = Some(OpenLog { opened, read: 0, limit: self.limit_step, state });
                    None
                }
                Err(error) => {
                    self.open = None;
                    self.notify_paused = false;
                    self.pending_event = None;
                    self.pending_sentences = None;
                    self.pending_copy = None;
                    Some(LogUpdate::Lines {
                        opened,
                        lines: Vec::new(),
                        unreadable: 0,
                        state: Reading::Failed(error),
                    })
                }
            };
        }

        if let (Some(open), Some(number)) = (self.open.as_ref(), self.pending_event.take()) {
            let opened = open.opened;
            let read = match source.events(&[number]) {
                Ok(mut events) => events.pop().map_or(EventRead::Gone, |(_, read)| read),
                Err(error) => EventRead::Failed(error.into()),
            };
            return Some(LogUpdate::Event { opened, number, read });
        }

        if let (Some(open), Some(numbers)) = (self.open.as_ref(), self.pending_sentences.take()) {
            let opened = open.opened;
            let sentences = match source.sentences(&numbers) {
                Ok(sentences) => sentences,
                Err(error) => {
                    let problem: rsvc_core::source::Problem = error.into();
                    numbers.into_iter().map(|n| (n, Sentence::Missing(problem.clone()))).collect()
                }
            };
            return Some(LogUpdate::Sentences { opened, sentences });
        }

        if let (Some(open), Some(pending)) = (self.open.as_ref(), self.pending_copy.as_mut()) {
            let opened = open.opened;
            let copy = pending.copy;
            let take = self.copy_group.min(pending.remaining.len());
            let mut batch = Vec::with_capacity(take);
            for _ in 0..take {
                if let Some(number) = pending.remaining.pop_front() {
                    batch.push(number);
                }
            }
            let is_end = pending.remaining.is_empty();
            if is_end {
                self.pending_copy = None;
            }
            let events = if batch.is_empty() {
                Vec::new()
            } else {
                match source.events(&batch) {
                    Ok(events) => events,
                    Err(error) => {
                        let problem: rsvc_core::source::Problem = error.into();
                        batch.into_iter().map(|n| (n, EventRead::Failed(problem.clone()))).collect()
                    }
                }
            };
            return Some(LogUpdate::Copied { opened, copy, events, is_end });
        }

        if self.pending_publishers {
            self.pending_publishers = false;
            return Some(LogUpdate::Publishers(source.publishers()));
        }

        if let Some(publisher) = self.pending_publisher_details.take() {
            let details = source.publisher_details(&publisher);
            return Some(LogUpdate::PublisherDetails { source: publisher, details });
        }

        if self.notify_paused {
            self.notify_paused = false;
            if let Some(open) = &self.open {
                return Some(LogUpdate::Lines {
                    opened: open.opened,
                    lines: Vec::new(),
                    unreadable: 0,
                    state: Reading::UserPaused,
                });
            }
        }

        if let Some(open) = self.open.as_mut().filter(|open| open.state == OpenState::Reading) {
            let wanted = if open.read == 0 { self.first_block } else { self.block };
            let remaining = open.limit.saturating_sub(open.read);
            let count = wanted.min(remaining);
            if count == 0 {
                open.state = OpenState::LimitReached;
                return Some(LogUpdate::Lines {
                    opened: open.opened,
                    lines: Vec::new(),
                    unreadable: 0,
                    state: Reading::Paused,
                });
            }
            return match source.next(count) {
                Ok(block) => {
                    let taken = block.lines.len() + block.unreadable;
                    open.read += taken;
                    let state = if block.is_end || taken < count {
                        open.state = OpenState::Done;
                        Reading::Ended
                    } else if open.read >= open.limit {
                        open.state = OpenState::LimitReached;
                        Reading::Paused
                    } else {
                        Reading::Going
                    };
                    Some(LogUpdate::Lines {
                        opened: open.opened,
                        lines: block.lines,
                        unreadable: block.unreadable,
                        state,
                    })
                }
                Err(error) => {
                    open.state = OpenState::Done;
                    Some(LogUpdate::Lines {
                        opened: open.opened,
                        lines: Vec::new(),
                        unreadable: 0,
                        state: Reading::Failed(error),
                    })
                }
            };
        }

        if !self.pending_infos.is_empty() {
            let count = self.info_group.min(self.pending_infos.len());
            let mut group = Vec::with_capacity(count);
            for _ in 0..count {
                if let Some(name) = self.pending_infos.pop_front() {
                    let info = source.info(&name);
                    group.push((name, info));
                }
            }
            return Some(LogUpdate::Infos(group));
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{
        event_filter::{Filter, FilterLevel, KeywordDef, TaskCategory},
        log_event::{EventTime, Field, FullEvent},
        logs::{Block, Level},
        model::Loadable,
        source::Problem,
        time::LocalTime,
    };
    use std::sync::Mutex;

    struct FakeLogs {
        names: Vec<LogName>,
        total_events: usize,
        cursor: usize,
        fail_open: Option<SourceError>,
        fail_next_at: Option<usize>,
        calls: Vec<String>,
    }

    impl FakeLogs {
        fn new(names: &[&str], total_events: usize) -> Self {
            Self {
                names: names.iter().map(|n| LogName((*n).into())).collect(),
                total_events,
                cursor: 0,
                fail_open: None,
                fail_next_at: None,
                calls: Vec::new(),
            }
        }
    }

    fn line(number: u64) -> EventLine {
        EventLine {
            number,
            time: LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 },
            second: 28,
            level: Level::Information,
            source: "TestSource".into(),
            id: 100,
            more: None,
        }
    }

    impl LogSource for FakeLogs {
        fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
            self.calls.push("names".into());
            Ok(self.names.clone())
        }

        fn info(&mut self, log: &LogName) -> Result<LogInfo, SourceError> {
            self.calls.push(format!("info:{}", log.0));
            Ok(LogInfo {
                kind: LogKind::Admin,
                is_on: true,
                events: Loadable::Ready(self.total_events as u64),
            })
        }

        fn open(&mut self, log: &LogName, _kind: LogKind) -> Result<(), SourceError> {
            self.calls.push(format!("open:{}", log.0));
            if let Some(error) = &self.fail_open {
                return Err(error.clone());
            }
            self.cursor = 0;
            Ok(())
        }

        fn open_more(&mut self, log: &LogName, kind: LogKind, more: bool) -> Result<(), SourceError> {
            if more {
                self.calls.push(format!("open:{}:more", log.0));
                if let Some(error) = &self.fail_open {
                    return Err(error.clone());
                }
                self.cursor = 0;
                Ok(())
            } else {
                self.open(log, kind)
            }
        }

        fn open_query(
            &mut self,
            log: &LogName,
            kind: LogKind,
            more: bool,
            query: Option<&Query>,
        ) -> Result<(), SourceError> {
            if let Some(q) = query {
                let tag = match q {
                    Query::Fields(_) => "fields",
                    Query::Xml(_) => "xml",
                };
                self.calls.push(format!("open:{}:{tag}", log.0));
                if let Some(error) = &self.fail_open {
                    return Err(error.clone());
                }
                self.cursor = 0;
                Ok(())
            } else {
                self.open_more(log, kind, more)
            }
        }

        fn publishers(&mut self) -> Result<Vec<Arc<str>>, SourceError> {
            self.calls.push("publishers".into());
            Ok(vec!["Service Control Manager".into()])
        }

        fn publisher_details(&mut self, source: &str) -> Result<SourceDetails, SourceError> {
            self.calls.push(format!("details:{source}"));
            Ok(SourceDetails {
                tasks: vec![TaskCategory { value: 1, name: "Task 1".into() }],
                keywords: vec![KeywordDef { mask: 0x1, name: "Kw 1".into() }],
            })
        }

        fn next(&mut self, count: usize) -> Result<Block, SourceError> {
            self.calls.push(format!("next:{count}"));
            if self.fail_next_at.is_some_and(|at| self.cursor >= at) {
                return Err(SourceError::Failed(Problem { code: 1722, message: "Lost.".into() }));
            }
            let remaining = self.total_events.saturating_sub(self.cursor);
            let take = remaining.min(count);
            let lines = (0..take).map(|i| line((self.total_events - self.cursor - i) as u64)).collect();
            self.cursor += take;
            Ok(Block { lines, unreadable: 0, is_end: self.cursor >= self.total_events })
        }

        fn sentences(&mut self, numbers: &[u64]) -> Result<Vec<(u64, Sentence)>, SourceError> {
            self.calls.push(format!("sentences:{numbers:?}"));
            Ok(numbers.iter().map(|&n| (n, Sentence::Text(format!("Event {n}").into()))).collect())
        }

        fn events(&mut self, numbers: &[u64]) -> Result<Vec<(u64, EventRead)>, SourceError> {
            self.calls.push(format!("events:{numbers:?}"));
            Ok(numbers.iter().map(|&n| (n, EventRead::Ready(Box::new(full_event(n))))).collect())
        }
    }

    fn full_event(number: u64) -> FullEvent {
        FullEvent {
            log: "System".into(),
            source: "TestSource".into(),
            id: 100,
            level: Level::Information,
            level_raw: 4,
            level_name: Some("Information".into()),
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
                second: 28,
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
            sentence: Sentence::Text(format!("Full event {number}").into()),
            values: Vec::new(),
            binary: Vec::new(),
            xml: format!("<Event><System><EventRecordID>{number}</EventRecordID></System></Event>").into(),
        }
    }

    fn drain(schedule: &mut Schedule, source: &mut FakeLogs) -> Vec<LogUpdate> {
        let mut updates = Vec::new();
        while schedule.has_work() {
            if let Some(update) = schedule.step(source) {
                updates.push(update);
            }
        }
        updates
    }

    #[test]
    fn priority_order_is_names_open_sentences_lines_infos() {
        let mut source = FakeLogs::new(&["System", "Application"], 500);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::List);
        schedule.receive(LogRequest::Open {
            opened: 1,
            log: LogName("System".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });
        schedule.receive(LogRequest::Sentences(vec![10, 9]));
        // A newer sentence request replaces the older one.
        schedule.receive(LogRequest::Sentences(vec![5, 4]));

        let updates = drain(&mut schedule, &mut source);
        assert_eq!(
            source.calls,
            [
                "names",
                "open:System",
                "sentences:[5, 4]",
                "next:200",
                "next:2000",
                "info:System",
                "info:Application",
            ]
        );
        assert!(matches!(updates[0], LogUpdate::Names(Ok(_))));
        assert!(matches!(updates[1], LogUpdate::Sentences { opened: 1, .. }));
        assert!(matches!(updates[2], LogUpdate::Lines { opened: 1, state: Reading::Going, .. }));
        assert!(matches!(updates[3], LogUpdate::Lines { opened: 1, state: Reading::Ended, .. }));
        assert!(matches!(&updates[4], LogUpdate::Infos(group) if group.len() == 2));
    }

    #[test]
    fn infos_arrive_in_groups_of_50_and_yield_to_open() {
        let owned: Vec<String> = (0..120).map(|i| format!("Log{i}")).collect();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        let mut source = FakeLogs::new(&refs, 10);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::List);

        let _ = schedule.step(&mut source); // names
        let Some(LogUpdate::Infos(first_group)) = schedule.step(&mut source) else { panic!() };
        assert_eq!(first_group.len(), 50);

        // User opens a log in the middle of loading infos: lines overtake remaining infos.
        schedule.receive(LogRequest::Open {
            opened: 2,
            log: LogName("Log0".into()),
            kind: LogKind::Operational,
            more: false,
            query: None,
        });
        let rest = drain(&mut schedule, &mut source);
        assert!(matches!(&rest[0], LogUpdate::Lines { opened: 2, state: Reading::Ended, .. }));
        assert!(matches!(&rest[1], LogUpdate::Infos(g) if g.len() == 50));
        assert!(matches!(&rest[2], LogUpdate::Infos(g) if g.len() == 20));
    }

    #[test]
    fn stops_at_100_000_lines_and_more_reads_100_000_more() {
        let mut source = FakeLogs::new(&["Big"], 205_000);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Open {
            opened: 1,
            log: LogName("Big".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });

        let first = drain(&mut schedule, &mut source);
        let total: usize = first
            .iter()
            .map(|u| match u {
                LogUpdate::Lines { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(total, 100_000);
        assert!(matches!(first.last(), Some(LogUpdate::Lines { state: Reading::Paused, .. })));
        // First block is 200, then 2,000, and the final block before 100,000 is 1,800.
        assert_eq!(source.calls[1], "next:200");
        assert_eq!(source.calls[2], "next:2000");
        assert_eq!(source.calls.last().map(String::as_str), Some("next:1800"));

        schedule.receive(LogRequest::More);
        let second = drain(&mut schedule, &mut source);
        let more: usize = second
            .iter()
            .map(|u| match u {
                LogUpdate::Lines { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(more, 100_000);
        assert!(matches!(second.last(), Some(LogUpdate::Lines { state: Reading::Paused, .. })));

        schedule.receive(LogRequest::More);
        let tail = drain(&mut schedule, &mut source);
        let tail_count: usize = tail
            .iter()
            .map(|u| match u {
                LogUpdate::Lines { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(tail_count, 5_000);
        assert!(matches!(tail.last(), Some(LogUpdate::Lines { state: Reading::Ended, .. })));

        // More after Ended does nothing.
        schedule.receive(LogRequest::More);
        assert!(!schedule.has_work());
    }

    #[test]
    fn new_open_or_close_abandons_old_reading() {
        let mut source = FakeLogs::new(&["A", "B"], 10_000);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Open {
            opened: 1,
            log: LogName("A".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });
        assert!(schedule.step(&mut source).is_none()); // open A
        assert!(matches!(
            schedule.step(&mut source),
            Some(LogUpdate::Lines { opened: 1, state: Reading::Going, .. })
        ));

        // Open B abandons A.
        schedule.receive(LogRequest::Open {
            opened: 2,
            log: LogName("B".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });
        assert!(schedule.step(&mut source).is_none()); // open B
        assert!(matches!(
            schedule.step(&mut source),
            Some(LogUpdate::Lines { opened: 2, state: Reading::Going, .. })
        ));

        // Close stops B immediately.
        schedule.receive(LogRequest::Close);
        assert!(!schedule.has_work());
    }

    #[test]
    fn open_and_halfway_failures_report_failed_and_stop() {
        let mut source = FakeLogs::new(&["Secret"], 500);
        source.fail_open = Some(SourceError::Denied);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Open {
            opened: 3,
            log: LogName("Secret".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });
        let updates = drain(&mut schedule, &mut source);
        assert_eq!(
            updates,
            [LogUpdate::Lines {
                opened: 3,
                lines: Vec::new(),
                unreadable: 0,
                state: Reading::Failed(SourceError::Denied),
            }]
        );

        let mut source = FakeLogs::new(&["Half"], 1000);
        source.fail_next_at = Some(200);
        schedule.receive(LogRequest::Open {
            opened: 4,
            log: LogName("Half".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });
        let updates = drain(&mut schedule, &mut source);
        assert_eq!(updates.len(), 2);
        let first_going = matches!(
            &updates[0],
            LogUpdate::Lines { opened: 4, lines, state: Reading::Going, .. } if lines.len() == 200
        );
        assert!(first_going);
        assert!(matches!(&updates[1], LogUpdate::Lines { opened: 4, state: Reading::Failed(_), .. }));
    }

    #[test]
    fn reader_thread_answers_and_stops_on_drop() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let (done_tx, done_rx) = channel();
        let got_out = got.clone();
        let reader = LogReader::start(Box::new(|| Box::new(FakeLogs::new(&["System"], 3))), move |update| {
            let is_infos = matches!(update, LogUpdate::Infos(_));
            got_out.lock().unwrap().push(update);
            if is_infos {
                let _ = done_tx.send(());
            }
        });
        reader.send(LogRequest::List);
        done_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        drop(reader);
        let updates = got.lock().unwrap();
        assert!(matches!(&updates[0], LogUpdate::Names(Ok(names)) if names.len() == 1));
        assert!(matches!(&updates[1], LogUpdate::Infos(infos) if infos.len() == 1));
    }

    #[test]
    fn event_overtakes_sentences_and_copy_runs_in_groups_of_50_before_lines() {
        let mut source = FakeLogs::new(&["System"], 500);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Open {
            opened: 1,
            log: LogName("System".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });
        schedule.receive(LogRequest::Sentences(vec![5, 4]));
        // Last event requested wins and runs before sentences.
        schedule.receive(LogRequest::Event { number: 1 });
        schedule.receive(LogRequest::Event { number: 9 });
        let numbers: Vec<u64> = (1..=120).collect();
        schedule.receive(LogRequest::Copy { number_of_copy: 7, numbers });

        let updates = drain(&mut schedule, &mut source);
        assert_eq!(source.calls[0], "open:System");
        assert_eq!(source.calls[1], "events:[9]");
        assert_eq!(source.calls[2], "sentences:[5, 4]");
        assert!(source.calls[3].starts_with("events:[1, 2,"));
        assert!(source.calls[4].starts_with("events:[51, 52,"));
        assert!(source.calls[5].starts_with("events:[101, 102,"));
        assert_eq!(source.calls[6], "next:200");

        assert!(matches!(updates[0], LogUpdate::Event { opened: 1, number: 9, read: EventRead::Ready(_) }));
        assert!(matches!(updates[1], LogUpdate::Sentences { opened: 1, .. }));
        assert!(matches!(
            &updates[2],
            LogUpdate::Copied { opened: 1, copy: 7, events, is_end: false } if events.len() == 50
        ));
        assert!(matches!(
            &updates[3],
            LogUpdate::Copied { opened: 1, copy: 7, events, is_end: false } if events.len() == 50
        ));
        assert!(matches!(
            &updates[4],
            LogUpdate::Copied { opened: 1, copy: 7, events, is_end: true } if events.len() == 20
        ));
    }

    #[test]
    fn new_copy_or_cancel_stops_the_old_copy() {
        let mut source = FakeLogs::new(&["System"], 500);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Open {
            opened: 1,
            log: LogName("System".into()),
            kind: LogKind::Admin,
            more: false,
            query: None,
        });
        assert!(schedule.step(&mut source).is_none()); // open

        schedule.receive(LogRequest::Copy { number_of_copy: 1, numbers: (1..=120).collect() });
        let first = schedule.step(&mut source);
        assert!(matches!(
            first,
            Some(LogUpdate::Copied { copy: 1, events, is_end: false, .. }) if events.len() == 50
        ));

        // A new copy replaces the old one.
        schedule.receive(LogRequest::Copy { number_of_copy: 2, numbers: vec![99, 98] });
        let second = schedule.step(&mut source);
        assert!(matches!(
            second,
            Some(LogUpdate::Copied { copy: 2, events, is_end: true, .. }) if events.len() == 2
        ));

        // CancelCopy stops a copy mid-flight.
        schedule.receive(LogRequest::Copy { number_of_copy: 3, numbers: (1..=120).collect() });
        let _ = schedule.step(&mut source);
        schedule.receive(LogRequest::CancelCopy);
        let next = schedule.step(&mut source);
        assert!(matches!(next, Some(LogUpdate::Lines { .. })));
    }

    #[test]
    fn pause_and_resume_keeps_limit_and_answers_other_requests() {
        let mut source = FakeLogs::new(&["Big", "Other"], 130_000);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::List);
        let _ = schedule.step(&mut source); // names (queues infos)

        schedule.receive(LogRequest::Open {
            opened: 1,
            log: LogName("Big".into()),
            kind: LogKind::Admin,
            more: true,
            query: None,
        });
        assert!(schedule.step(&mut source).is_none()); // open:Big:more
        assert!(source.calls.iter().any(|c| c == "open:Big:more"));

        // Read first block (200), then pause.
        let first = schedule.step(&mut source);
        assert!(matches!(
            first,
            Some(LogUpdate::Lines { opened: 1, lines, state: Reading::Going, .. }) if lines.len() == 200
        ));

        schedule.receive(LogRequest::Pause);
        let paused = schedule.step(&mut source);
        assert!(matches!(
            paused,
            Some(LogUpdate::Lines { opened: 1, lines, state: Reading::UserPaused, .. }) if lines.is_empty()
        ));

        // Infos, sentences and events are still answered while paused, without reading more lines.
        schedule.receive(LogRequest::Event { number: 130_000 });
        schedule.receive(LogRequest::Sentences(vec![130_000]));
        let while_paused = drain(&mut schedule, &mut source);
        assert!(matches!(while_paused[0], LogUpdate::Event { opened: 1, number: 130_000, .. }));
        assert!(matches!(while_paused[1], LogUpdate::Sentences { opened: 1, .. }));
        assert!(matches!(while_paused[2], LogUpdate::Infos(_)));
        assert_eq!(while_paused.len(), 3, "no lines read while paused");

        // Resume with More: must NOT raise the 100,000 limit since it was not reached.
        schedule.receive(LogRequest::More);
        let resumed = drain(&mut schedule, &mut source);
        let more_count: usize = resumed
            .iter()
            .map(|u| match u {
                LogUpdate::Lines { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(200 + more_count, 100_000, "resuming after pause stops at the original 100,000 limit");
        assert!(matches!(resumed.last(), Some(LogUpdate::Lines { state: Reading::Paused, .. })));

        // Now the limit was reached: More raises it and reads the remaining 30,000.
        schedule.receive(LogRequest::More);
        let tail = drain(&mut schedule, &mut source);
        let tail_count: usize = tail
            .iter()
            .map(|u| match u {
                LogUpdate::Lines { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(tail_count, 30_000);
        assert!(matches!(tail.last(), Some(LogUpdate::Lines { state: Reading::Ended, .. })));
    }

    #[test]
    fn filter_passed_on_opening_refused_and_lists_after_sentences() {
        let query =
            Arc::new(Query::Fields(Filter { levels: vec![FilterLevel::Error], ..Default::default() }));
        let mut source = FakeLogs::new(&["System"], 10);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Open {
            opened: 1,
            log: LogName("System".into()),
            kind: LogKind::Admin,
            more: false,
            query: Some(query.clone()),
        });
        schedule.receive(LogRequest::Sentences(vec![10]));
        schedule.receive(LogRequest::Publishers);
        // Requesting details for an older source then a newer one drops the older source.
        schedule.receive(LogRequest::PublisherDetails("OldSource".into()));
        schedule.receive(LogRequest::PublisherDetails("NewSource".into()));

        let updates = drain(&mut schedule, &mut source);
        assert_eq!(
            source.calls,
            ["open:System:fields", "sentences:[10]", "publishers", "details:NewSource", "next:200"]
        );
        assert!(matches!(updates[0], LogUpdate::Sentences { opened: 1, .. }));
        assert!(matches!(updates[1], LogUpdate::Publishers(Ok(_))));
        assert!(matches!(
            &updates[2],
            LogUpdate::PublisherDetails { source, details: Ok(_) } if &**source == "NewSource"
        ));
        assert!(matches!(updates[3], LogUpdate::Lines { opened: 1, state: Reading::Ended, .. }));

        // Refused filter reports InvalidQuery and stops reading.
        let mut refused_src = FakeLogs::new(&["System"], 10);
        refused_src.fail_open = Some(SourceError::InvalidQuery("Bad query.".into()));
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Open {
            opened: 2,
            log: LogName("System".into()),
            kind: LogKind::Admin,
            more: false,
            query: Some(query),
        });
        let updates = drain(&mut schedule, &mut refused_src);
        assert_eq!(
            updates,
            [LogUpdate::Lines {
                opened: 2,
                lines: Vec::new(),
                unreadable: 0,
                state: Reading::Failed(SourceError::InvalidQuery("Bad query.".into())),
            }]
        );
    }
}
