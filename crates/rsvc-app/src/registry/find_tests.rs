// Not `super::*`: `gpui_kit::*` would collide with `#[test]`. Name every import explicitly.

use super::{Registry, words};
use crate::{
    link::Link,
    window::{self, MainWindow},
};
use gpui_kit::{
    AppContext as _, Entity, Focusable as _, Modifiers, Role, TestAppContext, VisualTestContext, base::Root,
    test::TestQueryExt as _,
};
use rsvc_core::{
    demo::Demo,
    registry::{
        RegistrySource,
        demo::Invented,
        find::{Found, MAX_FOUND, Search, What},
        path::{KeyPath, Name, Root as RegRoot},
        value::Kind,
    },
};
use rsvc_engine::{
    registry::{Answer, Ask, LIST_VALUE_LIMIT},
    registry_long::{Job, LongAnswer},
};
use rsvc_platform::replacement::Replacement;
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn path(text: &str) -> KeyPath {
    KeyPath::parse(text).expect("valid test key path")
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn answer_from(source: &mut dyn RegistrySource, ask: Ask) -> Vec<Answer> {
    if matches!(ask, Ask::Forget) {
        return Vec::new();
    }
    if source.is_forbidden() {
        return vec![Answer::Forbidden];
    }
    match ask {
        Ask::Keys(key) => vec![Answer::Keys(key.clone(), source.keys(&key))],
        Ask::Content(key) => {
            let info = source.key(&key);
            let values = source.values(&key, LIST_VALUE_LIMIT);
            vec![Answer::Content(key, info, values)]
        }
        Ask::Value(key, name) => vec![Answer::Value(key.clone(), name.clone(), source.value(&key, &name))],
        Ask::Arrows(keys) => {
            keys.into_iter().map(|key| Answer::Inside(key.clone(), source.key(&key))).collect()
        }
        Ask::Security(key) => vec![Answer::Security(key.clone(), source.security(&key))],
        Ask::Effective(key, account) => {
            vec![Answer::Effective(key.clone(), account.clone(), source.effective(&key, &account))]
        }
        Ask::Forget => Vec::new(),
    }
}

struct FindHarness {
    reg: Entity<Registry>,
    asks: Rc<RefCell<Vec<Ask>>>,
    answers: async_channel::Sender<Answer>,
    jobs: Rc<RefCell<Vec<Job>>>,
    long_answers: async_channel::Sender<LongAnswer>,
    source: Invented,
}

impl FindHarness {
    fn open(source: Invented, cx: &mut TestAppContext) -> (Self, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            window::bind_keys(cx);
        });
        let (snapshots, snap_rx) = async_channel::unbounded();
        snapshots.try_send(Demo::new(4, 2, 1).snapshot()).unwrap();
        let (answers, ans_rx) = async_channel::unbounded();
        let (long_answers, long_rx) = async_channel::unbounded();
        let asks = Rc::new(RefCell::new(Vec::new()));
        let jobs = Rc::new(RefCell::new(Vec::new()));
        let link = Link {
            log_updates: async_channel::unbounded().1,
            log_work: crate::link::LogWorkLink::none(),
            send_log: std::rc::Rc::new(|_| {}),
            open_page: std::sync::Arc::new(|_| Ok(())),
            load_columns: std::sync::Arc::new(|| None),
            save_columns: std::sync::Arc::new(|_| {}),
            english: false,
            save_english: Arc::new(|_| {}),
            snapshots: snap_rx,
            send: Rc::new(|_| {}),
            registry_answers: ans_rx,
            ask_registry: {
                let asks = asks.clone();
                Rc::new(move |ask| asks.borrow_mut().push(ask))
            },
            registry_long_answers: long_rx,
            ask_registry_long: {
                let jobs = jobs.clone();
                Rc::new(move |job| jobs.borrow_mut().push(job))
            },
            registry_remembered: None,
            new_registry: None,
            can_change: true,
            replace: Arc::new(|_| Ok(Replacement::Off)),
            updates: None,
            is_new: false,
        };

        let mut window_entity = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let main = cx.new(|cx| MainWindow::new(link, window, cx));
            window_entity = Some(main.clone());
            Root::new(main, window, cx)
        });
        let reg = window_entity.unwrap().read_with(cx, |main, _| main.registry().clone());
        draw(cx);
        (Self { reg, asks, answers, jobs, long_answers, source }, cx)
    }

    fn show_registry(&mut self, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-5");
        draw(cx);
        self.answer_all(cx);
    }

    fn take_jobs(&self) -> Vec<Job> {
        self.jobs.borrow_mut().drain(..).collect()
    }

    fn push_long(&self, answer: LongAnswer, cx: &mut VisualTestContext) {
        self.long_answers.try_send(answer).unwrap();
        draw(cx);
    }

    fn answer_all(&mut self, cx: &mut VisualTestContext) {
        for _ in 0..64 {
            let batch: Vec<Ask> = self.asks.borrow_mut().drain(..).collect();
            if batch.is_empty() {
                break;
            }
            for ask in batch {
                for answer in answer_from(&mut self.source, ask) {
                    self.answers.try_send(answer).unwrap();
                }
            }
            draw(cx);
        }
    }

    /// Runs a single `Job::Find` synchronously against `self.source` via `Search` and feeds its answers.
    fn run_find_job(&mut self, job: Job, cx: &mut VisualTestContext) {
        let Job::Find { id, from, query } = job else { return };
        let mut search = Search::new(&from, query);
        while !search.is_done() {
            let step = search.step(&mut self.source);
            if !step.found.is_empty() {
                self.push_long(
                    LongAnswer::Found { id, found: step.found, keys_read: search.keys_read() },
                    cx,
                );
            }
        }
        self.push_long(
            LongAnswer::FindDone {
                id,
                keys_read: search.keys_read(),
                closed: search.closed(),
                not_searched: search.not_searched(),
                reached_limit: search.reached_limit(),
                stopped: false,
            },
            cx,
        );
    }

    fn click(&self, selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}")).center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }
}

