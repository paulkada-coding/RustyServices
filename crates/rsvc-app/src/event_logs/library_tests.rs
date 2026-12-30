//! Headless UI tests for the views and the saved logs, using invented data.

use crate::event_logs::{
    library::Action,
    library_dialogs::Editor,
    library_tree::{self, Item},
    library_words,
    tests::{Test, click, draw, log_name, open},
};
use gpui_kit::{Entity, SharedString, TestAppContext, VisualTestContext};
use rsvc_core::{
    event_filter::Query,
    event_library::{
        Folder, ItemId, Library, LibraryChange, SavedLog, SavedLogDraft, Shelf, View, ViewDraft,
    },
    logs::{LogInfo, LogKind, LogName},
    model::Loadable,
    source::{Problem, SourceError},
};
use rsvc_engine::{LogAnswer, LogJob, LogRequest, LogUpdate};
use std::{path::PathBuf, sync::Arc};

const SAVED_FILE: &str = r"C:\Logs\old-server.evtx";
const XML: &str = r#"<QueryList><Query Id="0"><Select Path="System">*</Select></Query></QueryList>"#;

fn folder(is_shared: bool, path: &[&str]) -> Folder {
    Folder { is_shared, path: path.iter().map(|name| Arc::from(*name)).collect() }
}

fn view(id: &str, folder: Folder, name: &str) -> View {
    View {
        id: ItemId(id.into()),
        folder,
        draft: ViewDraft { name: name.into(), description: String::new(), xml: XML.into(), fields: None },
    }
}

fn library() -> Library {
    Library {
        views: vec![
            view("disk", folder(false, &[]), "Disk errors"),
            view("boot", folder(false, &["Start"]), "Boot"),
            view("it", folder(true, &[]), "From IT"),
        ],
        saved: vec![SavedLog {
            id: ItemId("old".into()),
            folder: folder(false, &[]),
            draft: SavedLogDraft {
                name: "Old server".into(),
                description: String::new(),
                file: PathBuf::from(SAVED_FILE),
            },
        }],
        view_folders: vec![folder(false, &["Empty"]), folder(false, &["Start"])],
        saved_folders: vec![folder(false, &["Archive"])],
        ..Default::default()
    }
}

fn answer(test: &Test, answer: LogAnswer, cx: &mut VisualTestContext) {
    test.answers.try_send(answer).unwrap();
    draw(cx);
}

/// The tab shown, with one log and the views and saved logs above.
fn shown(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
    let (test, cx) = open(cx);
    cx.simulate_keystrokes("ctrl-4");
    draw(cx);
    test.send(LogUpdate::Names(Ok(vec![log_name("System")])), cx);
    answer(&test, LogAnswer::Library(Ok(library())), cx);
    (test, cx)
}

fn choose(test: &Test, id: SharedString, cx: &mut VisualTestContext) {
    test.logs.update(cx, |logs, cx| {
        logs.tree_state().update(cx, |tree, cx| {
            let ix = tree.index_of(&id).expect("the row is visible in the tree");
            tree.set_selected_index(Some(ix), cx);
        });
    });
    draw(cx);
}

fn view_row(id: &str) -> SharedString {
    library_tree::view_item_id(&ItemId(id.into()))
}

/// The log and the question of the last thing asked to be opened.
fn last_open(test: &Test) -> Option<(LogName, Option<Arc<Query>>)> {
    test.log_requests.borrow().iter().rev().find_map(|request| match request {
        LogRequest::Open { log, query, .. } => Some((log.clone(), query.clone())),
        _ => None,
    })
}

fn changes(test: &Test) -> Vec<(u64, LibraryChange)> {
    test.jobs
        .borrow()
        .iter()
        .filter_map(|job| match job {
            LogJob::Change { change, what } => Some((*change, what.clone())),
            _ => None,
        })
        .collect()
}

/// The changes of the files, without the places remembered as seen.
fn file_changes(test: &Test) -> Vec<(u64, LibraryChange)> {
    changes(test).into_iter().filter(|(_, what)| !matches!(what, LibraryChange::Seen(_))).collect()
}

fn run(test: &Test, action: Action, cx: &mut VisualTestContext) {
    test.logs.update_in(cx, |logs, window, cx| logs.run(action, window, cx));
    draw(cx);
}

fn editor(test: &Test, cx: &mut VisualTestContext) -> Entity<Editor> {
    test.logs.read_with(cx, |logs, _| logs.editor()).expect("the window is open")
}

fn write_name(test: &Test, name: &str, cx: &mut VisualTestContext) {
    let editor = editor(test, cx);
    editor.update_in(cx, |editor, window, cx| editor.set_name(name, window, cx));
    draw(cx);
}

