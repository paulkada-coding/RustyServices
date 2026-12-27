//! Reads every event log of this PC for the Event logs tab. It only reads; all `unsafe` calls stay in
//! `rsvc_platform::event_lines`.

use rsvc_core::{
    logs::{Block, EventLine, Level, LogInfo, LogKind, LogName, LogSource, Sentence, clean_sentence},
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_platform::{
    clock,
    event_lines::{self, Channel, RawSentence},
};
use std::{collections::HashMap, sync::Arc};

/// The logs of this PC, as the user of this process can read them.
#[derive(Default)]
pub struct WindowsLogs {
    channel: Option<Channel>,
    /// Shared source names while a log is open.
    sources: HashMap<String, Arc<str>>,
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
}

impl LogSource for WindowsLogs {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        Ok(event_lines::channel_names()?.into_iter().map(|name| LogName(name.into())).collect())
    }

    fn info(&mut self, log: &LogName) -> Result<LogInfo, SourceError> {
        event_lines::channel_info(&log.0)
    }

    fn open(&mut self, log: &LogName, kind: LogKind) -> Result<(), SourceError> {
        self.channel = None;
        self.sources.clear();
        self.channel = Some(Channel::open(&log.0, kind)?);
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
            let source = self.intern(item.source);
            lines.push(EventLine {
                number: item.number,
                time,
                second,
                level: Level::from_raw(item.level, item.keywords),
                source,
                id: item.id,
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
    }

    #[test]
    fn an_unknown_log_is_an_error_and_not_empty() {
        let mut logs = WindowsLogs::default();
        let unknown = LogName("rsvc-there-is-no-such-log".into());
        assert!(logs.info(&unknown).is_err());
        assert!(logs.open(&unknown, LogKind::Operational).is_err());
    }
}