#[gpui_kit::test]
fn ctrl_f_focuses_the_search_box_while_ctrl_l_stays_address(cx: &mut TestAppContext) {
    let (mut h, cx) = FindHarness::open(Invented::example(), cx);
    h.show_registry(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    h.reg.read_with(cx, |reg, _| {
        assert!(reg.find.keys && reg.find.values && reg.find.data);
        assert!(!reg.find.whole && !reg.find.from_start);
    });
    let find_focused = cx.update(|window, cx| h.reg.read(cx).find.input.focus_handle(cx).is_focused(window));
    assert!(find_focused);

    // Ctrl+L and Alt+D still focus the address bar, not Find.
    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    let addr_focused = cx.update(|window, cx| h.reg.read(cx).address.focus_handle(cx).is_focused(window));
    assert!(addr_focused);
}

#[gpui_kit::test]
fn enter_starts_search_and_fills_results_without_moving_selection(cx: &mut TestAppContext) {
    let mut source = Invented::new();
    let base = path(r"HKLM\SOFTWARE\Demo");
    source.set_value(&base.child(&Name::from("Alpha")), "TargetVal", Kind::SZ, utf16z("hello"));
    source.set_value(&base.child(&Name::from("Beta")), "Other", Kind::SZ, utf16z("target-data"));

    let (mut h, cx) = FindHarness::open(source, cx);
    h.show_registry(cx);
    // Navigate to HKLM\SOFTWARE\Demo first.
    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Demo");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    cx.simulate_input("target");
    cx.simulate_keystrokes("enter");
    draw(cx);

    let jobs = h.take_jobs();
    assert_eq!(jobs.len(), 1);
    let Job::Find { id, from, query } = jobs[0].clone() else {
        panic!("expected Job::Find, got {jobs:?}");
    };
    assert_eq!(from, base);
    assert_eq!(query.text, "target");

    // First batch arrives: selection stays None.
    let first = Found { key: base.child(&Name::from("Alpha")), what: What::Value(Name::from("TargetVal")) };
    h.push_long(LongAnswer::Found { id, found: vec![first], keys_read: 12 }, cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.find.selected), None);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.find.summary()), "Searching… 12 keys read, 1 found");

    // User clicks result 0; a second batch arrives and must NOT move selection.
    h.click("reg-find-row-0", cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.find.selected), Some(0));

    let second = Found { key: base.child(&Name::from("Beta")), what: What::Data(Name::from("Other")) };
    h.push_long(LongAnswer::Found { id, found: vec![second], keys_read: 25 }, cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.find.selected), Some(0));

    h.push_long(
        LongAnswer::FindDone {
            id,
            keys_read: 44,
            closed: 0,
            not_searched: 0,
            reached_limit: false,
            stopped: false,
        },
        cx,
    );
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.find.summary()), "2 found in 44 keys.");
}

