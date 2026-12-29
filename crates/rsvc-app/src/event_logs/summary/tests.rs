//! Headless tests of the page "Summary", with invented data.

use super::*;
use crate::event_logs::tests::{click, draw};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, base::Root};
use rsvc_core::{
    event_summary::{Counts, SummaryLevel},
    log_event::EventTime,
    log_properties::{LogFile, WhenFull},
    logs::{LogInfo, LogKind},
    model::Loadable,
    time::LocalTime,
};
// Named, so that it wins over the `test` of GPUI that `super::*` brings in.
use std::{cell::RefCell, prelude::v1::test};

struct Test {
    page: Entity<SummaryPage>,
    jobs: Rc<RefCell<Vec<LogJob>>>,
    events: Rc<RefCell<Vec<SummaryEvent>>>,
}

fn setup(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let jobs: Rc<RefCell<Vec<LogJob>>> = Rc::default();
    let ask: Rc<dyn Fn(LogJob)> = {
        let jobs = jobs.clone();
        Rc::new(move |job: LogJob| jobs.borrow_mut().push(job))
    };
    let events: Rc<RefCell<Vec<SummaryEvent>>> = Rc::default();
    let mut page = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let entity = cx.new(|cx| SummaryPage::new(ask, window, cx));
        let heard = events.clone();
        cx.subscribe(&entity, move |_, _, event: &SummaryEvent, _| heard.borrow_mut().push(event.clone()))
            .detach();
        page = Some(entity.clone());
        Root::new(entity, window, cx)
    });
    let test = Test { page: page.unwrap(), jobs, events };
    draw(cx);
    (test, cx)
}

fn name(text: &str) -> LogName {
    LogName(text.into())
}

fn log(text: &str, info: Loadable<LogInfo>) -> Log {
    Log { name: name(text), info }
}

fn info(kind: LogKind) -> Loadable<LogInfo> {
    Loadable::Ready(LogInfo { kind, is_on: true, events: Loadable::Ready(1) })
}

fn logs() -> Vec<Log> {
    vec![
        log("System", info(LogKind::Admin)),
        log("Security", info(LogKind::Admin)),
        log("Trace", info(LogKind::Debug)),
    ]
}

fn summary(refused: Vec<(LogName, Problem)>) -> Summary {
    let counts = Counts { hour: 1, day: 2, week: 3, total: 4 };
    let kind =
        SummaryKind { source: "Service Control Manager".into(), id: 7034, log: "System".into(), counts };
    Summary {
        levels: vec![
            SummaryLevel { level: Level::Error, counts, kinds: vec![kind] },
            SummaryLevel { level: Level::AuditFailure, counts: Counts::default(), kinds: Vec::new() },
        ],
        when: EventTime {
            time: LocalTime { year: 2026, month: 12, day: 29, hour: 9, minute: 30 },
            second: 5,
        },
        refused,
        unreadable: 0,
    }
}

impl Test {
    fn show(&self, logs: &[Log], cx: &mut VisualTestContext) {
        self.page.update(cx, |page, cx| {
            page.set_logs(logs, cx);
            page.on_show(cx);
        });
        draw(cx);
    }

    fn apply(&self, answer: LogAnswer, cx: &mut VisualTestContext) {
        self.page.update(cx, |page, cx| page.apply(answer, cx));
        draw(cx);
    }

    fn done(&self, summary_of: u64, result: Summary, cx: &mut VisualTestContext) {
        self.apply(LogAnswer::SummaryDone { summary: summary_of, result: Ok(result) }, cx);
    }

    fn status(&self, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
        self.page.read_with(cx, |page, _| page.status())
    }

    fn take_jobs(&self) -> Vec<LogJob> {
        self.jobs.borrow_mut().drain(..).collect()
    }
}

#[gpui_kit::test]
fn it_waits_for_the_logs_and_counts_once(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    let pending = [log("System", Loadable::Pending), log("Security", Loadable::Pending)];
    test.show(&pending, cx);
    assert!(test.take_jobs().is_empty(), "no summary of logs not yet known");
    assert_eq!(test.status(cx), [(words::WAITING.to_owned(), false)]);

    test.show(&[pending[0].clone(), log("Security", info(LogKind::Admin))], cx);
    assert!(test.take_jobs().is_empty());

    test.show(&logs(), cx);
    let asked = vec![name("System"), name("Security")];
    assert_eq!(
        test.take_jobs(),
        [LogJob::Summary { summary: 1, logs: asked.clone() }, LogJob::Sizes { sizes: 1, logs: asked },]
    );
    let mut more = logs();
    more.push(log("Application", info(LogKind::Admin)));
    test.show(&more, cx);
    assert!(test.take_jobs().is_empty(), "no new count for every group of logs");
}

