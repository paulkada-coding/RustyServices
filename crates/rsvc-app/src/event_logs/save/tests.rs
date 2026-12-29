//! Headless tests of the window "Save events", with invented data.

use super::*;
use crate::event_logs::tests::{click, draw};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, base::Root};
use rsvc_core::{event_filter::Filter, source::SourceError};
// Named, so that it wins over the `test` of GPUI that `super::*` brings in.
use std::{cell::RefCell, prelude::v1::test};

struct Test {
    saver: Entity<Saver>,
    jobs: Rc<RefCell<Vec<LogJob>>>,
}

fn setup(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let jobs: Rc<RefCell<Vec<LogJob>>> = Rc::default();
    let ask: Rc<dyn Fn(LogJob)> = {
        let jobs = jobs.clone();
        Rc::new(move |job: LogJob| jobs.borrow_mut().push(job))
    };
    let mut saver = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        saver = Some(cx.new(|cx| Saver::new(ask, cx)));
        Root::new(cx.new(|_| gpui_kit::Empty), window, cx)
    });
    (Test { saver: saver.unwrap(), jobs }, cx)
}

fn question() -> Arc<Query> {
    Arc::new(Query::Fields(Filter { sources: vec!["Disk".into()], ..Default::default() }))
}

fn to_save(log: LogName, query: Option<Arc<Query>>, chosen: Vec<u64>) -> ToSave {
    ToSave {
        name: log.0.to_string(),
        log,
        kind: LogKind::Admin,
        query,
        chosen,
        columns: vec![EventColumn::Level, EventColumn::Time],
    }
}

fn system(query: Option<Arc<Query>>, chosen: Vec<u64>) -> ToSave {
    to_save(LogName("System".into()), query, chosen)
}

/// What is asked when nothing is changed in the window, and the file is `System.evtx`.
fn plain_request(target: PathBuf) -> SaveRequest {
    SaveRequest {
        log: LogName("System".into()),
        kind: LogKind::Admin,
        query: None,
        numbers: None,
        format: SaveFormat::Evtx,
        columns: Vec::new(),
        with_sentences: false,
        target,
    }
}

fn folder() -> PathBuf {
    PathBuf::from(r"C:\Temp")
}

impl Test {
    fn open(&self, what: ToSave, cx: &mut VisualTestContext) {
        cx.update(|window, cx| self.saver.update(cx, |saver, cx| saver.open(what, window, cx)));
        draw(cx);
    }

    fn choose(&self, file: PathBuf, cx: &mut VisualTestContext) {
        click("save-choose", cx);
        cx.simulate_new_path_selection(move |_| Some(file));
        draw(cx);
    }

    fn apply(&self, answer: LogAnswer, cx: &mut VisualTestContext) {
        self.saver.update(cx, |saver, cx| saver.apply(answer, cx));
        draw(cx);
    }

    fn status(&self, cx: &mut VisualTestContext) -> Option<(String, bool)> {
        self.saver.read_with(cx, |saver, _| saver.status())
    }

    fn take_jobs(&self) -> Vec<LogJob> {
        self.jobs.borrow_mut().drain(..).collect()
    }

    fn request(&self) -> SaveRequest {
        match self.take_jobs().pop() {
            Some(LogJob::Save { request, .. }) => request,
            other => panic!("expected a saving, got {other:?}"),
        }
    }
}

