//! Headless UI tests of the search in the events and of the line about the new ones, on invented data.

use crate::event_logs::{
    find::FindState,
    tests::{Test, click, draw, event_line, open},
    words,
};
use gpui_kit::{TestAppContext, VisualTestContext};
use rsvc_core::{
    event_find::Way,
    event_view::{EventColumn, EventSort},
    logs::{EventLine, Level, LogKind},
    source::Problem,
};
use rsvc_engine::{Finding, LogRequest, LogUpdate, Reading};

impl Test {
    fn chosen(&self, cx: &mut VisualTestContext) -> Option<u64> {
        self.logs.read_with(cx, |logs, _| logs.current_lead().map(|line| line.number))
    }

    fn state(&self, cx: &mut VisualTestContext) -> FindState {
        self.logs.read_with(cx, |logs, _| logs.find_state().clone())
    }

    /// The last search asked to the reader, with the numbers of its events.
    fn asked(&self) -> Option<(u64, Vec<u64>)> {
        self.log_requests.borrow().iter().rev().find_map(|request| match request {
            LogRequest::Find { find, numbers, .. } => Some((*find, numbers.clone())),
            _ => None,
        })
    }

    fn answer(&self, find: u64, looked: usize, state: Finding, cx: &mut VisualTestContext) {
        let opened = self.opened_id(cx);
        self.send(LogUpdate::Find { opened, find, looked, unreadable: 0, state }, cx);
    }

    fn type_to_find(&self, text: &str, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-f");
        draw(cx);
        cx.simulate_input(text);
        draw(cx);
    }

    fn status_text(&self, cx: &mut VisualTestContext) -> String {
        let parts = self.logs.read_with(cx, |logs, cx| logs.status(cx));
        parts.into_iter().map(|(text, _)| text).collect::<Vec<_>>().join(" | ")
    }
}

#[gpui_kit::test]
fn finds_in_the_sentences_and_goes_on_from_there(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_system(&[50, 40, 30, 20], cx);
    assert!(cx.debug_bounds("find-bar").is_none());
    test.type_to_find("disk", cx);
    assert!(cx.debug_bounds("find-bar").is_some());
    assert_eq!(test.asked(), None, "nothing is read while typing");

    cx.simulate_keystrokes("enter");
    draw(cx);
    let (find, numbers) = test.asked().unwrap();
    assert_eq!(numbers, [50, 40, 30, 20]);
    assert_eq!(test.state(cx), FindState::Asking { looked: 0, total: 4 });
    assert!(cx.debug_bounds("find-stop").is_some());
    test.answer(find, 2, Finding::Going, cx);
    assert_eq!(test.state(cx).message().unwrap().0, "Looked in 2 of 4 events…");
    test.answer(find, 3, Finding::Found(30), cx);
    assert_eq!(test.chosen(cx), Some(30));
    assert_eq!(test.state(cx), FindState::Found { after_turn: None });
    assert!(test.logs.read_with(cx, |logs, _| logs.pane_open()));
    assert!(cx.debug_bounds("find-stop").is_none());

    // The keyboard is still in the box: Enter goes on, after the one found and then from the top.
    cx.simulate_keystrokes("enter");
    draw(cx);
    let (again, numbers) = test.asked().unwrap();
    assert_eq!(numbers, [20, 50, 40, 30]);
    // The late answers of the search before do nothing.
    test.answer(find, 1, Finding::Found(20), cx);
    assert_eq!(test.chosen(cx), Some(30));
    test.answer(again, 2, Finding::Found(50), cx);
    assert_eq!(test.chosen(cx), Some(50));
    assert_eq!(test.state(cx).message().unwrap().0, words::FROM_THE_TOP);

    cx.simulate_keystrokes("shift-enter");
    draw(cx);
    let (back, numbers) = test.asked().unwrap();
    assert_eq!(numbers, [20, 30, 40, 50]);
    test.answer(back, 4, Finding::Nowhere, cx);
    assert_eq!(test.chosen(cx), Some(50), "what was chosen stays");
    assert_eq!(test.state(cx).message().unwrap().0, "Not found.");
}

