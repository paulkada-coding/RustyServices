// Not `super::*`: `gpui_kit::*` would collide with `#[test]`. Name every import explicitly.

use super::{Registry, details, words};
use crate::{
    link::Link,
    window::{self, MainWindow},
};
use gpui_kit::{
    AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, NavigationDirection, Role,
    TestAppContext, VisualTestContext, base::Root, point, px, test::TestQueryExt as _,
};
use rsvc_core::{
    demo::Demo,
    registry::{
        KeyInfo, RegistrySource,
        demo::Invented,
        path::{KeyPath, Name, Root as RegRoot},
        tree::Inside,
        value::{Kind, ValueSeen},
    },
    source::SourceError,
};
use rsvc_engine::{
    Request,
    registry::{Answer, Ask, LIST_VALUE_LIMIT},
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
        Ask::Value(key, name) => {
            let value = source.value(&key, &name);
            vec![Answer::Value(key, name, value)]
        }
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

struct Harness {
    window: Entity<MainWindow>,
    reg: Entity<Registry>,
    asks: Rc<RefCell<Vec<Ask>>>,
    answers: async_channel::Sender<Answer>,
    requests: Rc<RefCell<Vec<Request>>>,
    source: Invented,
}

impl Harness {
    fn open(source: Invented, cx: &mut TestAppContext) -> (Self, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            window::bind_keys(cx);
        });
        let (snapshots, snap_rx) = async_channel::unbounded();
        snapshots.try_send(Demo::new(8, 4, 1).snapshot()).unwrap();
        let (answers, ans_rx) = async_channel::unbounded();
        let (_, long_rx) = async_channel::unbounded();
        let asks = Rc::new(RefCell::new(Vec::new()));
        let requests = Rc::new(RefCell::new(Vec::new()));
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
            send: {
                let requests = requests.clone();
                Rc::new(move |req| requests.borrow_mut().push(req))
            },
            registry_answers: ans_rx,
            ask_registry: {
                let asks = asks.clone();
                Rc::new(move |ask| asks.borrow_mut().push(ask))
            },
            registry_long_answers: long_rx,
            ask_registry_long: Rc::new(|_| {}),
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
        let window = window_entity.unwrap();
        let reg = window.read_with(cx, |main, _| main.registry().clone());
        draw(cx);
        (Self { window, reg, asks, answers, requests, source }, cx)
    }

    fn show_registry(&self, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-5");
        draw(cx);
    }

    fn take_asks(&self) -> Vec<Ask> {
        self.asks.borrow_mut().drain(..).collect()
    }

    fn peek_asks(&self) -> Vec<Ask> {
        self.asks.borrow().clone()
    }

    fn push(&self, answer: Answer, cx: &mut VisualTestContext) {
        self.answers.try_send(answer).unwrap();
        draw(cx);
    }

    fn answer_all_with(&self, source: &mut dyn RegistrySource, cx: &mut VisualTestContext) {
        for _ in 0..64 {
            let batch = self.take_asks();
            if batch.is_empty() {
                break;
            }
            for ask in batch {
                for answer in answer_from(source, ask) {
                    self.answers.try_send(answer).unwrap();
                }
            }
            draw(cx);
        }
    }

    fn answer_all(&mut self, cx: &mut VisualTestContext) {
        for _ in 0..64 {
            let batch = self.take_asks();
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

    fn selected(&self, cx: &mut VisualTestContext) -> KeyPath {
        self.reg.read_with(cx, |reg, _| reg.selected.clone())
    }

    fn address(&self, cx: &mut VisualTestContext) -> String {
        self.reg.read_with(cx, |reg, cx| reg.address.read(cx).value().to_string())
    }

    fn status(&self, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
        self.reg.read_with(cx, |reg, cx| reg.status(cx))
    }

    fn lines(&self, cx: &mut VisualTestContext) -> Vec<KeyPath> {
        self.reg.read_with(cx, |reg, _| reg.tree.lines().iter().map(|line| line.path.clone()).collect())
    }

    fn clipboard(&self, cx: &mut VisualTestContext) -> Option<String> {
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
    }

    fn click(&self, selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}")).center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }
}

/// Source where one parent cannot list subkeys (`keys` returns `Denied`), while a key inside it is readable.
struct UnlistableParent {
    inner: Invented,
    sealed: KeyPath,
}

impl RegistrySource for UnlistableParent {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        if *key == self.sealed {
            return Err(SourceError::Denied);
        }
        self.inner.key(key)
    }

    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
        if *key == self.sealed {
            return Err(SourceError::Denied);
        }
        self.inner.keys(key)
    }

    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
        if *key == self.sealed {
            return Err(SourceError::Denied);
        }
        self.inner.values(key, most)
    }

    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.inner.value(key, name)
    }

    fn is_forbidden(&mut self) -> bool {
        self.inner.is_forbidden()
    }
}

