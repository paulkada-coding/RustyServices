//! The page "Summary": how many events of each kind in the last hour, day and week. No Windows code.

use crate::{
    log_event::EventTime,
    logs::{EventLine, Level, LogName},
    source::Problem,
};
use std::{collections::HashMap, sync::Arc};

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

const HOUR: i64 = 3_600;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;

/// Always in the summary, also when there are none, and in this order.
const LEVELS: [Level; 7] = [
    Level::Critical,
    Level::Error,
    Level::Warning,
    Level::Information,
    Level::Verbose,
    Level::AuditFailure,
    Level::AuditSuccess,
];

impl Counts {
    /// `age` in seconds, less than zero for a date after now.
    fn add(&mut self, age: i64) {
        self.hour += u64::from(age <= HOUR);
        self.day += u64::from(age <= DAY);
        self.week += u64::from(age <= WEEK);
        self.total += 1;
    }

    fn add_all(&mut self, other: Self) {
        self.hour += other.hour;
        self.day += other.day;
        self.week += other.week;
        self.total += other.total;
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Kind {
    level: Level,
    id: u32,
    source: Arc<str>,
    log: Arc<str>,
}

/// Counts the events one by one.
pub struct Counter {
    now: EventTime,
    kinds: HashMap<Kind, Counts>,
}

impl Counter {
    /// `now` in local time, as the events are.
    pub fn new(now: EventTime) -> Self {
        Self { now, kinds: HashMap::new() }
    }

    /// An event with a date after `now` counts in the last hour. One of exactly an hour ago too, as for Windows.
    pub fn add(&mut self, line: &EventLine) {
        let log = line.more.as_ref().and_then(|more| more.log.clone()).unwrap_or_else(|| "unknown".into());
        let kind = Kind { level: line.level, id: line.id, source: line.source.clone(), log };
        let then = EventTime { time: line.time, second: line.second };
        self.kinds.entry(kind).or_default().add(seconds(self.now) - seconds(then));
    }

    pub fn finish(self, refused: Vec<(LogName, Problem)>, unreadable: u64) -> Summary {
        let empty = |level| SummaryLevel { level, counts: Counts::default(), kinds: Vec::new() };
        let mut levels: Vec<SummaryLevel> = LEVELS.into_iter().map(empty).collect();
        for (Kind { level, id, source, log }, counts) in self.kinds {
            let at = levels.iter().position(|known| known.level == level).unwrap_or_else(|| {
                levels.push(empty(level));
                levels.len() - 1
            });
            levels[at].counts.add_all(counts);
            levels[at].kinds.push(SummaryKind { source, id, log, counts });
        }
        levels[LEVELS.len()..].sort_by_key(|other| match other.level {
            Level::Other(number) => number,
            _ => 0,
        });
        for level in &mut levels {
            level.kinds.sort_by(|a, b| {
                let often = |kind: &SummaryKind| (kind.counts.total, kind.counts.week);
                often(b)
                    .cmp(&often(a))
                    .then_with(|| (&a.source, a.id, &a.log).cmp(&(&b.source, b.id, &b.log)))
            });
        }
        Summary { levels, when: self.now, refused, unreadable }
    }
}

/// From any fixed moment: only the difference counts.
fn seconds(time: EventTime) -> i64 {
    time.time.minutes_from_1970() * 60 + i64::from(time.second)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{logs::MoreFields, time::LocalTime};

    const NOW: EventTime =
        EventTime { time: LocalTime { year: 2026, month: 3, day: 1, hour: 0, minute: 30 }, second: 15 };

    /// An event of so many seconds before [`NOW`].
    fn line(age: i64, level: Level, source: &str, id: u32, log: &str) -> EventLine {
        let left = i64::from(NOW.second) - age;
        EventLine {
            number: 1,
            time: NOW.time.plus_minutes(left.div_euclid(60) as i32),
            second: left.rem_euclid(60) as u8,
            level,
            source: source.into(),
            id,
            more: Some(Box::new(MoreFields { log: Some(log.into()), ..Default::default() })),
        }
    }

    #[test]
    fn the_edges_of_hour_day_and_week() {
        let counts = |age| {
            let mut counter = Counter::new(NOW);
            counter.add(&line(age, Level::Error, "A", 1, "System"));
            let summary = counter.finish(Vec::new(), 0);
            let Counts { hour, day, week, total } = summary.levels[1].counts;
            assert_eq!(summary.levels[1].kinds[0].counts, summary.levels[1].counts);
            (hour, day, week, total)
        };
        assert_eq!(counts(0), (1, 1, 1, 1));
        assert_eq!(counts(3_600), (1, 1, 1, 1));
        assert_eq!(counts(3_601), (0, 1, 1, 1));
        assert_eq!(counts(86_400), (0, 1, 1, 1));
        assert_eq!(counts(86_401), (0, 0, 1, 1));
        assert_eq!(counts(604_800), (0, 0, 1, 1));
        assert_eq!(counts(604_801), (0, 0, 0, 1));
        // A PC whose clock was moved back.
        assert_eq!(counts(-5_000_000), (1, 1, 1, 1));
    }

    #[test]
    fn every_level_in_its_order_and_the_most_frequent_first() {
        let mut counter = Counter::new(NOW);
        for (level, source, id, log) in [
            (Level::Other(9), "A", 1, "System"),
            (Level::Error, "B", 1, "System"),
            (Level::Error, "A", 2, "System"),
            (Level::Error, "A", 2, "System"),
            (Level::Error, "B", 1, "Application"),
            (Level::Other(7), "A", 1, "System"),
            (Level::AuditFailure, "A", 1, "Security"),
        ] {
            counter.add(&line(10, level, source, id, log));
        }
        let refused = vec![(LogName("Security".into()), Problem { code: 5, message: "".into() })];
        let summary = counter.finish(refused.clone(), 3);
        assert_eq!((summary.when, summary.unreadable, &summary.refused), (NOW, 3, &refused));
        let levels: Vec<_> = summary.levels.iter().map(|level| (level.level, level.counts.total)).collect();
        assert_eq!(
            levels,
            [
                (Level::Critical, 0),
                (Level::Error, 4),
                (Level::Warning, 0),
                (Level::Information, 0),
                (Level::Verbose, 0),
                (Level::AuditFailure, 1),
                (Level::AuditSuccess, 0),
                (Level::Other(7), 1),
                (Level::Other(9), 1),
            ]
        );
        let kinds: Vec<_> = summary.levels[1]
            .kinds
            .iter()
            .map(|kind| (&*kind.source, kind.id, &*kind.log, kind.counts.total))
            .collect();
        assert_eq!(kinds, [("A", 2, "System", 2), ("B", 1, "Application", 1), ("B", 1, "System", 1)]);
    }

    #[test]
    fn a_log_that_is_not_known_is_said() {
        let mut counter = Counter::new(NOW);
        counter.add(&EventLine { more: None, ..line(0, Level::Warning, "A", 1, "") });
        assert_eq!(&*counter.finish(Vec::new(), 0).levels[2].kinds[0].log, "unknown");
    }
}