#[gpui_kit::test]
fn the_choices_of_the_window_make_the_request(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    let target = folder().join("System.evtx");

    test.open(system(None, Vec::new()), cx);
    assert!(cx.debug_bounds("save-scope-filtered").is_none());
    assert!(cx.debug_bounds("save-scope-chosen").is_none());
    test.choose(target.clone(), cx);
    assert_eq!(test.take_jobs(), [LogJob::Save { save: 1, request: plain_request(target.clone()) }]);
    test.apply(LogAnswer::SaveDone { save: 1, result: Ok(None) }, cx);
    click("save-close", cx);

    // With a filter, only its events unless asked otherwise; the sentences only if asked.
    test.open(system(Some(question()), vec![4, 7]), cx);
    click("save-sentences", cx);
    test.choose(target.clone(), cx);
    let expected =
        SaveRequest { query: Some(question()), with_sentences: true, ..plain_request(target.clone()) };
    assert_eq!(test.request(), expected);
    test.apply(LogAnswer::SaveDone { save: 2, result: Ok(None) }, cx);
    click("save-close", cx);

    test.open(system(Some(question()), vec![4, 7]), cx);
    click("save-scope-all", cx);
    click("save-format-xml", cx);
    assert!(cx.debug_bounds("save-sentences").is_none(), "only for .evtx");
    test.choose(folder().join("System.xml"), cx);
    let expected = SaveRequest { format: SaveFormat::Xml, ..plain_request(folder().join("System.xml")) };
    assert_eq!(test.request(), expected);
    test.apply(LogAnswer::SaveDone { save: 3, result: Ok(None) }, cx);
    click("save-close", cx);

    for (selector, format, name) in [
        ("save-format-text", SaveFormat::Text, "System.txt"),
        ("save-format-csv", SaveFormat::Csv, "System.csv"),
    ] {
        test.open(system(Some(question()), vec![4, 7]), cx);
        click("save-scope-chosen", cx);
        click(selector, cx);
        test.choose(folder().join(name), cx);
        let expected = SaveRequest {
            query: Some(question()),
            numbers: Some(vec![4, 7]),
            format,
            columns: vec![EventColumn::Level, EventColumn::Time],
            ..plain_request(folder().join(name))
        };
        assert_eq!(test.request(), expected);
        let save = test.saver.read_with(cx, |saver, _| saver.last);
        test.apply(LogAnswer::SaveDone { save, result: Ok(None) }, cx);
        click("save-close", cx);
    }
}

#[gpui_kit::test]
fn a_view_is_saved_with_its_question(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    test.open(to_save(LogName::view("problems"), Some(question()), Vec::new()), cx);
    assert!(cx.debug_bounds("save-scope-filtered").is_none(), "a view has no other events");
    test.choose(folder().join("View.evtx"), cx);
    assert_eq!(test.request().query, Some(question()));
}

#[gpui_kit::test]
fn cancelling_the_chooser_saves_nothing(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    test.open(system(None, Vec::new()), cx);
    click("save-choose", cx);
    cx.simulate_new_path_selection(|_| None);
    draw(cx);
    assert!(test.take_jobs().is_empty());
    assert_eq!(test.status(cx), None);
}

#[gpui_kit::test]
fn a_file_found_only_with_the_extension_is_replaced_after_asking(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    let chosen = std::env::temp_dir().join(format!("rsvc-save-test-{}", std::process::id()));
    let target = with_extension(chosen.clone(), SaveFormat::Evtx).0;
    std::fs::write(&target, b"old").unwrap();

    test.open(system(None, Vec::new()), cx);
    test.choose(chosen, cx);
    assert!(test.take_jobs().is_empty(), "nothing before the answer");
    click("save-replace", cx);
    assert_eq!(test.request(), plain_request(target.clone()));
    std::fs::remove_file(target).unwrap();
}

#[gpui_kit::test]
fn progress_stop_and_late_answers(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    test.open(system(None, Vec::new()), cx);
    test.choose(folder().join("System.evtx"), cx);
    test.take_jobs();
    assert_eq!(test.status(cx), Some(("Saving…".into(), false)));
    test.apply(LogAnswer::Saving { save: 1, events: 1_200 }, cx);
    assert_eq!(test.status(cx), Some(("Saving… 1,200 events".into(), false)));
    test.apply(LogAnswer::Saving { save: 0, events: 5 }, cx);
    assert_eq!(test.status(cx), Some(("Saving… 1,200 events".into(), false)));

    click("save-stop", cx);
    assert_eq!(test.take_jobs(), [LogJob::CancelSave { save: 1 }]);
    assert_eq!(test.status(cx), Some((words::STOPPING.into(), false)));

    // While one is running another cannot start.
    click("save-close", cx);
    test.open(system(None, Vec::new()), cx);
    click("save-choose", cx);
    assert!(!cx.did_prompt_for_new_path());

    test.apply(LogAnswer::SaveDone { save: 0, result: Ok(None) }, cx);
    assert_eq!(test.status(cx), Some((words::STOPPING.into(), false)));
    test.apply(LogAnswer::SaveDone { save: 1, result: Ok(None) }, cx);
    assert_eq!(test.status(cx), Some((words::STOPPED.into(), false)));
}

