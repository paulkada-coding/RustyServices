//! Reads from the logs of Windows what went wrong with one service or one task. Only `change` can do more than read. What the
//! events mean is decided by `rsvc_core::events`; why these logs and these events, in `docs/events.md`.

pub mod change;
pub mod library;
pub mod logs;
mod save;
mod summary;
pub mod work;
mod xml;

pub use xml::validate_query_xml;

use rsvc_core::{
    event_about::About,
    events::{
        self, Event, LogState, Records, ServiceInLogs, crash_window, knows_service_event, knows_task_event,
        needs_crashes,
    },
    model::TaskPath,
    source::{EventSource, Problem, SourceError},
    time::LocalTime,
};
use rsvc_platform::{
    clock,
    error::message,
    event_log::{Log, Order, Writer, is_on, read},
};

/// More than what a healthy PC has. Reading so many takes about 0.2 s.
const MOST: usize = 5000;
const MOST_CRASHES: usize = 1000;

/// The logs of this PC, as the user of this process can read them.
#[derive(Default)]
pub struct WindowsEvents;

impl EventSource for WindowsEvents {
    fn service(&mut self, service: &ServiceInLogs) -> Result<Records, SourceError> {
        // The name is not part of the question. It is written in several places, and the events of all the services are few.
        let found = Found::read(Log::System, &services_query(), MOST, |event| {
            (!knows_service_event(event)).then_some(Writer::ServiceManager)
        })?;
        let mut crashes = Vec::new();
        let mut crashes_unknown = None;
        let windows = needs_crashes(service, &found.events).map(crash_window);
        let window = windows.reduce(|all, one| (all.0.min(one.0), all.1.max(one.1)));
        if let Some((from, to)) = window {
            match Found::read(Log::Application, &crashes_query(from, to), MOST_CRASHES, |_| None) {
                Ok(found) => {
                    let too_many = || Problem {
                        code: 0,
                        message: "There are too many crashes to read them all.".into(),
                    };
                    crashes_unknown = found.incomplete.or_else(|| found.too_many.then(too_many));
                    crashes = found.events;
                }
                Err(error) => crashes_unknown = Some(error.into()),
            }
        }
        let folder = std::env::var("SystemRoot").unwrap_or_default();
        let (groups, other_copies) = events::of_service(service, &folder, &found.events, &crashes, &message);
        let about =
            About::Service { name: service.name.0.clone(), display_name: service.display_name.clone() };
        let no_events = groups.is_empty() && has_no_events(Log::System, &about);
        Ok(Records { groups, crashes_unknown, other_copies, no_events, ..found.records(Log::System)? })
    }

    fn task(&mut self, path: &TaskPath) -> Result<Records, SourceError> {
        let found = Found::read(Log::Tasks, &task_query(&path.0), MOST, |event| {
            (!knows_task_event(event)).then_some(Writer::TaskScheduler)
        })?;
        let groups = events::of_task(&path.0, &found.events, &message);
        let no_events = groups.is_empty() && has_no_events(Log::Tasks, &About::Task(path.0.clone()));
        Ok(Records { groups, no_events, ..found.records(Log::Tasks)? })
    }
}

/// Only if it is certain: if it cannot be known, there could be some. It takes about 0.1 s.
fn has_no_events(log: Log, about: &About) -> bool {
    let Ok(question) = about.question() else { return false };
    let mut found = false;
    read(log, &question, Order::NewestFirst, 1, &mut |_| found = true).is_ok() && !found
}

/// What was read from a log.
#[derive(Default)]
struct Found {
    /// The most recent first.
    events: Vec<Event>,
    unreadable: usize,
    too_many: bool,
    incomplete: Option<Problem>,
}

impl Found {
    /// `ask`: of which events the sentence of Windows is needed, given their number.
    fn read(
        log: Log,
        query: &str,
        most: usize,
        ask: impl Fn(u32) -> Option<Writer>,
    ) -> Result<Self, SourceError> {
        let mut found = Self::default();
        let result = read(log, query, Order::NewestFirst, most, &mut |event| match event
            .xml()
            .ok()
            .and_then(|text| xml::event(&text, in_local_time))
        {
            Some(mut known) => {
                known.sentence = ask(known.id).and_then(|writer| event.sentence(writer).ok());
                found.events.push(known);
            }
            None => found.unreadable += 1,
        });
        match result {
            Ok(too_many) => found.too_many = too_many,
            Err(error) if found.events.is_empty() => return Err(error),
            Err(error) => found.incomplete = Some(error.into()),
        }
        Ok(found)
    }