#[gpui_kit::test]
fn from_start_walks_all_five_roots_with_distinct_ids_and_single_total(cx: &mut TestAppContext) {
    let mut source = Invented::new();
    source.add_key(&path(r"HKCU\NeedleKey"));
    source.set_value(&path(r"HKLM\SOFTWARE\Box"), "NeedleVal", Kind::SZ, utf16z("v"));
    source.deny(&path(r"HKU\Locked"));

    let (mut h, cx) = FindHarness::open(source, cx);
    h.show_registry(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    h.click("reg-find-from-start", cx);
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.find.input.update(cx, |input, cx| input.focus(window, cx)));
    });
    cx.simulate_input("needle");
    cx.simulate_keystrokes("enter");
    draw(cx);

    let mut seen_roots = Vec::new();
    let mut seen_ids = Vec::new();
    for _ in 0..10 {
        let jobs = h.take_jobs();
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            if let Job::Find { id, ref from, .. } = job {
                seen_ids.push(id);
                seen_roots.push(from.root);
            }
            h.run_find_job(job, cx);
        }
    }

    assert_eq!(seen_roots, RegRoot::ALL.to_vec());
    seen_ids.sort_unstable();
    seen_ids.dedup();
    assert_eq!(seen_ids.len(), 5, "each root must receive its own job id");

    h.reg.read_with(cx, |reg, _| {
        assert!(!reg.find.running);
        assert_eq!(reg.find.results.len(), 2);
        assert_eq!(reg.find.closed, 1);
        assert!(reg.find.summary().contains("2 found."));
        assert!(reg.find.summary().contains("1 key is closed."));
    });
}

