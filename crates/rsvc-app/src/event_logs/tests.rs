//! Headless UI tests for the Event logs tab, using invented data.

use crate::{
    event_logs::{EventLogs, tree, words},
    link::Link,
    window::{self, MainWindow},
};
use gpui_kit::component::table::TableDelegate as _;
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, base::Root};
use rsvc_core::{
    demo::Demo,
    logs::{EventLine, Level, LogInfo, LogKind, LogName, Sentence},
    model::Loadable,
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_engine::{LogRequest, LogUpdate, Reading, Request};
use rsvc_platform::replacement::Replacement;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

struct Test {
    window: Entity<MainWindow>,
    logs: Entity<EventLogs>,
    updates: async_channel::Sender<LogUpdate>,
    log_requests: Rc<RefCell<Vec<LogRequest>>>,
    engine_requests: Rc<RefCell<Vec<Request>>>,
}

fn open(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        window::bind_keys(cx);
    });
    let demo = Demo::new(10, 5, 2026);
    let (snapshots_tx, snapshots) = async_channel::unbounded();
    snapshots_tx.try_send(demo.snapshot()).unwrap();
    let engine_requests = Rc::new(RefCell::new(Vec::new()));
    let send = {
        let requests = engine_requests.clone();
        Rc::new(move |request| requests.borrow_mut().push(request))
    };
    let (updates, log_updates) = async_channel::unbounded();
    let log_requests = Rc::new(RefCell::new(Vec::new()));
    let send_log = {
        let requests = log_requests.clone();
        Rc::new(move |request| requests.borrow_mut().push(request))
    };
    let link = Link {
        snapshots,
        send,
        log_updates,
        send_log,
        can_change: true,
        replace: Arc::new(|_| Ok(Replacement::Off)),
    };
    let mut main_view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let main = cx.new(|cx| MainWindow::new(link, window, cx));
        main_view = Some(main.clone());
        Root::new(main, window, cx)
    });
    let window = main_view.unwrap();
    let logs = window.read_with(cx, |view, _| view.event_logs().clone());
    logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, _| table.delegate_mut().set_sentence_delay(Duration::ZERO));
    });
    draw(cx);
    (Test { window, logs, updates, log_requests, engine_requests }, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn log_name(name: &str) -> LogName {
    LogName(name.into())
}

fn event_line(number: u64) -> EventLine {
    EventLine {
        number,
        time: LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 },
        second: (number % 60) as u8,
        level: Level::Error,
        source: "Service Control Manager".into(),
        id: 7034,
    }
}

impl Test {
    fn send(&self, update: LogUpdate, cx: &mut VisualTestContext) {
        self.updates.try_send(update).unwrap();
        draw(cx);
    }

    fn select_log(&self, name: &str, cx: &mut VisualTestContext) {
        let id = tree::leaf_item_id(&log_name(name));
        self.logs.update(cx, |logs, cx| {
            logs.tree_state().update(cx, |tree, cx| {
                let ix = tree.index_of(&id).expect("log is visible in the tree");
                tree.set_selected_index(Some(ix), cx);
            });
        });
        draw(cx);
    }

    fn opened_id(&self, cx: &mut VisualTestContext) -> u64 {
        self.logs.read_with(cx, |logs, _| logs.opened_id())
    }

    fn rows_count(&self, cx: &mut VisualTestContext) -> usize {
        self.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).delegate().rows_count(cx))
    }

    fn empty_state(&self, cx: &mut VisualTestContext) -> words::EmptyState {
        self.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).delegate().empty().clone())
    }

    fn cell_label(&self, row: usize, col: usize, cx: &mut VisualTestContext) -> String {
        self.logs.read_with(cx, |logs, cx| {
            logs.table_state().read(cx).delegate().cell_label(row, col, cx).unwrap().to_string()
        })
    }

    fn tree_labels(&self, cx: &mut VisualTestContext) -> Vec<String> {
        self.logs.read_with(cx, |logs, cx| {
            let tree = logs.tree_state().read(cx);
            let mut out = Vec::new();
            let mut ix = 0;
            while let Some(entry) = tree.entry(ix) {
                out.push(entry.item().label.to_string());
                ix += 1;
            }
            out
        })
    }
}