#[gpui_kit::test]
fn roots_drawn_at_once_and_nothing_asked_before_showing(cx: &mut TestAppContext) {
    let (h, cx) = Harness::open(Invented::example(), cx);
    assert!(h.peek_asks().is_empty(), "nothing may be asked before the tab is shown");

    h.show_registry(cx);
    assert_eq!(h.requests.borrow().last(), Some(&Request::Select(None)));
    let expected_roots: Vec<KeyPath> = RegRoot::ALL.into_iter().map(KeyPath::root).collect();
    assert_eq!(h.lines(cx), expected_roots);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::ClassesRoot));
    assert_eq!(h.address(cx), "HKEY_CLASSES_ROOT");

    let asks = h.peek_asks();
    assert!(asks.contains(&Ask::Content(KeyPath::root(RegRoot::ClassesRoot))));
    assert!(asks.iter().any(|ask| matches!(ask, Ask::Arrows(keys) if keys.len() == 5)));
}

#[gpui_kit::test]
fn open_and_close_with_arrow_click_left_right_and_enter(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    // Click arrow on HKEY_LOCAL_MACHINE (line 2): opens without changing selection.
    let before_selected = h.selected(cx);
    h.click("reg-arrow-2", cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), before_selected);
    assert!(h.lines(cx).contains(&path(r"HKLM\SOFTWARE")));

    // Click arrow again closes it.
    h.click("reg-arrow-2", cx);
    assert!(!h.lines(cx).contains(&path(r"HKLM\SOFTWARE")));

    // Move to HKEY_LOCAL_MACHINE with Down twice, open with Right, enter first child, collapse with Left.
    cx.simulate_keystrokes("down down");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));

    cx.simulate_keystrokes("right");
    draw(cx);
    h.answer_all(cx);
    assert!(h.lines(cx).contains(&path(r"HKLM\SOFTWARE")));

    cx.simulate_keystrokes("right");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx).depth(), 1);

    // Left from a closed child moves back to its parent; Left again closes the parent.
    cx.simulate_keystrokes("left");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));
    cx.simulate_keystrokes("left");
    draw(cx);
    assert!(!h.lines(cx).contains(&path(r"HKLM\SOFTWARE")));

    // Enter toggles open and closed.
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);
    assert!(h.lines(cx).contains(&path(r"HKLM\SOFTWARE")));
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(!h.lines(cx).contains(&path(r"HKLM\SOFTWARE")));
}

#[gpui_kit::test]
fn enter_in_address_goes_to_key_with_short_names_and_tree_casing(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"hklm\software\example\sync");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    assert_eq!(h.selected(cx), path(r"HKLM\SOFTWARE\Example\Sync"));
    assert_eq!(h.address(cx), r"HKEY_LOCAL_MACHINE\SOFTWARE\Example\Sync");
    assert!(h.lines(cx).contains(&path(r"HKLM\SOFTWARE\Example\Sync")));

    // Kernel path form works too.
    cx.simulate_keystrokes("alt-d");
    draw(cx);
    cx.simulate_input(r"\REGISTRY\MACHINE\SOFTWARE\Strange");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), path(r"HKLM\SOFTWARE\Strange"));
}