    /// Without the groups.
    fn records(self, log: Log) -> Result<Records, SourceError> {
        let since = match self.events.last() {
            Some(oldest) if self.too_many || self.incomplete.is_some() => Some(oldest.time),
            _ => first(log, Order::OldestFirst)?,
        };
        let log = match is_on(log)? {
            true => LogState::On,
            false => LogState::Off { last: first(log, Order::NewestFirst)? },
        };
        Ok(Records {
            log,
            since,
            too_many: self.too_many,
            incomplete: self.incomplete,
            unreadable: self.unreadable,
            ..Default::default()
        })
    }
}

/// The time of the first event of a log, in this order.
fn first(log: Log, order: Order) -> Result<Option<LocalTime>, SourceError> {
    let mut time = None;
    read(log, "*", order, 1, &mut |event| {
        time = event.xml().ok().and_then(|text| xml::event(&text, in_local_time)).map(|event| event.time);
    })?;
    Ok(time)
}

fn in_local_time(utc: LocalTime) -> LocalTime {
    utc.plus_minutes(clock::utc_offset(utc).unwrap_or_default())
}

/// Critical, error and warning.
const PROBLEM: &str = "(Level=1 or Level=2 or Level=3)";

fn services_query() -> String {
    format!("*[System[Provider[@Name='{}'] and {PROBLEM}]]", Writer::ServiceManager.name())
}

/// Some events that explain a failure are not marked as a problem. Windows accepts at most 20 conditions.
fn task_query(path: &str) -> String {
    let writer = Writer::TaskScheduler.name();
    let ids = "EventID=111 or EventID=128 or EventID=201 or (EventID>=327 and EventID<=330)";
    let events = format!("Provider[@Name='{writer}'] and ({PROBLEM} or {ids})");
    // The names of the files cannot have this character, and those of the tasks are names of files. If one had it, the answer
    // would be longer, and the choice is made anyway by who reads it.
    if path.contains('"') {
        return format!("*[System[{events}]]");
    }
    format!("*[System[{events}] and EventData[Data[@Name='TaskName']=\"{path}\"]]")
}

/// Seconds from 1970, both included.
fn crashes_query(from: i64, to: i64) -> String {
    let (from, to) = (xml::written(from), xml::written(to + 1));
    let when = format!("TimeCreated[@SystemTime>='{from}' and @SystemTime<'{to}']");
    format!("*[System[Provider[@Name='Application Error'] and EventID=1000 and {when}]]")
}

/// These read the logs of the PC where they run, whatever is there, and change nothing.
#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::model::ServiceName;

    #[test]
    fn questions_that_windows_understands() {
        for (log, query) in [
            (Log::System, services_query()),
            (Log::Tasks, task_query(r"\Example\Bob's & Ann's <copy>")),
            (Log::Tasks, task_query("\\Example\\\"odd\"")),
            (Log::Application, crashes_query(1_798_285_098, 1_798_285_108)),
        ] {
            let result = read(log, &query, Order::NewestFirst, 1, &mut |_| {});
            assert!(result.is_ok(), "{query}: {result:?}");
        }
    }

    #[test]
    fn the_name_of_a_task_cannot_change_the_question() {
        assert!(!task_query("\\a\"] or *[\"").contains("] or *["));
        assert!(task_query(r"\a' or 'b").ends_with(r#"="\a' or 'b"]]"#));
    }

    #[test]
    fn an_entry_that_never_had_problems() {
        let service = ServiceInLogs {
            name: ServiceName("rsvc-there-is-no-such-service".into()),
            display_name: None,
            command: None,
            is_user_copy: false,
        };
        let records = WindowsEvents.service(&service).unwrap();
        assert_eq!((records.count(), &records.log), (0, &LogState::On));
        assert!(records.since.is_some(), "the log of the system is never empty");
        assert!(records.no_events);
        let records = WindowsEvents.task(&TaskPath(r"\rsvc-there-is-no-such-task".into())).unwrap();
        assert_eq!(records.count(), 0);
    }

    #[test]
    fn a_log_with_too_many_events_says_from_when_it_was_read() {
        let found = Found::read(Log::System, "*", 3, |_| None).unwrap();
        assert!(found.too_many && found.events.len() == 3 && found.unreadable == 0);
        assert!(found.events.is_sorted_by_key(|event| std::cmp::Reverse(event.millis)));
        let oldest = found.events[2].time;
        let records = found.records(Log::System).unwrap();
        assert_eq!((records.since, records.too_many), (Some(oldest), true));
    }

    #[test]
    fn no_question_no_answer() {
        assert!(Found::read(Log::System, "*[", 3, |_| None).is_err());
    }
}
