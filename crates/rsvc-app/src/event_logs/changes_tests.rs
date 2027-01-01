//! Headless UI tests of the changes to the logs and of the copies made by administrators, on invented data.

use super::{
    tests::{Test, draw, event_line, log_name, open},
    words::{self, EmptyState},
};
use crate::text;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};
use rsvc_core::{
    change::{Change, Command, Refusal},
    history::{Outcome, Record},
    log_change::{
        CLEARED_FOLDER, Contents, LogCopy, LogEntry, LogSettings, LogState, ReadCopy, ToRead, default_path,
    },
    log_properties::WhenFull,
    logs::{LogInfo, LogKind, LogName},
    model::{Helper, Loadable, Snapshot},
    source::SourceError,
    task_event::EventKind,
    time::LocalTime,
};
use rsvc_engine::{LogRequest, LogUpdate, Reading, Request};
use std::sync::Arc;

const CHAT: &str = "Example-Chat/Operational";

fn state(log: &str, is_on: bool) -> LogState {
    LogState {
        kind: LogKind::Operational,
        settings: LogSettings {
            is_on,
            max_bytes: (20 << 20) + 4096,
            when_full: WhenFull::Overwrite,
            path: default_path(&log_name(log)).into(),
        },
        by_policy: Default::default(),
        contents: Loadable::Ready(Contents { events: 3, newest: Some(3), since: None }),
        file_bytes: None,
    }
}

fn knows(log: &str, is_on: bool) -> Snapshot {
    let state = Loadable::Ready(Some(state(log, is_on)));
    Snapshot { logs: vec![Arc::new(LogEntry { name: log_name(log), state })], ..Default::default() }
}

const NOON: LocalTime = LocalTime { year: 2026, month: 12, day: 31, hour: 12, minute: 5 };

fn copy(file: &str) -> Loadable<LogCopy> {
    Loadable::Ready(LogCopy { file: file.into(), events: 2 })
}

fn read(what: &ToRead, copy: Loadable<LogCopy>) -> Snapshot {
    Snapshot {
        read_logs: vec![ReadCopy { what: what.clone(), copy, time: Some(NOON) }],
        ..Default::default()
    }
}

impl Test {
    fn show(&self, snapshot: Snapshot, cx: &mut VisualTestContext) {
        self.snapshots.try_send(snapshot).unwrap();
        draw(cx);
    }

    /// Opens a log that is in the list.
    fn open_one(&self, log: &str, is_on: bool, reading: Reading, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-4");
        draw(cx);
        let info = LogInfo { kind: LogKind::Operational, is_on, events: Loadable::Ready(0) };
        self.send(LogUpdate::Names(Ok(vec![log_name(log)])), cx);
        self.send(LogUpdate::Infos(vec![(log_name(log), Ok(info))]), cx);
        self.logs.update(cx, |logs, cx| logs.open_place(log_name(log), cx));
        self.end(reading, cx);
    }

    fn end(&self, state: Reading, cx: &mut VisualTestContext) {
        let opened = self.opened_id(cx);
        self.send(LogUpdate::Lines { opened, lines: Vec::new(), unreadable: 0, state }, cx);
    }

    fn click(&self, name: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not there")).center();
        cx.simulate_click(at, Modifiers::none());
        draw(cx);
    }

    fn last_asked(&self) -> Option<Request> {
        self.engine_requests.borrow().last().cloned()
    }

    fn asked_changes(&self) -> Vec<Vec<Command>> {
        let requests = self.engine_requests.borrow();
        let changes = requests.iter().filter_map(|request| match request {
            Request::Change(change) => Some(change.commands.clone()),
            _ => None,
        });
        changes.collect()
    }

    fn last_opened(&self) -> LogName {
        let requests = self.log_requests.borrow();
        let last = requests.iter().rev().find_map(|request| match request {
            LogRequest::Open { log, .. } => Some(log.clone()),
            _ => None,
        });
        last.expect("a log was opened")
    }

