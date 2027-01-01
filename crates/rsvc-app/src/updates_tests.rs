// Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
use super::{Ask, MainWindow, Request, Said, Stage, UpdateLink, Updates, text};
use crate::{link::Link, look, window::bind_keys};
use gpui_kit::{
    AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, base::Root,
    component::WindowExt as _,
};
use rsvc_core::{
    demo::Demo,
    model::{Helper, Own, Snapshot},
    update::{Refusal, Version},
};
use rsvc_engine::updates::Trouble;
use rsvc_platform::replacement::Replacement;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

struct Test {
    view: Entity<MainWindow>,
    snapshots: async_channel::Sender<Snapshot>,
    states: async_channel::Sender<Updates>,
    requests: Rc<RefCell<Vec<Request>>>,
    asked: Rc<RefCell<Vec<Ask>>>,
    opened: Arc<AtomicUsize>,
    snapshot: Snapshot,
}

fn open(is_new: bool, cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        bind_keys(cx);
    });
    let snapshot = Demo::new(10, 10, 1).snapshot();
    let (snapshots, receiver) = async_channel::unbounded();
    snapshots.try_send(snapshot.clone()).unwrap();
    let (states, updates) = async_channel::unbounded();
    let (_, registry_answers) = async_channel::unbounded();
    let (_, registry_long_answers) = async_channel::unbounded();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let asked = Rc::new(RefCell::new(Vec::new()));
    let opened = Arc::new(AtomicUsize::new(0));
    let link = Link {
        snapshots: receiver,
        send: {
            let requests = requests.clone();
            Rc::new(move |request| requests.borrow_mut().push(request))
        },
        registry_answers,
        ask_registry: Rc::new(|_| {}),
        registry_long_answers,
        ask_registry_long: Rc::new(|_| {}),
        registry_remembered: None,
        new_registry: None,
        log_updates: async_channel::unbounded().1,
        log_work: crate::link::LogWorkLink::none(),
        send_log: Rc::new(|_| {}),
        open_page: Arc::new(|_| Ok(())),
        load_columns: Arc::new(|| None),
        save_columns: Arc::new(|_| {}),
        english: false,
        save_english: Arc::new(|_| {}),
        can_change: true,
        replace: Arc::new(|_| Ok(Replacement::Off)),
        updates: Some(UpdateLink {
            states: updates,
            ask: {
                let asked = asked.clone();
                Rc::new(move |ask| asked.borrow_mut().push(ask))
            },
            open_new: {
                let opened = opened.clone();
                Arc::new(move || {
                    opened.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                })
            },
        }),
        is_new,
    };
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let main = cx.new(|cx| MainWindow::new(link, window, cx));
        view = Some(main.clone());
        Root::new(main, window, cx)
    });
    draw(cx);
    (Test { view: view.unwrap(), snapshots, states, requests, asked, opened, snapshot }, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn version() -> Version {
    "9.8.7".parse().unwrap()
}

impl Test {
    fn tell(&self, stage: Stage, said: Option<Said>, cx: &mut VisualTestContext) {
        self.states.try_send(Updates { automatic: true, stage, said }).unwrap();
        draw(cx);
    }

    fn show(&self, change: impl FnOnce(&mut Snapshot), cx: &mut VisualTestContext) {
        let mut snapshot = self.snapshot.clone();
        change(&mut snapshot);
        self.snapshots.try_send(snapshot).unwrap();
        draw(cx);
    }

    fn status(&self, cx: &mut VisualTestContext) -> Option<(String, bool)> {
        self.view.read_with(cx, |view, _| view.updates.status())
    }

    fn is_installing(&self, cx: &mut VisualTestContext) -> bool {
        self.view.read_with(cx, |view, _| view.updates.is_installing())
    }

    fn asked(&self) -> Vec<Ask> {
        self.asked.borrow().clone()
    }

    fn locks(&self) -> usize {
        self.requests.borrow().iter().filter(|request| matches!(request, Request::Lock)).count()
    }
}

fn press(cx: &mut VisualTestContext) {
    let button = cx.debug_bounds("update").expect("the button is there");
    cx.simulate_click(button.center(), Modifiers::none());
    draw(cx);
}

fn has_dialog(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn the_button_is_there_only_when_a_version_is_ready(cx: &mut TestAppContext) {
    let (test, cx) = open(false, cx);
    for stage in [Stage::Idle, Stage::Checking, Stage::Downloading(version())] {
        test.tell(stage, None, cx);
        assert!(cx.debug_bounds("update").is_none(), "{stage:?}");
        assert_eq!(test.status(cx), None, "what it does by itself is not shown");
    }
    test.tell(Stage::Ready(version()), None, cx);
    press(cx);
    assert_eq!(test.asked(), [Ask::Install]);
    assert!(has_dialog(cx));
    assert_eq!(test.locks(), 0);
}

#[gpui_kit::test]
fn the_new_version_is_opened_once_it_is_installed(cx: &mut TestAppContext) {
    let (test, cx) = open(false, cx);
    test.tell(Stage::Ready(version()), None, cx);
    press(cx);
    test.tell(Stage::Installing(version()), None, cx);
    assert_eq!(test.opened.load(Ordering::Relaxed), 0);
    test.tell(Stage::Installed(version()), None, cx);
    assert_eq!(test.opened.load(Ordering::Relaxed), 1);
}

#[gpui_kit::test]
fn while_it_installs_the_dialog_stays_and_then_says_why_it_failed(cx: &mut TestAppContext) {
    let (test, cx) = open(false, cx);
    test.tell(Stage::Ready(version()), None, cx);
    press(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(has_dialog(cx) && test.is_installing(cx));
    let trouble = Trouble::Refused(Refusal::Damaged);
    test.tell(Stage::Ready(version()), Some(Said::CannotInstall(trouble)), cx);
    assert!(!test.is_installing(cx));
    let (says, is_trouble) = test.status(cx).unwrap();
    assert!(is_trouble && says.contains("damaged"), "{says}");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!has_dialog(cx));
    assert!(cx.debug_bounds("update").is_some(), "it can be tried again");
}

#[gpui_kit::test]
fn the_administrator_rights_are_locked_first(cx: &mut TestAppContext) {
    let (test, cx) = open(false, cx);
    test.tell(Stage::Ready(version()), None, cx);
    test.show(|snapshot| snapshot.own.helper = Some(Helper { process: 7, until_locked: true }), cx);
    press(cx);
    assert_eq!((test.locks(), test.asked()), (1, vec![]));
    assert!(test.is_installing(cx));
    test.show(|snapshot| snapshot.own = Own::default(), cx);
    assert_eq!(test.asked(), [Ask::Install]);
    test.show(|_| {}, cx);
    assert_eq!(test.asked().len(), 1, "only once");
}

#[gpui_kit::test]
fn it_waits_for_the_end_of_a_change(cx: &mut TestAppContext) {
    let (test, cx) = open(false, cx);
    test.tell(Stage::Ready(version()), None, cx);
    test.show(|snapshot| snapshot.changes.running = Some(1), cx);
    press(cx);
    assert!(test.asked().is_empty() && !has_dialog(cx));
}

#[gpui_kit::test]
fn who_asks_gets_an_answer(cx: &mut TestAppContext) {
    let (test, cx) = open(true, cx);
    assert_eq!(test.status(cx), Some((text::updated(), false)), "after an update it says so");
    test.view.update(cx, |view, cx| view.ask_updates(Ask::Check, cx));
    test.tell(Stage::Checking, None, cx);
    assert_eq!(test.status(cx), Some((text::LOOKING_FOR_UPDATES.into(), false)));
    test.tell(Stage::Idle, Some(Said::UpToDate), cx);
    assert_eq!(test.status(cx), Some((text::up_to_date(), false)));
    test.tell(Stage::Checking, None, cx);
    assert_eq!(test.status(cx), None, "this time nobody asked");
    assert_eq!(test.asked(), [Ask::Check]);
}

#[gpui_kit::test]
fn the_settings_ask_about_the_updates(cx: &mut TestAppContext) {
    let (test, cx) = open(false, cx);
    test.tell(Stage::Idle, None, cx);
    let click = |selector: &'static str, cx: &mut VisualTestContext| {
        let at = cx.debug_bounds(selector).expect("it is on the screen").center();
        cx.simulate_click(at, Modifiers::none());
        draw(cx);
    };
    click("settings", cx);
    draw(cx);
    assert!(has_dialog(cx));
    assert_eq!(look::heard_in_dialog(cx)[0], ("Group".to_owned(), text::SETTINGS.to_owned()));
    click("check-now", cx);
    click("check-always", cx);
    assert_eq!(test.asked(), [Ask::Check, Ask::Automatic(false)]);
}
