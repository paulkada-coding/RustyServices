// Not `super::*`: `gpui_kit::*` would collide with `#[test]`. Name every import explicitly.

use super::{
    Registry, flush_on_quit,
    font::{FontChoice, FontDialog},
    window::{RegistryWindow, close_if_main_closed, set_main_window, track_window},
    words,
};
use crate::{
    link::{Link, RegistryLink, RememberedLink},
    window::{self, MainWindow},
};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Focusable as _, Modifiers, Pixels, SharedString,
    TestAppContext, VisualTestContext,
    base::Root,
    component::{WindowExt as _, table::TableDelegate as _},
    px,
};
use rsvc_core::{
    demo::Demo,
    model::{Loadable, Service, ServiceName, ServiceState, ServiceStatus, Snapshot, Task, TaskPath},
    registry::{
        RegistrySource,
        demo::Invented,
        path::{KeyPath, Name},
        remembered::{FORMAT_VERSION, MAX_FONT_SIZE, MIN_FONT_SIZE, Remembered},
        value::Kind,
    },
    row::EntryId,
    startup::{StartupEntry, StartupId, StartupPlace, StartupState},
};
use rsvc_engine::{
    registry::{Answer, Ask, LIST_VALUE_LIMIT},
    registry_remembered::{RememberedCommand, RememberedEvent},
};
use rsvc_platform::replacement::Replacement;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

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

struct ExtrasHarness {
    window: Entity<MainWindow>,
    reg: Entity<Registry>,
    asks: Rc<RefCell<Vec<Ask>>>,
    answers: async_channel::Sender<Answer>,
    rem_cmds: Rc<RefCell<Vec<RememberedCommand>>>,
    rem_events: async_channel::Sender<RememberedEvent>,
    source: Invented,
}

impl ExtrasHarness {
    fn open(snapshot: Snapshot, source: Invented, cx: &mut TestAppContext) -> (Self, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            window::bind_keys(cx);
        });
        let (snapshots, snap_rx) = async_channel::unbounded();
        snapshots.try_send(snapshot).unwrap();
        let (answers, ans_rx) = async_channel::unbounded();
        let (_, long_rx) = async_channel::unbounded();
        let (rem_events, rem_rx) = async_channel::unbounded();
        let asks = Rc::new(RefCell::new(Vec::new()));
        let rem_cmds = Rc::new(RefCell::new(Vec::new()));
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
            registry_remembered: Some(RememberedLink {
                events: rem_rx,
                send: {
                    let rem_cmds = rem_cmds.clone();
                    Rc::new(move |cmd| rem_cmds.borrow_mut().push(cmd))
                },
                flush: {
                    let rem_cmds = rem_cmds.clone();
                    Rc::new(move |state| {
                        rem_cmds.borrow_mut().push(RememberedCommand::Flush(state));
                        let (tx, rx) = std::sync::mpsc::channel();
                        let _ = tx.send(());
                        rx
                    })
                },
            }),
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
        (Self { window, reg, asks, answers, rem_cmds, rem_events, source }, cx)
    }

    fn take_asks(&self) -> Vec<Ask> {
        self.asks.borrow_mut().drain(..).collect()
    }

    fn take_rem_cmds(&self) -> Vec<RememberedCommand> {
        self.rem_cmds.borrow_mut().drain(..).collect()
    }

    fn push_rem(&self, event: RememberedEvent, cx: &mut VisualTestContext) {
        self.rem_events.try_send(event).unwrap();
        draw(cx);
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

    fn select_entry(&self, id: &EntryId, cx: &mut VisualTestContext) {
        let table = self.window.read_with(cx, |w, _| w.table().clone());
        let line = table
            .read_with(cx, |table, cx| {
                let d = table.delegate();
                (0..d.rows_count(cx)).find(|&ix| d.row(ix).is_some_and(|r| r.id == *id))
            })
            .unwrap_or_else(|| panic!("missing row for {id:?}"));
        table.update(cx, |table, cx| table.set_selected_row(line, cx));
        draw(cx);
    }

    fn click(&self, selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}")).center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }
}