#[gpui_kit::test]
fn wrong_address_shows_notice_and_keeps_selection(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);
    let before = h.selected(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input("not a registry path");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(h.selected(cx), before);
    assert!(h.status(cx).iter().any(|(msg, trouble)| *trouble && msg == words::NOT_A_KEY));

    // Existing prefix, missing leaf: stops at nearest existing key and says "There is no key …".
    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Example\NoSuchKey");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), path(r"HKLM\SOFTWARE\Example"));
    assert!(
        h.status(cx).iter().any(|(msg, trouble)| *trouble && msg.contains("There is no key")),
        "{:?}",
        h.status(cx)
    );
}

#[gpui_kit::test]
fn address_stops_at_denied_level(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SECURITY\Policy");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    assert_eq!(h.selected(cx), path(r"HKLM\SECURITY"));
    assert!(
        h.status(cx).iter().any(|(msg, trouble)| *trouble && msg.contains(words::DENIED)),
        "{:?}",
        h.status(cx)
    );
}

#[gpui_kit::test]
fn address_opens_key_inside_unlistable_parent(cx: &mut TestAppContext) {
    let mut inner = Invented::new();
    let child = path(r"HKLM\Sealed\Inside");
    inner.set_value(&child, "Token", Kind::SZ, utf16z("reachable"));
    let mut custom = UnlistableParent { inner, sealed: path(r"HKLM\Sealed") };

    let (h, cx) = Harness::open(Invented::new(), cx);
    h.show_registry(cx);
    h.answer_all_with(&mut custom, cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\Sealed\Inside");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all_with(&mut custom, cx);

    assert_eq!(h.selected(cx), child);
    assert!(h.reg.read_with(cx, |reg, _| reg.selected_unlisted));
    let has_token = h.reg.read_with(cx, |reg, cx| {
        reg.values.read(cx).delegate().rows().iter().any(|row| row.name_text == "Token")
    });
    assert!(has_token, "values of the reachable child must be shown even when the tree cannot list it");
}

#[gpui_kit::test]
fn address_finds_key_created_after_last_read(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    // Open HKLM\SOFTWARE\Example so its children are already cached in the tree.
    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Example");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);
    cx.simulate_keystrokes("right");
    draw(cx);
    h.answer_all(cx);

    // A new subkey is created afterwards without pressing F5.
    let fresh = path(r"HKLM\SOFTWARE\Example\Fresh");
    h.source.set_value(&fresh, "Hello", Kind::SZ, utf16z("world"));

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Example\Fresh");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    assert_eq!(h.selected(cx), fresh);
    assert!(h.lines(cx).contains(&fresh), "re-reading the open parent brings the new key into the tree");
    assert!(!h.reg.read_with(cx, |reg, _| reg.selected_unlisted));
}

#[gpui_kit::test]
fn escape_in_address_restores_path_and_returns_to_tree(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input("something half typed");
    assert_eq!(h.address(cx), "something half typed");

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(h.address(cx), "HKEY_CLASSES_ROOT");

    // Focus is back in the tree: Down moves to the second root.
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::CurrentUser));
}