#[gpui_kit::test]
fn what_is_in_the_list_is_found_without_asking(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_system(&[50, 40, 30], cx);
    test.type_to_find("service control", cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!((test.asked(), test.chosen(cx)), (None, Some(50)));
    // From the list, with the usual keys.
    test.focus_table(cx);
    cx.simulate_keystrokes("f3");
    draw(cx);
    assert_eq!(test.chosen(cx), Some(40));
    cx.simulate_keystrokes("shift-f3");
    draw(cx);
    assert_eq!(test.chosen(cx), Some(50));
    cx.simulate_keystrokes("shift-f3");
    draw(cx);
    assert_eq!(test.chosen(cx), Some(30));
    assert_eq!(test.state(cx), FindState::Found { after_turn: Some(Way::Previous) });

    // A line that has it stops the sentences to ask: those before it are enough.
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("12:38:40");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    let (find, numbers) = test.asked().unwrap();
    assert_eq!(numbers, [50]);
    test.answer(find, 1, Finding::Nowhere, cx);
    assert_eq!(test.chosen(cx), Some(40));
    assert_eq!(test.state(cx), FindState::Found { after_turn: Some(Way::Next) });
}

#[gpui_kit::test]
fn escape_stops_then_closes_and_typing_abandons(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_system(&[50, 40], cx);
    test.type_to_find("disk", cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(test.log_requests.borrow().last(), Some(&LogRequest::CancelFind));
    assert_eq!(test.state(cx), FindState::Stopped);
    let (find, _) = test.asked().unwrap();
    test.answer(find, 1, Finding::Found(50), cx);
    assert_eq!(test.chosen(cx), None, "stopped is stopped");

    cx.simulate_keystrokes("enter");
    draw(cx);
    click("find-stop", cx);
    assert_eq!(test.state(cx), FindState::Stopped);
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_input("s");
    draw(cx);
    assert_eq!(test.state(cx), FindState::Idle);
    assert_eq!(test.log_requests.borrow().last(), Some(&LogRequest::CancelFind));

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("find-bar").is_none());
    // The keyboard is back in the list.
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(test.chosen(cx), Some(50));
    // With the pane open too, Esc from the list closes the pane, then the bar.
    cx.simulate_keystrokes("ctrl-f");
    test.focus_table(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("find-bar").is_some());
    assert!(!test.logs.read_with(cx, |logs, _| logs.pane_open()));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("find-bar").is_none());
}

