//! Headless UI tests for the Event logs tab, using invented data.

use crate::{
    event_logs::{EventLogs, event::EventTab, tree, words},
    link::{Link, LogWorkLink},
    window::{self, MainWindow},
};
use gpui_kit::component::{
    WindowExt as _,
    table::{ColumnSort, TableDelegate as _},
};
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, base::Root, px};
use rsvc_core::{
    demo::Demo,
    event_view::{self, ColumnSpec, EventColumn, EventSort},
    log_event::{EventRead, EventTime, EventValue, Field, FullEvent},
    logs::{EventLine, Level, LogInfo, LogKind, LogName, MoreFields, Sentence},
    model::{Loadable, Snapshot},
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_engine::{LogAnswer, LogJob, LogRequest, LogUpdate, Reading, Request};
use rsvc_platform::{browser::Page, replacement::Replacement};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

pub(super) struct Test {
    pub(super) window: Entity<MainWindow>,
    pub(super) logs: Entity<EventLogs>,
    pub(super) updates: async_channel::Sender<LogUpdate>,
    pub(super) log_requests: Rc<RefCell<Vec<LogRequest>>>,
    pub(super) engine_requests: Rc<RefCell<Vec<Request>>>,
    pub(super) opened_pages: mpsc::Receiver<Page>,
    pub(super) saved_columns: Arc<Mutex<Vec<String>>>,
    /// What was asked about the views and the saved logs, and where to answer.
    pub(super) jobs: Rc<RefCell<Vec<LogJob>>>,
    pub(super) answers: async_channel::Sender<LogAnswer>,
    pub(super) snapshots: async_channel::Sender<Snapshot>,
}

pub(super) fn open(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
    open_with_columns(None, cx)
}

fn open_with_columns(
    initial_columns: Option<String>,
    cx: &mut TestAppContext,
) -> (Test, &mut VisualTestContext) {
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
    let (answers, log_answers) = async_channel::unbounded();
    let jobs = Rc::new(RefCell::new(Vec::new()));
    let ask = {
        let jobs = jobs.clone();
        Rc::new(move |job| jobs.borrow_mut().push(job))
    };
    let (page_tx, opened_pages) = mpsc::channel();
    let open_page = Arc::new(move |page: Page| {
        let _ = page_tx.send(page);
        Ok(())
    });
    let saved_columns = Arc::new(Mutex::new(Vec::new()));
    let save_columns = {
        let saved = saved_columns.clone();
        Arc::new(move |text: String| saved.lock().unwrap().push(text))
    };
    let load_columns = Arc::new(move || initial_columns.clone());
    let link = Link {
        registry_answers: async_channel::unbounded().1,
        ask_registry: std::rc::Rc::new(|_| {}),
        registry_long_answers: async_channel::unbounded().1,
        ask_registry_long: std::rc::Rc::new(|_| {}),
        registry_remembered: None,
        new_registry: None,
        snapshots,
        send,
        log_updates,
        log_work: LogWorkLink { answers: log_answers, ask },
        send_log,
        open_page,
        load_columns,
        save_columns,
        english: false,
        save_english: Arc::new(|_| {}),
        can_change: true,
        replace: Arc::new(|_| Ok(Replacement::Off)),
        updates: None,
        is_new: false,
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
        logs.set_event_delay(Duration::ZERO);
        logs.set_save_delay(Duration::ZERO);
        logs.set_find_delay(Duration::ZERO);
        logs.table_state().update(cx, |table, _| table.delegate_mut().set_sentence_delay(Duration::ZERO));
    });
    draw(cx);
    let test = Test {
        window,
        logs,
        updates,
        log_requests,
        engine_requests,
        opened_pages,
        saved_columns,
        jobs,
        answers,
        snapshots: snapshots_tx,
    };
    (test, cx)
}

pub(super) fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

pub(super) fn log_name(name: &str) -> LogName {
    LogName(name.into())
}

pub(super) fn event_line(number: u64) -> EventLine {
    EventLine {
        number,
        time: LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 },
        second: (number % 60) as u8,
        level: Level::Error,
        source: "Service Control Manager".into(),
        id: 7034,
        more: None,
    }
}