#[gpui_kit::test]
fn escape_stops_running_search_then_closes_and_focuses_tree(cx: &mut TestAppContext) {
    let (mut h, cx) = FindHarness::open(Invented::example(), cx);
    h.show_registry(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    cx.simulate_input("example");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let jobs = h.take_jobs();
    let Job::Find { id, .. } = jobs[0] else { panic!("expected Find") };

    // First Escape stops the running search and keeps what it found.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(h.take_jobs(), vec![Job::Stop(id)]);
    assert!(h.reg.read_with(cx, |reg, _| !reg.find.running && reg.find.stopped));

    // Second Escape empties the box and returns focus to the tree.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(h.reg.read_with(cx, |reg, cx| reg.find.input.read(cx).value().is_empty() && !reg.find.ever_ran));
    let tree_focused = cx.update(|window, cx| h.reg.read(cx).tree_focus.is_focused(window));
    assert!(tree_focused);
}

#[gpui_kit::test]
fn click_enter_and_f3_jump_to_key_and_select_value_keeping_list(cx: &mut TestAppContext) {
    let mut source = Invented::new();
    let key_a = path(r"HKLM\SOFTWARE\One");
    let key_b = path(r"HKLM\SOFTWARE\Two");
    source.set_value(&key_a, "MatchA", Kind::SZ, utf16z("alpha"));
    source.set_value(&key_b, "OtherB", Kind::SZ, utf16z("match-data"));

    let (mut h, cx) = FindHarness::open(source, cx);
    h.show_registry(cx);

    // F3 without a search goes to the box.
    cx.simulate_keystrokes("f3");
    draw(cx);
    h.click("reg-find-from-start", cx);
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.find.input.update(cx, |input, cx| input.focus(window, cx)));
    });
    cx.simulate_input("match");
    cx.simulate_keystrokes("enter");
    draw(cx);

    for _ in 0..10 {
        let jobs = h.take_jobs();
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            h.run_find_job(job, cx);
        }
    }
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.find.results.len()), 2);

    // Move focus to the tree: F3 jumps to result 0 and selects its value, keeping the results panel open.
    cx.update(|window, cx| h.reg.update(cx, |reg, cx| reg.focus(window, cx)));
    cx.simulate_keystrokes("f3");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.selected.clone()), key_a);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.selected_value.clone()), Some(Name::from("MatchA")));
    assert!(h.reg.read_with(cx, |reg, _| reg.find.has_results_panel()));

    // F3 again moves to result 1, Shift+F3 moves back to result 0.
    cx.simulate_keystrokes("f3");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.selected.clone()), key_b);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.selected_value.clone()), Some(Name::from("OtherB")));

    cx.simulate_keystrokes("shift-f3");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.selected.clone()), key_a);

    // Focus results list, press Down then Enter -> jumps back to result 1.
    cx.update(|window, cx| {
        let focus = h.reg.read(cx).find.results_focus.clone();
        focus.focus(window, cx);
    });
    cx.simulate_keystrokes("down enter");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.selected.clone()), key_b);
}

#[gpui_kit::test]
fn summary_wording_and_stale_ids_and_tab_switch(cx: &mut TestAppContext) {
    assert_eq!(words::find_summary(44_089, 27, 0, 0, false, false), "27 found in 44,089 keys.");
    assert_eq!(
        words::find_summary(500, 0, 1_328, 0, false, false),
        "Not found in what could be read. 1,328 keys are closed."
    );
    assert_eq!(words::find_summary(500, 27, 1_328, 0, false, false), "27 found. 1,328 keys are closed.");
    assert_eq!(
        words::find_summary(500, 0, 0, 3, false, false),
        "Not found in what could be read. 3 values were not searched."
    );
    assert_eq!(
        words::find_summary(10_000, MAX_FOUND, 0, 0, true, false),
        "The first 10,000. There are more."
    );

    let (mut h, cx) = FindHarness::open(Invented::example(), cx);
    h.show_registry(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    cx.simulate_input("example");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let Job::Find { id, .. } = h.take_jobs()[0] else { panic!("expected Find") };

    // Answers for an old/unknown id are ignored.
    h.push_long(
        LongAnswer::Found {
            id: id + 99,
            found: vec![Found { key: path(r"HKLM\SOFTWARE"), what: What::Key }],
            keys_read: 999,
        },
        cx,
    );
    assert!(h.reg.read_with(cx, |reg, _| reg.find.results.is_empty()));

    // Switching tab does NOT stop or lose the search; answers keep arriving while away.
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    assert!(h.take_jobs().is_empty(), "leaving tab must not send Job::Stop");

    let gone_key = path(r"HKLM\SOFTWARE\Removed");
    h.push_long(
        LongAnswer::Found { id, found: vec![Found { key: gone_key, what: What::Key }], keys_read: 5 },
        cx,
    );
    h.push_long(
        LongAnswer::FindDone {
            id,
            keys_read: 10,
            closed: 0,
            not_searched: 0,
            reached_limit: false,
            stopped: false,
        },
        cx,
    );

    // Return to Registry tab: results are intact; clicking the gone result shows the jump error.
    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.find.results.len()), 1);

    h.click("reg-find-row-0", cx);
    h.answer_all(cx);
    let status = h.reg.read_with(cx, |reg, cx| reg.status(cx));
    assert!(status.iter().any(|(msg, trouble)| *trouble && msg.contains("There is no key")));

    // Escape drops the results.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(h.reg.read_with(cx, |reg, _| !reg.find.ever_ran && reg.find.results.is_empty()));
}