#[gpui_kit::test]
fn remembered_loads_lazily_restores_state_flushes_on_leave_and_warns_once_on_write_error(
    cx: &mut TestAppContext,
) {
    let mut reg = Invented::new();
    let target = path(r"HKLM\SOFTWARE\Demo");
    let other = path(r"HKLM\SOFTWARE\Other");
    reg.set_value(&target, "KeyVal", Kind::SZ, utf16z("hello")).add_key(&other);

    let (mut h, cx) = ExtrasHarness::open(Demo::new(2, 1, 1).snapshot(), reg, cx);

    // Nothing is read from `registry.json` before the Registry tab is opened.
    assert!(h.take_rem_cmds().is_empty());

    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    assert_eq!(h.take_rem_cmds(), vec![RememberedCommand::Load]);
    h.answer_all(cx);

    let saved = Remembered {
        version: FORMAT_VERSION,
        key: Some(target.text()),
        columns: [Some(260.0), Some(150.0), Some(420.0)],
        tree_width: 340.0,
        font_family: Some("Consolas".into()),
        font_size: Some(16),
    };
    h.push_rem(RememberedEvent::Loaded(saved), cx);
    h.answer_all(cx);
    // Restored column widths must survive extra frames and a table width change.
    draw(cx);
    cx.update(|_, cx| {
        let values = h.reg.read(cx).values.clone();
        values.update(cx, |table, _| {
            assert!(!table.delegate_mut().set_table_width(px(1_500.)));
        });
    });
    draw(cx);

    assert_eq!(h.reg.read_with(cx, |r, _| r.selected.clone()), target);
    assert!(!h.reg.read_with(cx, |r, _| r.can_go_back()), "only the last key is restored, not Back history");
    let before = cx.update(|window, _| window.viewport_size());
    for width in [px(900.), before.width] {
        cx.simulate_resize(gpui_kit::size(width, before.height));
        draw(cx);
        draw(cx);
        assert_eq!(h.reg.read_with(cx, |r, _| r.current_tree_width()), 340.0, "in a window of {width:?}");
    }
    assert_eq!(
        h.reg.read_with(cx, |r, _| r.current_font().clone()),
        FontChoice { family: Some(SharedString::from("Consolas")), size: Some(16) }
    );
    assert_eq!(
        h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().remembered_widths()),
        [Some(260.0), Some(150.0), Some(420.0)]
    );
    assert_eq!(
        h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().effective_widths()),
        [260.0, 150.0, 420.0]
    );
    assert_eq!(
        h.reg.read_with(cx, |r, cx| {
            let table = r.values.read(cx);
            [table.col_width(0), table.col_width(1), table.col_width(2)]
        }),
        [Some(px(260.)), Some(px(150.)), Some(px(420.))]
    );

    // Selecting another key schedules a Save with the new key.
    h.take_rem_cmds();
    cx.update(|window, cx| {
        h.reg.update(cx, |r, cx| r.select_key(other.clone(), true, true, false, window, cx));
    });
    draw(cx);
    h.answer_all(cx);
    let cmds = h.take_rem_cmds();
    let other_text = other.text();
    assert!(cmds.iter().any(|cmd| {
        matches!(cmd, RememberedCommand::Save(saved) if saved.key.as_deref() == Some(other_text.as_str()))
    }));

    // Write failure is shown in the status bar once, not repeated.
    h.push_rem(RememberedEvent::WriteFailed("disk full".into()), cx);
    assert!(
        h.reg
            .read_with(cx, |r, cx| r.status(cx))
            .iter()
            .any(|(msg, trouble)| *trouble && msg == &words::remembered_write_failed("disk full"))
    );
    h.reg.update(cx, |r, _| r.notice = None);
    h.push_rem(RememberedEvent::WriteFailed("disk still full".into()), cx);
    assert!(h.reg.read_with(cx, |r, _| r.notice.is_none()), "write failure must be reported only once");

    // Leaving the tab flushes the remembered state immediately.
    h.take_rem_cmds();
    cx.simulate_keystrokes("ctrl-1");
    draw(cx);
    assert!(h.take_rem_cmds().iter().any(|c| matches!(c, RememberedCommand::Flush(Some(_)))));
}