fn full_event(number: u64) -> FullEvent {
    let xml = format!(
        "<Event><System><EventID>7034</EventID><EventRecordID>{number}</EventRecordID></System></Event>"
    );
    FullEvent {
        log: "System".into(),
        source: "Service Control Manager".into(),
        id: 7034,
        level: Level::Error,
        level_raw: 2,
        level_name: Some("Error".into()),
        task: Field::Value(12),
        task_name: Some("Service".into()),
        opcode: Field::Value(0),
        opcode_name: Some("Info".into()),
        keywords: Field::Value(0x8080_0000_0000_0000),
        keyword_names: vec!["Classic".into()],
        user: Field::Value(r"NT AUTHORITY\SYSTEM".into()),
        computer: Field::Value("WORKSTATION".into()),
        time: Field::Value(EventTime {
            time: LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 38 },
            second: (number % 60) as u8,
        }),
        record_number: Field::Value(number),
        process_id: Field::Value(420),
        thread_id: Field::Value(88),
        processor_id: Field::Absent,
        session_id: Field::Absent,
        kernel_time: Field::Absent,
        user_time: Field::Absent,
        processor_time: Field::Absent,
        activity_id: Field::Absent,
        related_activity_id: Field::Absent,
        event_source_name: Field::Absent,
        version: Field::Value(0),
        qualifiers: Field::Absent,
        sentence: Sentence::Text(format!("Event {number} stopped unexpectedly.").into()),
        values: vec![EventValue { name: Some("Service".into()), value: format!("Svc{number}") }],
        binary: vec![0x41, 0x42, 0x00, 0xFF],
        xml: rsvc_core::log_event::clean_xml(&xml).into(),
    }
}

pub(super) fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing selector {selector}")).center();
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

impl Test {
    pub(super) fn open_system(&self, numbers: &[u64], cx: &mut VisualTestContext) -> u64 {
        cx.simulate_keystrokes("ctrl-4");
        draw(cx);
        self.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
        self.select_log("System", cx);
        let opened = self.opened_id(cx);
        let lines = numbers.iter().copied().map(event_line).collect();
        self.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Ended }, cx);
        self.focus_table(cx);
        opened
    }

    pub(super) fn focus_table(&self, cx: &mut VisualTestContext) {
        self.logs.update_in(cx, |logs, window, cx| logs.focus(window, cx));
        draw(cx);
    }

    pub(super) fn send(&self, update: LogUpdate, cx: &mut VisualTestContext) {
        self.updates.try_send(update).unwrap();
        draw(cx);
    }

    pub(super) fn select_log(&self, name: &str, cx: &mut VisualTestContext) {
        let id = tree::leaf_item_id(&log_name(name));
        self.logs.update(cx, |logs, cx| {
            logs.tree_state().update(cx, |tree, cx| {
                let ix = tree.index_of(&id).expect("log is visible in the tree");
                tree.set_selected_index(Some(ix), cx);
            });
        });
        draw(cx);
    }

    pub(super) fn opened_id(&self, cx: &mut VisualTestContext) -> u64 {
        self.logs.read_with(cx, |logs, _| logs.opened_id())
    }

    pub(super) fn rows_count(&self, cx: &mut VisualTestContext) -> usize {
        self.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).delegate().rows_count(cx))
    }

    pub(super) fn empty_state(&self, cx: &mut VisualTestContext) -> words::EmptyState {
        self.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).delegate().empty().clone())
    }

    pub(super) fn cell_label(&self, row: usize, col: usize, cx: &mut VisualTestContext) -> String {
        self.logs.read_with(cx, |logs, cx| {
            logs.table_state().read(cx).delegate().cell_label(row, col, cx).unwrap().to_string()
        })
    }

    pub(super) fn tree_labels(&self, cx: &mut VisualTestContext) -> Vec<String> {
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
        Some(LogRequest::Open { opened: id, log, kind: LogKind::Operational, more: false, query: None })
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

#[gpui_kit::test]
fn choosing_an_event_shows_pane_and_tabs_and_discards_late_answers(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[30, 20, 10], cx);
    assert!(!test.logs.read_with(cx, |logs, _| logs.pane_open()));
    assert!(cx.debug_bounds("event-detail-pane").is_none());

    // Choosing row 0 opens the pane, shows "Reading…" and asks for event 30.
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    draw(cx);
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()));
    // Not the least height: the share of the window that it is made for, also after the window has changed.
    let is_share = |cx: &mut VisualTestContext| {
        let pane = cx.debug_bounds("event-detail-pane").unwrap().size.height;
        let window = cx.update(|window, _| window.viewport_size().height);
        assert!((pane - window * 0.6).abs() < px(2.), "{pane:?} of {window:?}");
    };
    is_share(cx);
    cx.simulate_resize(gpui_kit::size(px(1900.), px(1300.)));
    draw(cx);
    is_share(cx);
    // The share given by dragging the edge stays too.
    let edge = cx.debug_bounds("event-detail-pane").unwrap().origin + gpui_kit::point(px(300.), px(0.));
    cx.simulate_mouse_down(edge, gpui_kit::MouseButton::Left, Modifiers::none());
    for step in [20., 130.] {
        cx.simulate_mouse_move(
            edge + gpui_kit::point(px(0.), px(step)),
            gpui_kit::MouseButton::Left,
            Modifiers::none(),
        );
        draw(cx);
    }
    cx.simulate_mouse_up(
        edge + gpui_kit::point(px(0.), px(130.)),
        gpui_kit::MouseButton::Left,
        Modifiers::none(),
    );
    draw(cx);
    let height = |cx: &mut VisualTestContext| cx.debug_bounds("event-detail-pane").unwrap().size.height;
    assert!((height(cx) - px(1300. * 0.5)).abs() < px(6.), "{:?}", height(cx));
    cx.simulate_resize(gpui_kit::size(px(1900.), px(1000.)));
    draw(cx);
    assert!((height(cx) - px(1000. * 0.5)).abs() < px(6.), "{:?}", height(cx));
    assert!(cx.debug_bounds("pane-reading").is_some());
    assert!(test.log_requests.borrow().contains(&LogRequest::Event { number: 30 }));

    // A late answer for an old opened id or another record number is thrown away.
    test.send(
        LogUpdate::Event { opened: opened + 9, number: 30, read: EventRead::Ready(Box::new(full_event(30))) },
        cx,
    );
    test.send(LogUpdate::Event { opened, number: 20, read: EventRead::Ready(Box::new(full_event(20))) }, cx);
    assert!(cx.debug_bounds("pane-reading").is_some(), "late answers must not replace Reading");

    // The matching answer fills General, Values and XML.
    test.send(LogUpdate::Event { opened, number: 30, read: EventRead::Ready(Box::new(full_event(30))) }, cx);
    // The pane is lower than its content: it scrolls, and does not squeeze the sentence.
    let sentence = cx.debug_bounds("pane-sentence").expect("the sentence is shown");
    assert!(sentence.size.height > px(30.), "{sentence:?}");
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.event_tab()), EventTab::General);

    click("pane-event-tab-1", cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.event_tab()), EventTab::Values);
    assert!(cx.debug_bounds("pane-values").is_some());
    assert!(cx.debug_bounds("pane-binary").is_some());

    click("pane-event-tab-2", cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.event_tab()), EventTab::Xml);
    assert!(cx.debug_bounds("pane-xml").is_some());
    assert!(test.logs.read_with(cx, |logs, _| logs.xml_lines().count()) > 1);
}

