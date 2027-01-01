//! Reads every event log of this PC for the Event logs tab, the saved ones, and several together (views). It only reads; all
//! `unsafe` calls stay in `rsvc_platform::event_lines`.

use crate::xml::{self, FormattedNames};
use rsvc_core::{
    event_filter::{
        self, KeywordDef, MAX_PUBLISHER_ITEMS, MAX_PUBLISHERS, Query, SourceDetails, TaskCategory, XmlError,
    },
    log_event::{
        EventRead, EventTime, MAX_VALUE_CHARS, clean_inline, clean_multiline, format_keywords, format_opcode,
        format_task,
    },
    log_properties::{LogFile, LogProperties, WhenFull},
    logs::{
        Arrived, Block, EventLine, Level, LogInfo, LogKind, LogName, LogSource, MoreFields, Place, Sentence,
        Watching, clean_sentence,
    },
    model::Loadable,
    source::{Problem, SourceError},
    text::fold,
    time::LocalTime,
};
use rsvc_platform::{
    account, clock,
    error::file_error,
    event_lines::{self, Channel, RawEventRead, RawMore, RawSentence},
    event_watch::Watch,
};
use std::{collections::HashMap, os::windows::fs::MetadataExt as _, sync::Arc};

/// Maximum number of SID-to-account resolutions kept while a log is open.
const MAX_USERS: usize = 1_000;
/// Maximum number of repeated extra texts interned while a log is open.
const MAX_INTERNED: usize = 5_000;

/// The logs of this PC, as the user of this process can read them.
#[derive(Default)]
pub struct WindowsLogs {
    open_log: Option<LogName>,
    channel: Option<Channel>,
    /// Shared source names while a log is open.
    sources: HashMap<String, Arc<str>>,
    /// Cached SID -> account name lookups while a log is open.
    users: HashMap<String, Arc<str>>,
    /// Interned extra column texts (task, opcode, keywords, log, computer, event source name).
    texts: HashMap<String, Arc<str>>,
    /// Cached UTC-to-local offset in minutes for the last quarter-hour bucket.
    offset_cache: OffsetCache,
}

impl WindowsLogs {
    fn intern(&mut self, source: String) -> Arc<str> {
        if let Some(shared) = self.sources.get(&source) {
            return shared.clone();
        }
        let shared: Arc<str> = Arc::from(source.as_str());
        self.sources.insert(source, shared.clone());
        shared
    }

    fn intern_text(&mut self, text: String) -> Arc<str> {
        if let Some(shared) = self.texts.get(&text) {
            return shared.clone();
        }
        let shared: Arc<str> = Arc::from(text.as_str());
        if self.texts.len() < MAX_INTERNED {
            self.texts.insert(text, shared.clone());
        }
        shared
    }

    fn resolve_user_arc(&mut self, sid: &str) -> Option<Arc<str>> {
        let sid = sid.trim();
        if sid.is_empty() {
            return None;
        }
        if let Some(cached) = self.users.get(sid) {
            return (!cached.is_empty()).then(|| cached.clone());
        }
        let resolved = account::account_name(sid);
        let cleaned = clean_inline(&resolved, MAX_VALUE_CHARS);
        let shared: Arc<str> = Arc::from(cleaned.as_str());
        if self.users.len() < MAX_USERS {
            self.users.insert(sid.to_owned(), shared.clone());
        }
        (!shared.is_empty()).then_some(shared)
    }

    fn resolve_user(&mut self, sid: &str) -> String {
        self.resolve_user_arc(sid).map_or_else(String::new, |s| s.to_string())
    }

    /// The log of an event that does not name it. Of an event in a view or in a file it is not known.
    fn default_log(&self) -> &str {
        self.open_log.as_ref().filter(|log| log.is_log()).map_or("", |log| &log.0)
    }