#[gpui_kit::test]
fn remembered_missing_key_falls_back_to_nearest_ancestor(cx: &mut TestAppContext) {
    let mut reg = Invented::new();
    let parent = path(r"HKLM\SOFTWARE");
    reg.add_key(&parent);

    let (mut h, cx) = ExtrasHarness::open(Demo::new(1, 0, 1).snapshot(), reg, cx);
    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);

    let missing =
        Remembered { key: Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Deleted\Leaf".into()), ..Remembered::default() };
    h.push_rem(RememberedEvent::Loaded(missing), cx);
    h.answer_all(cx);

    assert_eq!(h.reg.read_with(cx, |r, _| r.selected.clone()), parent);
    assert!(h.reg.read_with(cx, |r, _| r.notice.is_none()));
}

#[gpui_kit::test]
fn user_navigation_before_remembered_loads_wins(cx: &mut TestAppContext) {
    let mut reg = Invented::new();
    let chosen = path(r"HKCU\Chosen");
    let old = path(r"HKLM\Old");
    reg.add_key(&chosen).add_key(&old);

    let (mut h, cx) = ExtrasHarness::open(Demo::new(1, 0, 1).snapshot(), reg, cx);
    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);

    // User submits an address while `registry.json` has not loaded yet.
    cx.update(|window, cx| {
        h.reg.update(cx, |r, cx| {
            r.address.update(cx, |input, cx| input.set_value(chosen.text(), window, cx));
            r.submit_address(window, cx);
        });
    });
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |r, _| r.selected.clone()), chosen);

    // Late `Loaded` arrives with `HKLM\Old` -> must NOT override `HKCU\Chosen`.
    let late = Remembered { key: Some(old.text()), ..Remembered::default() };
    h.push_rem(RememberedEvent::Loaded(late), cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |r, _| r.selected.clone()), chosen);
}

#[gpui_kit::test]
fn font_dialog_virtualizes_searches_applies_size_and_resets_to_default(cx: &mut TestAppContext) {
    let mut reg = Invented::new();
    reg.set_value(&path(r"HKCR"), "Sample", Kind::SZ, utf16z("abc"));
    let (mut h, cx) = ExtrasHarness::open(Demo::new(1, 0, 1).snapshot(), reg, cx);

    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);
    h.push_rem(RememberedEvent::Loaded(Remembered::default()), cx);
    h.take_rem_cmds();

    let fonts: Vec<SharedString> = (0..1_500).map(|i| SharedString::from(format!("Font {i:04}"))).collect();
    let reg_weak = h.reg.downgrade();
    let dialog = cx.update(|window, cx| {
        FontDialog::open_with_fonts(
            FontChoice::default(),
            fonts,
            Rc::new(move |choice, _, cx| {
                reg_weak.update(cx, |r, cx| r.apply_font(choice, true, cx)).ok();
            }),
            window,
            cx,
        )
    });
    draw(cx);

    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        cx.update(|window, cx| dialog.read(cx).search_input().focus_handle(cx).is_focused(window)),
        "font search box must receive focus when the dialog opens"
    );
    assert!(cx.debug_bounds("reg-font-row-0").is_some());
    assert!(cx.debug_bounds("reg-font-row-1000").is_none(), "font list must be virtualized");
    assert!(cx.debug_bounds("reg-font-preview").is_some());

    // Typing into the focused search box narrows the list to one font; pick it and size 18, then apply.
    cx.simulate_input("0999");
    draw(cx);
    assert_eq!(dialog.read_with(cx, |d, _| d.filtered_len()), 1);
    h.click("reg-font-row-0", cx);
    h.click("reg-font-size-18", cx);
    h.click("reg-font-apply", cx);

    let applied = h.reg.read_with(cx, |r, _| r.current_font().clone());
    assert_eq!(applied, FontChoice { family: Some(SharedString::from("Font 0999")), size: Some(18) });
    assert!(applied.tree_row_height() > FontChoice::default().tree_row_height());
    assert!(applied.table_row_height() > FontChoice::default().table_row_height());
    assert!(applied.bytes_row_height() > FontChoice::default().bytes_row_height());
    assert!(h.take_rem_cmds().iter().any(|c| matches!(
        c,
        RememberedCommand::Save(s) if s.font_family.as_deref() == Some("Font 0999") && s.font_size == Some(18)
    )));

    // Re-open and click Default -> restores default font and persists reset.
    let reg_weak = h.reg.downgrade();
    cx.update(|window, cx| {
        FontDialog::open_with_fonts(
            applied,
            vec![SharedString::from("Font 0999")],
            Rc::new(move |choice, _, cx| {
                reg_weak.update(cx, |r, cx| r.apply_font(choice, true, cx)).ok();
            }),
            window,
            cx,
        );
    });
    draw(cx);
    h.click("reg-font-default", cx);
    assert_eq!(h.reg.read_with(cx, |r, _| r.current_font().clone()), FontChoice::default());
    assert!(h.take_rem_cmds().iter().any(|c| matches!(
        c,
        RememberedCommand::Save(s) if s.font_family.is_none() && s.font_size.is_none()
    )));
}