#[gpui_kit::test]
fn previous_and_next_move_and_debounce_waits_80ms(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let _opened = test.open_system(&[30, 20, 10], cx);
    test.logs.update(cx, |logs, _| logs.set_event_delay(Duration::from_millis(80)));

    // Select row 0, then move quickly with Alt+Down before 80 ms elapses.
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    draw(cx);
    cx.executor().advance_clock(Duration::from_millis(30));
    cx.simulate_keystrokes("alt-down");
    draw(cx);
    cx.executor().advance_clock(Duration::from_millis(30));
    cx.simulate_keystrokes("alt-down");
    draw(cx);

    let asked = |test: &Test| -> Vec<u64> {
        test.log_requests
            .borrow()
            .iter()
            .filter_map(|req| match req {
                LogRequest::Event { number } => Some(*number),
                _ => None,
            })
            .collect()
    };
    assert_eq!(asked(&test), Vec::<u64>::new(), "still waiting for selection to settle");

    cx.executor().advance_clock(Duration::from_millis(80));
    draw(cx);
    assert_eq!(asked(&test), vec![10], "only the final event is asked after 80 ms");

    // Previous button moves back to row 1 (event 20), Alt+Up moves to row 0 (event 30).
    test.logs.update(cx, |logs, _| logs.set_event_delay(Duration::ZERO));
    click("pane-prev-event", cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(20));
    cx.simulate_keystrokes("alt-up");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(30));
    click("pane-next-event", cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(20));
}