    /// What there is to know of a saved log is in the file itself. It has neither settings nor a largest size: they stay at 0
    /// and at the first choice of Windows.
    fn file_properties(&mut self, path: &str) -> Result<LogProperties, SourceError> {
        let info = event_lines::file_info(path)?;
        let file = std::fs::metadata(path).map_err(|error| file_error(&error))?;
        let mut time = |time: u64| {
            // 0: the disk does not keep it.
            let time = Some(time).filter(|time| *time != 0)?;
            let (time, second) = self.offset_cache.local_time(time, clock::utc_offset)?;
            Some(EventTime { time, second })
        };
        Ok(LogProperties {
            kind: info.kind,
            is_on: info.is_on,
            is_classic: false,
            publisher: None,
            path: Some(clean_inline(path, MAX_VALUE_CHARS).into()),
            max_bytes: 0,
            when_full: WhenFull::Overwrite,
            file: Loadable::Ready(LogFile {
                bytes: Some(file.file_size()),
                created: time(file.creation_time()),
                written: time(file.last_write_time()),
                opened: time(file.last_access_time()),
                events: info.events.ready().copied(),
                is_full: None,
            }),
        })
    }

    fn build_more(&mut self, raw: RawMore, keywords_raw: u64) -> Box<MoreFields> {
        let task_name = raw.task_name.map(|s| clean_inline(&s, MAX_VALUE_CHARS)).filter(|s| !s.is_empty());
        let opcode_name =
            raw.opcode_name.map(|s| clean_inline(&s, MAX_VALUE_CHARS)).filter(|s| !s.is_empty());
        let keyword_names: Vec<String> = raw
            .keyword_names
            .into_iter()
            .map(|s| clean_inline(&s, MAX_VALUE_CHARS))
            .filter(|s| !s.is_empty())
            .collect();

        let task = format_task(task_name.as_deref(), raw.task).map(|s| self.intern_text(s));
        let opcode = format_opcode(opcode_name.as_deref(), raw.opcode).map(|s| self.intern_text(s));
        let keywords = format_keywords(&keyword_names, Some(keywords_raw)).map(|s| self.intern_text(s));
        let user = raw.user_sid.as_deref().and_then(|sid| self.resolve_user_arc(sid));

        let channel =
            raw.channel.map(|s| clean_inline(&s, MAX_VALUE_CHARS)).filter(|s| !s.is_empty()).or_else(|| {
                Some(clean_inline(self.default_log(), MAX_VALUE_CHARS)).filter(|s| !s.is_empty())
            });
        let log = channel.map(|s| self.intern_text(s));
        let computer = raw
            .computer
            .map(|s| clean_inline(&s, MAX_VALUE_CHARS))
            .filter(|s| !s.is_empty())
            .map(|s| self.intern_text(s));
        let event_source_name = raw
            .event_source_name
            .map(|s| clean_inline(&s, MAX_VALUE_CHARS))
            .filter(|s| !s.is_empty())
            .map(|s| self.intern_text(s));

        Box::new(MoreFields {
            keywords,
            task,
            user,
            opcode,
            log,
            computer,
            process_id: raw.process_id,
            thread_id: raw.thread_id,
            processor_id: raw.processor_id,
            session_id: raw.session_id,
            kernel_time: raw.kernel_time,
            user_time: raw.user_time,
            processor_time: raw.processor_time,
            correlation_id: raw.activity_id,
            relative_correlation_id: raw.related_activity_id,
            event_source_name,
        })
    }
}

/// Only the kind of a log: it does not open it, so it can be asked about all of them.
pub fn kind(name: &str) -> Result<LogKind, SourceError> {
    event_lines::channel_kind(name)
}

