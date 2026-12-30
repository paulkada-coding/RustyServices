// Not `super::*`: `gpui_kit::*` would collide with `#[test]`. Name every import explicitly.

use super::{
    Registry,
    permissions::{PermissionsDialog, SecurityState},
    words,
};
use crate::{
    link::Link,
    window::{self, MainWindow},
};
use gpui_kit::{
    AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, base::Root,
    component::WindowExt as _,
};
use rsvc_core::{
    demo::Demo,
    registry::{
        RegistrySource,
        demo::Invented,
        path::KeyPath,
        security::{Account, Descriptor, KEY_READ},
    },
    source::SourceError,
};
use rsvc_engine::registry::{Answer, Ask, LIST_VALUE_LIMIT};
use rsvc_platform::replacement::Replacement;
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn path(text: &str) -> KeyPath {
    KeyPath::parse(text).expect("valid test key path")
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

struct PermHarness {
    reg: Entity<Registry>,
    asks: Rc<RefCell<Vec<Ask>>>,
    answers: async_channel::Sender<Answer>,
    source: Invented,
}

impl PermHarness {
    fn open(source: Invented, cx: &mut TestAppContext) -> (Self, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            window::bind_keys(cx);
        });
        let (snapshots, snap_rx) = async_channel::unbounded();
        snapshots.try_send(Demo::new(4, 2, 1).snapshot()).unwrap();
        let (answers, ans_rx) = async_channel::unbounded();
        let (_, long_rx) = async_channel::unbounded();
        let asks = Rc::new(RefCell::new(Vec::new()));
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
        let reg = window_entity.unwrap().read_with(cx, |main, _| main.registry().clone());
        draw(cx);
        cx.simulate_keystrokes("ctrl-5");
        draw(cx);
        let mut h = Self { reg, asks, answers, source };
        h.answer_all(cx);
        (h, cx)
    }

    fn answer_all(&mut self, cx: &mut VisualTestContext) {
        for _ in 0..32 {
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

    fn open_permissions(&mut self, key: KeyPath, cx: &mut VisualTestContext) -> Entity<PermissionsDialog> {
        cx.update(|window, cx| self.reg.update(cx, |reg, cx| reg.open_permissions(key, window, cx)));
        draw(cx);
        self.answer_all(cx);
        self.reg
            .read_with(cx, |reg, _| reg.permissions.as_ref().and_then(gpui_kit::WeakEntity::upgrade))
            .expect("permissions dialog open")
    }

    fn click(&self, selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}")).center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }
}

#[gpui_kit::test]
fn permissions_dialog_shows_owner_entries_unknown_sid_and_effective_access(cx: &mut TestAppContext) {
    let (mut h, cx) = PermHarness::open(Invented::example(), cx);
    let sync = path(r"HKLM\SOFTWARE\Example\Sync");

    let dialog = h.open_permissions(sync.clone(), cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    dialog.read_with(cx, |dlg, _| match &dlg.state {
        SecurityState::Ready(desc) => {
            assert_eq!(desc.owner.as_ref().map(Account::display), Some(r"NT AUTHORITY\SYSTEM"));
            assert!(!desc.protected);
            assert_eq!(desc.entries.len(), 4);
            assert_eq!(desc.entries[3].account.display(), "S-1-5-21-1-2-3-999");
            assert!(!desc.entries[3].allow);
        }
        other => panic!("expected Ready, got {other:?}"),
    });
    assert!(cx.debug_bounds("reg-perm-row-0").is_some());
    assert!(cx.debug_bounds("reg-perm-row-3").is_some());

    // Query effective access for BUILTIN\Users and check the answer.
    cx.update(|window, cx| {
        dialog.update(cx, |dlg, cx| {
            dlg.account_input.update(cx, |input, cx| input.set_value(r"BUILTIN\Users", window, cx));
        });
    });
    draw(cx);
    h.click("reg-perm-check", cx);
    assert!(h.asks.borrow().contains(&Ask::Effective(sync, r"BUILTIN\Users".into())));
    h.answer_all(cx);

    dialog.read_with(cx, |dlg, _| {
        assert_eq!(dlg.effective_result, Some((r"BUILTIN\Users".into(), Ok(KEY_READ))));
    });
    assert!(cx.debug_bounds("reg-perm-eff-ok").is_some());
}

#[gpui_kit::test]
fn permissions_distinguishes_absent_dacl_empty_dacl_and_denied(cx: &mut TestAppContext) {
    let mut source = Invented::new();
    let absent = path(r"HKLM\SOFTWARE\NoDacl");
    let empty = path(r"HKLM\SOFTWARE\EmptyDacl");
    let denied = path(r"HKLM\SOFTWARE\Denied");
    source
        .security(&absent, Descriptor { no_list: true, protected: true, ..Descriptor::default() })
        .security(&empty, Descriptor { no_list: false, entries: Vec::new(), ..Descriptor::default() })
        .deny(&denied);

    let (mut h, cx) = PermHarness::open(source, cx);

    // Absent DACL ("no_list: true") -> "everyone can do everything" notice.
    let dlg = h.open_permissions(absent, cx);
    assert!(cx.debug_bounds("reg-perm-no-list").is_some());
    assert!(cx.debug_bounds("reg-perm-empty-list").is_none());
    assert!(matches!(dlg.read_with(cx, |d, _| d.state.clone()), SecurityState::Ready(d) if d.protected));
    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);

    // Empty DACL ("no_list: false, entries: []") -> "nobody has access" notice.
    let _ = h.open_permissions(empty, cx);
    assert!(cx.debug_bounds("reg-perm-empty-list").is_some());
    assert!(cx.debug_bounds("reg-perm-no-list").is_none());
    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);

    // Denied -> error notice, never an empty table.
    let dlg = h.open_permissions(denied, cx);
    assert_eq!(dlg.read_with(cx, |d, _| d.state.clone()), SecurityState::Error(SourceError::Denied));
    assert!(cx.debug_bounds("reg-perm-error").is_some());
    assert_eq!(words::PERM_AUDITING_NOTE, "Auditing is shown by Windows only with administrator rights.");
}