#[gpui_kit::test]
fn gone_and_failed_events_are_shown_and_f5_marks_disappeared_event_gone(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[30, 20, 10], cx);
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    draw(cx);

    test.send(LogUpdate::Event { opened, number: 30, read: EventRead::Gone }, cx);
    assert!(cx.debug_bounds("pane-event-gone").is_some());

    test.send(
        LogUpdate::Event {
            opened,
            number: 30,
            read: EventRead::Failed(Problem { code: 5, message: "Access denied.".into() }),
        },
        cx,
    );
    assert!(cx.debug_bounds("pane-event-failed").is_some());

    // After F5, if event 30 is no longer in the reloaded log, the pane says it is gone.
    cx.simulate_keystrokes("f5");
    draw(cx);
    let refreshed = test.opened_id(cx);
    assert!(refreshed > opened);
    test.send(
        LogUpdate::Lines {
            opened: refreshed,
            lines: vec![event_line(20), event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()));
    assert!(cx.debug_bounds("pane-event-gone").is_some());
}

#[gpui_kit::test]
fn multi_select_copy_ctrl_c_menu_and_over_1000_limit(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[30, 20, 10], cx);

    // Select all 3 events with Ctrl+A.
    cx.simulate_keystrokes("ctrl-a");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).selected_row_count(cx)), 3);
    assert!(cx.debug_bounds("pane-selected-count").is_some());

    // Ctrl+C copies the selected events as text.
    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    let copy_id = test
        .log_requests
        .borrow()
        .iter()
        .rev()
        .find_map(|req| match req {
            LogRequest::Copy { number_of_copy, numbers } if numbers == &[30, 20, 10] => Some(*number_of_copy),
            _ => None,
        })
        .expect("Ctrl+C asks for all 3 selected events");
    let reading_status = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert!(reading_status.iter().any(|(text, _)| text == words::COPY_READING));

    // Deliver two ready and one gone across two batches.
    test.send(
        LogUpdate::Copied {
            opened,
            copy: copy_id,
            events: vec![(30, EventRead::Ready(Box::new(full_event(30)))), (20, EventRead::Gone)],
            is_end: false,
        },
        cx,
    );
    test.send(
        LogUpdate::Copied {
            opened,
            copy: copy_id,
            events: vec![(10, EventRead::Ready(Box::new(full_event(10))))],
            is_end: true,
        },
        cx,
    );
    let copied = clipboard(cx).expect("clipboard populated");
    assert!(copied.contains("Log Name:      System"));
    assert!(copied.contains("Event 30 stopped unexpectedly."));
    assert!(copied.contains("Event 10 stopped unexpectedly."));
    let done_status = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert!(done_status.iter().any(|(text, _)| text == "Copied 2 events. 1 could not be read."));

    // Copy menu -> "Copy as table" (second item) works on the 3 selected events too.
    click("pane-copy-event", cx);
    cx.simulate_keystrokes("down down enter");
    draw(cx);
    let table_copy_id = test
        .log_requests
        .borrow()
        .iter()
        .rev()
        .find_map(|req| match req {
            LogRequest::Copy { number_of_copy, .. } => Some(*number_of_copy),
            _ => None,
        })
        .unwrap();
    assert!(table_copy_id > copy_id);
    test.send(
        LogUpdate::Copied {
            opened,
            copy: table_copy_id,
            events: vec![(30, EventRead::Ready(Box::new(full_event(30))))],
            is_end: true,
        },
        cx,
    );
    let table_text = clipboard(cx).expect("table copied");
    assert!(table_text.starts_with("Level\tDate and time\tSource\tEvent ID\tTask category\tSentence\n"));

    // Selecting more than 1,000 events refuses to copy and sends no Copy request.
    let many: Vec<EventLine> = (1..=1_005u64).rev().map(event_line).collect();
    let before = test.log_requests.borrow().len();
    test.send(LogUpdate::Lines { opened, lines: many, unreadable: 0, state: Reading::Ended }, cx);
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_rows(0..1_005, cx));
    });
    draw(cx);
    test.focus_table(cx);
    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    let new_copies =
        test.log_requests.borrow()[before..].iter().any(|req| matches!(req, LogRequest::Copy { .. }));
    assert!(!new_copies, "must not read more than 1,000 events to copy");
    let over_status = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert!(over_status.iter().any(|(text, trouble)| *trouble && text.contains("1,000")));
}

#[gpui_kit::test]
fn online_help_opens_only_when_pressed_with_right_page(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[30], cx);
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    draw(cx);
    test.send(LogUpdate::Event { opened, number: 30, read: EventRead::Ready(Box::new(full_event(30))) }, cx);
    assert!(test.opened_pages.try_recv().is_err(), "help must never open by itself");

    click("pane-online-help", cx);
    click("pane-help-windows", cx);
    let first = test.opened_pages.recv_timeout(Duration::from_secs(5)).expect("EventHelp opened");
    assert_eq!(first, Page::EventHelp { source: "Service Control Manager".into(), id: 7034 });

    click("pane-online-help", cx);
    click("pane-help-learn", cx);
    let second = test.opened_pages.recv_timeout(Duration::from_secs(5)).expect("LearnSearch opened");
    assert_eq!(second, Page::LearnSearch { source: "Service Control Manager".into(), id: 7034 });
}