#[gpui_kit::test]
fn show_in_registry_works_for_services_and_registry_startup_but_not_tasks_folders_or_packages(
    cx: &mut TestAppContext,
) {
    let svc_name = ServiceName("DemoSvc".into());
    let service = Arc::new(Service {
        status: ServiceStatus {
            name: svc_name.clone(),
            display_name: "Demo Service".into(),
            state: ServiceState::Running,
            pid: None,
            failure: None,
            accepts_stop: true,
            is_user_copy: false,
        },
        config: Loadable::Pending,
        provenance: Loadable::Pending,
    });
    let task_path = TaskPath(r"\DemoTask".into());
    let task = Arc::new(Task {
        path: task_path.clone(),
        status: Loadable::Pending,
        definition: Loadable::Pending,
        provenance: Loadable::Pending,
    });
    let make_startup = |place, name: &str| {
        Arc::new(StartupEntry {
            id: StartupId { place, name: name.into() },
            title: name.into(),
            runs: Loadable::Ready(r"C:\app.exe".into()),
            state: Loadable::Ready(StartupState::On),
            provenance: Loadable::Pending,
        })
    };
    let startup_reg32 = make_startup(StartupPlace::PcRun32, "LegacyApp");
    let startup_folder = make_startup(StartupPlace::UserFolder, "FolderApp");
    let startup_pkg = make_startup(StartupPlace::Package, r"Pkg_1\Start");

    let snapshot = Snapshot {
        services: vec![service],
        tasks: vec![task],
        startup: vec![startup_reg32.clone(), startup_folder.clone(), startup_pkg.clone()],
        ..Default::default()
    };

    let svc_key = path(r"HKLM\SYSTEM\CurrentControlSet\Services\DemoSvc");
    let run32_key = path(r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run");
    let mut reg = Invented::new();
    reg.set_value(&svc_key, "ImagePath", Kind::SZ, utf16z(r"C:\svc.exe"))
        .set_value(&run32_key, "LegacyApp", Kind::SZ, utf16z(r"C:\legacy.exe"))
        .set_value(&run32_key, "OtherApp", Kind::SZ, utf16z(r"C:\other.exe"));

    let (mut h, cx) = ExtrasHarness::open(snapshot, reg, cx);

    // Service -> button is shown and jumps straight to HKLM\SYSTEM\CurrentControlSet\Services\DemoSvc.
    h.select_entry(&EntryId::Service(svc_name), cx);
    assert!(cx.debug_bounds("show-in-registry").is_some());
    h.click("show-in-registry", cx);
    h.answer_all(cx);
    assert!(h.window.read_with(cx, |w, _| w.registry_shown()));
    assert_eq!(h.reg.read_with(cx, |r, _| r.selected.clone()), svc_key);

    // Task -> no button.
    cx.simulate_keystrokes("ctrl-2");
    draw(cx);
    h.select_entry(&EntryId::Task(task_path), cx);
    assert!(cx.debug_bounds("show-in-registry").is_none());

    // Startup folder & packaged app -> the button is there, and does nothing.
    cx.simulate_keystrokes("ctrl-3");
    draw(cx);
    for not_there in [&startup_folder, &startup_pkg] {
        h.select_entry(&EntryId::Startup(not_there.id.clone()), cx);
        h.click("show-in-registry", cx);
        assert!(!h.window.read_with(cx, |w, _| w.registry_shown()));
    }

    // 32-bit registry startup app -> button jumps to WOW6432Node\...\Run and selects its value.
    h.select_entry(&EntryId::Startup(startup_reg32.id.clone()), cx);
    assert!(cx.debug_bounds("show-in-registry").is_some());
    h.click("show-in-registry", cx);
    h.answer_all(cx);
    assert!(h.window.read_with(cx, |w, _| w.registry_shown()));
    assert_eq!(h.reg.read_with(cx, |r, _| r.selected.clone()), run32_key);
    assert_eq!(h.reg.read_with(cx, |r, _| r.selected_value.clone()), Some(Name::from("LegacyApp")));
}

#[gpui_kit::test]
fn second_window_starts_at_key_handles_f5_does_not_persist_and_closes_with_main(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        window::bind_keys(cx);
    });

    // Main window tracked as the primary window, with remembered flush tracking.
    let main_flushed = Rc::new(RefCell::new(Vec::new()));
    let (rem_events_tx, rem_events_rx) = async_channel::unbounded();
    let mut main_any: Option<AnyWindowHandle> = None;
    let (_, main_cx) = cx.add_window_view(|window, cx| {
        let handle = window.window_handle();
        main_any = Some(handle);
        set_main_window(handle, cx);
        let (snaps, snap_rx) = async_channel::unbounded();
        snaps.try_send(Demo::new(1, 0, 1).snapshot()).unwrap();
        let (_, ans_rx) = async_channel::unbounded();
        let (_, long_rx) = async_channel::unbounded();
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
            ask_registry: Rc::new(|_| {}),
            registry_long_answers: long_rx,
            ask_registry_long: Rc::new(|_| {}),
            registry_remembered: Some(RememberedLink {
                events: rem_events_rx,
                send: Rc::new(|_| {}),
                flush: {
                    let main_flushed = main_flushed.clone();
                    Rc::new(move |state| {
                        main_flushed.borrow_mut().push(state);
                        let (tx, rx) = std::sync::mpsc::channel();
                        let _ = tx.send(());
                        rx
                    })
                },
            }),
            new_registry: None,
            can_change: true,
            replace: Arc::new(|_| Ok(Replacement::Off)),
            updates: None,
            is_new: false,
        };
        let main = cx.new(|cx| MainWindow::new(link, window, cx));
        Root::new(main, window, cx)
    });
    draw(main_cx);
    main_cx.simulate_keystrokes("ctrl-5");
    draw(main_cx);
    rem_events_tx.try_send(RememberedEvent::Loaded(Remembered::default())).unwrap();
    draw(main_cx);

    // Secondary Registry window opened at `HKLM\SOFTWARE\Second`, with drop-tracking worker guard.
    struct DropCounter(Arc<AtomicUsize>);
    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let dropped = Arc::new(AtomicUsize::new(0));
    let asks = Rc::new(RefCell::new(Vec::new()));
    let (answers_tx, answers_rx) = async_channel::unbounded();
    let (_, long_rx) = async_channel::unbounded();
    let guard = DropCounter(Arc::clone(&dropped));
    let link = RegistryLink {
        answers: answers_rx,
        ask: {
            let asks = asks.clone();
            Rc::new(move |ask| {
                let _keep_alive = &guard;
                asks.borrow_mut().push(ask);
            })
        },
        long_answers: long_rx,
        ask_long: Rc::new(|_| {}),
    };
    let make_link = Rc::new(|| {
        let (_, answers) = async_channel::unbounded();
        let (_, long_answers) = async_channel::unbounded();
        RegistryLink { answers, ask: Rc::new(|_| {}), long_answers, ask_long: Rc::new(|_| {}) }
    });
    let editor_clicks = Arc::new(AtomicUsize::new(0));
    let open_editor = {
        let editor_clicks = Arc::clone(&editor_clicks);
        Rc::new(move |_: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
            editor_clicks.fetch_add(1, Ordering::SeqCst);
        })
    };

    let target = path(r"HKLM\SOFTWARE\Second");
    let mut source = Invented::new();
    source.set_value(&target, "Flag", Kind::DWORD, 1u32.to_le_bytes());

    let mut second_any: Option<AnyWindowHandle> = None;
    let mut reg_win_entity = None;
    let (_, second_cx) = cx.add_window_view(|window, cx| {
        let handle = window.window_handle();
        second_any = Some(handle);
        track_window(handle, cx);
        let view = cx.new(|cx| {
            RegistryWindow::new(
                target.clone(),
                FontChoice { family: None, size: Some(15) },
                link,
                make_link,
                open_editor,
                window,
                cx,
            )
        });
        reg_win_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let reg_win = reg_win_entity.unwrap();
    let second_reg = reg_win.read_with(second_cx, |w, _| w.registry().clone());
    draw(second_cx);

    for _ in 0..32 {
        let batch: Vec<Ask> = asks.borrow_mut().drain(..).collect();
        if batch.is_empty() {
            break;
        }
        for ask in batch {
            for ans in answer_from(&mut source, ask) {
                answers_tx.try_send(ans).unwrap();
            }
        }
        draw(second_cx);
    }

    assert_eq!(second_reg.read_with(second_cx, |r, _| r.selected.clone()), target);
    assert!(
        second_reg.read_with(second_cx, |r, _| r.remembered_send.is_none()),
        "secondary windows must never write registry.json"
    );

    // F5 works inside the secondary window.
    asks.borrow_mut().clear();
    second_cx.simulate_keystrokes("f5");
    draw(second_cx);
    assert!(asks.borrow().iter().any(|ask| matches!(ask, Ask::Content(k) if *k == target)));

    // Open Registry Editor callback works inside the secondary window.
    second_cx.update(|window, cx| {
        if let Some(cb) = second_reg.read(cx).open_editor.clone() {
            cb(window, cx);
        }
    });
    assert_eq!(editor_clicks.load(Ordering::SeqCst), 1);

    // Drop strong handles held by the test, close the main window -> flushes remembered state on release,
    // closes the secondary window, drops its workers, and `flush_on_quit` completes cleanly.
    drop(second_reg);
    drop(reg_win);
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    let main_any = main_any.unwrap();
    let second_any = second_any.unwrap();
    cx.update(|cx| {
        let _ = main_any.update(cx, |_, window, _| window.remove_window());
        close_if_main_closed(cx);
    });
    cx.run_until_parked();
    let quit_task = cx.update(flush_on_quit);
    cx.run_until_parked();
    drop(quit_task);
    assert!(!main_flushed.borrow().is_empty(), "closing the main window must flush remembered state");
    assert!(!cx.update(|cx| cx.windows().contains(&second_any)));
    assert_eq!(dropped.load(Ordering::SeqCst), 1, "closing a secondary window must drop its workers");
}

#[gpui_kit::test]
fn column_widths_save_only_dragged_columns_none_data_fills_and_resize_saves_nothing(cx: &mut TestAppContext) {
    let reg = Invented::new();
    let (mut h, cx) = ExtrasHarness::open(Demo::new(1, 0, 1).snapshot(), reg, cx);
    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);

    // Restoring `[Some(250), None, None]` keeps Name at 250 and lets Data auto-fill the table width.
    let restored = Remembered { columns: [Some(250.0), None, None], ..Remembered::default() };
    h.push_rem(RememberedEvent::Loaded(restored), cx);
    draw(cx);

    let initial_data = h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().effective_widths()[2]);
    assert!(initial_data > 360.0, "auto-filled Data column should stretch, got {initial_data}");
    assert_eq!(
        h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().remembered_widths()),
        [Some(250.0), None, None]
    );

    // Changing the table width re-fits Data (both growing and shrinking back on draw) without saving.
    h.take_rem_cmds();
    let wider_data = cx.update(|_, cx| {
        let values = h.reg.read(cx).values.clone();
        values.update(cx, |table, cx| {
            assert!(table.delegate_mut().set_table_width(px(2_000.)));
            super::values::refresh(table, cx);
            table.delegate().effective_widths()[2]
        })
    });
    assert!(
        wider_data > initial_data,
        "Data column should fill the wider table ({wider_data} > {initial_data})"
    );
    draw(cx);
    assert!(h.take_rem_cmds().is_empty(), "window/table resize must not save");
    assert_eq!(
        h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().remembered_widths()),
        [Some(250.0), None, None]
    );

    // Dragging only Name updates Name to Some(310) while Data stays None and re-fits.
    let before = h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().effective_widths());
    cx.update(|_, cx| {
        let values = h.reg.read(cx).values.clone();
        h.reg.update(cx, |r, cx| {
            r.on_values_event(
                values,
                &gpui_kit::component::table::TableEvent::ColumnWidthsChanged(vec![
                    px(310.),
                    px(before[1]),
                    px(before[2]),
                ]),
                cx,
            );
        });
    });
    draw(cx);

    let after = h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().effective_widths());
    assert!(after[2] < before[2], "Data column should shrink to keep filling after Name widened");
    assert_eq!(
        h.reg.read_with(cx, |r, cx| r.values.read(cx).delegate().remembered_widths()),
        [Some(310.0), None, None]
    );
    let saved_cmds = h.take_rem_cmds();
    assert!(
        saved_cmds.iter().any(|cmd| {
            matches!(cmd, RememberedCommand::Save(s) if s.columns == [Some(310.0), None, None])
        })
    );
}