impl LogSource for WindowsLogs {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        Ok(event_lines::channel_names()?.into_iter().map(|name| LogName(name.into())).collect())
    }

    fn info(&mut self, log: &LogName) -> Result<LogInfo, SourceError> {
        match log.place() {
            Place::Log(name) => event_lines::channel_info(name),
            Place::File(path) => event_lines::file_info(path),
            Place::View(_) => Err(only_of_logs()),
        }
    }

    fn properties(&mut self, log: &LogName) -> Result<LogProperties, SourceError> {
        match log.place() {
            Place::Log(_) => {}
            Place::File(path) => return self.file_properties(path),
            Place::View(_) => return Err(only_of_logs()),
        }
        let raw = event_lines::channel_properties(&log.0)?;
        let info = event_lines::channel_info(&log.0)?;
        let text = |text: Option<String>| {
            text.map(|text| clean_inline(&text, MAX_VALUE_CHARS))
                .filter(|text| !text.is_empty())
                .map(Arc::from)
        };
        let mut time = |time: Option<u64>| {
            let (time, second) = self.offset_cache.local_time(time?, clock::utc_offset)?;
            Some(EventTime { time, second })
        };
        let file = match raw.file {
            Ok(file) => Loadable::Ready(LogFile {
                bytes: file.bytes,
                created: time(file.created),
                written: time(file.written),
                opened: time(file.opened),
                events: file.events,
                is_full: file.is_full,
            }),
            Err(error) => Loadable::from(Err(error)),
        };
        Ok(LogProperties {
            kind: info.kind,
            is_on: info.is_on,
            is_classic: raw.is_classic,
            publisher: text(raw.publisher),
            path: text(raw.path),
            max_bytes: raw.max_bytes,
            when_full: WhenFull::from_flags(raw.keeps, raw.archives),
            file,
        })
    }

    fn open(&mut self, log: &LogName, kind: LogKind) -> Result<(), SourceError> {
        self.open_query(log, kind, false, None)
    }

    fn open_more(&mut self, log: &LogName, kind: LogKind, more: bool) -> Result<(), SourceError> {
        self.open_query(log, kind, more, None)
    }

    fn open_query(
        &mut self,
        log: &LogName,
        kind: LogKind,
        more: bool,
        query: Option<&Query>,
    ) -> Result<(), SourceError> {
        let query_xml = query_xml(log, query)?;
        // Open before replacing `self.channel` so a refused filter never drops the open log.
        let query_xml = query_xml.as_deref();
        let channel = match log.place() {
            Place::Log(name) => Channel::open(name, kind, more, query_xml)?,
            Place::File(path) => Channel::open_file(path, kind, more, query_xml)?,
            Place::View(_) => {
                let query = query_xml.ok_or_else(no_question)?;
                Channel::open_view(&xml::query_paths(query), kind, more, query)?
            }
        };
        self.sources.clear();
        self.users.clear();
        self.texts.clear();
        self.channel = Some(channel);
        self.open_log = Some(log.clone());
        Ok(())
    }

    fn refused(&mut self) -> Vec<(LogName, Problem)> {
        match (&self.channel, &self.open_log) {
            (Some(channel), Some(open)) => match channel.refused() {
                Ok(logs) => {
                    logs.iter().map(|(name, why)| (LogName(name.as_str().into()), why.clone())).collect()
                }
                // Not to be hidden: some logs can be missing, and nobody knows which.
                Err(problem) => vec![(open.clone(), problem.clone())],
            },
            _ => Vec::new(),
        }
    }

    fn next(&mut self, count: usize) -> Result<Block, SourceError> {
        let raw = self.channel.as_mut().ok_or_else(not_open)?.next(count)?;
        let mut lines = Vec::with_capacity(raw.lines.len());
        let mut unreadable = raw.unreadable;
        for item in raw.lines {
            let Some((time, second)) = self.offset_cache.local_time(item.file_time, clock::utc_offset) else {
                unreadable += 1;
                continue;
            };
            let source = self.intern(clean_inline(&item.source, MAX_VALUE_CHARS));
            let more = item.more.map(|more| self.build_more(*more, item.keywords));
            lines.push(EventLine {
                number: item.number,
                time,
                second,
                level: Level::from_raw(item.level, item.keywords),
                source,
                id: item.id,
                more,
            });
        }
        Ok(Block { lines, unreadable, is_end: raw.is_end })
    }

    fn sentences(&mut self, numbers: &[u64]) -> Result<Vec<(u64, Sentence)>, SourceError> {
        let raw = self.channel.as_mut().ok_or_else(not_open)?.sentences(numbers)?;
        let mapped = raw
            .into_iter()
            .map(|(number, sentence)| {
                let sentence = match sentence {
                    RawSentence::Text(text) => Sentence::Text(clean_sentence(&text)),
                    RawSentence::Missing(problem) => Sentence::Missing(problem),
                    RawSentence::Gone => Sentence::Gone,
                };
                (number, sentence)
            })
            .collect();
        Ok(mapped)
    }

    fn events(&mut self, numbers: &[u64]) -> Result<Vec<(u64, EventRead)>, SourceError> {
        let raw = self.channel.as_mut().ok_or_else(not_open)?.events(numbers)?;
        let default_log = self.default_log().to_owned();
        let mut mapped = Vec::with_capacity(raw.len());
        for (number, read) in raw {
            let read = match read {
                RawEventRead::Gone => EventRead::Gone,
                RawEventRead::Failed(problem) => EventRead::Failed(problem),
                RawEventRead::Ready(raw) => {
                    let sentence = match raw.sentence {
                        RawSentence::Text(text) => {
                            Sentence::Text(clean_multiline(&text, MAX_VALUE_CHARS).into())
                        }
                        RawSentence::Missing(problem) => Sentence::Missing(problem),
                        RawSentence::Gone => Sentence::Gone,
                    };
                    let names = FormattedNames {
                        level: raw.level_name,
                        task: raw.task_name,
                        opcode: raw.opcode_name,
                        keywords: raw.keyword_names,
                    };
                    let parsed = xml::full_event(
                        &raw.xml,
                        &default_log,
                        sentence,
                        names,
                        |utc| utc.plus_minutes(clock::utc_offset(utc).unwrap_or_default()),
                        |sid| self.resolve_user(sid),
                    );
                    match parsed {
                        Some(event) => EventRead::Ready(Box::new(event)),
                        None => EventRead::Failed(Problem {
                            code: 0,
                            message: "The event XML could not be read.".into(),
                        }),
                    }
                }
            };
            mapped.push((number, read));
        }
        Ok(mapped)
    }

    fn texts(&mut self, numbers: &[u64]) -> Result<Vec<Option<String>>, SourceError> {
        let channel = self.channel.as_mut().ok_or_else(not_open)?;
        // In the order of the log Windows goes through it once, instead of once for each event.
        let mut in_order = numbers.to_vec();
        channel.sort_for_reading(&mut in_order);
        let mut texts = HashMap::with_capacity(numbers.len());
        let mut without = Vec::new();
        for (number, sentence) in channel.sentences(&in_order)? {
            match sentence {
                RawSentence::Text(text) => {
                    drop(texts.insert(number, clean_multiline(&text, MAX_VALUE_CHARS)))
                }
                RawSentence::Missing(_) => without.push(number),
                RawSentence::Gone => drop(texts.insert(number, String::new())),
            }
        }
        for (number, read) in self.events(&without)? {
            match read {
                EventRead::Ready(event) => {
                    let values: Vec<_> = event.values.into_iter().map(|value| value.value).collect();
                    texts.insert(number, values.join(" "));
                }
                EventRead::Gone => drop(texts.insert(number, String::new())),
                EventRead::Failed(_) => {}
            }
        }
        Ok(numbers.iter().map(|number| texts.get(number).cloned()).collect())
    }

    fn watch(
        &mut self,
        log: &LogName,
        kind: LogKind,
        query: Option<&Query>,
        arrived: Arrived,
    ) -> Result<Option<Watching>, SourceError> {
        if kind.is_direct() {
            return Ok(None);
        }
        let query = query_xml(log, query)?;
        let watch = match log.place() {
            Place::Log(name) => Watch::start(name, query.as_deref(), arrived)?,
            // Nobody writes in it any more.
            Place::File(_) => return Ok(None),
            Place::View(_) => {
                let query = query.ok_or_else(no_question)?;
                let names = xml::query_paths(&query);
                if names.iter().all(|name| !LogName(name.as_str().into()).is_log()) {
                    return Ok(None);
                }
                Watch::start_view(&names, &query, arrived)?
            }
        };
        Ok(Some(Box::new(watch)))
    }

    fn publishers(&mut self) -> Result<Vec<Arc<str>>, SourceError> {
        let mut names: Vec<String> = event_lines::publishers()?
            .into_iter()
            .map(|name| clean_inline(&name, MAX_VALUE_CHARS))
            .filter(|name| !name.is_empty())
            .collect();
        names.sort_by(|a, b| fold(a).cmp(&fold(b)).then_with(|| a.cmp(b)));
        names.dedup();
        names.truncate(MAX_PUBLISHERS);
        Ok(names.into_iter().map(Arc::<str>::from).collect())
    }

    fn publisher_details(&mut self, source: &str) -> Result<SourceDetails, SourceError> {
        let raw = event_lines::publisher_details(source)?;
        let mut tasks = Vec::new();
        for item in raw.tasks {
            let name = clean_inline(&item.name, MAX_VALUE_CHARS);
            if !name.is_empty() && !tasks.iter().any(|t: &TaskCategory| t.value == item.value) {
                tasks.push(TaskCategory { value: item.value, name: name.into() });
                if tasks.len() >= MAX_PUBLISHER_ITEMS {
                    break;
                }
            }
        }
        tasks.sort_by(|a, b| fold(&a.name).cmp(&fold(&b.name)).then_with(|| a.value.cmp(&b.value)));

        let mut keywords = Vec::new();
        for item in raw.keywords {
            let name = clean_inline(&item.name, MAX_VALUE_CHARS);
            if !name.is_empty() && !keywords.iter().any(|k: &KeywordDef| k.mask == item.mask) {
                keywords.push(KeywordDef { mask: item.mask, name: name.into() });
                if keywords.len() >= MAX_PUBLISHER_ITEMS {
                    break;
                }
            }
        }
        keywords.sort_by(|a, b| fold(&a.name).cmp(&fold(&b.name)).then_with(|| a.mask.cmp(&b.mask)));
        Ok(SourceDetails { tasks, keywords })
    }
}