#[gpui_kit::test]
fn escape_enlarge_dialog_and_shortcuts_keep_working_after_closing_pane(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[30, 20, 10], cx);
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    draw(cx);
    test.send(LogUpdate::Event { opened, number: 30, read: EventRead::Ready(Box::new(full_event(30))) }, cx);
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()));

    // Enlarge opens the dialog; Alt+Down and Previous button work inside it; Esc closes the dialog.
    click("enlarge-event", cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(cx.debug_bounds("event-dialog-body").is_some());
    cx.simulate_keystrokes("alt-down");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(20));
    click("dialog-prev-event", cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(30));

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()), "Esc closed only the dialog");

    // Esc now closes the pane; choosing a line opens it again.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!test.logs.read_with(cx, |logs, _| logs.pane_open()));

    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    draw(cx);
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()), "choosing a line reopens the pane");

    // Closing the pane via the Close button leaves keyboard shortcuts working (down, F5, Ctrl+1, Ctrl+4).
    click("pane-close-event", cx);
    assert!(!test.logs.read_with(cx, |logs, _| logs.pane_open()));
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).selected_row()), Some(1));

    let before_f5 = test.opened_id(cx);
    cx.simulate_keystrokes("f5");
    draw(cx);
    assert!(test.opened_id(cx) > before_f5, "F5 still works after closing pane");

    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    assert!(!test.window.read_with(cx, |view, _| view.logs_shown()), "Ctrl+1 still works");
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    assert!(test.window.read_with(cx, |view, _| view.logs_shown()), "Ctrl+4 still works");
}

#[gpui_kit::test]
fn columns_load_toggle_last_kept_move_restore_and_debounced_save(cx: &mut TestAppContext) {
    let initial = "source\t220\nid\t95\nunknown\t100\nsource\t300\n";
    let (test, cx) = open_with_columns(Some(initial.into()), cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);

    let cols = |cx: &mut VisualTestContext| -> Vec<ColumnSpec> {
        test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).delegate().columns().to_vec())
    };
    assert_eq!(
        cols(cx),
        [
            ColumnSpec { column: EventColumn::Source, width: 220. },
            ColumnSpec { column: EventColumn::Id, width: 95. },
        ]
    );

    // Turning off Source leaves Id; turning off the last visible column (Id) is refused.
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::Source, cx));
    draw(cx);
    assert_eq!(cols(cx).len(), 1);
    assert_eq!(cols(cx)[0].column, EventColumn::Id);
    let saves_before = test.saved_columns.lock().unwrap().len();
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::Id, cx));
    draw(cx);
    assert_eq!(cols(cx).len(), 1, "last visible column cannot be turned off");
    assert_eq!(test.saved_columns.lock().unwrap().len(), saves_before);

    // Restore defaults brings back the 5 default columns in their order and default widths.
    test.logs.update(cx, |logs, cx| logs.restore_default_columns(cx));
    draw(cx);
    assert_eq!(cols(cx), event_view::default_columns());

    // Moving a column updates the visible order.
    let table = test.logs.read_with(cx, |logs, _| logs.table_state().clone());
    table.update_in(cx, |table, window, cx| {
        assert!(table.delegate().column(0, cx).movable);
        table.delegate_mut().move_column(0, 2, window, cx);
    });
    draw(cx);
    let order: Vec<EventColumn> = cols(cx).into_iter().map(|spec| spec.column).collect();
    assert_eq!(
        order,
        [EventColumn::Time, EventColumn::Source, EventColumn::Level, EventColumn::Id, EventColumn::Sentence,]
    );

    // Saving is debounced by ~1 s after the last change.
    test.logs.update(cx, |logs, _| logs.set_save_delay(Duration::from_secs(1)));
    let before_debounce = test.saved_columns.lock().unwrap().len();
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::Computer, cx));
    draw(cx);
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::User, cx));
    draw(cx);
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    assert_eq!(test.saved_columns.lock().unwrap().len(), before_debounce, "still debouncing");
    cx.executor().advance_clock(Duration::from_millis(600));
    draw(cx);
    let saved = test.saved_columns.lock().unwrap();
    assert_eq!(saved.len(), before_debounce + 1, "saved once after the quiet second");
    assert!(saved.last().unwrap().contains("computer\t150\n"));
    assert!(saved.last().unwrap().contains("user\t160\n"));
}

