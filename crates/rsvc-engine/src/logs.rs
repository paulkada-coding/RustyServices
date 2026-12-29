//! Reader thread and pure scheduler for the Event logs tab. Apart from `Plan` and `Snapshot` so thousands of
//! event lines are never copied on service refreshes, and with no timers.

use rsvc_core::{
    event_filter::{Query, SourceDetails},
    event_find::Wanted,
    log_event::EventRead,
    log_properties::LogProperties,
    logs::{Arrived, EventLine, LogInfo, LogKind, LogName, LogSource, Sentence, Watching},
    source::{Problem, SourceError},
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
    Open {
        opened: u64,
        log: LogName,
        kind: LogKind,
        more: bool,
        query: Option<Arc<Query>>,
    },
    Close,
    Pause,
    More,
    Sentences(Vec<u64>),
    Event {
        number: u64,
    },
    Copy {
        number_of_copy: u64,
        numbers: Vec<u64>,
    },
    CancelCopy,
    /// Looks for a text in the events with these numbers, and tells all that have it. Replaces the one before.
    Find {
        find: u64,
        wanted: Wanted,
        numbers: Vec<u64>,
    },
    CancelFind,
    /// Reads again what is known of one log.
    Info(LogName),
    /// The settings of a log and of its file. Replaces the one before.
    Properties(LogName),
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
    Find {
        opened: u64,
        find: u64,
        /// How many events were looked at so far.
        looked: usize,
        /// How many of them could not be read.
        unreadable: usize,
        state: Finding,
    },
    /// How many events Windows wrote in the open log since it was read.
    NewEvents {
        opened: u64,
        count: usize,
    },
    /// Windows does not say when there are new events in the open log.
    NotWatched {
        opened: u64,
        problem: Problem,
    },
    /// The logs of the open view that Windows refused: their events are missing. Before the first lines.
    Refused {
        opened: u64,
        logs: Vec<(LogName, Problem)>,
    },
    Properties {
        log: LogName,
        properties: Result<LogProperties, SourceError>,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// The events of the last group that have the text; more are to be looked at.
    Going(Vec<u64>),
    /// Those of the last group: all have been looked at.
    Done(Vec<u64>),
    Failed(Problem),
}

enum Message {
    Request(LogRequest),
    Arrived { opened: u64, numbers: Result<Vec<u64>, SourceError> },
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
        let sender = messages.clone();
        crate::spawn("event-logs", move || run(source, publish, inbox, sender));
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
    sender: Sender<Message>,
) {
    let mut source = source();
    let mut schedule = Schedule { sender: Some(sender), ..Schedule::default() };
    loop {
        if !schedule.has_work() {
            match inbox.recv() {
                Ok(Message::Request(request)) => schedule.receive(request),
                Ok(Message::Arrived { opened, numbers }) => schedule.arrived(opened, numbers),
                Ok(Message::Stop) | Err(_) => return,
            }
        }
        while let Ok(message) = inbox.try_recv() {
            match message {
                Message::Request(request) => schedule.receive(request),
                Message::Arrived { opened, numbers } => schedule.arrived(opened, numbers),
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
    /// One log, where a higher number is a newer event. Not so in a view.
    is_log: bool,
    read: usize,
    limit: usize,
    state: OpenState,
    news: News,
    /// Dropped with the log: Windows no longer says anything about it.
    _watching: Option<Watching>,
}

/// What was written in the open log since it is open.
#[derive(Default)]
struct News {
    /// Before the first lines are read, those that arrive can be among them.
    early: Vec<u64>,
    is_read: bool,
    count: usize,
    /// Why Windows does not say it, not told yet.
    problem: Option<Problem>,
    is_to_tell: bool,
}

impl News {
    fn arrived(&mut self, numbers: Result<Vec<u64>, SourceError>) {
        match numbers {
            Ok(numbers) if self.is_read => {
                self.count += numbers.len();
                self.is_to_tell |= !numbers.is_empty();
            }
            Ok(mut numbers) => self.early.append(&mut numbers),
            Err(error) => self.problem = Some(error.into()),
        }
    }

    /// The newest events are in the first lines. After them everything is new, also with lower numbers: a cleared
    /// log starts counting again.
    fn first_lines(&mut self, lines: &[EventLine], is_log: bool) {
        if self.is_read {
            return;
        }
        self.is_read = true;
        let mut early = std::mem::take(&mut self.early);
        if is_log {
            let newest = lines.iter().map(|line| line.number).max();
            early.retain(|number| newest.is_none_or(|newest| *number > newest));
        } else {
            early.retain(|number| lines.iter().all(|line| line.number != *number));
        }
        self.arrived(Ok(early));
    }

    fn has_something(&self) -> bool {
        self.is_to_tell || self.problem.is_some()
    }

    fn tell(&mut self, opened: u64) -> Option<LogUpdate> {
        if let Some(problem) = self.problem.take() {
            return Some(LogUpdate::NotWatched { opened, problem });
        }
        std::mem::take(&mut self.is_to_tell).then_some(LogUpdate::NewEvents { opened, count: self.count })
    }
}

struct PendingFind {
    find: u64,
    wanted: Wanted,
    remaining: VecDeque<u64>,
    looked: usize,
    unreadable: usize,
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
    /// How the events that arrive come back here.
    sender: Option<Sender<Message>>,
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
    pending_find: Option<PendingFind>,
    pending_properties: Option<LogName>,
    pending_publishers: bool,
    pending_publisher_details: Option<Arc<str>>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            sender: None,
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
            pending_find: None,
            pending_properties: None,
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
                    || self.pending_copy.is_some()
                    || self.pending_find.is_some()))
            || self.open.as_ref().is_some_and(|open| open.news.has_something())
            || self.pending_properties.is_some()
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
                self.pending_find = None;
            }
            LogRequest::Close => {
                self.pending_open = None;
                self.pending_open_paused = false;
                self.notify_paused = false;
                self.open = None;
                self.pending_event = None;
                self.pending_sentences = None;
                self.pending_copy = None;
                self.pending_find = None;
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
            LogRequest::Find { find, wanted, numbers } => {
                if self.open.is_none() && self.pending_open.is_none() {
                    return;
                }
                let remaining = numbers.into();
                self.pending_find = Some(PendingFind { find, wanted, remaining, looked: 0, unreadable: 0 });
            }
            LogRequest::CancelFind => {
                self.pending_find = None;
            }
            LogRequest::Info(log) => {
                self.pending_infos.retain(|name| *name != log);
                self.pending_infos.push_front(log);
            }
            LogRequest::Properties(log) => {
                self.pending_properties = Some(log);
            }
            LogRequest::Publishers => {
                self.pending_publishers = true;
            }
            LogRequest::PublisherDetails(source) => {
                self.pending_publisher_details = Some(source);
            }
        }
    }

    /// The late ones of a log that is no longer open are dropped.
    fn arrived(&mut self, opened: u64, numbers: Result<Vec<u64>, SourceError>) {
        if let Some(open) = self.open.as_mut().filter(|open| open.opened == opened) {
            open.news.arrived(numbers);
        }
    }

    fn announce(&self, opened: u64) -> Arrived {
        let sender = self.sender.clone();
        Box::new(move |numbers| {
            if let Some(sender) = &sender {
                // It fails only when the reader is closing.
                let _ = sender.send(Message::Arrived { opened, numbers });
            }
        })
    }

    /// Looks in the next group of events, so that the rest is never kept waiting for long.
    fn find_step(&mut self, source: &mut dyn LogSource) -> Option<LogUpdate> {
        let opened = self.open.as_ref()?.opened;
        let mut pending = self.pending_find.take()?;
        let count = self.copy_group.min(pending.remaining.len());
        let group: Vec<u64> = pending.remaining.drain(..count).collect();
        let mut found = Vec::new();
        let mut failed = None;
        match source.texts(&group) {
            Ok(texts) => {
                for (number, text) in group.into_iter().zip(texts) {
                    pending.looked += 1;
                    match text {
                        Some(text) if pending.wanted.is_in(&text) => found.push(number),
                        Some(_) => {}
                        None => pending.unreadable += 1,
                    }
                }
            }
            Err(error) => failed = Some(Finding::Failed(error.into())),
        }
        let PendingFind { find, looked, unreadable, .. } = pending;
        let state = match failed {
            Some(failed) => failed,
            None if pending.remaining.is_empty() => Finding::Done(found),
            None => {
                self.pending_find = Some(pending);
                Finding::Going(found)
            }
        };
        Some(LogUpdate::Find { opened, find, looked, unreadable, state })
    }

    /// Runs the single highest-priority piece of work: names, open, properties, full event, sentences, copy batch,
    /// filter source lists, new events, next block of lines, a group of events to look in, infos.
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
            // Before the first line is read, or the events in between would be lost.
            let watched = source.watch(&log, kind, query.as_deref(), self.announce(opened));
            return match source.open_query(&log, kind, more, query.as_deref()) {
                Ok(()) => {
                    let mut news = News::default();
                    let watching = watched.unwrap_or_else(|error| {
                        news.arrived(Err(error));
                        None
                    });
                    let state = if start_paused {
                        self.notify_paused = true;
                        OpenState::UserPaused
                    } else {
                        OpenState::Reading
                    };
                    self.open = Some(OpenLog {
                        opened,
                        is_log: log.is_log(),
                        read: 0,
                        limit: self.limit_step,
                        state,
                        news,
                        _watching: watching,
                    });
                    let logs = source.refused();
                    (!logs.is_empty()).then_some(LogUpdate::Refused { opened, logs })
                }
                Err(error) => {
                    self.open = None;
                    self.notify_paused = false;
                    self.pending_event = None;
                    self.pending_sentences = None;
                    self.pending_copy = None;
                    self.pending_find = None;
                    Some(LogUpdate::Lines {
                        opened,
                        lines: Vec::new(),
                        unreadable: 0,
                        state: Reading::Failed(error),
                    })
                }
            };
        }

        if let Some(log) = self.pending_properties.take() {
            let properties = source.properties(&log);
            return Some(LogUpdate::Properties { log, properties });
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
                    let problem: Problem = error.into();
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
                        let problem: Problem = error.into();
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

        if let Some(open) = &mut self.open
            && let Some(update) = open.news.tell(open.opened)
        {
            return Some(update);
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
                    open.news.first_lines(&block.lines, open.is_log);
                    // Fewer lines without the end: Windows stopped halfway, and the next read says why.
                    let state = if block.is_end || taken == 0 {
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

        if let Some(update) = self.find_step(source) {
            return Some(update);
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
        log_properties::WhenFull,
        logs::{Block, Level},
        model::Loadable,
        time::LocalTime,
    };
    use std::sync::Mutex;

    struct FakeLogs {
        names: Vec<LogName>,
        total_events: usize,
        cursor: usize,
        fail_open: Option<SourceError>,
        fail_next_at: Option<usize>,
        /// The block before the failure has fewer lines than asked.
        is_cut_short: bool,
        calls: Vec<String>,
        /// What each event says, beyond "Event" and its number. `None`: it cannot be read.
        texts: Vec<(u64, Option<&'static str>)>,
        fail_texts: bool,
        /// Each log watched, whether with a filter, and after how many of `calls`.
        watches: Vec<(String, bool, usize)>,
        /// Given to who watches as soon as it starts.
        arrive_at_once: Vec<u64>,
        fail_watch: Option<SourceError>,
        arrived: Option<Arrived>,
        /// How many logs are watched now.
        watched: Arc<()>,
    }

    impl FakeLogs {
        fn new(names: &[&str], total_events: usize) -> Self {
            Self {
                names: names.iter().map(|n| LogName((*n).into())).collect(),
                total_events,
                cursor: 0,
                fail_open: None,
                fail_next_at: None,
                is_cut_short: false,
                calls: Vec::new(),
                texts: Vec::new(),
                fail_texts: false,
                watches: Vec::new(),
                arrive_at_once: Vec::new(),
                fail_watch: None,
                arrived: None,
                watched: Arc::new(()),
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

        fn properties(&mut self, log: &LogName) -> Result<LogProperties, SourceError> {
            self.calls.push(format!("properties:{log}"));
            if &*log.0 == "Security" {
                return Err(SourceError::Denied);
            }
            Ok(LogProperties {
                kind: LogKind::Admin,
                is_on: true,
                is_classic: true,
                publisher: None,
                path: None,
                max_bytes: 20_971_520,
                when_full: WhenFull::Overwrite,
                file: Loadable::Denied,
            })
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
            let before = self.fail_next_at.filter(|_| self.is_cut_short).map(|at| at - self.cursor);
            let take = remaining.min(count).min(before.unwrap_or(count));
            let lines = (0..take).map(|i| line((self.total_events - self.cursor - i) as u64)).collect();
            self.cursor += take;
            Ok(Block { lines, unreadable: 0, is_end: self.cursor >= self.total_events })
        }

        fn sentences(&mut self, numbers: &[u64]) -> Result<Vec<(u64, Sentence)>, SourceError> {
            self.calls.push(format!("sentences:{numbers:?}"));
            Ok(numbers.iter().map(|&n| (n, Sentence::Text(format!("Event {n}").into()))).collect())
        }

        fn texts(&mut self, numbers: &[u64]) -> Result<Vec<Option<String>>, SourceError> {
            self.calls.push(format!("texts:{numbers:?}"));
            if self.fail_texts {
                return Err(SourceError::Failed(Problem { code: 1722, message: "Lost.".into() }));
            }
            let text = |number: &u64| match self.texts.iter().find(|(known, _)| known == number) {
                Some((_, text)) => text.map(String::from),
                None => Some(format!("Event {number}")),
            };
            Ok(numbers.iter().map(text).collect())
        }

        fn watch(
            &mut self,
            log: &LogName,
            _kind: LogKind,
            query: Option<&Query>,
            mut arrived: Arrived,
        ) -> Result<Option<Watching>, SourceError> {
            self.watches.push((log.0.to_string(), query.is_some(), self.calls.len()));
            if let Some(error) = &self.fail_watch {
                return Err(error.clone());
            }
            if !self.arrive_at_once.is_empty() {
                arrived(Ok(self.arrive_at_once.clone()));
            }
            self.arrived = Some(arrived);
            Ok(Some(Box::new(self.watched.clone())))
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
    fn open_request(opened: u64, query: Option<Arc<Query>>) -> LogRequest {
        LogRequest::Open { opened, log: LogName("System".into()), kind: LogKind::Admin, more: false, query }
    }

    fn find_request(find: u64, text: &str, numbers: Vec<u64>) -> LogRequest {
        LogRequest::Find { find, wanted: Wanted::new(text).unwrap(), numbers }
    }

    /// `(find, looked, unreadable, state)` of the updates about a search.
    fn finds(updates: &[LogUpdate]) -> Vec<(u64, usize, usize, Finding)> {
        let find = |update: &LogUpdate| match update {
            LogUpdate::Find { opened: 1, find, looked, unreadable, state } => {
                Some((*find, *looked, *unreadable, state.clone()))
            }
            _ => None,
        };
        updates.iter().filter_map(find).collect()
    }

    fn news(updates: &[LogUpdate]) -> Vec<usize> {
        let count = |update: &LogUpdate| match update {
            LogUpdate::NewEvents { opened: 1, count } => Some(*count),
            _ => None,
        };
        updates.iter().filter_map(count).collect()
    }

    #[test]
    fn finds_in_groups_and_says_how_far_it_is() {
        let mut source = FakeLogs::new(&["System"], 200);
        source.texts = vec![(130, None), (80, Some("The disk is FULL.")), (70, Some("The disk is full."))];
        let mut schedule = Schedule::default();
        schedule.receive(open_request(1, None));
        schedule.receive(find_request(7, "disk is full", (1..=200).rev().collect()));

        let updates = drain(&mut schedule, &mut source);
        // The lines come first: they are fast, and the search is not.
        assert_eq!(&source.calls[..2], ["open:System", "next:200"]);
        assert_eq!(
            finds(&updates),
            [
                (7, 50, 0, Finding::Going(vec![])),
                (7, 100, 1, Finding::Going(vec![])),
                (7, 150, 1, Finding::Going(vec![80, 70])),
                (7, 200, 1, Finding::Done(vec![])),
            ]
        );

        schedule.receive(find_request(8, "nowhere", vec![3, 2, 1]));
        assert_eq!(finds(&drain(&mut schedule, &mut source)), [(8, 3, 0, Finding::Done(vec![]))]);
        source.fail_texts = true;
        schedule.receive(find_request(9, "nowhere", (1..=60).collect()));
        let failed = Finding::Failed(Problem { code: 1722, message: "Lost.".into() });
        assert_eq!(finds(&drain(&mut schedule, &mut source)), [(9, 0, 0, failed)]);
    }

    #[test]
    fn a_search_lets_the_rest_pass_and_can_be_stopped() {
        let mut source = FakeLogs::new(&["System"], 200);
        let mut schedule = Schedule::default();
        schedule.receive(open_request(1, None));
        drain(&mut schedule, &mut source);
        schedule.receive(find_request(1, "nowhere", (1..=200).collect()));
        assert_eq!(finds(&[schedule.step(&mut source).unwrap()]), [(1, 50, 0, Finding::Going(vec![]))]);
        schedule.receive(LogRequest::Sentences(vec![9]));
        assert!(matches!(schedule.step(&mut source), Some(LogUpdate::Sentences { .. })));

        // A new search takes the place of the old one, which says nothing more.
        schedule.receive(find_request(2, "nowhere", (1..=60).collect()));
        assert_eq!(finds(&[schedule.step(&mut source).unwrap()]), [(2, 50, 0, Finding::Going(vec![]))]);
        schedule.receive(LogRequest::CancelFind);
        assert!(!schedule.has_work());

        schedule.receive(find_request(3, "nowhere", vec![1]));
        schedule.receive(LogRequest::Close);
        schedule.receive(find_request(4, "nowhere", vec![1]));
        assert!(!schedule.has_work(), "nothing to look in without a log");
    }

    #[test]
    fn a_block_cut_short_is_not_the_end() {
        let mut source = FakeLogs::new(&["System"], 500);
        source.fail_next_at = Some(120);
        source.is_cut_short = true;
        let mut schedule = Schedule::default();
        schedule.receive(open_request(1, None));
        let updates = drain(&mut schedule, &mut source);
        let states = updates.iter().filter_map(|update| match update {
            LogUpdate::Lines { lines, state, .. } => Some((lines.len(), state.clone())),
            _ => None,
        });
        let failed = SourceError::Failed(Problem { code: 1722, message: "Lost.".into() });
        assert_eq!(states.collect::<Vec<_>>(), [(120, Reading::Going), (0, Reading::Failed(failed))]);
    }

    #[test]
    fn in_a_view_a_new_event_can_have_a_lower_number() {
        let mut source = FakeLogs::new(&["System"], 100);
        source.arrive_at_once = vec![0, 100];
        let (sender, inbox) = channel();
        let mut schedule = Schedule { sender: Some(sender), ..Schedule::default() };
        let query = Some(Arc::new(Query::Xml("<QueryList/>".into())));
        let (log, kind) = (LogName::view("x"), LogKind::Admin);
        schedule.receive(LogRequest::Open { opened: 1, log, kind, more: false, query });
        assert_eq!(schedule.step(&mut source), None);
        while let Ok(Message::Arrived { opened, numbers }) = inbox.try_recv() {
            schedule.arrived(opened, numbers);
        }
        assert_eq!(news(&drain(&mut schedule, &mut source)), [1]);
    }

    #[test]
    fn counts_the_new_events_without_those_already_read() {
        let query = Arc::new(Query::Xml("<QueryList/>".into()));
        let mut source = FakeLogs::new(&["System"], 100);
        // 99 and 100 were written between the start of the watch and the read, 101 after it.
        source.arrive_at_once = vec![99, 100, 101];
        let (sender, inbox) = channel();
        let mut schedule = Schedule { sender: Some(sender), ..Schedule::default() };
        let deliver = |schedule: &mut Schedule| {
            while let Ok(Message::Arrived { opened, numbers }) = inbox.try_recv() {
                schedule.arrived(opened, numbers);
            }
        };
        schedule.receive(open_request(1, Some(query)));
        assert_eq!(schedule.step(&mut source), None);
        assert_eq!(
            source.watches,
            [("System".into(), true, 0)],
            "watched before it is opened, with its filter"
        );
        deliver(&mut schedule);
        assert_eq!(news(&drain(&mut schedule, &mut source)), [1]);

        // Many together are told once. A cleared log starts again from 1.
        let mut arrived = source.arrived.take().unwrap();
        arrived(Ok(vec![102, 103]));
        arrived(Ok(vec![1]));
        deliver(&mut schedule);
        assert_eq!(news(&drain(&mut schedule, &mut source)), [4]);
        assert!(!schedule.has_work(), "it waits for Windows, without asking");

        arrived(Err(SourceError::Denied));
        deliver(&mut schedule);
        let updates = drain(&mut schedule, &mut source);
        assert!(matches!(updates[..], [LogUpdate::NotWatched { opened: 1, .. }]), "{updates:?}");

        // What arrives late about the log of before does not count for the new one.
        source.arrive_at_once.clear();
        schedule.receive(open_request(2, None));
        drain(&mut schedule, &mut source);
        arrived(Ok(vec![104]));
        deliver(&mut schedule);
        assert!(!schedule.has_work());
    }

    #[test]
    fn an_empty_log_counts_everything_and_an_unwatched_one_says_why() {
        let mut source = FakeLogs::new(&["System"], 0);
        let mut schedule = Schedule::default();
        schedule.receive(open_request(1, None));
        schedule.step(&mut source);
        schedule.arrived(1, Ok(vec![1, 2]));
        assert_eq!(news(&drain(&mut schedule, &mut source)), [2]);

        source.fail_watch = Some(SourceError::Failed(Problem { code: 15, message: "No.".into() }));
        schedule.receive(open_request(1, None));
        let updates = drain(&mut schedule, &mut source);
        let problem = Problem { code: 15, message: "No.".into() };
        assert_eq!(updates[0], LogUpdate::NotWatched { opened: 1, problem });
        assert!(
            matches!(updates[1], LogUpdate::Lines { state: Reading::Ended, .. }),
            "it is read all the same"
        );
    }

    #[test]
    fn a_log_is_no_longer_watched_when_it_is_closed_or_refused() {
        let mut source = FakeLogs::new(&["System"], 5);
        let watched = source.watched.clone();
        let now = || Arc::strong_count(&watched) - 2;
        let mut schedule = Schedule::default();
        schedule.receive(open_request(1, None));
        drain(&mut schedule, &mut source);
        assert_eq!(now(), 1);
        schedule.receive(open_request(2, None));
        drain(&mut schedule, &mut source);
        assert_eq!(now(), 1, "only the open one");
        schedule.receive(LogRequest::Close);
        assert_eq!(now(), 0);
        source.fail_open = Some(SourceError::Denied);
        schedule.receive(open_request(3, None));
        assert_eq!(drain(&mut schedule, &mut source).len(), 1);
        assert_eq!(now(), 0);
    }

    #[test]
    fn one_log_is_asked_again_before_the_others() {
        let mut source = FakeLogs::new(&["System", "Application"], 5);
        let mut schedule = Schedule { info_group: 1, ..Schedule::default() };
        schedule.receive(LogRequest::List);
        schedule.step(&mut source);
        schedule.receive(LogRequest::Info(LogName("Application".into())));
        drain(&mut schedule, &mut source);
        assert_eq!(source.calls, ["names", "info:Application", "info:System"]);
    }

    #[test]
    fn the_properties_of_a_log_need_no_open_log_and_only_the_last_asked_is_read() {
        let mut source = FakeLogs::new(&["System", "Security"], 5);
        let mut schedule = Schedule::default();
        schedule.receive(LogRequest::Properties(LogName("System".into())));
        schedule.receive(LogRequest::Properties(LogName("Security".into())));
        let updates = drain(&mut schedule, &mut source);
        let log = LogName("Security".into());
        assert_eq!(updates, [LogUpdate::Properties { log, properties: Err(SourceError::Denied) }]);
        assert_eq!(source.calls, ["properties:Security"]);
        assert!(!schedule.has_work());
    }
}