#[gpui_kit::test]
fn the_tree_has_views_folders_and_saved_logs_and_finds_them(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    let labels = test.tree_labels(cx);
    let at = |label: &str| {
        labels.iter().position(|it| it == label).unwrap_or_else(|| panic!("{label} not in {labels:?}"))
    };
    let order = [
        library_words::SUMMARY,
        library_words::VIEWS,
        library_words::PROBLEMS,
        "Empty",
        "Start",
        "Disk errors",
        library_words::ALL_USERS,
        "System",
        library_words::SAVED_LOGS,
        "Archive",
        "Old server",
    ];
    assert!(order.windows(2).all(|pair| at(pair[0]) < at(pair[1])), "{labels:?}");

    test.logs.update_in(cx, |logs, window, cx| logs.focus_filter(window, cx));
    draw(cx);
    cx.simulate_input("boot");
    draw(cx);
    assert_eq!(test.tree_labels(cx), [library_words::VIEWS, "Start", "Boot"]);
}

#[gpui_kit::test]
fn each_kind_is_opened_with_its_question_and_called_by_its_name(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);

    choose(&test, view_row("disk"), cx);
    let (log, query) = last_open(&test).unwrap();
    assert_eq!(log, LogName::view("disk"));
    assert_eq!(query.as_deref(), Some(&Query::Xml(XML.into())));
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.place_name(&log)), "Disk errors");

    choose(&test, library_tree::saved_item_id(&ItemId("old".into())), cx);
    let (log, query) = last_open(&test).unwrap();
    assert_eq!(log, LogName::file(SAVED_FILE));
    assert_eq!(query, None);
    assert_eq!(test.logs.read_with(cx, |logs, _| logs.place_name(&log)), "Old server");
    assert!(test.log_requests.borrow().contains(&LogRequest::Info(log)));
    assert!(cx.debug_bounds("saved-log-note").is_some());
    assert!(cx.debug_bounds("log-properties-open").is_some(), "a file has properties");
}

#[gpui_kit::test]
fn problems_waits_for_what_is_known_of_the_logs(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    choose(&test, library_tree::problems_item_id(), cx);
    assert_eq!(last_open(&test), None, "which logs to ask is not known yet");
    assert!(cx.debug_bounds("event-filter").is_none());

    let info = LogInfo { kind: LogKind::Admin, is_on: true, events: Loadable::Ready(2) };
    test.send(LogUpdate::Infos(vec![(log_name("System"), Ok(info))]), cx);
    let (log, query) = last_open(&test).unwrap();
    assert!(!log.is_log());
    let Some(Query::Fields(filter)) = query.as_deref() else { panic!("{query:?}") };
    assert_eq!(filter.logs, [log_name("System")]);
    assert!(cx.debug_bounds("log-properties-open").is_none(), "a view is not a log");
}