#[gpui_kit::test]
fn reopens_only_on_first_extra_column_and_keeps_selection(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let first_opened = test.open_system(&[30, 20, 10], cx);
    assert!(matches!(
        test.log_requests.borrow().iter().rev().find(|r| matches!(r, LogRequest::Open { .. })),
        Some(LogRequest::Open { more: false, .. })
    ));

    // Select event 20 (row 1).
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(1, cx));
    });
    draw(cx);

    // Turning on the first extra column reopens the log with `more: true`.
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::User, cx));
    draw(cx);
    let reopened = test.opened_id(cx);
    assert!(reopened > first_opened);
    assert!(matches!(
        test.log_requests.borrow().iter().rev().find(|r| matches!(r, LogRequest::Open { .. })),
        Some(LogRequest::Open { opened, more: true, .. }) if *opened == reopened
    ));

    let mut lines: Vec<EventLine> = [30, 20, 10].into_iter().map(event_line).collect();
    for line in &mut lines {
        line.more =
            Some(Box::new(MoreFields { user: Some(r"NT AUTHORITY\SYSTEM".into()), ..MoreFields::default() }));
    }
    test.send(LogUpdate::Lines { opened: reopened, lines, unreadable: 0, state: Reading::Ended }, cx);
    assert_eq!(test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).selected_row()), Some(1));
    assert_eq!(test.cell_label(1, 4, cx), r"NT AUTHORITY\SYSTEM");

    // Turning on a second extra column or turning extra columns off reopens nothing.
    let opens_before =
        test.log_requests.borrow().iter().filter(|r| matches!(r, LogRequest::Open { .. })).count();
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::Computer, cx));
    draw(cx);
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::User, cx));
    draw(cx);
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::Computer, cx));
    draw(cx);
    let opens_after =
        test.log_requests.borrow().iter().filter(|r| matches!(r, LogRequest::Open { .. })).count();
    assert_eq!(opens_after, opens_before);
    assert_eq!(test.opened_id(cx), reopened);
}

#[gpui_kit::test]
fn header_click_orders_after_reading_and_discards_stale_results(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.send(
        LogUpdate::Infos(vec![(
            log_name("System"),
            Ok(LogInfo { kind: LogKind::Admin, is_on: true, events: Loadable::Ready(230_000) }),
        )]),
        cx,
    );
    test.select_log("System", cx);
    let opened = test.opened_id(cx);

    let make = |number: u64, id: u32| EventLine { id, ..event_line(number) };
    test.send(
        LogUpdate::Lines {
            opened,
            lines: vec![make(30, 7034), make(20, 100)],
            unreadable: 0,
            state: Reading::Going,
        },
        cx,
    );

    // Clicking Event ID header (column 3): ascending, waits for whole log while reading goes on.
    click("event-col-3", cx);
    assert!(says_reading_to_order(&test, cx), "said in the status bar, which does not move the list");
    let shown_ids = |cx: &mut VisualTestContext| -> Vec<u32> {
        test.logs.read_with(cx, |logs, cx| {
            let d = logs.table_state().read(cx).delegate();
            (0..d.rows_count(cx)).filter_map(|ix| d.event_at(ix).map(|l| l.id)).collect()
        })
    };
    let col_sort = |col_ix: usize, cx: &mut VisualTestContext| -> Option<ColumnSort> {
        test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).delegate().column(col_ix, cx).sort)
    };
    assert_eq!(col_sort(3, cx), Some(ColumnSort::Ascending));
    assert_eq!(shown_ids(cx), [7034, 100], "arrival order kept while reading goes on");

    // Reaching the limit applies the order and shows the partial-order banner with Read more.
    test.send(
        LogUpdate::Lines { opened, lines: vec![make(10, 500)], unreadable: 0, state: Reading::Paused },
        cx,
    );
    assert!(!says_reading_to_order(&test, cx));
    assert!(cx.debug_bounds("read-more").is_some());
    assert_eq!(shown_ids(cx), [100, 500, 7034]);

    // Selection follows the event when order reverses.
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(20));

    // Second click -> descending; event 20 (id 100) moves from row 0 to row 2 and stays selected.
    click("event-col-3", cx);
    assert_eq!(col_sort(3, cx), Some(ColumnSort::Descending));
    assert_eq!(shown_ids(cx), [7034, 500, 100]);
    assert_eq!(test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).selected_row()), Some(2));

    // Third click -> back to arrival order ("newest first").
    click("event-col-3", cx);
    assert_eq!(col_sort(3, cx), Some(ColumnSort::Default));
    assert_eq!(shown_ids(cx), [7034, 100, 500]);

    // A stale background ordering result (old generation or old opened id) is thrown away.
    let current_gen = test.logs.read_with(cx, |logs, _| logs.view_gen());
    let wrong = event_view::arrange(
        &[make(30, 7034), make(20, 100), make(10, 500)],
        Some(EventSort { column: EventColumn::Id, descending: false }),
        None,
    );
    test.logs.update(cx, |logs, cx| {
        logs.apply_arranged_for_test(opened, current_gen.saturating_sub(1), wrong.clone(), cx);
        logs.apply_arranged_for_test(opened + 99, current_gen, wrong, cx);
    });
    draw(cx);
    assert_eq!(shown_ids(cx), [7034, 100, 500], "stale ordering results must be ignored");

    // Date descending with no groups needs no whole-log banner while reading.
    click("event-col-1", cx);
    click("event-col-1", cx);
    assert_eq!(col_sort(1, cx), Some(ColumnSort::Descending));
    test.send(LogUpdate::Lines { opened, lines: Vec::new(), unreadable: 0, state: Reading::Going }, cx);
    assert!(!says_reading_to_order(&test, cx));
}

