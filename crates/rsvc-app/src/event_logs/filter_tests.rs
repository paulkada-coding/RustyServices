//! Headless UI tests for the Event logs filter dialog, strip, persistence, error handling and XML editing.

use crate::{
    event_logs::{
        EventLogs,
        filter::{FilterTab, LoggedKind},
        tree, words,
    },
    link::Link,
    window::{self, MainWindow},
};
use gpui_kit::component::{WindowExt as _, table::TableDelegate as _};
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, base::Root};
use rsvc_core::{
    demo::Demo,
    event_filter::{self, FilterLevel, KeywordDef, Query, SourceDetails, TaskCategory},
    event_view::EventColumn,
    log_event::EventTime,
    logs::{EventLine, Level, LogInfo, LogKind, LogName},
    model::Loadable,
    source::SourceError,
    time::LocalTime,
};
use rsvc_engine::{LogRequest, LogUpdate, Reading, Request};
use rsvc_platform::replacement::Replacement;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

struct Harness {
    logs: Entity<EventLogs>,
    updates: async_channel::Sender<LogUpdate>,
    log_requests: Rc<RefCell<Vec<LogRequest>>>,
}

fn setup(cx: &mut TestAppContext) -> (Harness, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        window::bind_keys(cx);
    });
    let demo = Demo::new(5, 3, 2026);
    let (snapshots_tx, snapshots) = async_channel::unbounded();
    snapshots_tx.try_send(demo.snapshot()).unwrap();
    let send = Rc::new(|_: Request| {});
    let (updates, log_updates) = async_channel::unbounded();
    let log_requests = Rc::new(RefCell::new(Vec::new()));
    let send_log = {
        let requests = log_requests.clone();
        Rc::new(move |request| requests.borrow_mut().push(request))
    };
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
        log_work: crate::link::LogWorkLink::none(),
        send_log,
        open_page: Arc::new(|_| Ok(())),
        load_columns: Arc::new(|| None),
        save_columns: Arc::new(|_| {}),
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
        logs.table_state().update(cx, |table, _| table.delegate_mut().set_sentence_delay(Duration::ZERO));
    });
    draw(cx);
    (Harness { logs, updates, log_requests }, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing selector {selector}")).center();
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
}

fn log_name(name: &str) -> LogName {
    LogName(name.into())
}

fn event_line(number: u64) -> EventLine {
    EventLine {
        number,
        time: LocalTime { year: 2026, month: 12, day: 27, hour: 10, minute: 15 },
        second: (number % 60) as u8,
        level: Level::Error,
        source: "Service Control Manager".into(),
        id: 7034,
        more: None,
    }
}

impl Harness {
    fn send(&self, update: LogUpdate, cx: &mut VisualTestContext) {
        self.updates.try_send(update).unwrap();
        draw(cx);
    }

    fn open_logs(&self, names: &[&str], cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-4");
        draw(cx);
        self.send(LogUpdate::Names(Ok(names.iter().map(|n| log_name(n)).collect())), cx);
        let infos = names
            .iter()
            .map(|n| {
                (log_name(n), Ok(LogInfo { kind: LogKind::Admin, is_on: true, events: Loadable::Ready(500) }))
            })
            .collect();
        self.send(LogUpdate::Infos(infos), cx);
    }