#[gpui_kit::test]
fn ten_thousand_results_are_capped_and_virtualized(cx: &mut TestAppContext) {
    let (mut h, cx) = FindHarness::open(Invented::example(), cx);
    h.show_registry(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    cx.simulate_input("k");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let Job::Find { id, .. } = h.take_jobs()[0] else { panic!("expected Find") };

    let batch: Vec<Found> = (0..(MAX_FOUND + 50))
        .map(|ix| Found { key: path(&format!(r"HKLM\SOFTWARE\K{ix:05}")), what: What::Key })
        .collect();
    h.push_long(LongAnswer::Found { id, found: batch, keys_read: 12_000 }, cx);

    assert_eq!(h.take_jobs(), vec![Job::Stop(id)], "reaching 10,000 must stop the worker");
    h.reg.read_with(cx, |reg, _| {
        assert_eq!(reg.find.results.len(), MAX_FOUND);
        assert!(reg.find.reached_limit);
        assert_eq!(reg.find.summary(), "The first 10,000. There are more.");
    });

    let drawn_rows = cx.update(|window, _| window.find_all_by_role(Role::ListItem).len());
    assert!(drawn_rows > 0 && drawn_rows < 80, "expected virtualized results, drew {drawn_rows}");
}

#[gpui_kit::test]
fn f3_scrolls_values_table_to_offscreen_match(cx: &mut TestAppContext) {
    let mut source = Invented::new();
    let key = path(r"HKLM\SOFTWARE\ManyVals");
    for ix in 0..30 {
        source.set_value(&key, format!("Val{ix:02}").as_str(), Kind::SZ, utf16z("plain"));
    }
    source.set_value(&key, "ZzzNeedle", Kind::SZ, utf16z("target"));

    let (mut h, cx) = FindHarness::open(source, cx);
    h.show_registry(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    h.click("reg-find-from-start", cx);
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.find.input.update(cx, |input, cx| input.focus(window, cx)));
    });
    cx.simulate_input("ZzzNeedle");
    cx.simulate_keystrokes("enter");
    draw(cx);
    for _ in 0..10 {
        let jobs = h.take_jobs();
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            h.run_find_job(job, cx);
        }
    }

    cx.update(|window, cx| h.reg.update(cx, |reg, cx| reg.focus(window, cx)));
    cx.simulate_keystrokes("f3");
    draw(cx);
    h.answer_all(cx);
    draw(cx);

    let (selected_row, visible_rows) = h.reg.read_with(cx, |reg, cx| {
        let table = reg.values.read(cx);
        (table.selected_row(), table.visible_range().rows().clone())
    });
    assert_eq!(selected_row, Some(31), "ZzzNeedle is row 31 after (Default) and Val00..Val29");
    assert!(visible_rows.contains(&31), "table must scroll row 31 into view, visible={visible_rows:?}");
}

#[gpui_kit::test]
fn typing_searches_after_a_moment_without_enter(cx: &mut TestAppContext) {
    let (mut h, cx) = FindHarness::open(Invented::example(), cx);
    h.show_registry(cx);

    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    cx.simulate_input("example");
    assert!(h.take_jobs().is_empty(), "not at every letter");
    cx.executor().advance_clock(crate::registry::find::TYPING_DELAY);
    draw(cx);
    let jobs = h.take_jobs();
    assert!(matches!(jobs.as_slice(), [Job::Find { query, .. }] if query.text == "example"), "{jobs:?}");
}