#[gpui_kit::test]
fn opens_with_ctrl_4_and_lists_only_on_first_visit(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    assert!(!test.window.read_with(cx, |view, _| view.logs_shown()));
    assert!(test.log_requests.borrow().is_empty(), "nothing read before opening the tab");

    // Select a service first so we verify selection is cleared on entry and restored on exit.
    cx.simulate_keystrokes("down down");
    draw(cx);
    let selected_before = test.engine_requests.borrow().last().cloned();
    assert!(matches!(selected_before, Some(Request::Select(Some(_)))));

    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    assert!(test.window.read_with(cx, |view, _| view.logs_shown()));
    assert_eq!(test.log_requests.borrow().as_slice(), &[LogRequest::List]);
    assert_eq!(test.engine_requests.borrow().last(), Some(&Request::Select(None)));
    assert_eq!(test.empty_state(cx), words::EmptyState::NoLog);

    // Typing on the Event logs tab does not go into the search box of the entries.
    cx.simulate_input("updater");
    draw(cx);
    assert!(!test.window.read_with(cx, |view, cx| view.table().read(cx).delegate().query().is_search()));

    // Leaving and coming back does not re-list, and restores the engine selection.
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    assert!(!test.window.read_with(cx, |view, _| view.logs_shown()));
    assert_eq!(test.engine_requests.borrow().last(), selected_before.as_ref());

    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    assert_eq!(test.log_requests.borrow().len(), 1, "still only listed once");

    // The keyboard goes back to the entries, and does not move them while they are hidden.
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(test.engine_requests.borrow().last(), Some(&Request::Select(None)));
    cx.simulate_keystrokes("ctrl-1 down");
    draw(cx);
    let after = test.engine_requests.borrow().last().cloned();
    assert!(matches!(after, Some(Request::Select(Some(_)))) && after != selected_before);
}

#[gpui_kit::test]
fn shows_names_before_infos_and_choosing_a_log_asks_for_it(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);

    test.send(
        LogUpdate::Names(Ok(vec![
            log_name("System"),
            log_name("Security"),
            log_name("Microsoft-Windows-Test/Analytic"),
        ])),
        cx,
    );
    let labels = test.tree_labels(cx);
    assert!(labels.contains(&"System".into()), "names shown before infos arrive: {labels:?}");
    assert!(labels.contains(&"Security".into()));

    // Choosing System asks to open it even before infos arrive.
    test.select_log("System", cx);
    let opened = test.opened_id(cx);
    assert!(matches!(
        test.log_requests.borrow().last(),
        Some(LogRequest::Open { opened: id, log, kind: LogKind::Operational })
            if *id == opened && &*log.0 == "System"
    ));
    assert_eq!(test.empty_state(cx), words::EmptyState::Reading);

    // Arriving infos hide the analytic log until the checkbox is checked.
    test.send(
        LogUpdate::Infos(vec![
            (
                log_name("System"),
                Ok(LogInfo { kind: LogKind::Admin, is_on: true, events: Loadable::Ready(2) }),
            ),
            (
                log_name("Microsoft-Windows-Test/Analytic"),
                Ok(LogInfo { kind: LogKind::Analytic, is_on: false, events: Loadable::Denied }),
            ),
        ]),
        cx,
    );
    assert!(!test.tree_labels(cx).contains(&"Analytic".into()));
    test.logs.update(cx, |logs, cx| logs.set_show_direct(true, cx));
    draw(cx);
    assert!(cx.debug_bounds("direct-order-note").is_some());
    assert!(test.tree_labels(cx).contains(&"Applications and services".into()));
    assert!(test.logs.read_with(cx, |logs, _| logs.open_log().is_some()));
}