#[gpui_kit::test]
fn thirty_thousand_keys_only_draw_and_ask_visible_lines(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    // Open HKCR then HKCR\Interface (30,000 children).
    cx.simulate_keystrokes("right");
    draw(cx);
    h.answer_all(cx);
    let iface = path(r"HKCR\Interface");
    let iface_ix = h.lines(cx).iter().position(|p| *p == iface).unwrap();
    h.reg.update_in(cx, |reg, window, cx| reg.select_tree_index(iface_ix, window, cx));
    draw(cx);
    h.answer_all(cx);
    h.take_asks();

    cx.simulate_keystrokes("right");
    draw(cx);
    // Answer Ask::Keys(Interface), then inspect how many items were drawn and how many arrows asked.
    let keys_ask = h.take_asks().into_iter().find(|ask| *ask == Ask::Keys(iface.clone())).unwrap();
    for answer in answer_from(&mut h.source, keys_ask) {
        h.push(answer, cx);
    }

    assert!(h.lines(cx).len() > 30_000);
    let drawn = cx.update(|window, _| window.find_all_by_role(Role::TreeItem).len());
    assert!(drawn > 0 && drawn < 100, "only visible rows should be drawn, got {drawn}");
    let arrow_asks: Vec<usize> = h
        .take_asks()
        .into_iter()
        .filter_map(|ask| match ask {
            Ask::Arrows(keys) => Some(keys.len()),
            _ => None,
        })
        .collect();
    assert!(!arrow_asks.is_empty());
    assert!(arrow_asks.iter().all(|&n| n < 100), "only visible arrows should be asked: {arrow_asks:?}");

    // Another draw without scrolling or changing the tree must not re-ask Ask::Arrows.
    draw(cx);
    assert!(h.take_asks().is_empty(), "arrows must not be asked on every frame");
}

#[gpui_kit::test]
fn late_content_answer_for_other_key_is_ignored(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    // Move to HKCU and do not answer yet, then move to HKLM.
    cx.simulate_keystrokes("down");
    draw(cx);
    let hkcu_ask = h
        .take_asks()
        .into_iter()
        .find(|ask| *ask == Ask::Content(KeyPath::root(RegRoot::CurrentUser)))
        .unwrap();

    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));

    // Deliver the late HKCU answer while HKLM is selected.
    for answer in answer_from(&mut h.source, hkcu_ask) {
        h.push(answer, cx);
    }
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));
    assert!(h.reg.read_with(cx, |reg, _| reg.loading_content), "late answer must be discarded");
}

#[gpui_kit::test]
fn denied_failed_and_link_keys_show_their_states(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    // Navigate to denied SECURITY.
    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SECURITY");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);
    let sec_state = h.reg.read_with(cx, |reg, _| {
        let ix = reg.tree.line_of(&path(r"HKLM\SECURITY")).unwrap();
        reg.tree.lines()[ix].state.inside.clone()
    });
    assert_eq!(sec_state, Inside::Denied);
    let err_shown = h.reg.read_with(cx, |reg, cx| reg.values.read(cx).delegate().error().map(str::to_owned));
    assert_eq!(err_shown.as_deref(), Some(words::DENIED));

    // Navigate to Perflib\009 (failed with error 1010).
    let perflib = path(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Perflib\009");
    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(&perflib.text());
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);
    let fail_err = h.reg.read_with(cx, |reg, cx| reg.values.read(cx).delegate().error().map(str::to_owned));
    assert!(fail_err.as_deref().is_some_and(|msg| msg.contains("1010")), "{fail_err:?}");

    // Navigate to symbolic link CurrentControlSet.
    let link_key = path(r"HKLM\SYSTEM\CurrentControlSet");
    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(&link_key.text());
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);
    let has_link = h.reg.read_with(cx, |reg, _| {
        let ix = reg.tree.line_of(&link_key).unwrap();
        let in_tree = reg.tree.lines()[ix].state.link.is_some();
        let in_details = reg.details.as_ref().is_some_and(|d| {
            d.fields.iter().any(|(k, v)| *k == words::FIELD_LINK && v.contains("ControlSet001"))
        });
        in_tree && in_details
    });
    assert!(has_link);
}