#[gpui_kit::test]
fn late_answers_are_thrown_away_and_the_count_can_be_stopped(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    test.show(&logs(), cx);
    test.page.update(cx, |page, cx| page.refresh(cx));
    draw(cx);
    test.take_jobs();

    test.apply(LogAnswer::Summing { summary: 1, events: 9 }, cx);
    test.done(1, summary(Vec::new()), cx);
    assert_eq!(test.status(cx), [("Counting…".to_owned(), false)]);
    test.apply(LogAnswer::Summing { summary: 2, events: 1_500 }, cx);
    assert_eq!(test.status(cx), [("Counting… 1,500 events".to_owned(), false)]);

    click("event-summary-stop", cx);
    assert_eq!(test.take_jobs(), [LogJob::CancelSummary]);
    test.done(2, summary(Vec::new()), cx);
    assert_eq!(test.status(cx), [(words::STOPPED.to_owned(), false)]);
    assert!(cx.debug_bounds("summary-level-0").is_none());
}

#[gpui_kit::test]
fn refused_logs_are_said_with_their_reason(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    test.show(&logs(), cx);
    test.done(1, summary(vec![(name("Security"), Problem::from(SourceError::Denied))]), cx);
    assert_eq!(
        test.status(cx),
        [
            ("Counted at 2026-12-29 09:30:05 in 1 log".to_owned(), false),
            ("1 log was not counted.".to_owned(), true),
        ]
    );
    assert!(cx.debug_bounds("event-summary-not-counted").is_some());
    assert!(cx.debug_bounds("summary-refused-0").is_some());
}

#[test]
fn what_is_not_known_is_never_zero() {
    let zero = Counts::default();
    assert_eq!(words::counts(zero, false), ["?", "?", "?", "?"]);
    assert_eq!(words::counts(zero, true), ["0", "0", "0", "0"]);

    let security = log("Security", info(LogKind::Admin));
    let cells = words::log_cells(&security, Some(&Err(SourceError::Denied)), false);
    assert_eq!(cells, ["On", "denied", "denied", "denied", "denied"]);
    assert_eq!(words::log_cells(&security, None, true)[1], "…");

    let properties = LogProperties {
        kind: LogKind::Admin,
        is_on: true,
        is_classic: true,
        publisher: None,
        path: None,
        max_bytes: 20 << 20,
        when_full: WhenFull::Overwrite,
        file: Loadable::Denied,
    };
    let cells = words::log_cells(&security, Some(&Ok(properties.clone())), false);
    assert_eq!(cells, ["On", "denied", "20 MB", "denied", "Overwrites oldest"]);
    let empty = LogProperties { file: Loadable::Ready(LogFile::default()), ..properties };
    let cells = words::log_cells(&security, Some(&Ok(empty)), false);
    assert_eq!((cells[1].as_str(), cells[3].as_str()), ("no file yet", "never"));
}

#[gpui_kit::test]
fn a_level_opens_and_its_kinds_and_the_logs_open(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    test.show(&logs(), cx);
    test.done(1, summary(Vec::new()), cx);
    assert!(cx.debug_bounds("summary-kind-0-0").is_none());
    click("summary-level-0", cx);
    click("summary-kind-0-0", cx);
    click("summary-log-0", cx);

    let filter = Filter {
        levels: vec![FilterLevel::Error],
        sources: vec!["Service Control Manager".into()],
        event_ids: EventIds { include: vec![IdRange::single(7034)], exclude: Vec::new() },
        ..Default::default()
    };
    assert_eq!(
        *test.events.borrow(),
        [
            SummaryEvent::OpenKind { log: name("System"), filter: Box::new(filter) },
            SummaryEvent::Open(name("System")),
        ]
    );
}

#[gpui_kit::test]
fn the_list_is_used_from_the_keyboard(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    test.show(&logs(), cx);
    test.done(1, summary(Vec::new()), cx);
    cx.update(|window, cx| test.page.read(cx).focus.clone().focus(window, cx));
    draw(cx);
    // The first level, opened, then its kind.
    cx.simulate_keystrokes("down right down enter");
    draw(cx);
    assert!(matches!(&test.events.borrow()[..], [SummaryEvent::OpenKind { .. }]));
    // `left` closes the level of the kind; the last line is the last log.
    cx.simulate_keystrokes("left end enter");
    draw(cx);
    assert!(cx.debug_bounds("summary-kind-0-0").is_none());
    assert_eq!(test.events.borrow().last(), Some(&SummaryEvent::Open(name("Security"))));
}

#[test]
fn audits_are_told_by_their_keywords() {
    let kind = &summary(Vec::new()).levels[0].kinds[0];
    let SummaryEvent::OpenKind { filter, .. } = open_kind(Level::AuditFailure, kind) else { panic!() };
    assert_eq!((filter.levels.len(), filter.keywords), (0, AUDIT_FAILURE));
}