#[gpui_kit::test]
fn only_what_the_user_opens_is_remembered_as_seen(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    choose(&test, view_row("disk"), cx);
    let seen = |test: &Test| {
        changes(test)
            .into_iter()
            .filter_map(|(_, what)| match what {
                LibraryChange::Seen(seen) => Some(seen.name.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(seen(&test), ["Disk errors"]);

    test.logs.update(cx, |logs, cx| logs.refresh(cx));
    draw(cx);
    answer(&test, LogAnswer::Library(Ok(library())), cx);
    assert_eq!(seen(&test), ["Disk errors"]);
}

#[gpui_kit::test]
fn a_new_folder_is_asked_and_a_failure_stays_on_screen(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    run(&test, Action::NewFolder(Shelf::Views, Folder::default()), cx);
    write_name(&test, "Reports", cx);
    click("library-confirm", cx);
    let sent = file_changes(&test);
    let [(change, LibraryChange::NewFolder(Shelf::Views, new))] = sent.as_slice() else { panic!("{sent:?}") };
    assert_eq!(*new, folder(false, &["Reports"]));

    let failure = SourceError::Failed(Problem { code: 183, message: "Already there.".into() });
    answer(&test, LogAnswer::Changed { change: *change, result: Err(failure) }, cx);
    assert!(cx.debug_bounds("library-error").is_some());
    let shown = editor(&test, cx);
    assert_eq!(shown.read_with(cx, |editor, cx| editor.name(cx)), "Reports");
    assert!(shown.read_with(cx, |editor, _| editor.error().is_some()));

    click("library-confirm", cx);
    let (change, _) = file_changes(&test)[1];
    answer(&test, LogAnswer::Changed { change, result: Ok(()) }, cx);
    assert!(cx.debug_bounds("library-dialog").is_none());
}

#[gpui_kit::test]
fn a_view_is_edited_copied_and_deleted(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    let item = Item::View(ItemId("disk".into()));

    run(&test, Action::Edit(item.clone()), cx);
    write_name(&test, "Disks", cx);
    click("library-confirm", cx);
    let (change, what) = file_changes(&test).pop().unwrap();
    let LibraryChange::SaveView { id: Some(id), view, .. } = what else { panic!("{what:?}") };
    assert_eq!((&*id.0, view.name.as_str(), view.xml.as_str()), ("disk", "Disks", XML));
    answer(&test, LogAnswer::Changed { change, result: Ok(()) }, cx);

    run(&test, Action::Copy(item.clone()), cx);
    click("library-confirm", cx);
    let (change, what) = file_changes(&test).pop().unwrap();
    let LibraryChange::SaveView { id: None, view, .. } = what else { panic!("{what:?}") };
    assert_eq!(view.xml, XML);
    answer(&test, LogAnswer::Changed { change, result: Ok(()) }, cx);

    run(&test, Action::Remove(item), cx);
    click("library-confirm", cx);
    let (_, what) = file_changes(&test).pop().unwrap();
    assert_eq!(what, LibraryChange::Remove(ItemId("disk".into())));
}

#[gpui_kit::test]
fn what_is_of_all_users_cannot_be_changed(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    let item = Item::View(ItemId("it".into()));
    let (lines, note) = test.logs.read_with(cx, |logs, _| logs.menu_lines(&item));
    assert_eq!(note, Some(library_words::SHARED_NOTE));
    for line in lines {
        let changes_it = [library_words::EDIT, library_words::DELETE_VIEW].contains(&line.label);
        assert_eq!(line.action.is_none(), changes_it, "{}", line.label);
    }
}

#[gpui_kit::test]
fn the_logs_that_a_view_cannot_read_are_named(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    choose(&test, view_row("disk"), cx);
    let opened = test.opened_id(cx);
    let problem = Problem { code: 5, message: "Access denied.".into() };
    test.send(LogUpdate::Refused { opened, logs: vec![(log_name("Security"), problem)] }, cx);
    assert!(cx.debug_bounds("refused-log-0").is_none(), "only in the dialog");
    click("refused-logs", cx);
    draw(cx);
    assert!(cx.debug_bounds("refused-log-0").is_some());
    let status = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert!(status.contains(&(library_words::refused_short(1), true)), "{status:?}");
}

#[gpui_kit::test]
fn a_view_is_imported_after_the_name_is_confirmed(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    run(&test, Action::ImportView, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from(r"C:\Exports\net.xml")]));
    draw(cx);
    let read = test
        .jobs
        .borrow()
        .iter()
        .find_map(|job| match job {
            LogJob::ReadView { read, .. } => Some(*read),
            _ => None,
        })
        .expect("the file is asked to be read");
    let draft = ViewDraft { name: String::new(), description: String::new(), xml: XML.into(), fields: None };
    answer(&test, LogAnswer::ViewRead { read, result: Ok(Box::new(draft)) }, cx);
    assert!(file_changes(&test).is_empty(), "nothing is saved before the user says so");
    let shown = editor(&test, cx);
    assert_eq!(shown.read_with(cx, |editor, cx| editor.name(cx)), "net");

    click("library-confirm", cx);
    let (_, what) = file_changes(&test).pop().unwrap();
    assert!(matches!(what, LibraryChange::SaveView { id: None, .. }), "{what:?}");
}

#[gpui_kit::test]
fn a_view_is_exported_to_the_chosen_file(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    run(&test, Action::Export(Item::View(ItemId("disk".into()))), cx);
    cx.simulate_new_path_selection(|_| Some(PathBuf::from(r"C:\Exports\disk.xml")));
    draw(cx);
    let write = test
        .jobs
        .borrow()
        .iter()
        .find_map(|job| match job {
            LogJob::WriteView { write, view, .. } if view.xml == XML => Some(*write),
            _ => None,
        })
        .expect("the view is asked to be written");
    answer(&test, LogAnswer::ViewWritten { write, result: Ok(()) }, cx);
    let status = test.logs.read_with(cx, |logs, cx| logs.status(cx));
    assert!(status.contains(&(library_words::exported("disk.xml"), false)), "{status:?}");
}

#[gpui_kit::test]
fn every_action_of_the_chosen_item_is_a_button(cx: &mut TestAppContext) {
    let (test, cx) = shown(cx);
    choose(&test, view_row("disk"), cx);
    let every = [
        "library-new-view",
        "library-import-view",
        "library-new-folder",
        "library-open-log",
        "library-new-log-folder",
        "library-edit",
        "library-copy",
        "library-export",
        "library-remove",
    ];
    for id in every {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    click("library-remove", cx);
    draw(cx);
    click("library-confirm", cx);
    let (_, what) = file_changes(&test).pop().unwrap();
    assert_eq!(what, LibraryChange::Remove(ItemId("disk".into())));
}