#[gpui_kit::test]
fn forbidden_hides_everything_and_leaving_and_returning_recovers(cx: &mut TestAppContext) {
    let mut source = Invented::example();
    source.forbid();
    let (mut h, cx) = Harness::open(source, cx);
    h.show_registry(cx);
    h.answer_all(cx);

    assert!(h.reg.read_with(cx, |reg, _| reg.forbidden));
    assert_eq!(h.status(cx), vec![(words::FORBIDDEN.to_owned(), true)]);
    assert!(cx.debug_bounds("reg-back").is_none(), "forbidden tab must show nothing else");

    // Shortcuts still work while forbidden: switch away and back after policy is lifted.
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    assert!(!h.window.read_with(cx, |main, _| main.registry_shown()));
    h.source = Invented::example();
    h.take_asks();

    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);
    assert!(!h.reg.read_with(cx, |reg, _| reg.forbidden));
    assert!(cx.debug_bounds("reg-back").is_some());
}

#[gpui_kit::test]
fn back_and_forward_navigate_history(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("down down");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));

    cx.simulate_keystrokes("alt-left");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::CurrentUser));

    cx.simulate_keystrokes("alt-right");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));

    // Extra mouse navigation buttons work too.
    let pos = point(px(200.), px(200.));
    cx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Back), Modifiers::default());
    cx.simulate_mouse_up(pos, MouseButton::Navigate(NavigationDirection::Back), Modifiers::default());
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::CurrentUser));

    cx.simulate_mouse_down(pos, MouseButton::Navigate(NavigationDirection::Forward), Modifiers::default());
    cx.simulate_mouse_up(pos, MouseButton::Navigate(NavigationDirection::Forward), Modifiers::default());
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));
}

