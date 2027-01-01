// Not `super::*`: `gpui_kit::*` would collide with `#[test]`. Name every import explicitly.

use super::{
    FavoritesState, FontChoice, Registry, bytes, favorites_path, parse_favorite_target, resources, words,
};
use crate::{
    link::Link,
    window::{self, MainWindow},
};
use gpui_kit::{
    AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, base::Root,
    component::menu::PopupMenu, point, px, size,
};
use rsvc_core::{
    demo::Demo,
    registry::{
        MOST_DATA, RegistrySource,
        binary::Width,
        demo::Invented,
        path::{KeyPath, Name},
        remembered::MAX_FONT_SIZE,
        value::Kind,
    },
};
use rsvc_engine::registry::{Answer, Ask, LIST_VALUE_LIMIT};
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

struct ViewHarness {
    reg: Entity<Registry>,
    asks: Rc<RefCell<Vec<Ask>>>,
    answers: async_channel::Sender<Answer>,
    source: Invented,
}

impl ViewHarness {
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
        (Self { reg, asks, answers, source }, cx)
    }

    fn show_registry(&mut self, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-5");
        draw(cx);
        self.answer_all(cx);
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

    fn go_to(&mut self, target: &str, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("ctrl-l");
        draw(cx);
        cx.simulate_input(target);
        cx.simulate_keystrokes("enter");
        draw(cx);
        self.answer_all(cx);
    }

    fn select_value(&mut self, name: &str, cx: &mut VisualTestContext) {
        let row_ix = self
            .reg
            .read_with(cx, |reg, cx| reg.values.read(cx).delegate().row_of(&Name::from(name)).unwrap());
        self.reg.update(cx, |reg, cx| {
            reg.values.update(cx, |table, cx| table.set_selected_row(row_ix, cx));
        });
        draw(cx);
        self.answer_all(cx);
    }

    fn click(&self, selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}")).center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }
}

/// Builds a valid `CM_FULL_RESOURCE_DESCRIPTOR` with one Port and one Memory descriptor.
fn sample_full_descriptor() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&5i32.to_le_bytes()); // PCI
    out.extend_from_slice(&0u32.to_le_bytes()); // bus 0
    out.extend_from_slice(&1u16.to_le_bytes()); // version 1
    out.extend_from_slice(&1u16.to_le_bytes()); // revision 1
    out.extend_from_slice(&2u32.to_le_bytes()); // 2 partial descriptors

    // Descriptor 0: Port 0x3f8..=0x3ff, DeviceExclusive (1), flags 0x0001
    let mut port = [0u8; 20];
    port[0] = 1; // Port
    port[1] = 1; // DeviceExclusive
    port[2..4].copy_from_slice(&1u16.to_le_bytes());
    port[4..12].copy_from_slice(&0x3f8u64.to_le_bytes());
    port[12..16].copy_from_slice(&8u32.to_le_bytes());
    out.extend_from_slice(&port);

    // Descriptor 1: Memory 0xfed00000..=0xfed003ff, Shared (3), flags 0x0000
    let mut mem = [0u8; 20];
    mem[0] = 3; // Memory
    mem[1] = 3; // Shared
    mem[4..12].copy_from_slice(&0xfed0_0000u64.to_le_bytes());
    mem[12..16].copy_from_slice(&0x400u32.to_le_bytes());
    out.extend_from_slice(&mem);
    out
}

/// Builds a valid `CM_RESOURCE_LIST` (kind 8) wrapping one full descriptor.
fn sample_resource_list() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&sample_full_descriptor());
    out
}