fn says_reading_to_order(test: &Test, cx: &mut VisualTestContext) -> bool {
    let parts = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    parts.iter().any(|(text, _)| text.starts_with("Reading the whole log to order it"))
}

#[gpui_kit::test]
fn groups_headings_keyboard_skip_copy_and_pane_rules(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let opened = test.opened_id(cx);
    let lines = vec![
        EventLine { level: Level::Error, ..event_line(30) },
        EventLine { level: Level::Warning, ..event_line(20) },
        EventLine { level: Level::Error, ..event_line(10) },
    ];
    test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Ended }, cx);
    test.focus_table(cx);

    test.logs.update(cx, |logs, cx| logs.set_group_by(Some(EventColumn::Level), cx));
    draw(cx);

    // Groups by Level gravity: Error (2) then Warning (1) -> 5 rows total.
    assert_eq!(test.rows_count(cx), 5);
    assert_eq!(test.cell_label(0, 0, cx), "Error, 2 events, open");
    assert_eq!(test.cell_label(3, 0, cx), "Warning, 1 event, open");

    // Clicking a heading does not open the pane and toggles it closed.
    click("event-row-0", cx);
    assert!(!test.logs.read_with(cx, |logs, _| logs.pane_open()), "heading must never open the pane");
    assert_eq!(test.rows_count(cx), 3);
    assert_eq!(test.cell_label(0, 0, cx), "Error, 2 events, closed");

    // Enter re-opens the heading; Left closes it; Right opens it then steps to its first event.
    test.focus_table(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(test.rows_count(cx), 5);
    cx.simulate_keystrokes("left");
    draw(cx);
    assert_eq!(test.rows_count(cx), 3);
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_eq!(test.rows_count(cx), 5);
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(30));
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()));

    // Previous and Next skip over headings.
    test.logs.update(cx, |logs, cx| {
        logs.table_state().update(cx, |table, cx| table.set_selected_row(2, cx));
    });
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(10));
    cx.simulate_keystrokes("alt-down");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(20));
    cx.simulate_keystrokes("alt-up");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(10));

    // Collapsing the group that holds the lead event leaves the pane open on that event.
    test.logs.update(cx, |logs, cx| logs.collapse_all_groups(cx));
    draw(cx);
    assert_eq!(test.rows_count(cx), 2);
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()));
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.current_lead().map(|l| l.number)), Some(10));

    // Ctrl+A on only collapsed headings copies nothing and counts 0 chosen events.
    test.focus_table(cx);
    let before_copy = test.log_requests.borrow().len();
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, cx| logs.navigation_state(cx).2), 0);
    assert!(
        !test.log_requests.borrow()[before_copy..].iter().any(|r| matches!(r, LogRequest::Copy { .. })),
        "headings must never be copied"
    );

    // Expand all, Ctrl+A, Ctrl+C: counts and copies only the 3 events, not the 2 headings.
    test.logs.update(cx, |logs, cx| logs.expand_all_groups(cx));
    draw(cx);
    test.focus_table(cx);
    cx.simulate_keystrokes("ctrl-a");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, cx| logs.navigation_state(cx).2), 3);
    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    let copied_numbers = test.log_requests.borrow().iter().rev().find_map(|r| match r {
        LogRequest::Copy { numbers, .. } => Some(numbers.clone()),
        _ => None,
    });
    assert_eq!(copied_numbers, Some(vec![30, 10, 20]));
}

