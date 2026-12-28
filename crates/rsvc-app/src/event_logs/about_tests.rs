//! Headless UI tests of the way from the details to the events, and of the properties of a log, on invented data.

use crate::event_logs::{
    tests::{Test, click, draw, log_name, open},
    words::{self, EmptyState},
};
use gpui_kit::{TestAppContext, VisualTestContext, component::WindowExt as _};
use rsvc_core::{
    event_about::About,
    event_filter::{Filter, Query},
    log_event::EventTime,
    log_properties::{LogFile, LogProperties, WhenFull},
    logs::{LogInfo, LogKind, LogName, TASK_HISTORY},
    model::Loadable,
    source::SourceError,
    time::LocalTime,
};
use rsvc_engine::{LogRequest, LogUpdate, Reading};
use std::sync::Arc;

impl Test {
    /// The last log asked, with its filter.
    fn last_open(&self) -> Option<(LogName, Option<Arc<Query>>)> {
        self.log_requests.borrow().iter().rev().find_map(|request| match request {
            LogRequest::Open { log, query, .. } => Some((log.clone(), query.clone())),
            _ => None,
        })
    }

    fn has_dialog(&self, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| window.has_active_dialog(cx))
    }

    fn list(&self, names: &[&str], is_on: bool, cx: &mut VisualTestContext) {
        let names: Vec<_> = names.iter().map(|name| log_name(name)).collect();
        self.send(LogUpdate::Names(Ok(names.clone())), cx);
        let info = LogInfo { kind: LogKind::Operational, is_on, events: Loadable::Ready(0) };
        self.send(LogUpdate::Infos(names.into_iter().map(|name| (name, Ok(info.clone()))).collect()), cx);
    }
}

fn properties() -> LogProperties {
    LogProperties {
        kind: LogKind::Admin,
        is_on: true,
        is_classic: true,
        publisher: None,
        path: Some(r"%SystemRoot%\System32\Winevt\Logs\System.evtx".into()),
        max_bytes: 20_971_520,
        when_full: WhenFull::Overwrite,
        file: Loadable::Ready(LogFile { bytes: Some(69_632), events: Some(1_234), ..Default::default() }),
    }
}

/// Chooses the first line of a list and presses "Show in Event logs" in its details.
fn show_first(test: &Test, tab: &str, cx: &mut VisualTestContext) -> About {
    cx.simulate_keystrokes(tab);
    draw(cx);
    cx.simulate_keystrokes("ctrl-f down");
    draw(cx);
    click("show-in-event-logs", cx);
    draw(cx);
    let (log, query) = test.last_open().expect("the log is asked");
    let Some(Query::Fields(Filter { about: Some(about), .. })) = query.as_deref() else {
        panic!("{query:?}");
    };
    assert_eq!(log, about.log());
    about.clone()
}

#[gpui_kit::test]
fn from_a_service_to_its_events(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let about = show_first(&test, "ctrl-1", cx);
    assert!(matches!(&about, About::Service { display_name: Some(_), .. }), "{about:?}");
    assert!(cx.debug_bounds("filter-strip").is_some(), "it says that the log is filtered");
    test.list(&["Application", "System"], true, cx);
    assert_eq!(test.empty_state(cx), EmptyState::Reading);
    let first = test.log_requests.borrow().first().cloned();
    assert_eq!(first, Some(LogRequest::List), "the logs are listed, as on every first visit");
    // The arriving list must not open another log, nor this one again.
    let opened = test.log_requests.borrow().iter().filter(|r| matches!(r, LogRequest::Open { .. })).count();
    assert_eq!(opened, 1);
    click("filter-strip-clear", cx);
    assert_eq!(test.last_open(), Some((log_name("System"), None)));
}

#[gpui_kit::test]
fn from_a_task_to_its_history_also_while_windows_does_not_keep_it(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let about = show_first(&test, "ctrl-2", cx);
    assert!(matches!(&about, About::Task(path) if path.starts_with('\\')), "{about:?}");
    test.list(&["System", TASK_HISTORY], false, cx);
    let labels = test.tree_labels(cx);
    assert!(labels.iter().any(|label| label.contains("Operational")), "its folders are open: {labels:?}");
    let opened = test.opened_id(cx);
    let ended = LogUpdate::Lines { opened, lines: Vec::new(), unreadable: 0, state: Reading::Ended };
    test.send(ended, cx);
    assert_eq!(test.empty_state(cx), EmptyState::NoHistory, "it is not known, which is not nothing");
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.to_reveal.clone()), None, "the tree is free to move");
    click("empty-clear-filter", cx);
    assert_eq!(test.last_open(), Some((log_name(TASK_HISTORY), None)));
}

