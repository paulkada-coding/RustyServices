// Not `super::*`: `gpui_kit::*` would collide with `#[test]`. Name every import explicitly.

use super::{Registry, export, words};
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
        demo::Invented,
        export::{Exported, Exporter, Format},
        path::{KeyPath, Name},
        value::Kind,
    },
};
use rsvc_engine::registry_long::{ExportFormat, Job, LongAnswer};
use rsvc_platform::replacement::Replacement;
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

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

struct ExportHarness {
    reg: Entity<Registry>,
    jobs: Rc<RefCell<Vec<Job>>>,
    long_answers: async_channel::Sender<LongAnswer>,
}

impl ExportHarness {
    fn open(cx: &mut TestAppContext) -> (Self, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            window::bind_keys(cx);
        });
        let (snapshots, snap_rx) = async_channel::unbounded();
        snapshots.try_send(Demo::new(4, 2, 1).snapshot()).unwrap();
        let (_, ans_rx) = async_channel::unbounded();
        let (long_answers, long_rx) = async_channel::unbounded();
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
            ask_registry: Rc::new(|_| {}),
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
        cx.simulate_keystrokes("ctrl-5");
        draw(cx);
        (Self { reg, jobs, long_answers }, cx)
    }

    fn take_jobs(&self) -> Vec<Job> {
        self.jobs.borrow_mut().drain(..).collect()
    }

    fn push_long(&self, answer: LongAnswer, cx: &mut VisualTestContext) {
        self.long_answers.try_send(answer).unwrap();
        draw(cx);
    }

    fn status(&self, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
        self.reg.read_with(cx, |reg, cx| reg.status(cx))
    }

    fn click(&self, selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("missing {selector}")).center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }
}

#[test]
fn safe_filename_strips_windows_forbidden_chars_and_handles_reserved_names() {
    let weird = path(r#"HKLM\SOFTWARE\a<b>c:d"e/f|g?h*i..."#);
    assert_eq!(export::safe_filename(&weird, ExportFormat::Reg5), "abcdefghi.reg");
    assert_eq!(export::safe_filename(&weird, ExportFormat::Reg4), "abcdefghi.reg");
    assert_eq!(export::safe_filename(&weird, ExportFormat::Text), "abcdefghi.txt");

    let reserved = path(r"HKLM\SOFTWARE\CON");
    assert_eq!(export::safe_filename(&reserved, ExportFormat::Reg5), "key_CON.reg");

    let only_dots = path(r"HKLM\SOFTWARE\...");
    assert_eq!(export::safe_filename(&only_dots, ExportFormat::Text), "registry.txt");

    let root = path("HKCU");
    assert_eq!(export::safe_filename(&root, ExportFormat::Reg5), "HKEY_CURRENT_USER.reg");
}

#[gpui_kit::test]
fn preview_opens_save_dialog_and_starts_export_without_extra_confirm(cx: &mut TestAppContext) {
    let (h, cx) = ExportHarness::open(cx);
    let target = path(r"HKLM\SOFTWARE\Example");

    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export(vec![target.clone()], ExportFormat::Reg5, window, cx));
    });
    draw(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(h.take_jobs().is_empty(), "nothing exported until preview is confirmed and path chosen");

    // Confirming the preview opens the OS Save dialog; choosing a path starts Job::Export immediately.
    h.click("export-confirm", cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));

    let chosen = PathBuf::from(r"C:\Temp\Example.reg");
    let chosen_clone = chosen.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen_clone));
    draw(cx);

    let jobs = h.take_jobs();
    assert_eq!(jobs.len(), 1);
    assert!(matches!(
        &jobs[0],
        Job::Export { from, format: ExportFormat::Reg5, file, .. }
            if from.as_slice() == [target.clone()] && *file == chosen
    ));
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)), "no extra replace dialog");

    // Cancelling the Save dialog sends no new job.
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export(vec![target.clone()], ExportFormat::Text, window, cx));
    });
    draw(cx);
    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|_| None);
    draw(cx);
    assert!(h.take_jobs().is_empty());
}