#[gpui_kit::test]
fn waits_for_the_log_and_says_when_it_was_not_read_whole(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    test.open_system(&[], cx);
    cx.simulate_keystrokes("f5");
    draw(cx);
    let opened = test.opened_id(cx);
    let lines = |numbers: &[u64]| numbers.iter().copied().map(event_line).collect::<Vec<_>>();
    test.send(LogUpdate::Lines { opened, lines: lines(&[50]), unreadable: 0, state: Reading::Going }, cx);
    test.type_to_find("disk", cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(test.asked(), None);
    assert_eq!(test.state(cx).message().unwrap().0, words::FIND_WAITS);
    test.send(LogUpdate::Lines { opened, lines: lines(&[40]), unreadable: 0, state: Reading::Paused }, cx);
    let (find, numbers) = test.asked().unwrap();
    assert_eq!(numbers, [50, 40]);
    test.answer(find, 2, Finding::Nowhere, cx);
    assert_eq!(test.state(cx).message().unwrap().0, "Not found in the 2 events read so far.");

    cx.simulate_keystrokes("enter");
    draw(cx);
    let (find, _) = test.asked().unwrap();
    let problem = Problem { code: 1722, message: "Lost.".into() };
    test.answer(find, 0, Finding::Failed(problem), cx);
    assert!(test.state(cx).message().unwrap().1, "a failure is not a text that is not there");

    // Opening again forgets the search, as the reader does.
    cx.simulate_keystrokes("enter f5");
    draw(cx);
    assert_eq!(test.state(cx), FindState::Idle);
}

#[gpui_kit::test]
fn follows_the_order_and_opens_a_closed_group(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[], cx);
    let lines = vec![
        EventLine { level: Level::Error, ..event_line(50) },
        EventLine { level: Level::Warning, ..event_line(40) },
        EventLine { level: Level::Error, ..event_line(30) },
    ];
    test.send(LogUpdate::Lines { opened, lines, unreadable: 0, state: Reading::Ended }, cx);
    test.logs.update(cx, |logs, cx| {
        logs.set_group_by(Some(EventColumn::Level), cx);
    });
    draw(cx);
    test.logs.update(cx, |logs, cx| logs.collapse_all_groups(cx));
    draw(cx);
    assert_eq!(test.rows_count(cx), 2);
    test.type_to_find("disk", cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    let (find, numbers) = test.asked().unwrap();
    assert_eq!(numbers, [50, 30, 40], "also what is in the closed groups");
    test.answer(find, 3, Finding::Found(40), cx);
    assert_eq!(test.chosen(cx), Some(40));
    assert_eq!(test.rows_count(cx), 3, "only its group is open");

    // Another order means another "next": what was going on stops.
    cx.simulate_keystrokes("enter");
    draw(cx);
    let by_id = EventSort { column: EventColumn::Id, descending: false };
    test.logs.update(cx, |logs, cx| logs.set_sort(Some(by_id), cx));
    draw(cx);
    assert_eq!(test.state(cx), FindState::Stopped);
    assert!(test.log_requests.borrow().contains(&LogRequest::CancelFind));
}

#[gpui_kit::test]
fn without_a_log_the_same_keys_look_for_a_log(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    assert!(cx.debug_bounds("find-bar").is_none() && cx.debug_bounds("event-find").is_none());
    cx.simulate_input("nothing like this");
    draw(cx);
    assert!(test.tree_labels(cx).is_empty());
}

#[gpui_kit::test]
fn new_events_are_told_and_shown_only_when_asked(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[50, 40, 30], cx);
    cx.simulate_keystrokes("down down");
    draw(cx);
    assert_eq!(test.chosen(cx), Some(40));
    assert!(cx.debug_bounds("new-events").is_none());
    let row = |cx: &mut VisualTestContext| cx.debug_bounds("event-row-1").unwrap().size;
    let before = row(cx);

    test.send(LogUpdate::NewEvents { opened: opened + 9, count: 5 }, cx);
    assert!(cx.debug_bounds("new-events").is_none(), "of another log");
    test.send(LogUpdate::NewEvents { opened, count: 2 }, cx);
    assert!(cx.debug_bounds("new-events").is_some());
    assert_eq!((test.rows_count(cx), row(cx)), (3, before), "the list stays as it is");

    click("show-new-events", cx);
    let again = test.opened_id(cx);
    assert_ne!(again, opened);
    assert!(cx.debug_bounds("new-events").is_none());
    let is_open = |request: &LogRequest| matches!(request, LogRequest::Open { opened, kind: LogKind::Operational, .. } if *opened == again);
    {
        let requests = test.log_requests.borrow();
        assert!(requests.iter().any(is_open));
        assert!(
            requests.iter().any(|request| matches!(request, LogRequest::Info(log) if &*log.0 == "System"))
        );
        assert_eq!(requests.iter().filter(|request| **request == LogRequest::List).count(), 1);
    }
    let lines = [52, 51, 50, 40, 30].into_iter().map(event_line).collect();
    test.send(LogUpdate::Lines { opened: again, lines, unreadable: 0, state: Reading::Ended }, cx);
    assert_eq!((test.rows_count(cx), test.chosen(cx)), (5, Some(40)), "the chosen event stays chosen");
    // The keyboard is in the list, on the same event.
    cx.simulate_keystrokes("up");
    draw(cx);
    assert_eq!(test.chosen(cx), Some(50));

    // The button of the bar reads everything again, as F5.
    test.send(LogUpdate::NewEvents { opened: again, count: 1 }, cx);
    click("logs-refresh", cx);
    assert!(cx.debug_bounds("new-events").is_none());
    assert_eq!(test.log_requests.borrow().iter().filter(|request| **request == LogRequest::List).count(), 2);
    assert!(cx.debug_bounds("open-event-viewer").is_some());
}

#[gpui_kit::test]
fn a_log_that_is_not_watched_says_so(cx: &mut TestAppContext) {
    let (test, cx) = open(cx);
    let opened = test.open_system(&[50], cx);
    let problem = Problem { code: 15, message: "Not now.".into() };
    test.send(LogUpdate::NotWatched { opened, problem }, cx);
    assert!(test.status_text(cx).contains("New events are only seen with F5: Not now."));
    cx.simulate_keystrokes("f5");
    draw(cx);
    assert!(!test.status_text(cx).contains("Not now."));
}

#[test]
fn counts_in_words() {
    assert_eq!(words::new_events(1, false), "1 new event.");
    assert_eq!(words::new_events(1_200, false), "1,200 new events.");
    assert_eq!(words::new_events(1, true), "1 new event matches the filter.");
    assert_eq!(words::new_events(2, true), "2 new events match the filter.");
    assert_eq!(words::found_nowhere(1, None), "Not found. 1 event could not be read.");
    assert_eq!(
        words::found_nowhere(3, Some(100_000)),
        "Not found in the 100,000 events read so far. 3 events could not be read."
    );
}