#[gpui_kit::test]
fn ctrl_c_copies_key_from_tree_and_exact_whole_value_over_limit(cx: &mut TestAppContext) {
    let mut source = Invented::example();
    let sync = path(r"HKLM\SOFTWARE\Example\Sync");
    let long_text = "A".repeat(1500);
    source.set_value(&sync, "LongText", Kind::SZ, utf16z(&long_text));

    let (mut h, cx) = Harness::open(source, cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Example\Sync");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    // Ctrl+C in tree copies full key path.
    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    assert_eq!(h.clipboard(cx).as_deref(), Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Example\Sync"));

    // Select LongText (> 1,024 bytes, so not whole from Ask::Content) in the values table and press Ctrl+C.
    let row_ix = h
        .reg
        .read_with(cx, |reg, cx| reg.values.read(cx).delegate().row_of(&Name::from("LongText")).unwrap());
    h.reg.update_in(cx, |reg, window, cx| {
        reg.values.update(cx, |table, cx| {
            table.focus_handle(cx).focus(window, cx);
            table.set_selected_row(row_ix, cx);
        });
    });
    draw(cx);
    // Clear the automatic Ask::Value from selection to test waiting on Ask::Value during Ctrl+C.
    let _ = h.take_asks();

    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    assert!(
        h.peek_asks().contains(&Ask::Value(sync.clone(), Name::from("LongText"))),
        "Ctrl+C must ask for the whole value before copying"
    );
    h.answer_all(cx);
    assert_eq!(h.clipboard(cx).as_deref(), Some(format!("LongText, Text, {long_text}").as_str()));
}

#[gpui_kit::test]
fn selecting_another_value_cancels_pending_copy_with_notice(cx: &mut TestAppContext) {
    let mut source = Invented::example();
    let sync = path(r"HKLM\SOFTWARE\Example\Sync");
    source.set_value(&sync, "LongText", Kind::SZ, utf16z(&"B".repeat(1500)));

    let (mut h, cx) = Harness::open(source, cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Example\Sync");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    let (long_ix, other_ix) = h.reg.read_with(cx, |reg, cx| {
        let d = reg.values.read(cx).delegate();
        (d.row_of(&Name::from("LongText")).unwrap(), d.row_of(&Name::from("Interval")).unwrap())
    });
    h.reg.update_in(cx, |reg, window, cx| {
        reg.values.update(cx, |table, cx| {
            table.focus_handle(cx).focus(window, cx);
            table.set_selected_row(long_ix, cx);
        });
    });
    draw(cx);
    h.take_asks();

    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    assert!(h.reg.read_with(cx, |reg, _| reg.pending_copy.is_some()));

    // Select another value before Answer::Value arrives: copy is cancelled with a notice.
    h.reg.update(cx, |reg, cx| {
        reg.values.update(cx, |table, cx| table.set_selected_row(other_ix, cx));
    });
    draw(cx);
    assert!(h.reg.read_with(cx, |reg, _| reg.pending_copy.is_none()));
    assert!(h.status(cx).iter().any(|(msg, trouble)| *trouble && msg == words::COPY_INTERRUPTED));
}

#[gpui_kit::test]
fn f5_keeps_open_keys_handles_gone_and_discovers_added(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Example\Sync");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    // Delete Sync and add a sibling Added under Example, then press F5.
    let sync = path(r"HKLM\SOFTWARE\Example\Sync");
    let added = path(r"HKLM\SOFTWARE\Example\Added");
    h.source.remove(&sync);
    h.source.add_key(&added);

    cx.simulate_keystrokes("f5");
    draw(cx);
    h.answer_all(cx);

    assert_eq!(h.selected(cx), path(r"HKLM\SOFTWARE\Example"));
    assert!(h.lines(cx).contains(&added), "newly added sibling must appear after F5");
    assert!(!h.lines(cx).contains(&sync));
    assert!(h.status(cx).iter().any(|(msg, trouble)| *trouble && msg == words::KEY_GONE));
}

#[gpui_kit::test]
fn leaving_during_read_and_returning_reasks_and_clears_reading(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    // Start opening HKLM (Ask::Keys sent), then leave the tab before it answers.
    cx.simulate_keystrokes("down down right");
    draw(cx);
    assert!(h.reg.read_with(cx, |reg, _| reg.tree.is_reading(&KeyPath::root(RegRoot::LocalMachine))));
    h.take_asks();

    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    assert!(h.take_asks().contains(&Ask::Forget));

    // Returning must re-ask Ask::Keys for the key still marked reading, so it does not stay "Reading…".
    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    assert!(h.peek_asks().contains(&Ask::Keys(KeyPath::root(RegRoot::LocalMachine))));
    h.answer_all(cx);
    assert!(!h.reg.read_with(cx, |reg, _| reg.tree.is_reading(&KeyPath::root(RegRoot::LocalMachine))));
    assert!(h.lines(cx).contains(&path(r"HKLM\SOFTWARE")));
}

#[gpui_kit::test]
fn answers_arriving_after_leaving_do_not_fill_values_or_details(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    let initial_asks = h.take_asks();

    // Leave before any answer arrives, then deliver the in-flight Content answer.
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    for ask in initial_asks {
        for answer in answer_from(&mut h.source, ask) {
            h.push(answer, cx);
        }
    }

    let (has_content, has_details, rows) = h.reg.read_with(cx, |reg, cx| {
        (reg.content.is_some(), reg.details.is_some(), reg.values.read(cx).delegate().rows().len())
    });
    assert!(!has_content && !has_details && rows == 0);
}

#[gpui_kit::test]
fn typing_letters_in_tree_jumps_to_matching_key(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    // Expand HKLM so SECURITY, SOFTWARE, SYSTEM are visible.
    cx.simulate_keystrokes("down down right");
    draw(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("s y");
    draw(cx);
    assert_eq!(h.selected(cx), path(r"HKLM\SYSTEM"));
}

#[gpui_kit::test]
fn address_follows_tree_click_while_address_was_focused(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input("unfinished");
    assert_eq!(h.address(cx), "unfinished");

    // Click HKEY_LOCAL_MACHINE (row 2) while address has focus.
    h.click("reg-tree-row-2", cx);
    h.answer_all(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::LocalMachine));
    assert_eq!(h.address(cx), "HKEY_LOCAL_MACHINE");
}

#[gpui_kit::test]
fn tab_shortcuts_keep_keyboard_working_after_each_switch(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);

    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);
    assert!(h.window.read_with(cx, |main, _| main.registry_shown()));
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(h.selected(cx), KeyPath::root(RegRoot::CurrentUser));

    // Ctrl+Tab cycles from Registry back to Services, and arrows move in the table.
    cx.simulate_keystrokes("ctrl-tab");
    draw(cx);
    assert!(!h.window.read_with(cx, |main, _| main.registry_shown()));
    cx.simulate_keystrokes("down");
    draw(cx);
    let row = h.window.read_with(cx, |main, cx| main.table().read(cx).selected_row());
    assert!(row.is_some(), "arrows must work after returning from Registry");

    // Back to Registry via Ctrl+5, then leave via Ctrl+1: arrows still work in Services.
    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    cx.simulate_keystrokes("down");
    draw(cx);
    assert!(!h.window.read_with(cx, |main, _| main.registry_shown()));
    let next_row = h.window.read_with(cx, |main, cx| main.table().read(cx).selected_row());
    assert!(next_row.is_some());
}