#[gpui_kit::test]
fn permissions_shows_unknown_entries_notice_and_no_owner_and_ignores_stale_effective(
    cx: &mut TestAppContext,
) {
    let mut source = Invented::new();
    let only_unknown = path(r"HKLM\SOFTWARE\OnlyUnknown");
    source
        .security(&only_unknown, Descriptor { owner: None, unknown_entries: 2, ..Descriptor::default() })
        .effective(&only_unknown, "First", Ok(KEY_READ))
        .effective(&only_unknown, "Second", Ok(0x000F_003F));

    let (mut h, cx) = PermHarness::open(source, cx);
    let dlg = h.open_permissions(only_unknown.clone(), cx);

    // Unknown entries with empty decoded list must show the unknown notice and NOT "nobody has access".
    assert!(cx.debug_bounds("reg-perm-unknown").is_some());
    assert!(cx.debug_bounds("reg-perm-empty-list").is_none());
    assert_eq!(words::perm_unknown_entries(2), "2 entries of a kind this app does not know are not shown.");
    assert_eq!(words::PERM_NO_OWNER, "No owner");

    // Ask Effective for "First", then ask for "Second" before "First" answers.
    cx.update(|window, cx| {
        dlg.update(cx, |d, cx| {
            d.account_input.update(cx, |input, cx| input.set_value("First", window, cx));
        });
    });
    draw(cx);
    h.click("reg-perm-check", cx);
    cx.update(|window, cx| {
        dlg.update(cx, |d, cx| {
            d.account_input.update(cx, |input, cx| input.set_value("Second", window, cx));
        });
    });
    draw(cx);
    h.click("reg-perm-check", cx);
    h.asks.borrow_mut().clear();

    // Deliver stale answer for "First": must be ignored while still waiting for "Second".
    h.answers.try_send(Answer::Effective(only_unknown.clone(), "First".into(), Ok(KEY_READ))).unwrap();
    draw(cx);
    dlg.read_with(cx, |d, _| {
        assert_eq!(d.effective_loading.as_deref(), Some("Second"));
        assert_eq!(d.effective_result, None);
    });

    // Deliver answer for "Second": accepted.
    h.answers.try_send(Answer::Effective(only_unknown.clone(), "Second".into(), Ok(0x000F_003F))).unwrap();
    draw(cx);
    dlg.read_with(cx, |d, _| {
        assert_eq!(d.effective_loading, None);
        assert_eq!(d.effective_result, Some(("Second".into(), Ok(0x000F_003F))));
    });

    // A second check of the same account ("Second") must still send a request and accept the new answer.
    h.click("reg-perm-check", cx);
    assert!(h.asks.borrow().contains(&Ask::Effective(only_unknown.clone(), "Second".into())));
    h.asks.borrow_mut().clear();
    h.answers.try_send(Answer::Effective(only_unknown, "Second".into(), Ok(KEY_READ))).unwrap();
    draw(cx);
    dlg.read_with(cx, |d, _| {
        assert_eq!(d.effective_loading, None);
        assert_eq!(d.effective_result, Some(("Second".into(), Ok(KEY_READ))));
    });
}