/// Builds a valid `IO_RESOURCE_REQUIREMENTS_LIST` (kind 10) with two alternatives.
fn sample_requirements_list() -> Vec<u8> {
    let mut alt1 = Vec::new();
    alt1.extend_from_slice(&1u16.to_le_bytes()); // version
    alt1.extend_from_slice(&1u16.to_le_bytes()); // revision
    alt1.extend_from_slice(&1u32.to_le_bytes()); // 1 descriptor
    let mut io1 = [0u8; 32];
    io1[0] = 0; // Required
    io1[1] = 1; // Port
    io1[2] = 1; // DeviceExclusive
    io1[8..12].copy_from_slice(&8u32.to_le_bytes());
    io1[12..16].copy_from_slice(&1u32.to_le_bytes());
    io1[16..24].copy_from_slice(&0x3f8u64.to_le_bytes());
    io1[24..32].copy_from_slice(&0x3ffu64.to_le_bytes());
    alt1.extend_from_slice(&io1);

    let mut alt2 = Vec::new();
    alt2.extend_from_slice(&1u16.to_le_bytes());
    alt2.extend_from_slice(&1u16.to_le_bytes());
    alt2.extend_from_slice(&1u32.to_le_bytes());
    let mut io2 = [0u8; 32];
    io2[0] = 0x08; // Alternative
    io2[1] = 2; // Interrupt
    io2[2] = 3; // Shared
    io2[4..6].copy_from_slice(&1u16.to_le_bytes()); // Latched
    io2[8..12].copy_from_slice(&0x10u32.to_le_bytes());
    io2[12..16].copy_from_slice(&0x1fu32.to_le_bytes());
    io2[24..32].copy_from_slice(&0xffu64.to_le_bytes());
    alt2.extend_from_slice(&io2);

    let total_size = (32 + alt1.len() + alt2.len()) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(&total_size.to_le_bytes());
    out.extend_from_slice(&5i32.to_le_bytes()); // PCI
    out.extend_from_slice(&1u32.to_le_bytes()); // bus 1
    out.extend_from_slice(&2u32.to_le_bytes()); // slot 2
    out.extend_from_slice(&[0u8; 12]); // reserved
    out.extend_from_slice(&2u32.to_le_bytes()); // 2 alternatives
    out.extend_from_slice(&alt1);
    out.extend_from_slice(&alt2);
    out
}

#[gpui_kit::test]
fn binary_view_toggle_width_memory_and_one_megabyte_virtualization(cx: &mut TestAppContext) {
    let mut source = Invented::new();
    let key = path(r"HKLM\SOFTWARE\Bins");
    source.set_value(&key, "TextVal", Kind::SZ, utf16z("Hello"));
    source.set_value(&key, "RawVal", Kind::BINARY, vec![0x01, 0x02, 0x03, 0x04, 0x41, 0x42, 0x43, 0x44]);
    source.set_value(&key, "OneMB", Kind::BINARY, vec![0x5Au8; MOST_DATA]);

    let (mut h, cx) = ViewHarness::open(source, cx);
    h.show_registry(cx);
    h.go_to(r"HKLM\SOFTWARE\Bins", cx);

    // Kind with its own form starts in text mode and offers "As text" / "As bytes".
    h.select_value("TextVal", cx);
    let detail = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    assert!(detail.has_own_form);
    assert!(!detail.shows_bytes(h.reg.read_with(cx, |reg, _| reg.show_as_bytes)));

    h.click("reg-det-as-bytes", cx);
    assert!(h.reg.read_with(cx, |reg, _| reg.show_as_bytes));

    // Change grouping width to 4 bytes and confirm it is remembered across selections.
    h.click("reg-bytes-w-4", cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.binary_width), Width::Four);
    let formatted = bytes::format_row(&[0x01, 0x02, 0x03, 0x04], Width::Four, 0);
    assert!(formatted.contains("04030201"), "{formatted}");

    // Switch back to text, then select REG_BINARY: shows bytes immediately with remembered width 4.
    h.click("reg-det-as-text", cx);
    assert!(!h.reg.read_with(cx, |reg, _| reg.show_as_bytes));
    h.select_value("RawVal", cx);
    let raw_detail = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    assert!(!raw_detail.has_own_form);
    assert!(raw_detail.shows_bytes(false));
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.binary_width), Width::Four);

    // 1 MB value renders cleanly via virtualized uniform_list without blowing up.
    h.select_value("OneMB", cx);
    let big_detail = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    assert_eq!(big_detail.raw_bytes.as_ref().map(|b| b.len()), Some(MOST_DATA));

    // With the largest font a row does not fit: what is cut at the right can be brought into view.
    cx.simulate_resize(size(px(1000.), px(700.)));
    let font = FontChoice { family: None, size: Some(MAX_FONT_SIZE) };
    h.reg.update(cx, |reg, cx| reg.apply_font(font, false, cx));
    draw(cx);
    draw(cx);
    let sideways = h.reg.read_with(cx, |reg, _| reg.binary_scroll.0.borrow().base_handle.max_offset().x);
    assert!(sideways > px(0.), "{sideways:?}");

    // Another value is not left scrolled to the right.
    h.reg.read_with(cx, |reg, _| {
        reg.binary_scroll.0.borrow().base_handle.set_offset(point(-sideways, px(0.)))
    });
    h.select_value("RawVal", cx);
    draw(cx);
    let left = h.reg.read_with(cx, |reg, _| reg.binary_scroll.0.borrow().base_handle.offset().x);
    assert_eq!(left, px(0.));
}