#[test]
fn rows_are_never_lower_than_the_line_at_every_size() {
    let sizes = (MIN_FONT_SIZE..=MAX_FONT_SIZE).map(Some).chain([None]);
    for size in sizes {
        let font = FontChoice { family: None, size };
        assert!(font.tree_row_height() >= font.line_height(), "tree, {size:?}");
        // Cell top padding (4 px once the large preset's extra is taken back), line, row border.
        assert!(font.table_row_height() >= font.line_height() + px(5.), "table, {size:?}");
        assert!(font.bytes_row_height() >= font.bytes_line_height(), "bytes, {size:?}");
        assert!(font.label_line_height() >= font.bytes_line_height(), "labels, {size:?}");
    }
    let default = FontChoice::default();
    assert_eq!(default.tree_row_height(), px(32.));
    assert_eq!(default.table_row_height(), px(28.));
    assert_eq!(default.bytes_row_height(), px(20.));
    assert_eq!(default.label_line_height(), px(21.));
}

fn bounds_of(selector: String, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let selector: &'static str = Box::leak(selector.into_boxed_str());
    cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}"))
}

fn assert_inside(inner: String, outer: String, cx: &mut VisualTestContext) {
    let what = format!("{inner} in {outer}");
    let inner = bounds_of(inner, cx);
    let outer = bounds_of(outer, cx);
    assert!(
        inner.top() >= outer.top() && inner.bottom() <= outer.bottom(),
        "{what}: {inner:?} is not within {outer:?}"
    );
}