#[gpui_kit::test]
fn the_end_says_what_was_saved_and_what_was_not(cx: &mut TestAppContext) {
    let (test, cx) = setup(cx);
    let save = |cx: &mut VisualTestContext| {
        test.open(system(None, Vec::new()), cx);
        test.choose(folder().join("System.evtx"), cx);
        test.saver.read_with(cx, |saver, _| saver.last)
    };

    let id = save(cx);
    let saved = Saved { events: Some(3), unreadable: 2, bytes: 100, ..Default::default() };
    test.apply(LogAnswer::SaveDone { save: id, result: Ok(Some(saved)) }, cx);
    let expected = "Saved 3 events, 100 bytes. 2 events could not be read and are not in the file.";
    assert_eq!(test.status(cx), Some((expected.into(), true)));
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    click("save-close", cx);

    let id = save(cx);
    let problem = Problem { code: 267, message: "The directory name is invalid.".into() };
    let saved = Saved { bytes: 100, without_sentences: Some(problem), ..Default::default() };
    test.apply(LogAnswer::SaveDone { save: id, result: Ok(Some(saved)) }, cx);
    let (text, is_problem) = test.status(cx).unwrap();
    assert!(text.starts_with("Saved, 100 bytes. Windows does not say how many events."), "{text}");
    assert!(text.contains("(error 267)"), "{text}");
    assert!(is_problem);
    assert!(cx.debug_bounds("save-sentences-warning").is_some());
    click("save-close", cx);

    let id = save(cx);
    let refused =
        vec![(LogName("Security".into()), Problem { code: 5, message: "Access is denied.".into() })];
    let saved = Saved { events: Some(3), bytes: 100, refused, ..Default::default() };
    test.apply(LogAnswer::SaveDone { save: id, result: Ok(Some(saved)) }, cx);
    let (text, is_problem) = test.status(cx).unwrap();
    assert!(text.contains("not in the file: Security: ") && is_problem, "{text}");
    click("save-close", cx);

    let id = save(cx);
    test.apply(LogAnswer::SaveDone { save: id, result: Err(SourceError::Denied) }, cx);
    let expected = "The events were not saved: Access denied. (error 5)";
    assert_eq!(test.status(cx), Some((expected.into(), true)));
}

#[test]
fn the_name_of_the_file_comes_from_that_of_the_tree() {
    let mut what = system(None, Vec::new());
    what.name = "Microsoft-Windows-X/Operational".into();
    assert_eq!(file_name(&what, SaveFormat::Evtx), "Microsoft-Windows-X-Operational.evtx");
    what.name = r#" a<b>c:d"e\f|g?h*i . "#.into();
    assert_eq!(file_name(&what, SaveFormat::Xml), "a-b-c-d-e-f-g-h-i.xml");
    what.name = "..".into();
    assert_eq!(file_name(&what, SaveFormat::Csv), "Events.csv");
    what.name = "com1".into();
    assert_eq!(file_name(&what, SaveFormat::Text), "_com1.txt");
    let file = to_save(LogName::file(r"C:\logs\old.evtx"), None, Vec::new());
    assert_eq!(file_name(&file, SaveFormat::Csv), "old.csv");
}

#[test]
fn the_extension_is_added_only_if_missing() {
    let with = |path: &str| with_extension(PathBuf::from(path), SaveFormat::Evtx);
    assert_eq!(with(r"C:\a\b.EVTX"), (PathBuf::from(r"C:\a\b.EVTX"), false));
    assert_eq!(with(r"C:\a\b"), (PathBuf::from(r"C:\a\b.evtx"), true));
    assert_eq!(with(r"C:\a\b.xml"), (PathBuf::from(r"C:\a\b.xml.evtx"), true));
}

#[test]
fn security_is_told_apart() {
    assert!(!reads_security(&system(None, Vec::new())));
    assert!(reads_security(&to_save(LogName("Security".into()), None, Vec::new())));
    let asks = |xml: &str| Some(Arc::new(Query::Xml(xml.into())));
    assert!(reads_security(&system(asks(r#"<Select Path="Security">*</Select>"#), Vec::new())));
}