#[gpui_kit::test]
fn sentences_asked_only_for_visible_rows_even_with_100_000_lines(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let opened = test.opened_id(cx);

    let lines: Vec<EventLine> = (1..=100_000u64).rev().map(event_line).collect();
    test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Paused }, cx);
    assert_eq!(test.rows_count(cx), 100_000);
    let status = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert_eq!(status[0].0, "100,000 events since 2026-12-26");

    let asked: Vec<u64> = test
        .log_requests
        .borrow()
        .iter()
        .filter_map(|req| match req {
            LogRequest::Sentences(nums) => Some(nums.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!asked.is_empty(), "visible rows must request sentences");
    assert!(asked.len() < 100, "only visible rows asked, got {}", asked.len());
    assert_eq!(test.cell_label(0, 4, cx), words::READING);

    // Late sentences from an old opened id are ignored.
    test.send(
        LogUpdate::Sentences {
            opened: opened + 99,
            sentences: vec![(100_000, Sentence::Text("Stale".into()))],
        },
        cx,
    );
    assert_eq!(test.cell_label(0, 4, cx), words::READING);

    // Matching sentences appear in the table.
    test.send(
        LogUpdate::Sentences {
            opened,
            sentences: vec![
                (100_000, Sentence::Text("The service stopped.".into())),
                (99_999, Sentence::Missing(Problem { code: 15027, message: "".into() })),
                (99_998, Sentence::Gone),
            ],
        },
        cx,
    );
    assert_eq!(test.cell_label(0, 4, cx), "The service stopped.");
    assert_eq!(test.cell_label(1, 4, cx), words::SENTENCE_MISSING);
    assert_eq!(test.cell_label(2, 4, cx), words::SENTENCE_GONE);

    // Clicking "Read more" asks the reader for more lines.
    let button = cx.debug_bounds("read-more").expect("limit banner has Read more button").center();
    cx.simulate_click(button, Modifiers::default());
    draw(cx);
    assert!(test.log_requests.borrow().contains(&LogRequest::More));
}

#[gpui_kit::test]
fn denied_off_empty_and_failed_states_are_shown_as_such(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(
        LogUpdate::Names(Ok(vec![
            log_name("Security"),
            log_name("Application"),
            log_name("Setup"),
            log_name("System"),
        ])),
        cx,
    );
    test.send(
        LogUpdate::Infos(vec![
            (
                log_name("Security"),
                Ok(LogInfo { kind: LogKind::Admin, is_on: true, events: Loadable::Denied }),
            ),
            (
                log_name("Application"),
                Ok(LogInfo { kind: LogKind::Admin, is_on: false, events: Loadable::Ready(0) }),
            ),
            (
                log_name("Setup"),
                Ok(LogInfo { kind: LogKind::Operational, is_on: true, events: Loadable::Ready(0) }),
            ),
            (
                log_name("System"),
                Ok(LogInfo { kind: LogKind::Admin, is_on: true, events: Loadable::Ready(10) }),
            ),
        ]),
        cx,
    );

    // Denied
    test.select_log("Security", cx);
    let id = test.opened_id(cx);
    test.send(
        LogUpdate::Lines {
            opened: id,
            lines: Vec::new(),
            unreadable: 0,
            state: Reading::Failed(SourceError::Denied),
        },
        cx,
    );
    assert_eq!(test.empty_state(cx), words::EmptyState::Denied);

    // Empty and off
    test.select_log("Application", cx);
    let id = test.opened_id(cx);
    test.send(LogUpdate::Lines { opened: id, lines: Vec::new(), unreadable: 0, state: Reading::Ended }, cx);
    assert_eq!(test.empty_state(cx), words::EmptyState::EmptyOff);

    // Empty and on
    test.select_log("Setup", cx);
    let id = test.opened_id(cx);
    test.send(LogUpdate::Lines { opened: id, lines: Vec::new(), unreadable: 0, state: Reading::Ended }, cx);
    assert_eq!(test.empty_state(cx), words::EmptyState::EmptyOn);

    // Failed with Windows error
    test.select_log("System", cx);
    let id = test.opened_id(cx);
    let err = SourceError::Failed(Problem { code: 1722, message: "RPC server unavailable.".into() });
    test.send(
        LogUpdate::Lines { opened: id, lines: Vec::new(), unreadable: 0, state: Reading::Failed(err) },
        cx,
    );
    assert!(matches!(
        test.empty_state(cx),
        words::EmptyState::Failed(msg) if msg.contains("RPC server unavailable. (error 1722)")
    ));
}

#[gpui_kit::test]
fn leaving_and_coming_back_keeps_the_log_and_f5_keeps_selection(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let id = test.opened_id(cx);
    test.send(
        LogUpdate::Lines {
            opened: id,
            lines: vec![event_line(30), event_line(20), event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );
    // Select event 20 (row 1).
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(1, cx));
    });
    draw(cx);

    // Leave to Services and come back: same log and rows remain without re-opening.
    let before = test.log_requests.borrow().len();
    cx.simulate_keystrokes("ctrl-1 ctrl-4");
    draw(cx);
    assert_eq!(test.log_requests.borrow().len(), before);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.open_log().cloned()), Some(log_name("System")));
    assert_eq!(test.rows_count(cx), 3);

    // F5 reloads both the list and the open log, and selection follows event 20 even if a newer event arrived.
    cx.simulate_keystrokes("f5");
    draw(cx);
    let refreshed_id = test.opened_id(cx);
    assert!(refreshed_id > id);
    test.send(
        LogUpdate::Lines {
            opened: refreshed_id,
            lines: vec![event_line(40), event_line(30), event_line(20), event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );
    let selected_row = test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).selected_row());
    assert_eq!(selected_row, Some(2), "event 20 moved from row 1 to row 2 and stayed selected");
}

#[gpui_kit::test]
fn a_long_reading_does_not_put_off_the_sentences(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.logs.update(cx, |logs, cx| {
        let delay = Duration::from_millis(80);
        logs.table_state().update(cx, |table, _| table.delegate_mut().set_sentence_delay(delay));
    });
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let opened = test.opened_id(cx);
    let is_asked = |test: &Test| {
        test.log_requests.borrow().iter().any(|request| matches!(request, LogRequest::Sentences(_)))
    };
    // A block every 50 ms: less than the wait.
    for block in 0..4u64 {
        assert!(block > 0 || !is_asked(&test));
        let first = 10_000 - block * 200;
        let lines = (first - 199..=first).rev().map(event_line).collect();
        test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Going }, cx);
        cx.executor().advance_clock(Duration::from_millis(50));
        draw(cx);
    }
    assert!(is_asked(&test));
}

#[gpui_kit::test]
fn events_that_cannot_be_read_are_not_an_empty_log(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let opened = test.opened_id(cx);
    test.send(LogUpdate::Lines { opened, lines: Vec::new(), unreadable: 7, state: Reading::Ended }, cx);
    assert_eq!(test.empty_state(cx), words::EmptyState::AllUnreadable);
}