#[gpui_kit::test]
fn value_with_hidden_characters_shows_deceiving_notice_and_truncates(cx: &mut TestAppContext) {
    let mut source = Invented::example();
    let strange = path(r"HKLM\SOFTWARE\Strange");
    let huge_text = format!("{}\u{202E}", "x".repeat(details::MAX_TEXT_CHARS + 50));
    source.set_value(&strange, "LongHidden", Kind::SZ, utf16z(&huge_text));

    let (mut h, cx) = Harness::open(source, cx);
    h.show_registry(cx);
    h.answer_all(cx);

    cx.simulate_keystrokes("ctrl-l");
    draw(cx);
    cx.simulate_input(r"HKLM\SOFTWARE\Strange");
    cx.simulate_keystrokes("enter");
    draw(cx);
    h.answer_all(cx);

    let row_ix = h
        .reg
        .read_with(cx, |reg, cx| reg.values.read(cx).delegate().row_of(&Name::from("LongHidden")).unwrap());
    h.reg.update(cx, |reg, cx| {
        reg.values.update(cx, |table, cx| table.set_selected_row(row_ix, cx));
    });
    draw(cx);
    h.answer_all(cx);

    let detail = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    assert_eq!(detail.title.as_ref(), "LongHidden");
    assert!(detail.fields.iter().all(|(name, _)| *name != "Name"), "heading must not repeat Name");
    assert_eq!(detail.notice.as_ref().map(|(m, _)| m.as_ref()), Some(words::DECEIVING_NOTICE));
    assert_eq!(detail.footnote.as_deref(), Some(words::TEXT_TRUNCATED));
}

#[gpui_kit::test]
fn tree_and_lines_expose_roles_and_labels_for_screen_reader(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);

    let (trees, items) =
        cx.update(|window, _| (window.find_all_by_role(Role::Tree), window.find_all_by_role(Role::TreeItem)));
    assert_eq!(trees.len(), 1);
    assert_eq!(trees[0].label(), Some(words::TREE));
    assert_eq!(items.len(), 5);
    assert_eq!(items[0].selected(), Some(true));
    assert!(items[0].label().is_some_and(|label| label.starts_with("HKEY_CLASSES_ROOT")));
    for item in &items {
        assert!(item.label().is_some_and(|label| !label.is_empty()));
    }
}

#[gpui_kit::test]
fn delete_and_f2_do_nothing_and_ask_nothing(cx: &mut TestAppContext) {
    let (mut h, cx) = Harness::open(Invented::example(), cx);
    h.show_registry(cx);
    h.answer_all(cx);
    h.take_asks();

    cx.simulate_keystrokes("delete f2");
    draw(cx);
    assert!(h.take_asks().is_empty());
    assert_eq!(h.lines(cx).len(), 5);
}