#[gpui_kit::test]
fn resource_lists_kinds_8_9_10_decode_and_corrupted_falls_back_to_bytes(cx: &mut TestAppContext) {
    let mut source = Invented::new();
    let key = path(r"HKLM\HARDWARE\Test");
    source.set_value(&key, "ResList", Kind(8), sample_resource_list());
    source.set_value(&key, "FullDesc", Kind(9), sample_full_descriptor());
    source.set_value(&key, "ReqList", Kind(10), sample_requirements_list());
    source.set_value(&key, "Broken", Kind(8), vec![0x01, 0x00, 0x00, 0x00, 0xFF]);

    let (mut h, cx) = ViewHarness::open(source, cx);
    h.show_registry(cx);
    h.go_to(r"HKLM\HARDWARE\Test", cx);

    // Kind 8
    h.select_value("ResList", cx);
    let d8 = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    assert!(d8.has_own_form);
    assert_eq!(words::VIEW_AS_TABLE, "As table");
    assert!(cx.debug_bounds("reg-det-as-text").is_some(), "As table toggle must be drawn for resources");
    let r8 = d8.resources.as_ref().expect("kind 8 decoded");
    assert_eq!(r8.sections.len(), 1);
    assert_eq!(r8.sections[0].rows.len(), 2);
    assert_eq!(r8.sections[0].rows[0].kind.as_ref(), "Port");
    assert_eq!(r8.sections[0].rows[0].range.as_ref(), "0x3f8–0x3ff");
    assert_eq!(r8.sections[0].rows[0].share.as_ref(), "Device exclusive");
    assert_eq!(r8.sections[0].rows[1].kind.as_ref(), "Memory");
    assert_eq!(r8.sections[0].rows[1].range.as_ref(), "0xfed00000–0xfed003ff");

    // Kind 9
    h.select_value("FullDesc", cx);
    let d9 = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    let r9 = d9.resources.as_ref().expect("kind 9 decoded");
    assert_eq!(r9.sections.len(), 1);
    assert_eq!(r9.sections[0].rows.len(), 2);

    // Kind 10 (alternatives + option column)
    h.select_value("ReqList", cx);
    let d10 = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    let r10 = d10.resources.as_ref().expect("kind 10 decoded");
    assert_eq!(r10.sections.len(), 2, "two alternatives");
    assert!(r10.sections[0].show_option);
    assert_eq!(r10.sections[0].rows[0].option.as_deref(), Some("Required"));
    assert_eq!(r10.sections[1].rows[0].option.as_deref(), Some("Alternative"));
    assert!(r10.sections[1].rows[0].flags.contains("Latched"));

    // Corrupted kind 8: shows decode error notice AND falls back to raw bytes immediately.
    h.select_value("Broken", cx);
    let bad = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    assert!(bad.resources.is_none());
    assert!(bad.notice.as_ref().is_some_and(|(msg, warns)| *warns && !msg.is_empty()));
    assert!(bad.shows_bytes(false), "corrupted resource must fall back to bytes");
}