#[gpui_kit::test]
fn a_change_of_font_keeps_the_selection_in_view_and_the_letters_whole(cx: &mut TestAppContext) {
    let mut reg = Invented::new();
    for i in 0..200 {
        reg.add_key(&path(&format!(r"HKLM\SOFTWARE\K{i:03}")));
    }
    let target = path(r"HKLM\SOFTWARE\K150");
    for i in 0..100 {
        reg.set_value(&target, format!("V{i:03}").as_str(), Kind::SZ, utf16z("gpqy"));
    }

    let (mut h, cx) = ExtrasHarness::open(Demo::new(1, 0, 1).snapshot(), reg, cx);
    cx.simulate_keystrokes("ctrl-5");
    draw(cx);
    h.answer_all(cx);
    cx.update(|window, cx| {
        h.reg.update(cx, |r, cx| {
            r.address.update(cx, |input, cx| input.set_value(target.text(), window, cx));
            r.submit_address(window, cx);
        });
    });
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |r, _| r.selected.clone()), target);
    h.reg.update(cx, |r, cx| r.select_value_by_name(&Name::from("V060"), cx));
    draw(cx);
    h.answer_all(cx);

    let line = h.reg.read_with(cx, |r, _| r.tree.line_of(&target)).expect("selected key is listed");
    let row = h
        .reg
        .read_with(cx, |r, cx| r.values.read(cx).delegate().row_of(&Name::from("V060")))
        .expect("selected value is listed");

    for size in [Some(MAX_FONT_SIZE), Some(17), Some(16), Some(MIN_FONT_SIZE), Some(MAX_FONT_SIZE), None] {
        h.reg.update(cx, |r, cx| r.apply_font(FontChoice { family: None, size }, false, cx));
        draw(cx);
        draw(cx);
        assert_inside(format!("reg-tree-row-{line}"), "reg-tree-box".into(), cx);
        assert_inside(format!("reg-val-row-{row}"), "reg-values-box".into(), cx);
        assert_inside(format!("reg-tree-name-{line}"), format!("reg-tree-row-{line}"), cx);
        assert_inside(format!("reg-val-text-{row}-0"), format!("reg-val-row-{row}"), cx);
    }
}