/// What Windows wants for a filter, or for a view. `None`: every event, which cannot be for a view. That of a file does not
/// name it: its path has to be given apart.
pub(crate) fn query_xml(log: &LogName, query: Option<&Query>) -> Result<Option<String>, SourceError> {
    let is_view = matches!(log.place(), Place::View(_));
    let refused = |error: XmlError| SourceError::InvalidQuery(error.to_string().into());
    let xml = match query {
        None if is_view => return Err(no_question()),
        Some(Query::Fields(filter)) if is_view && filter.logs.is_empty() => {
            return Err(SourceError::InvalidQuery("This view does not name any log.".into()));
        }
        None => return Ok(None),
        Some(Query::Fields(filter)) if filter.is_empty() => return Ok(None),
        Some(Query::Fields(filter)) => {
            let xml = filter
                .to_xml_resolved(
                    log,
                    |local| EventTime { time: clock::local_to_utc(local.time), second: local.second },
                    resolve_user_to_sid,
                )
                .map_err(|reason| SourceError::InvalidQuery(reason.into()))?;
            xml::check_query_paths(&xml, log).map_err(refused)?;
            xml
        }
        Some(Query::Xml(xml)) => {
            xml::validate_query_xml(xml, log).map_err(refused)?;
            xml.clone()
        }
    };
    if xml::has_text_lost_in_xml(&xml) {
        let alone = if is_view { None } else { xml::only_condition(&xml) };
        return alone.map(Some).ok_or_else(|| {
            SourceError::InvalidQuery(
                "Windows may not find a text that has “'” together with “&” or “<”, except in one log and without events left out."
                    .into(),
            )
        });
    }
    Ok(Some(match log.place() {
        Place::Log(_) => xml,
        Place::File(_) => xml::without_paths(&xml),
        Place::View(_) => xml::with_plain_paths(&xml),
    }))
}

