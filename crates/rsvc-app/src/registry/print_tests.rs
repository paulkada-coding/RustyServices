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
        path::{KeyPath, Name, Root as RegRoot},
        print::Printed,
    },
};
use rsvc_engine::registry_long::{ExportFormat, Job, LongAnswer};
use rsvc_platform::replacement::Replacement;
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn path(text: &str) -> KeyPath {
    KeyPath::parse(text).expect("valid test key path")
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

struct PrintHarness {
    reg: Entity<Registry>,
    jobs: Rc<RefCell<Vec<Job>>>,
    long_answers: async_channel::Sender<LongAnswer>,
}

impl PrintHarness {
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

#[gpui_kit::test]
fn ctrl_p_opens_preview_and_starts_print_with_progress_stop_and_report(cx: &mut TestAppContext) {
    let (h, cx) = PrintHarness::open(cx);

    // Ctrl+P in the Registry tab opens the print preview for the selected key (HKCR).
    cx.simulate_keystrokes("ctrl-p");
    draw(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(h.take_jobs().is_empty());

    h.click("print-confirm", cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    let jobs = h.take_jobs();
    assert_eq!(jobs.len(), 1);
    let Job::Print { id, from, .. } = jobs[0].clone() else {
        panic!("expected Job::Print, got {jobs:?}");
    };
    assert_eq!(from, vec![KeyPath::root(RegRoot::ClassesRoot)]);

    // Progress updates status bar and exposes Stop button.
    h.push_long(LongAnswer::Printing { id, keys: 120, pages: 4 }, cx);
    assert!(h.status(cx).iter().any(|(msg, trouble)| !*trouble && msg == "Printing… 120 keys, 4 pages"));

    // Attempting an export while printing is blocked without stopping the print.
    cx.update(|window, cx| {
        h.reg.update(cx, |reg, cx| {
            reg.begin_export(vec![path(r"HKLM\SOFTWARE")], ExportFormat::Reg5, window, cx);
        });
    });
    draw(cx);
    h.click("export-confirm", cx);
    cx.simulate_new_path_selection(|dir| Some(dir.join("blocked.reg")));
    draw(cx);
    assert!(h.take_jobs().is_empty());
    assert!(h.status(cx).iter().any(|(msg, trouble)| *trouble && msg == words::PRINT_ALREADY_RUNNING));

    // Clicking Stop sends Job::Stop and reports Print stopped.
    h.click("reg-print-stop", cx);
    assert_eq!(h.take_jobs(), vec![Job::Stop(id)]);
    assert!(h.status(cx).iter().any(|(msg, _)| msg == words::PRINT_STOPPED));

    // Second print completes with closed keys -> status shows count and opens report dialog.
    cx.simulate_keystrokes("ctrl-p");
    draw(cx);
    h.click("print-confirm", cx);
    let Job::Print { id: id2, .. } = h.take_jobs()[0] else { panic!("expected Job::Print") };

    let printed = Printed {
        keys: 500,
        pages: 18,
        closed: vec![path(r"HKLM\SECURITY")],
        closed_count: 1,
        links: Vec::new(),
        links_count: 0,
        too_big: 1,
        too_big_values: vec![(path(r"HKLM\Big"), Name::from("Huge"))],
    };
    h.push_long(LongAnswer::PrintDone { id: id2, result: Ok(Some(printed)) }, cx);
    assert!(
        h.status(cx)
            .iter()
            .any(|(msg, _)| msg.starts_with("Printed 500 keys (18 pages). 1 could not be read.")),
        "{:?}",
        h.status(cx)
    );
    h.click("reg-print-report", cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn print_everything_preview_warns_and_cancel_in_printer_dialog_clears_quietly(cx: &mut TestAppContext) {
    let (h, cx) = PrintHarness::open(cx);

    cx.update(|window, cx| h.reg.update(cx, |reg, cx| reg.begin_print_everything(window, cx)));
    draw(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(cx.debug_bounds("reg-print-everything-notice").is_some());
    assert!(words::PRINT_EVERYTHING_WARNING.contains("tens of thousands of pages"));

    h.click("print-confirm", cx);
    let jobs = h.take_jobs();
    assert_eq!(jobs.len(), 1);
    let Job::Print { id, from, .. } = jobs[0].clone() else { panic!("expected Job::Print") };
    assert_eq!(from, export::everything_roots());

    // Cancelling the Windows printer dialog (`Ok(None)`) clears status without an error.
    h.push_long(LongAnswer::PrintDone { id, result: Ok(None) }, cx);
    assert!(h.reg.read_with(cx, |reg, _| reg.print.running.is_none() && reg.print.outcome.is_none()));

    // Error (e.g. no printer installed) is shown as trouble in status bar.
    cx.simulate_keystrokes("ctrl-p");
    draw(cx);
    h.click("print-confirm", cx);
    let Job::Print { id: id2, .. } = h.take_jobs()[0] else { panic!("expected Job::Print") };
    h.push_long(
        LongAnswer::PrintDone { id: id2, result: Err("No printer is installed on this PC.".into()) },
        cx,
    );
    assert!(
        h.status(cx)
            .iter()
            .any(|(msg, trouble)| *trouble && msg == "Print failed: No printer is installed on this PC.")
    );
}

#[gpui_kit::test]
fn status_tells_choosing_a_printer_from_printing(cx: &mut TestAppContext) {
    let (h, cx) = PrintHarness::open(cx);
    let says = |h: &PrintHarness, cx: &mut VisualTestContext, text: &str| {
        h.status(cx).iter().any(|(msg, _)| msg == text)
    };
    let silent = |h: &PrintHarness, cx: &mut VisualTestContext| {
        h.status(cx).iter().all(|(msg, _)| !msg.contains("Print") && msg != words::PRINT_CHOOSING)
    };
    let start = |h: &PrintHarness, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-p");
        draw(cx);
        h.click("print-confirm", cx);
        let Job::Print { id, .. } = h.take_jobs()[0] else { panic!("expected Job::Print") };
        id
    };

    // Choosing, then printing.
    let id = start(&h, cx);
    assert!(says(&h, cx, words::PRINT_CHOOSING));
    assert!(!says(&h, cx, "Printing…"));
    h.push_long(LongAnswer::PrintStarted { id }, cx);
    assert!(says(&h, cx, "Printing…"));
    assert!(!says(&h, cx, words::PRINT_CHOOSING));

    // Cancelled in the dialog: no trace.
    h.push_long(LongAnswer::PrintDone { id, result: Ok(None) }, cx);
    let id = start(&h, cx);
    h.push_long(LongAnswer::PrintDone { id, result: Ok(None) }, cx);
    assert!(silent(&h, cx), "{:?}", h.status(cx));

    // Stop while choosing; a late start of the same job changes nothing.
    let id = start(&h, cx);
    h.click("reg-print-stop", cx);
    assert_eq!(h.take_jobs(), vec![Job::Stop(id)]);
    h.push_long(LongAnswer::PrintStarted { id }, cx);
    assert!(says(&h, cx, words::PRINT_STOPPED));
    assert!(!says(&h, cx, "Printing…"));
}
