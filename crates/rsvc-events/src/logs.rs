//! Reads every event log of this PC for the Event logs tab. It only reads; all `unsafe` calls stay in
//! `rsvc_platform::event_lines`.

use crate::xml::{self, FormattedNames};
use rsvc_core::{
    log_event::{
        EventRead, MAX_VALUE_CHARS, clean_inline, clean_multiline, format_keywords, format_opcode,
        format_task,
    },
    logs::{
        Block, EventLine, Level, LogInfo, LogKind, LogName, LogSource, MoreFields, Sentence, clean_sentence,
    },
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_platform::{
    account, clock,
    event_lines::{self, Channel, RawEventRead, RawMore, RawSentence},
};
use std::{collections::HashMap, sync::Arc};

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
                self.open_log.as_ref().map(|l| clean_inline(&l.0, MAX_VALUE_CHARS)).filter(|s| !s.is_empty())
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

impl LogSource for WindowsLogs {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        Ok(event_lines::channel_names()?.into_iter().map(|name| LogName(name.into())).collect())
    }

    fn info(&mut self, log: &LogName) -> Result<LogInfo, SourceError> {
        event_lines::channel_info(&log.0)
    }

    fn open(&mut self, log: &LogName, kind: LogKind) -> Result<(), SourceError> {
        self.open_more(log, kind, false)
    }

    fn open_more(&mut self, log: &LogName, kind: LogKind, more: bool) -> Result<(), SourceError> {
        self.open_log = None;
        self.channel = None;
        self.sources.clear();
        self.users.clear();
        self.texts.clear();
        self.channel = Some(Channel::open(&log.0, kind, more)?);
        self.open_log = Some(log.clone());
        Ok(())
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
        let default_log = self.open_log.as_ref().map_or("", |log| &*log.0).to_owned();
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
    use rsvc_core::model::Loadable;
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
}