    fn select_log(&self, name: &str, cx: &mut VisualTestContext) {
        let id = tree::leaf_item_id(&log_name(name));
        self.logs.update(cx, |logs, cx| {
            logs.tree_state().update(cx, |tree, cx| {
                let ix = tree.index_of(&id).expect("log visible in tree");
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

    fn last_open_query(&self) -> Option<Arc<Query>> {
        self.log_requests.borrow().iter().rev().find_map(|req| match req {
            LogRequest::Open { query, .. } => Some(query.clone()),
            _ => None,
        })?
    }
}

#[gpui_kit::test]
fn apply_clear_edit_again_and_wrong_number_disables_apply(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    assert!(cx.debug_bounds("event-filter").is_none(), "no Filter button before a log is open");

    h.select_log("System", cx);
    let opened = h.opened_id(cx);
    h.send(
        LogUpdate::Lines {
            opened,
            lines: vec![event_line(30), event_line(20), event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );
    assert!(cx.debug_bounds("event-filter").is_some());

    // Open Filter dialog -> requests publishers.
    click("event-filter", cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(h.log_requests.borrow().contains(&LogRequest::Publishers));

    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().expect("dialog open"));

    // Wrong Event IDs disables Apply and shows field error.
    dialog.update_in(cx, |d, window, cx| d.set_event_ids_text("99-5", window, cx));
    draw(cx);
    assert!(!dialog.read_with(cx, |d, _| d.can_apply()));
    assert!(cx.debug_bounds("filter-event-ids-error").is_some());

    // Fixing Event IDs, picking Critical + Error and Last 24 hours re-enables Apply.
    dialog.update_in(cx, |d, window, cx| {
        d.set_event_ids_text("7034, -7035", window, cx);
        d.set_level(FilterLevel::Critical, true, cx);
        d.set_level(FilterLevel::Error, true, cx);
        d.set_logged_kind(LoggedKind::Last24Hours, cx);
    });
    draw(cx);
    assert!(dialog.read_with(cx, |d, _| d.can_apply()));
    assert!(cx.debug_bounds("filter-event-ids-error").is_none());

    // Apply closes dialog, sends filtered Open, shows strip and matching status count.
    click("filter-apply", cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    let filtered_open = h.opened_id(cx);
    assert!(filtered_open > opened);
    let query = h.last_open_query().expect("filter query sent");
    assert!(matches!(
        query.as_ref(),
        Query::Fields(f) if f.levels == [FilterLevel::Critical, FilterLevel::Error]
    ));
    h.send(
        LogUpdate::Lines {
            opened: filtered_open,
            lines: vec![event_line(30), event_line(20)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );
    assert!(cx.debug_bounds("filter-strip").is_some());
    // Before the logs: "Summary", "Views" and "Problems of this PC".
    assert!(cx.debug_bounds("log-filtered-4").is_some(), "tree leaf must show filter mark");
    let status = h.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert_eq!(status[0].0, "2 events match since 2026-12-27");

    // Edit reopens the dialog with the exact same values; Clear resets all fields.
    click("filter-strip-edit", cx);
    let reopened = h.logs.read_with(cx, |logs, _| logs.filter_dialog().expect("dialog reopened"));
    reopened.read_with(cx, |d, _| {
        assert_eq!(d.draft().event_ids, "7034, -7035");
        assert_eq!(d.draft().levels, [FilterLevel::Critical, FilterLevel::Error]);
        assert_eq!(d.draft().logged_kind, LoggedKind::Last24Hours);
    });
    click("filter-clear", cx);
    reopened.read_with(cx, |d, _| {
        assert!(d.draft().event_ids.is_empty());
        assert!(d.draft().levels.is_empty());
        assert_eq!(d.draft().logged_kind, LoggedKind::Any);
    });
    click("filter-cancel", cx);

    // Clear filter removes the strip, removes the tree mark, and reopens unfiltered.
    click("filter-strip-clear", cx);
    assert!(cx.debug_bounds("filter-strip").is_none());
    assert!(cx.debug_bounds("log-filtered-4").is_none());
    assert!(h.last_open_query().is_none());
}

#[gpui_kit::test]
fn the_levels_above_the_list_change_the_filter_of_the_log(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    assert!(cx.debug_bounds("event-level-0").is_none(), "no levels before a log is open");
    h.select_log("System", cx);

    click("event-level-1", cx);
    click("event-level-0", cx);
    let query = h.last_open_query().expect("filter query sent");
    assert!(matches!(
        query.as_ref(),
        Query::Fields(f) if f.levels == [FilterLevel::Critical, FilterLevel::Error]
    ));
    assert!(cx.debug_bounds("filter-strip").is_some());

    // The last one taken off leaves the log whole.
    click("event-level-0", cx);
    click("event-level-1", cx);
    assert!(h.last_open_query().is_none());
    assert!(cx.debug_bounds("filter-strip").is_none());
}

#[gpui_kit::test]
fn one_filter_per_log_and_f5_and_extra_column_keep_it(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System", "Application"], cx);
    h.select_log("System", cx);
    let sys_open = h.opened_id(cx);
    h.send(
        LogUpdate::Lines {
            opened: sys_open,
            lines: vec![event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );

    // Apply a filter on System.
    click("event-filter", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());
    dialog.update(cx, |d, cx| d.set_level(FilterLevel::Error, true, cx));
    draw(cx);
    click("filter-apply", cx);
    let sys_filtered = h.opened_id(cx);
    h.send(
        LogUpdate::Lines {
            opened: sys_filtered,
            lines: vec![event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );
    assert!(cx.debug_bounds("filter-strip").is_some());

    // Switch to Application: no filter there.
    h.select_log("Application", cx);
    assert!(cx.debug_bounds("filter-strip").is_none());
    assert!(h.last_open_query().is_none());

    // Switch back to System: its filter is kept and sent again.
    h.select_log("System", cx);
    assert!(cx.debug_bounds("filter-strip").is_some());
    assert!(h.last_open_query().is_some());
    let back_open = h.opened_id(cx);
    h.send(
        LogUpdate::Lines {
            opened: back_open,
            lines: vec![event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );

    // F5 keeps the filter.
    h.logs.update_in(cx, |logs, window, cx| logs.focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes("f5");
    draw(cx);
    assert!(h.last_open_query().is_some(), "F5 must keep active filter");
    let f5_open = h.opened_id(cx);
    h.send(
        LogUpdate::Lines {
            opened: f5_open,
            lines: vec![event_line(10)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );

    // Adding an extra column (User) reopens with `more: true` AND keeps the filter.
    h.logs.update(cx, |logs, cx| logs.toggle_column(EventColumn::User, cx));
    draw(cx);
    let last_open = h.log_requests.borrow().iter().rev().find_map(|r| match r {
        LogRequest::Open { more, query, .. } => Some((*more, query.clone())),
        _ => None,
    });
    assert!(matches!(last_open, Some((true, Some(_)))), "extra column must keep active filter");
}

#[gpui_kit::test]
fn no_event_found_shows_filter_empty_state_with_clear_button(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    h.select_log("System", cx);
    click("event-filter", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());
    dialog.update(cx, |d, cx| d.set_level(FilterLevel::Critical, true, cx));
    draw(cx);
    click("filter-apply", cx);

    let opened = h.opened_id(cx);
    h.send(LogUpdate::Lines { opened, lines: Vec::new(), unreadable: 0, state: Reading::Ended }, cx);
    assert_eq!(h.empty_state(cx), words::EmptyState::NoMatch);
    assert_eq!(h.empty_state(cx).message(), words::NO_EVENT_MATCHES);
    assert!(cx.debug_bounds("empty-clear-filter").is_some());

    // Clicking "Clear filter" in the empty state removes the filter.
    click("empty-clear-filter", cx);
    assert!(cx.debug_bounds("filter-strip").is_none());
    assert!(h.last_open_query().is_none());
}

#[gpui_kit::test]
fn refused_by_windows_shows_every_event_with_the_reason_and_reopens_as_left(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    h.select_log("System", cx);
    let initial = h.opened_id(cx);
    h.send(
        LogUpdate::Lines {
            opened: initial,
            lines: vec![event_line(30), event_line(20)],
            unreadable: 0,
            state: Reading::Ended,
        },
        cx,
    );
    assert_eq!(h.rows_count(cx), 2);

    // Apply a filter with an unknown user name.
    click("event-filter", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());
    dialog.update_in(cx, |d, window, cx| d.set_users_text("GhostUser", window, cx));
    draw(cx);
    click("filter-apply", cx);
    let attempt = h.opened_id(cx);

    // Windows refuses it with InvalidQuery.
    h.send(
        LogUpdate::Lines {
            opened: attempt,
            lines: Vec::new(),
            unreadable: 0,
            state: Reading::Failed(SourceError::InvalidQuery("Unknown user: GhostUser.".into())),
        },
        cx,
    );

    // The log is read again whole, never left empty, and the strip says why.
    let whole = h.opened_id(cx);
    assert!(whole > attempt);
    assert_eq!(h.last_open_query(), None);
    let lines = vec![event_line(30), event_line(20)];
    h.send(LogUpdate::Lines { opened: whole, lines, unreadable: 0, state: Reading::Ended }, cx);
    assert_eq!(h.rows_count(cx), 2);
    assert!(cx.debug_bounds("filter-strip-refused").is_some());
    assert!(h.logs.read_with(cx, |logs, _| logs.filtered_logs.is_empty()), "the tree has no mark");
    let (_, refused) = h.logs.read_with(cx, |logs, _| logs.open_filter_for(&log_name("System")).unwrap());
    assert_eq!(refused.as_deref(), Some("Unknown user: GhostUser."));

    // Clicking Edit reopens the dialog with GhostUser still there.
    click("filter-strip-edit", cx);
    let reopened = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());
    assert_eq!(reopened.read_with(cx, |d, _| d.draft().users.clone()), "GhostUser");
}

#[gpui_kit::test]
fn xml_by_hand_validation_and_back_to_fields(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    h.select_log("System", cx);
    click("event-filter", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());

    // Switch to XML tab, click Edit by hand -> confirmation shown, confirm -> editable manual XML.
    click("filter-tab-1", cx);
    click("xml-edit-by-hand", cx);
    assert!(cx.debug_bounds("xml-confirm-edit").is_some());
    click("xml-confirm-edit", cx);
    assert!(dialog.read_with(cx, |d, _| d.draft().manual_xml));

    // Another log path in XML disables Apply and shows error.
    let other_log = concat!(
        "<QueryList><Query Id=\"0\" Path=\"Application\">",
        "<Select Path=\"Application\">*</Select></Query></QueryList>",
    );
    dialog.update_in(cx, |d, window, cx| d.set_xml_text(other_log, window, cx));
    draw(cx);
    assert!(!dialog.read_with(cx, |d, _| d.can_apply()));
    assert!(cx.debug_bounds("filter-xml-error").is_some());

    // Valid XML for System (other case allowed) enables Apply.
    let ok_xml = concat!(
        "<QueryList><Query Id=\"0\" Path=\"SYSTEM\">",
        "<Select Path=\"system\">*[System[(Level=2)]]</Select></Query></QueryList>",
    );
    dialog.update_in(cx, |d, window, cx| d.set_xml_text(ok_xml, window, cx));
    draw(cx);
    assert!(dialog.read_with(cx, |d, _| d.can_apply()));
    click("filter-apply", cx);
    assert!(matches!(h.last_open_query().as_deref(), Some(Query::Xml(xml)) if xml == ok_xml));

    // Reopen, switch back to fields after confirmation.
    click("filter-strip-edit", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());
    assert!(dialog.read_with(cx, |d, _| d.draft().manual_xml));
    click("xml-back-to-fields", cx);
    assert!(cx.debug_bounds("xml-confirm-back").is_some());
    click("xml-confirm-back", cx);
    assert!(!dialog.read_with(cx, |d, _| d.draft().manual_xml));
    dialog.update_in(cx, |d, window, cx| d.set_tab(FilterTab::Filter, window, cx));
    draw(cx);
    assert!(cx.debug_bounds("filter-manual-notice").is_none());
}

#[gpui_kit::test]
fn choices_survive_arriving_lists_and_stale_source_details_are_discarded(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    h.select_log("System", cx);
    click("event-filter", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());

    // While publishers are still loading, user checks Error and selects source A, then switches to source B.
    assert!(cx.debug_bounds("filter-sources-loading").is_some());
    dialog.update(cx, |d, cx| {
        d.set_level(FilterLevel::Error, true, cx);
        d.toggle_source("SourceA", cx);
    });
    draw(cx);
    assert!(h.log_requests.borrow().contains(&LogRequest::PublisherDetails("SourceA".into())));

    // Switch single source from SourceA to SourceB before SourceA answers.
    dialog.update(cx, |d, cx| {
        d.toggle_source("SourceA", cx);
        d.toggle_source("SourceB", cx);
    });
    draw(cx);

    // Late answer for SourceA is thrown away; publishers list arrives without losing user choices.
    h.send(
        LogUpdate::PublisherDetails {
            source: "SourceA".into(),
            details: Ok(SourceDetails {
                tasks: vec![TaskCategory { value: 1, name: "OldTask".into() }],
                keywords: Vec::new(),
            }),
        },
        cx,
    );
    h.send(LogUpdate::Publishers(Ok(vec!["SourceA".into(), "SourceB".into()])), cx);
    assert!(matches!(dialog.read_with(cx, |d, _| d.current_source_details()), Some(Loadable::Pending)));
    assert_eq!(dialog.read_with(cx, |d, _| d.draft().levels.clone()), [FilterLevel::Error]);
    assert_eq!(dialog.read_with(cx, |d, _| d.draft().sources.clone()), ["SourceB"]);
    assert_eq!(dialog.read_with(cx, |d, _| d.available_sources().len()), 2);

    // The late answer is kept for when the user goes back, and never replaces the one of SourceB.
    // Now SourceB's details arrive and populate the dialog.
    h.send(
        LogUpdate::PublisherDetails {
            source: "SourceB".into(),
            details: Ok(SourceDetails {
                tasks: vec![TaskCategory { value: 2, name: "NewTask".into() }],
                keywords: vec![KeywordDef { mask: 0x1, name: "CustomKw".into() }],
            }),
        },
        cx,
    );
    assert!(matches!(
        dialog.read_with(cx, |d, _| d.current_source_details()),
        Some(Loadable::Ready(ref det)) if det.tasks.len() == 1 && &*det.tasks[0].name == "NewTask"
    ));
}

#[gpui_kit::test]
fn a_source_left_before_its_answer_is_asked_again(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    h.select_log("System", cx);
    click("event-filter", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());
    // The reader keeps only the last source asked, so the first one may never be answered.
    for name in ["SourceA", "SourceA", "SourceB", "SourceB", "SourceA"] {
        dialog.update(cx, |d, cx| d.toggle_source(name, cx));
        draw(cx);
    }
    let asked = LogRequest::PublisherDetails("SourceA".into());
    assert_eq!(h.log_requests.borrow().iter().filter(|request| **request == asked).count(), 2);
}

#[gpui_kit::test]
fn the_query_to_edit_by_hand_is_the_one_that_windows_gets(cx: &mut TestAppContext) {
    let (h, cx) = setup(cx);
    h.open_logs(&["System"], cx);
    h.select_log("System", cx);
    click("event-filter", cx);
    let dialog = h.logs.read_with(cx, |logs, _| logs.filter_dialog().unwrap());
    dialog.update_in(cx, |d, window, cx| {
        d.set_logged_kind(LoggedKind::Custom, cx);
        d.set_has_from(true, window, cx);
        d.confirm_edit_by_hand(window, cx);
    });
    draw(cx);
    let draft = dialog.read_with(cx, |d, _| d.draft().clone());
    let local = event_filter::parse_date_time(&draft.from_date, &draft.from_time).unwrap();
    let utc = EventTime { time: rsvc_platform::clock::local_to_utc(local.time), ..local };
    let wanted = format!("{}T{}.000Z", event_filter::format_date(utc), event_filter::format_clock(utc));
    assert!(draft.xml_text.contains(&wanted), "{} without {wanted}", draft.xml_text);
}