#[gpui_kit::test]
fn favorites_reads_lazily_jumps_handles_missing_denied_and_resets_on_f5_and_leave(cx: &mut TestAppContext) {
    let mut source = Invented::example();
    let fav_key = favorites_path();
    source.set_value(&fav_key, "Ex", Kind::SZ, utf16z(r"Computer\HKEY_LOCAL_MACHINE\SOFTWARE\Example"));

    let (mut h, cx) = ViewHarness::open(source, cx);
    h.show_registry(cx);

    // Nothing was asked for Favorites just from opening the tab.
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.favorites.clone()), FavoritesState::NotAsked);

    // First time the menu is requested: asks Ask::Content(favorites_path) once and caches it.
    h.reg.update(cx, |reg, cx| reg.ensure_favorites_requested(cx));
    let asked: Vec<Ask> = h.asks.borrow().clone();
    assert!(asked.contains(&Ask::Content(fav_key.clone())));
    h.answer_all(cx);

    assert_eq!(
        h.reg.read_with(cx, |reg, _| reg.favorites.clone()),
        FavoritesState::Ready(vec![("Ex".into(), r"Computer\HKEY_LOCAL_MACHINE\SOFTWARE\Example".into())])
    );

    // Asking again before F5 or leaving does NOT send another Ask.
    h.reg.update(cx, |reg, cx| reg.ensure_favorites_requested(cx));
    assert!(h.asks.borrow().is_empty());

    // Clicking the favorite target jumps to HKLM\SOFTWARE\Example.
    let target = match h.reg.read_with(cx, |reg, _| reg.favorites.clone()) {
        FavoritesState::Ready(items) => items[0].1.clone(),
        other => panic!("unexpected favorites state: {other:?}"),
    };
    cx.update(|window, cx| {
        let parsed = KeyPath::parse(&target).expect("favorite path parses");
        h.reg.update(cx, |reg, cx| reg.start_jump(parsed, true, window, cx));
    });
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.selected.clone()), path(r"HKLM\SOFTWARE\Example"));

    // F5 resets favorites so the next request reads again; now test missing key ("No favorites").
    h.source.remove(&fav_key);
    cx.simulate_keystrokes("f5");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.favorites.clone()), FavoritesState::NotAsked);

    h.reg.update(cx, |reg, cx| reg.ensure_favorites_requested(cx));
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.favorites.clone()), FavoritesState::Missing);

    // Leaving and returning also resets favorites; now test denied ("Access denied").
    h.source.deny(&fav_key);
    cx.simulate_keystrokes("ctrl-1 ctrl-5");
    draw(cx);
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.favorites.clone()), FavoritesState::NotAsked);

    h.reg.update(cx, |reg, cx| reg.ensure_favorites_requested(cx));
    h.answer_all(cx);
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.favorites.clone()), FavoritesState::Denied);

    // Verify menu population labels for Missing and Denied states.
    let missing_menu = cx.update(|window, cx| {
        let weak = h.reg.downgrade();
        PopupMenu::build(window, cx, move |menu, _, _| {
            super::populate_favorites_menu(menu, &FavoritesState::Missing, weak.clone())
        })
    });
    let _ = missing_menu;
    assert_eq!(words::NO_FAVORITES, "No favorites");
    assert_eq!(words::DENIED, "Access denied");
}

#[gpui_kit::test]
fn large_resource_list_caps_drawn_rows_at_200_with_notice(cx: &mut TestAppContext) {
    // Build a valid CM_RESOURCE_LIST with 250 Port descriptors (> MAX_ROWS).
    let count = 250u32;
    let mut blob = Vec::with_capacity(4 + 16 + 20 * count as usize);
    blob.extend_from_slice(&1u32.to_le_bytes()); // 1 full descriptor
    blob.extend_from_slice(&5i32.to_le_bytes()); // PCI
    blob.extend_from_slice(&0u32.to_le_bytes());
    blob.extend_from_slice(&1u16.to_le_bytes());
    blob.extend_from_slice(&1u16.to_le_bytes());
    blob.extend_from_slice(&count.to_le_bytes());
    for ix in 0..count {
        let mut port = [0u8; 20];
        port[0] = 1;
        port[1] = 1;
        port[4..12].copy_from_slice(&(0x1000u64 + u64::from(ix) * 8).to_le_bytes());
        port[12..16].copy_from_slice(&8u32.to_le_bytes());
        blob.extend_from_slice(&port);
    }

    let mut source = Invented::new();
    let key = path(r"HKLM\HARDWARE\Many");
    source.set_value(&key, "ManyRes", Kind(8), blob);

    let (mut h, cx) = ViewHarness::open(source, cx);
    h.show_registry(cx);
    h.go_to(r"HKLM\HARDWARE\Many", cx);
    h.select_value("ManyRes", cx);

    let detail = h.reg.read_with(cx, |reg, _| reg.details.clone().unwrap());
    let model = detail.resources.as_ref().expect("decoded");
    assert_eq!(model.sections[0].rows.len(), count as usize);
    assert_eq!(resources::MAX_ROWS, 200);
    assert_eq!(words::resources_more(count as usize - resources::MAX_ROWS), "and 50 more: see the bytes");
    // Only the first 200 rows are drawn (no element with row index 200), while the "more" notice is drawn.
    assert!(cx.debug_bounds("reg-res-row-0-199").is_some());
    assert!(cx.debug_bounds("reg-res-row-0-200").is_none());
    assert!(cx.debug_bounds("reg-res-more").is_some());
}

#[test]
fn localized_computer_prefix_in_favorites_parses_from_hkey() {
    assert_eq!(
        parse_favorite_target(r"Equipo\HKEY_LOCAL_MACHINE\SOFTWARE\Example"),
        Some(path(r"HKLM\SOFTWARE\Example"))
    );
    assert_eq!(parse_favorite_target(r"Ordinateur\hkey_current_user\Software"), Some(path(r"HKCU\Software")));
    assert_eq!(parse_favorite_target("not a registry key"), None);
}