fn no_question() -> SourceError {
    SourceError::InvalidQuery("This view has nothing to ask to Windows.".into())
}

fn only_of_logs() -> SourceError {
    let message = "A view has no properties of its own: it shows the events of other logs.".into();
    SourceError::Failed(Problem { code: 0, message })
}

fn resolve_user_to_sid(user: &str) -> Result<String, String> {
    if let Some(sid) = event_filter::normalize_sid(user) {
        return Ok(sid);
    }
    account::find_identifier(user).ok_or_else(|| format!("Unknown user: {user}."))
}

fn not_open() -> SourceError {
    SourceError::Failed(Problem { code: 0, message: "No log is open.".into() })
}

/// Keeps the timezone offset of the last 15-minute UTC bucket so we do not call Windows for every event.
#[derive(Default)]
struct OffsetCache {
    last: Option<(i64, i32)>,
}

impl OffsetCache {
    fn local_time(
        &mut self,
        file_time: u64,
        lookup: impl FnOnce(LocalTime) -> Option<i32>,
    ) -> Option<(LocalTime, u8)> {
        let utc = LocalTime::from_file_time(file_time)?;
        // 1601-01-01 to 1970-01-01 is an exact multiple of 60 seconds, so modulo 60 gives the UTC second.
        let second = ((file_time / 10_000_000) % 60) as u8;
        let quarter = utc.minutes_from_1970().div_euclid(15);
        let offset = match self.last {
            Some((cached, offset)) if cached == quarter => offset,
            _ => {
                let offset = lookup(utc).unwrap_or_default();
                self.last = Some((quarter, offset));
                offset
            }
        };
        Some((utc.plus_minutes(offset), second))
    }
}