#[gpui_kit::test]
fn pause_and_resume_buttons_status_ordering_and_shortcuts(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let opened = test.opened_id(cx);

    let lines = vec![EventLine { id: 7034, ..event_line(30) }, EventLine { id: 100, ..event_line(20) }];
    test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Going }, cx);
    click("event-col-3", cx);
    assert!(cx.debug_bounds("pause-reading").is_some());
    assert!(cx.debug_bounds("resume-reading").is_none());

    // Pressing Pause sends LogRequest::Pause, applies the pending order, shows Paused in status, and keeps
    // keyboard shortcuts working.
    click("pause-reading", cx);
    assert!(test.log_requests.borrow().contains(&LogRequest::Pause));
    assert!(cx.debug_bounds("resume-reading").is_some());
    assert!(cx.debug_bounds("pause-reading").is_none());
    let status = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert!(status.iter().any(|(text, _)| text == words::PAUSED));
    let first_id =
        test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).delegate().event_at(0).map(|l| l.id));
    assert_eq!(first_id, Some(100), "order applied immediately on user pause");

    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(test.logs.read_with(cx, |logs, cx| logs.table_state().read(cx).selected_row()), Some(0));

    // Pressing Resume sends LogRequest::More and switches back to Pause.
    click("resume-reading", cx);
    assert!(test.log_requests.borrow().contains(&LogRequest::More));
    assert!(cx.debug_bounds("pause-reading").is_some());
}

#[gpui_kit::test]
fn sort_menu_choices_and_order_of_a_removed_column(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let opened = test.opened_id(cx);
    let lines = vec![
        EventLine { id: 500, ..event_line(30) },
        EventLine { id: 100, ..event_line(20) },
        EventLine { id: 7034, ..event_line(10) },
    ];
    test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Ended }, cx);
    let ids = |cx: &mut VisualTestContext| -> Vec<u32> {
        test.logs.read_with(cx, |logs, cx| {
            let table = logs.table_state().read(cx);
            let delegate = table.delegate();
            (0..delegate.row_count()).filter_map(|ix| delegate.event_at(ix).map(|line| line.id)).collect()
        })
    };
    assert!(cx.debug_bounds("event-sort-by").is_none(), "it is in the menu of the columns");
    assert!(cx.debug_bounds("event-columns").is_some());

    let by_id = EventSort { column: EventColumn::Id, descending: true };
    test.logs.update(cx, |logs, cx| logs.set_sort(Some(by_id), cx));
    draw(cx);
    assert_eq!(ids(cx), [7034, 500, 100]);
    assert_eq!(words::sort_by_button(Some(by_id)), "Sort by: Event ID, descending");

    // Without its column the order could not be seen: back to the newest first.
    test.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::Id, cx));
    draw(cx);
    assert_eq!(ids(cx), [500, 100, 7034]);
}

#[gpui_kit::test]
fn the_list_of_the_logs_can_be_closed(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    assert!(cx.debug_bounds("log-tree-0").is_some());

    click("toggle-tree", cx);
    assert!(cx.debug_bounds("log-tree-0").is_none());
    assert!(cx.debug_bounds("toggle-tree").is_some(), "to open it again");
    click("column-apps", cx);
    assert!(cx.debug_bounds("log-tree-0").is_some());
}

#[gpui_kit::test]
fn closed_groups_stay_closed_after_a_refresh(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    test.select_log("System", cx);
    let lines = || {
        vec![
            EventLine { level: Level::Error, ..event_line(30) },
            EventLine { level: Level::Warning, ..event_line(20) },
        ]
    };
    let opened = test.opened_id(cx);
    test.send(LogUpdate::Lines { opened, lines: lines(), unreadable: 0, state: Reading::Ended }, cx);
    test.logs.update(cx, |logs, cx| logs.set_group_by(Some(EventColumn::Level), cx));
    draw(cx);
    click("event-row-0", cx);
    assert_eq!(test.rows_count(cx), 3);

    test.focus_table(cx);
    cx.simulate_keystrokes("f5");
    draw(cx);
    let again = test.opened_id(cx);
    assert_ne!(again, opened);
    test.send(LogUpdate::Lines { opened: again, lines: lines(), unreadable: 0, state: Reading::Ended }, cx);
    assert_eq!(test.rows_count(cx), 3);
    assert_eq!(test.cell_label(0, 0, cx), "Error, 1 event, closed");
}