    fn dialogs(&self, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| window.has_active_dialog(cx))
    }
}

#[gpui_kit::test]
fn a_log_that_is_off_is_turned_on_after_the_preview(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_one(CHAT, false, Reading::Ended, cx);
    assert_eq!(test.empty_state(cx), EmptyState::EmptyOff);
    test.click("empty-offer", cx);
    assert!(
        matches!(test.last_asked(), Some(Request::Log(log)) if log == log_name(CHAT)),
        "it is read first"
    );
    test.click("confirm", cx);
    assert!(test.asked_changes().is_empty(), "until it is read nothing can be confirmed");
    test.show(knows(CHAT, false), cx);
    test.click("confirm", cx);
    let changes = test.asked_changes();
    assert!(
        matches!(&changes[..], [change] if matches!(&change[..], [Command::SetLog { from, to, .. }] if !from.is_on && to.is_on)),
        "{changes:?}"
    );
    assert!(!test.dialogs(cx));
}

#[gpui_kit::test]
fn the_form_of_the_properties_becomes_one_change(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_one(CHAT, true, Reading::Ended, cx);
    test.logs.update_in(cx, |logs, window, cx| logs.show_properties(log_name(CHAT), window, cx));
    draw(cx);
    assert!(matches!(test.last_asked(), Some(Request::Log(_))));
    let change = |cx: &mut VisualTestContext| {
        test.logs.read_with(cx, |logs, cx| logs.form.as_ref().unwrap().read(cx).change(cx))
    };
    assert_eq!(change(cx), None, "nothing is known yet");
    test.show(knows(CHAT, true), cx);
    assert_eq!(change(cx), None, "what is written is what Windows says, rounded");
    let choose = |megabytes: &'static str, cx: &mut VisualTestContext| {
        test.logs.update_in(cx, |logs, window, cx| {
            let form = logs.form.clone().unwrap();
            form.update(cx, |form, cx| form.choose(true, megabytes, WhenFull::Archive, window, cx));
        });
        draw(cx);
    };
    choose("a lot", cx);
    assert_eq!(change(cx), None);
    test.click("log-properties-continue", cx);
    choose("64", cx);
    let wanted = Change::SetLog(LogSettings {
        max_bytes: 64 << 20,
        when_full: WhenFull::Archive,
        ..state(CHAT, true).settings
    });
    assert_eq!(change(cx), Some(wanted.clone()));
    // Another answer must not take away what was chosen.
    test.show(knows(CHAT, false), cx);
    assert!(change(cx).is_some());
    test.show(knows(CHAT, true), cx);
    test.click("log-properties-continue", cx);
    test.click("confirm", cx);
    assert_eq!(test.asked_changes().len(), 1);
    assert!(!test.dialogs(cx), "both windows close");
}

#[gpui_kit::test]
fn what_cannot_be_done_is_said_in_the_form(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_one("System", true, Reading::Ended, cx);
    test.logs.update_in(cx, |logs, window, cx| logs.show_properties(log_name("System"), window, cx));
    test.show(knows("System", true), cx);
    assert!(cx.debug_bounds("log-properties").is_some());
    let choose = |is_on, megabytes: &'static str, cx: &mut VisualTestContext| {
        test.logs.update_in(cx, |logs, window, cx| {
            let form = logs.form.clone().unwrap();
            form.update(cx, |form, cx| form.choose(is_on, megabytes, WhenFull::Overwrite, window, cx));
        });
        draw(cx);
        test.logs.read_with(cx, |logs, cx| {
            let form = logs.form.as_ref().unwrap().read(cx);
            (form.change(cx).is_some(), form.refusal(cx))
        })
    };
    assert_eq!(choose(true, "20", cx), (false, None), "nothing is different");
    assert_eq!(choose(true, "0.5", cx), (false, Some(Refusal::LogSize)));
    test.click("log-properties-continue", cx);
    assert!(cx.debug_bounds("confirm").is_none(), "there is no second window only to say no");
    // Another answer must not take away what is being corrected.
    test.show(knows("System", false), cx);
    assert_eq!(
        test.logs.read_with(cx, |logs, cx| logs.form.as_ref().unwrap().read(cx).refusal(cx)),
        Some(Refusal::LogSize)
    );
    assert_eq!(choose(false, "20", cx), (false, Some(Refusal::AlwaysOn)));
    assert_eq!(choose(true, "64", cx), (true, None));
}

