//! Counts the events of many logs for the page "Summary".

use crate::logs::WindowsLogs;
use rsvc_core::{
    event_filter::{Filter, Query},
    event_summary::{Counter, Summary},
    event_work::Progress,
    log_event::EventTime,
    logs::{LogKind, LogName, LogSource},
    source::SourceError,
    time::LocalTime,
};
use rsvc_platform::clock;
use std::time::{SystemTime, UNIX_EPOCH};

const BLOCK: usize = 2_000;

pub(crate) fn summary(logs: &[LogName], progress: Progress) -> Result<Option<Summary>, SourceError> {
    count(&mut WindowsLogs::default(), logs, now(), progress)
}

fn count(
    source: &mut dyn LogSource,
    logs: &[LogName],
    now: EventTime,
    progress: Progress,
) -> Result<Option<Summary>, SourceError> {
    let mut counter = Counter::new(now);
    if logs.is_empty() {
        return Ok(Some(counter.finish(Vec::new(), 0)));
    }
    let query = Query::Fields(Filter { logs: logs.to_vec(), ..Default::default() });
    // With every column, because the log of each event is among the others.
    source.open_query(&LogName::view("summary"), LogKind::Admin, true, Some(&query))?;
    let (mut read, mut unreadable) = (0, 0);
    loop {
        let block = source.next(BLOCK)?;
        for line in &block.lines {
            counter.add(line);
        }
        let in_block = block.lines.len() + block.unreadable;
        unreadable += block.unreadable as u64;
        read += in_block as u64;
        if progress(read).is_break() {
            return Ok(None);
        }
        if block.is_end || in_block == 0 {
            break;
        }
    }
    Ok(Some(counter.finish(source.refused(), unreadable)))
}

/// The local time, with the seconds: [`clock::now`] does not have them, and the edge of the last hour would move by a minute.
fn now() -> EventTime {
    const FROM_1601_TO_1970: u64 = 11_644_473_600;
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    let utc = LocalTime::from_file_time((seconds + FROM_1601_TO_1970) * 10_000_000);
    let local = utc.and_then(|utc| Some(utc.plus_minutes(clock::utc_offset(utc)?)));
    match local {
        Some(time) => EventTime { time, second: (seconds % 60) as u8 },
        None => EventTime { time: clock::now(), second: 0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{
        log_event::EventRead,
        log_properties::LogProperties,
        logs::{Block, EventLine, Level, LogInfo, MoreFields, Sentence},
        source::Problem,
    };
    use std::ops::ControlFlow;

    const NOW: EventTime =
        EventTime { time: LocalTime { year: 2026, month: 12, day: 29, hour: 12, minute: 0 }, second: 0 };

    /// Invented logs: only what the summary uses.
    #[derive(Default)]
    struct Invented {
        /// The last one first.
        blocks: Vec<Result<Block, SourceError>>,
        refused: Vec<(LogName, Problem)>,
        asked: Option<(LogName, bool, Query)>,
    }

    impl LogSource for Invented {
        fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
            unreachable!()
        }

        fn info(&mut self, _: &LogName) -> Result<LogInfo, SourceError> {
            unreachable!()
        }

        fn properties(&mut self, _: &LogName) -> Result<LogProperties, SourceError> {
            unreachable!()
        }

        fn open(&mut self, _: &LogName, _: LogKind) -> Result<(), SourceError> {
            unreachable!()
        }

        fn open_query(
            &mut self,
            log: &LogName,
            _: LogKind,
            more: bool,
            query: Option<&Query>,
        ) -> Result<(), SourceError> {
            self.asked = query.map(|query| (log.clone(), more, query.clone()));
            Ok(())
        }

        fn refused(&mut self) -> Vec<(LogName, Problem)> {
            std::mem::take(&mut self.refused)
        }

        fn next(&mut self, _: usize) -> Result<Block, SourceError> {
            self.blocks.pop().unwrap()
        }

        fn sentences(&mut self, _: &[u64]) -> Result<Vec<(u64, Sentence)>, SourceError> {
            unreachable!()
        }

        fn events(&mut self, _: &[u64]) -> Result<Vec<(u64, EventRead)>, SourceError> {
            unreachable!()
        }

        fn texts(&mut self, _: &[u64]) -> Result<Vec<Option<String>>, SourceError> {
            unreachable!()
        }
    }

    fn block(events: usize, unreadable: usize, is_end: bool) -> Result<Block, SourceError> {
        let line = EventLine {
            number: 1,
            time: NOW.time,
            second: 0,
            level: Level::Error,
            source: "Example".into(),
            id: 7,
            more: Some(Box::new(MoreFields { log: Some("System".into()), ..Default::default() })),
        };
        Ok(Block { lines: vec![line; events], unreadable, is_end })
    }

    fn logs() -> Vec<LogName> {
        vec![LogName("System".into()), LogName("Security".into())]
    }

    #[test]
    fn counts_every_block_and_says_what_is_missing() {
        let denied = vec![(LogName("Security".into()), Problem { code: 5, message: "".into() })];
        let mut source = Invented {
            blocks: vec![block(1, 0, true), block(3, 2, false)],
            refused: denied.clone(),
            asked: None,
        };
        let mut told = Vec::new();
        let summary = count(&mut source, &logs(), NOW, &mut |events: u64| {
            told.push(events);
            ControlFlow::Continue(())
        });
        let summary = summary.unwrap().unwrap();
        assert_eq!(told, [5, 6]);
        assert_eq!((summary.levels[1].counts.hour, summary.unreadable), (4, 2));
        assert_eq!(&*summary.levels[1].kinds[0].log, "System");
        assert_eq!((summary.refused, summary.when), (denied, NOW));

        let (name, more, query) = source.asked.unwrap();
        assert_eq!((name, more), (LogName::view("summary"), true));
        assert_eq!(query, Query::Fields(Filter { logs: logs(), ..Default::default() }));
    }

    #[test]
    fn stopped_or_failed_it_is_not_a_summary() {
        let mut source =
            Invented { blocks: vec![block(1, 0, true), block(3, 0, false)], ..Default::default() };
        let stopped = count(&mut source, &logs(), NOW, &mut |_: u64| ControlFlow::Break(()));
        assert_eq!(stopped, Ok(None));
        assert_eq!(source.blocks.len(), 1);

        let mut source =
            Invented { blocks: vec![Err(SourceError::Denied), block(3, 0, false)], ..Default::default() };
        let failed = count(&mut source, &logs(), NOW, &mut |_: u64| ControlFlow::Continue(()));
        assert_eq!(failed, Err(SourceError::Denied));
    }

    #[test]
    fn without_logs_nothing_is_asked() {
        let mut source = Invented::default();
        let none = count(&mut source, &[], NOW, &mut |_: u64| ControlFlow::Break(())).unwrap().unwrap();
        assert!(source.asked.is_none() && none.levels.iter().all(|level| level.counts.total == 0));
    }

    #[test]
    fn now_is_the_local_time() {
        let (before, now, after) = (clock::now(), super::now(), clock::now());
        assert!((before..=after).contains(&now.time), "{before} {} {after}", now.format());
    }
}