#[gpui_kit::test]
fn the_filter_about_a_service_can_be_left_out_and_taken_back(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let about = show_first(&test, "ctrl-1", cx);
    click("filter-strip-edit", cx);
    let dialog = test.logs.read_with(cx, |logs, _| logs.filter_dialog()).expect("the dialog is open");
    assert!(cx.debug_bounds("filter-about").is_some());
    dialog.update(cx, |dialog, cx| dialog.set_about(false, cx));
    draw(cx);
    assert_eq!(dialog.read_with(cx, |dialog, _| dialog.draft().about.clone()), None);
    assert!(cx.debug_bounds("filter-about").is_some(), "it can be chosen again");
    dialog.update(cx, |dialog, cx| dialog.set_about(true, cx));
    assert_eq!(dialog.read_with(cx, |dialog, _| dialog.draft().about.clone()), Some(about));
}

#[gpui_kit::test]
fn the_properties_of_the_open_log(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_system(&[3, 2, 1], cx);
    test.focus_table(cx);
    cx.simulate_keystrokes("alt-enter");
    draw(cx);
    assert!(test.has_dialog(cx));
    assert_eq!(test.log_requests.borrow().last(), Some(&LogRequest::Properties(log_name("System"))));
    let shown = |cx: &mut VisualTestContext| {
        test.logs.read_with(cx, |logs, _| logs.properties.clone()).map(|(_, known)| known)
    };
    assert_eq!(shown(cx), Some(Loadable::Pending));
    let answer = |name: &str, properties| LogUpdate::Properties { log: log_name(name), properties };
    test.send(answer("Security", Err(SourceError::Denied)), cx);
    assert_eq!(shown(cx), Some(Loadable::Pending), "it is about another log");
    test.send(answer("System", Ok(properties())), cx);
    assert_eq!(shown(cx), Some(Loadable::Ready(properties())));
    click("log-properties-close", cx);
    draw(cx);
    assert!(!test.has_dialog(cx));
    // The keyboard is back in the tab.
    cx.simulate_keystrokes("alt-enter");
    draw(cx);
    assert!(test.has_dialog(cx));
}

#[test]
fn the_words_of_the_properties() {
    let words = |properties: &LogProperties| {
        let boxes = words::properties(&log_name("System"), properties);
        let lines = boxes.into_iter().flat_map(|(_, fields)| fields);
        lines.map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>()
    };
    let full = words(&properties());
    for line in [
        "Kind: Administrative, classic",
        "State: On",
        "Largest size: 20 MB (20,971,520 bytes)",
        "Size: 68 KB (69,632 bytes)",
        "Events: 1,234",
        "Created: Windows does not say it",
        "Is it full: Windows does not say it",
    ] {
        assert!(full.iter().any(|found| found == line), "{line}: {full:?}");
    }
    let time = LocalTime { year: 2026, month: 12, day: 28, hour: 9, minute: 5 };
    let written = Some(EventTime { time, second: 7 });
    let dated = LogFile { written, is_full: Some(false), ..Default::default() };
    let dated = words(&LogProperties { file: Loadable::Ready(dated), ..properties() });
    assert!(
        dated.contains(&"Last written: 2026-12-28 09:05:07".into())
            && dated.contains(&"Is it full: No".into())
    );

    // What is not known is never zero.
    let denied = words(&LogProperties { file: Loadable::Denied, ..properties() });
    assert_eq!(denied.last().map(String::as_str), Some("Contents: Access denied"));
    let missing = words(&LogProperties { file: Loadable::Ready(LogFile::default()), ..properties() });
    assert_eq!(missing.last(), Some(&format!("Contents: {}", words::NO_FILE)));
}

#[test]
fn a_log_that_is_on_or_off_says_what_can_be_missing() {
    let banners = |is_on, is_direct| words::banners(5, None, &Reading::Ended, is_on, is_direct, false, 0);
    assert!(banners(Some(true), true).direct_on.is_some());
    for (is_on, is_direct) in [(Some(true), false), (Some(false), true), (None, true)] {
        assert_eq!(banners(is_on, is_direct).direct_on, None);
    }
    let empty = |is_on| words::empty_state(true, &Reading::Ended, is_on, 0, true);
    assert_eq!([empty(Some(true)), empty(Some(false))], [EmptyState::NoMatch, EmptyState::NoMatchOff]);
}