#[gpui_kit::test]
fn security_is_read_from_a_copy_only_after_the_button(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_one("Security", true, Reading::Failed(SourceError::Denied), cx);
    let what = ToRead::Log(log_name("Security"));
    let asked = |test: &Test| {
        let requests = test.engine_requests.borrow();
        requests.iter().filter(|request| matches!(request, Request::ReadLog(_))).count()
    };
    assert_eq!((test.empty_state(cx), asked(&test)), (EmptyState::Denied, 0));
    test.click("empty-offer", cx);
    assert!(matches!(test.last_asked(), Some(Request::ReadLog(asked)) if asked == what));
    // While it is made, and when the user says no.
    test.show(read(&what, Loadable::Pending), cx);
    test.click("empty-offer", cx);
    assert_eq!(asked(&test), 1, "it is off");
    test.show(read(&what, Loadable::Denied), cx);
    let offer = test.logs.read_with(cx, |logs, _| logs.empty_offer()).unwrap();
    assert_eq!((offer.note.as_deref(), offer.is_possible), (Some(words::NO_PERMISSION_GIVEN), true));

    test.show(read(&what, copy(r"C:\copies\1.evtx")), cx);
    assert_eq!(test.last_opened(), LogName::file(r"C:\copies\1.evtx"));
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.open_log().cloned()), Some(log_name("Security")));
    let opened = test.opened_id(cx);
    let lines = vec![event_line(2), event_line(1)];
    test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Ended }, cx);
    assert!(cx.debug_bounds("copy-note").is_some(), "it says that it is a copy");
    test.click("events-save", cx);
    let saved = test.logs.read_with(cx, |logs, cx| logs.saver.read(cx).what().cloned());
    assert_eq!(saved.map(|what| (what.name, what.log)), Some(("Security".into(), test.last_opened())));
    cx.simulate_keystrokes("escape");
    draw(cx);

    // F5: Windows would ask for the permission, so the same copy is read again.
    cx.simulate_keystrokes("f5");
    draw(cx);
    assert_eq!((asked(&test), test.last_opened()), (1, LogName::file(r"C:\copies\1.evtx")));
    // With the rights already there it is a new one, and the old one stays meanwhile.
    let mut unlocked = read(&what, copy(r"C:\copies\1.evtx"));
    unlocked.own.helper = Some(Helper { process: 1, until_locked: true });
    test.show(unlocked, cx);
    cx.simulate_keystrokes("f5");
    draw(cx);
    assert_eq!(asked(&test), 2);
    test.show(read(&what, Loadable::Pending), cx);
    test.show(read(&what, copy(r"C:\copies\2.evtx")), cx);
    assert_eq!(test.last_opened(), LogName::file(r"C:\copies\2.evtx"));
}