/// Read-only tests on the PC where they run, plus unit tests for the offset cache and interning.
#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{event_about::About, event_filter::Filter};
    use std::cell::Cell;

    #[test]
    fn offset_cache_reuses_within_the_same_quarter_hour() {
        let calls = Cell::new(0);
        let mut cache = OffsetCache::default();
        // 2026-12-25 16:30:59 UTC
        let base = 134_426_898_590_000_000u64;
        let lookup = |_: LocalTime| {
            calls.set(calls.get() + 1);
            Some(60)
        };
        let (t1, s1) = cache.local_time(base, lookup).unwrap();
        // 10 minutes later: same 15-minute quarter (16:30..16:45).
        let (t2, s2) = cache.local_time(base + 600 * 10_000_000, lookup).unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!((t1.to_string(), s1), ("2026-12-25 17:30".into(), 59));
        assert_eq!((t2.to_string(), s2), ("2026-12-25 17:40".into(), 59));
        // 20 minutes later: next 15-minute quarter (16:45..17:00).
        let (t3, s3) = cache.local_time(base + 1200 * 10_000_000, lookup).unwrap();
        assert_eq!(calls.get(), 2);
        assert_eq!((t3.to_string(), s3), ("2026-12-25 17:50".into(), 59));
    }

    #[test]
    fn source_names_are_shared() {
        let mut logs = WindowsLogs::default();
        let a = logs.intern("Service Control Manager".into());
        let b = logs.intern("Service Control Manager".into());
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn system_has_events_newest_first_with_sentences() {
        let mut logs = WindowsLogs::default();
        let names = logs.names().unwrap();
        let system = LogName("System".into());
        assert!(names.contains(&system));

        let info = logs.info(&system).unwrap();
        assert_eq!(info.kind, LogKind::Admin);
        assert!(info.is_on);
        assert!(matches!(info.events, Loadable::Ready(count) if count > 0));

        logs.open(&system, info.kind).unwrap();
        let block = logs.next(20).unwrap();
        assert!(!block.lines.is_empty());
        assert!(block.lines.is_sorted_by_key(|line| std::cmp::Reverse(line.number)));

        let numbers: Vec<u64> = block.lines.iter().take(5).map(|line| line.number).collect();
        let sentences = logs.sentences(&numbers).unwrap();
        assert_eq!(sentences.len(), numbers.len());
        assert!(sentences.iter().zip(&numbers).all(|((got, _), asked)| got == asked));
        let has_text = sentences
            .iter()
            .any(|(_, sentence)| matches!(sentence, Sentence::Text(text) if !text.is_empty()));
        assert!(has_text, "expected at least one formatted sentence in System: {sentences:?}");

        let full = logs.events(&numbers).unwrap();
        assert_eq!(full.len(), numbers.len());
        for (line, (number, read)) in block.lines.iter().take(5).zip(&full) {
            assert_eq!(*number, line.number);
            let EventRead::Ready(event) = read else { panic!("expected Ready, got {read:?}") };
            assert_eq!(event.id, line.id);
            assert_eq!(event.record_number.value(), Some(&line.number));
            assert!(event.xml.contains(&format!(">{}</EventID>", line.id)), "{}", event.xml);
        }
    }

    #[test]
    fn an_unknown_log_is_an_error_and_not_empty() {
        let mut logs = WindowsLogs::default();
        let unknown = LogName("rsvc-there-is-no-such-log".into());
        assert!(logs.info(&unknown).is_err());
        assert!(logs.open(&unknown, LogKind::Operational).is_err());
    }

    #[test]
    fn a_view_has_only_its_question() {
        let mut logs = WindowsLogs::default();
        let view = LogName::view("mine");
        assert!(logs.info(&view).is_err());
        assert!(logs.properties(&view).is_err());
        assert!(matches!(logs.open(&view, LogKind::Admin), Err(SourceError::InvalidQuery(_))));

        let named = |names: &[&str]| {
            let logs = names.iter().map(|name| LogName((*name).into())).collect();
            Query::Fields(Filter { logs, ..Default::default() })
        };
        let missing = "rsvc-there-is-no-such-log";
        logs.open_query(&view, LogKind::Admin, true, Some(&named(&["System", missing]))).unwrap();
        let refused = logs.refused();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert_eq!((&*refused[0].0.0, refused[0].1.code), (missing, 15007));
        let lines = logs.next(5).unwrap().lines;
        assert!(!lines.is_empty());
        for line in lines {
            assert_eq!(line.more.unwrap().log.as_deref(), Some("System"));
        }
        // What is open stays open.
        assert!(logs.open_query(&view, LogKind::Admin, false, Some(&named(&[missing]))).is_err());
        assert!(logs.next(5).is_ok());
    }

    #[test]
    fn the_properties_of_a_file_are_those_of_the_file() {
        let path = std::env::temp_dir().join(format!("rsvc-logs-{}.evtx", std::process::id()));
        std::fs::write(&path, "not a log").unwrap();
        let file = LogName::file(&path.to_string_lossy());
        let mut logs = WindowsLogs::default();
        let refused = (logs.properties(&file), logs.open(&file, LogKind::Operational));
        let watched = logs.watch(&file, LogKind::Operational, None, Box::new(|_| {}));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(refused, (Err(_), Err(_))), "{refused:?}");
        assert!(matches!(watched, Ok(None)));
        assert!(matches!(logs.properties(&file), Err(SourceError::NotFound)));
    }

    #[test]
    fn system_extra_values_match_full_events() {
        use rsvc_core::event_view::{self, EventColumn};

        let mut logs = WindowsLogs::default();
        let system = LogName("System".into());
        let info = logs.info(&system).unwrap();
        logs.open_more(&system, info.kind, true).unwrap();
        let block = logs.next(50).unwrap();
        assert!(!block.lines.is_empty());
        assert!(block.lines.iter().all(|line| line.more.is_some()));

        let numbers: Vec<u64> = block.lines.iter().map(|line| line.number).collect();
        let full = logs.events(&numbers).unwrap();
        assert_eq!(full.len(), block.lines.len());

        let mut compared = 0usize;
        for (line, (number, read)) in block.lines.iter().zip(&full) {
            assert_eq!(*number, line.number);
            let EventRead::Ready(event) = read else { continue };
            compared += 1;
            let fields = event.fields();
            for col in EventColumn::ALL.into_iter().filter(|c| c.needs_more()) {
                let from_line = event_view::value(line, col);
                let from_full = fields
                    .iter()
                    .find(|(label, _)| *label == col.label())
                    .map_or("", |(_, val)| val.as_str());
                assert_eq!(
                    from_line.as_ref(),
                    from_full,
                    "record {number}, column {:?} ({})",
                    col,
                    col.label()
                );
            }
        }
        assert!(compared > 0, "expected at least one readable System event");
    }

    #[test]
    fn filter_information_on_system_returns_only_information() {
        use rsvc_core::event_filter::{Filter, FilterLevel};

        let mut logs = WindowsLogs::default();
        let system = LogName("System".into());
        let query = Query::Fields(Filter { levels: vec![FilterLevel::Information], ..Default::default() });
        logs.open_query(&system, LogKind::Admin, false, Some(&query)).unwrap();
        let block = logs.next(50).unwrap();
        assert!(!block.lines.is_empty(), "System should have Information events");
        assert!(
            block.lines.iter().all(|line| line.level == Level::Information),
            "every returned event must be Information: {:?}",
            block.lines.iter().map(|l| l.level).collect::<Vec<_>>()
        );
    }

    #[test]
    fn invalid_xml_filter_is_refused_with_a_reason() {
        let mut logs = WindowsLogs::default();
        let system = LogName("System".into());
        let bad = Query::Xml(
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\">",
                "<Select Path=\"System\">*[System[</Select></Query></QueryList>",
            )
            .into(),
        );
        let result = logs.open_query(&system, LogKind::Admin, false, Some(&bad));
        assert!(
            matches!(result, Err(SourceError::InvalidQuery(ref reason)) if !reason.is_empty()),
            "expected InvalidQuery with reason, got {result:?}"
        );
    }

    #[test]
    fn the_properties_of_the_logs_of_this_pc() {
        let mut logs = WindowsLogs::default();
        let system = logs.properties(&LogName("System".into())).unwrap();
        assert!(system.is_on && system.is_classic && system.max_bytes > 0);
        assert!(system.path.unwrap().to_lowercase().ends_with("system.evtx"));
        let file = system.file.ready().unwrap();
        assert!(!file.is_missing() && file.bytes > Some(0) && file.events > Some(0));
        assert!(file.created <= file.written);
        let none = logs.properties(&LogName("rsvc-there-is-no-such-log".into()));
        assert!(none.is_err(), "{none:?}");
    }

    #[test]
    fn windows_understands_the_question_about_a_task_and_a_service() {
        let mut logs = WindowsLogs::default();
        let service = About::Service { name: "rsvc-no's".into(), display_name: Some("A & <B>".into()) };
        for about in [About::Task(r"\Example\Bob's & Ann's <copy>".into()), service] {
            let log = about.log();
            let query = Query::Fields(Filter { about: Some(about), ..Default::default() });
            logs.open_query(&log, LogKind::Operational, false, Some(&query)).unwrap();
            assert_eq!(logs.next(10).unwrap(), Block { is_end: true, ..Default::default() });
        }
    }

    #[test]
    fn a_name_that_windows_loses_in_xml_is_asked_without_it() {
        let ask = |log: &LogName, about: &str, left_out: &str| {
            let filter = Filter {
                about: Some(About::Task(about.into())),
                event_ids: rsvc_core::event_filter::EventIds::parse(left_out).unwrap(),
                ..Default::default()
            };
            query_xml(log, Some(&Query::Fields(filter)))
        };
        let log = LogName("System".into());
        let odd = r"\A & 'b'";
        let plain =
            "*[EventData[Data[@Name='TaskName']=\"\\A & 'b'\" or Data[@Name='TaskPath']=\"\\A & 'b'\"]]";
        assert_eq!(ask(&log, odd, ""), Ok(Some(plain.into())));
        assert_eq!(ask(&LogName::file(r"C:\a.evtx"), odd, ""), Ok(Some(plain.into())));
        // Better than an empty list.
        assert!(matches!(ask(&log, odd, "-3"), Err(SourceError::InvalidQuery(_))));
        for usual in [r"\A & b", r"\A 'b'", r"\A > 'b'"] {
            assert!(ask(&log, usual, "-3").unwrap().unwrap().starts_with("<QueryList>"), "{usual}");
        }
    }
}