#[gpui_kit::test]
fn export_progress_stop_and_exporter_report_dialog(cx: &mut TestAppContext) {
    let (h, cx) = ExportHarness::open(cx);
    let target = path(r"HKLM\SOFTWARE\Example");

    // Start export via preview + path selection.
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export(vec![target.clone()], ExportFormat::Reg5, window, cx));
    });
    draw(cx);
    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|dir| Some(dir.join("Example.reg")));
    draw(cx);

    let Job::Export { id, .. } = h.take_jobs()[0] else { panic!("expected Job::Export") };

    // Progress updates status bar and exposes Stop button.
    h.push_long(LongAnswer::Exporting { id, keys: 12_340 }, cx);
    assert!(h.status(cx).iter().any(|(msg, trouble)| !*trouble && msg == "Exporting… 12,340 keys"));

    // Clicking Stop sends Job::Stop and reports stopped.
    h.click("reg-export-stop", cx);
    assert_eq!(h.take_jobs(), vec![Job::Stop(id)]);
    assert!(h.status(cx).iter().any(|(msg, _)| msg == words::EXPORT_STOPPED));

    // Stale answers for the stopped id are ignored.
    h.push_long(LongAnswer::Exporting { id, keys: 99_999 }, cx);
    assert!(!h.status(cx).iter().any(|(msg, _)| msg.contains("99,999")));

    // Start a second export and drive it through `Exporter` + report with unread keys, too big, links.
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export(vec![target.clone()], ExportFormat::Reg5, window, cx));
    });
    draw(cx);
    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|dir| Some(dir.join("Example2.reg")));
    draw(cx);
    let Job::Export { id: id2, .. } = h.take_jobs()[0] else { panic!("expected Job::Export") };

    let mut source = Invented::new();
    source.set_value(&target, "Ok", Kind::SZ, utf16z("yes"));
    source.deny(&target.child(&Name::from("Locked")));
    let mut exporter = Exporter::new(std::slice::from_ref(&target), Format::Reg5);
    let mut sink = Vec::new();
    while exporter.step(&mut source, &mut sink).unwrap() {}
    let real_report = exporter.into_report();
    assert_eq!(real_report.keys, 1);
    assert_eq!(real_report.closed_count, 1);

    let mut rich = Exported {
        keys: 3_950,
        values: 12_000,
        closed: (0..100).map(|ix| path(&format!(r"HKLM\SOFTWARE\Closed{ix}"))).collect(),
        closed_count: 209,
        links: vec![path(r"HKLM\SOFTWARE\Alias")],
        links_count: 1,
        too_big: 2,
        too_big_values: vec![
            (path(r"HKLM\SOFTWARE\Big"), Name::from("Huge1")),
            (path(r"HKLM\SOFTWARE\Big"), Name::from("Huge2")),
        ],
    };
    rich.closed[0] = real_report.closed[0].clone();
    h.push_long(LongAnswer::ExportDone { id: id2, result: Ok(rich) }, cx);

    let status = h.status(cx);
    assert!(
        status.iter().any(|(msg, _)| msg.starts_with("Exported 3,950 keys. 209 could not be read.")),
        "{status:?}"
    );
    // Clicking the status bar button opens the report dialog.
    h.click("reg-export-report", cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn export_failure_shows_trouble_in_status_bar(cx: &mut TestAppContext) {
    let (h, cx) = ExportHarness::open(cx);
    let target = path(r"HKLM\SOFTWARE\Example");

    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export(vec![target.clone()], ExportFormat::Reg4, window, cx));
    });
    draw(cx);
    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|dir| Some(dir.join("fail.reg")));
    draw(cx);
    let Job::Export { id, .. } = h.take_jobs()[0] else { panic!("expected Job::Export") };

    h.push_long(LongAnswer::ExportDone { id, result: Err("Disk full".into()) }, cx);
    assert!(
        h.status(cx).iter().any(|(msg, trouble)| *trouble && msg == "Export failed: Disk full"),
        "{:?}",
        h.status(cx)
    );
}

#[gpui_kit::test]
fn starting_second_export_while_one_runs_does_not_stop_it_and_warns(cx: &mut TestAppContext) {
    let (h, cx) = ExportHarness::open(cx);
    let target = path(r"HKLM\SOFTWARE\Example");

    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export(vec![target.clone()], ExportFormat::Reg5, window, cx));
    });
    draw(cx);
    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|dir| Some(dir.join("first.reg")));
    draw(cx);
    let Job::Export { id, .. } = h.take_jobs()[0] else { panic!("expected first Job::Export") };

    // Try starting a second export while the first is still active.
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export(vec![target.clone()], ExportFormat::Text, window, cx));
    });
    draw(cx);
    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|dir| Some(dir.join("second.txt")));
    draw(cx);

    assert!(h.take_jobs().is_empty(), "must neither stop the active export nor start a second one");
    assert_eq!(h.reg.read_with(cx, |reg, _| reg.export.running.as_ref().map(|r| r.id)), Some(id));
    assert!(
        h.status(cx).iter().any(|(msg, trouble)| *trouble && msg == words::EXPORT_ALREADY_RUNNING),
        "{:?}",
        h.status(cx)
    );
}

#[gpui_kit::test]
fn export_everything_previews_hklm_and_hku_and_starts_multi_root_job(cx: &mut TestAppContext) {
    let (h, cx) = ExportHarness::open(cx);

    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| reg.begin_export_everything(ExportFormat::Reg5, window, cx));
    });
    draw(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        cx.debug_bounds("reg-export-everything-notice").is_some(),
        "preview must warn about minutes and hundreds of MB"
    );
    assert!(words::EXPORT_EVERYTHING_WARNING.contains("HKEY_LOCAL_MACHINE"));
    assert!(words::EXPORT_EVERYTHING_WARNING.contains("HKEY_USERS"));
    assert_eq!(export::safe_filename_for(&export::everything_roots(), ExportFormat::Reg5), "registry.reg");

    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|dir| Some(dir.join("all.reg")));
    draw(cx);

    let jobs = h.take_jobs();
    assert_eq!(jobs.len(), 1);
    assert!(matches!(
        &jobs[0],
        Job::Export { from, format: ExportFormat::Reg5, .. }
            if *from == export::everything_roots()
    ));
}