#[gpui_kit::test]
fn after_clearing_the_log_is_read_again_and_its_copy_opens_from_the_history(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_one(CHAT, true, Reading::Ended, cx);
    let before = test.opened_id(cx);
    test.logs.update(cx, |logs, cx| logs.ask_change(log_name(CHAT), Change::ClearLog, 0, cx));
    test.show(knows(CHAT, true), cx);
    test.click("confirm", cx);
    let commands = test.asked_changes().concat();
    assert_eq!(commands, [Command::ClearLog { log: log_name(CHAT), last: Some(3) }]);
    let mut done = knows(CHAT, true);
    let file = r"C:\ProgramData\RustyWinAdmin\Cleared logs\Chat.evtx";
    let outcome = Outcome::Copied(LogCopy { file: file.into(), events: 3 });
    assert!(text::outcome(&outcome).contains(file));
    let record = Record { id: 1, time: NOON, name: CHAT.into(), commands, outcome, undoes: None };
    Arc::make_mut(&mut done.changes.history).put(record);
    done.changes.last = Some(1);
    test.show(done, cx);
    assert!(test.opened_id(cx) > before, "the list shows what is left");
    assert!(cx.debug_bounds("undo-last").is_none(), "it cannot be undone");
    cx.simulate_keystrokes("ctrl-1");
    let view = test.window.downgrade();
    cx.update(|window, cx| crate::history::open(view, window, cx));
    draw(cx);
    test.click("open-copy-1", cx);
    assert_eq!(test.last_opened(), LogName::file(file));
    assert!(test.window.read_with(cx, |window, _| window.logs_shown()));
    // Only administrators can read it: the button asks for a copy of it by its name.
    test.end(Reading::Failed(SourceError::Denied), cx);
    test.click("empty-offer", cx);
    assert!(
        matches!(test.last_asked(), Some(Request::ReadLog(ToRead::Cleared(name))) if &*name == "Chat.evtx")
    );
}

#[gpui_kit::test]
fn other_files_and_views_have_nothing_to_ask(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_one(CHAT, true, Reading::Ended, cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.empty_offer()), None);
    let file = LogName::file(r"C:\Users\Ann\a.evtx");
    test.logs.update(cx, |logs, cx| logs.open_place(file.clone(), cx));
    test.end(Reading::Failed(SourceError::Denied), cx);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.empty_offer()), None);
    test.logs.update_in(cx, |logs, window, cx| logs.show_properties(file, window, cx));
    draw(cx);
    assert!(cx.debug_bounds("log-properties-continue").is_none(), "a file has no settings");
}

#[gpui_kit::test]
fn a_task_is_made_from_an_event(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_system(&[30, 20], cx);
    let waits =
        |test: &Test, cx: &mut VisualTestContext| test.logs.read_with(cx, |logs, _| logs.to_wait_for());
    assert_eq!(waits(&test, cx), Err(words::TASK_AFTER_READING), "no event is chosen");
    let choose_first = |test: &Test, cx: &mut VisualTestContext| {
        test.logs.update(cx, |logs, cx| {
            logs.table_state().update(cx, |table, cx| table.set_selected_row(0, cx));
        });
        draw(cx);
    };
    choose_first(&test, cx);
    // In a log everything is in the line: there is nothing to wait for.
    let event = EventKind::new("System", "Service Control Manager", Some(7034));
    assert_eq!(waits(&test, cx), Ok(event));
    assert!(!test.dialogs(cx));
    test.click("pane-task-on-event", cx);
    assert!(test.dialogs(cx), "the form of a new task opens");
    assert_eq!(test.asked_changes().len(), 0, "nothing is changed without the preview");
    cx.simulate_keystrokes("escape");
    draw(cx);

    // The events of a file can be of another PC, those of a log cleared here cannot: they say which log it was.
    for (file, expected) in [
        (r"C:\Users\Ann\a.evtx".to_owned(), Err(words::TASK_NOT_OF_FILE)),
        (format!(r"C:\ProgramData\{CLEARED_FOLDER}\a.evtx"), Err(words::TASK_AFTER_READING)),
    ] {
        test.logs.update(cx, |logs, cx| logs.open_place(LogName::file(&file), cx));
        draw(cx);
        let opened = test.opened_id(cx);
        let lines = vec![event_line(5)];
        test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Ended }, cx);
        choose_first(&test, cx);
        assert_eq!(waits(&test, cx), expected, "{file}");
        test.click("pane-task-on-event", cx);
        assert!(!test.dialogs(cx), "the button is off");
    }
}
