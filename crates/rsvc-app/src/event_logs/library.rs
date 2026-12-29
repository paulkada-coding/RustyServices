//! The views and the saved logs in the tab: opening them, what the library answers, and what can be done with them.
//! Everything on the disk goes through [`LogJob`]; the windows are in `library_dialogs.rs`.

use crate::{
    event_logs::{
        EventLogs,
        filter::FilterDraft,
        library_dialogs::{Form, Prefill},
        library_tree::{self, Item},
        library_words as words, tree,
    },
    look,
};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    menu::{PopupMenu, PopupMenuItem},
};
use gpui_kit::*;
use rsvc_core::{
    event_filter::{Filter, MAX_XML_QUERY_CHARS, Query},
    event_library::{
        self, Folder, ItemId, Library, LibraryChange, PROBLEMS_VIEW, SavedLog, Seen, Shelf, View, ViewDraft,
    },
    log_event::EventTime,
    logs::{LogName, Place},
    model::Loadable,
    source::{Problem, SourceError},
};
use rsvc_engine::{LogAnswer, LogJob, LogRequest};
use rsvc_platform::clock;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The files that hold events.
const LOG_EXTENSIONS: [&str; 3] = ["evtx", "evt", "etl"];
/// Of those that could not be read, how many are named.
const UNREADABLE_SHOWN: usize = 3;

/// Why the open view has not been asked to Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NotYet {
    /// The logs, or the views, are still being read.
    Waiting,
    Cannot(String),
}

/// What to open when the library has been read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Follow {
    View { folder: Folder, name: String },
    File(PathBuf),
}

/// What to do when a change of the files has been made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum After {
    Nothing,
    Open(Follow),
    /// The view was saved with the temporary filter that it had.
    Saved(LogName, Follow),
}

/// Something that the user can do with the views and the saved logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Action {
    NewView(Folder),
    ImportView,
    OpenFile(Folder),
    NewFolder(Shelf, Folder),
    RenameFolder(Shelf, Folder),
    RemoveFolder(Shelf, Folder),
    Edit(Item),
    Copy(Item),
    Export(Item),
    Remove(Item),
}

/// One line of a menu. Without an action it is off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MenuLine {
    pub label: &'static str,
    pub action: Option<Action>,
}

fn line(label: &'static str, action: Action) -> MenuLine {
    MenuLine { label, action: Some(action) }
}

fn line_if(label: &'static str, is_possible: bool, action: Action) -> MenuLine {
    MenuLine { label, action: is_possible.then_some(action) }
}

fn root_folder() -> Folder {
    Folder { is_shared: false, path: Vec::new() }
}

/// What a view asks to Windows. The XML, unless it is too long to be checked as one written by hand and the fields
/// say the same.
fn question_of(draft: &ViewDraft) -> Query {
    match &draft.fields {
        Some(fields) if draft.xml.chars().count() > MAX_XML_QUERY_CHARS => Query::Fields(fields.clone()),
        _ => Query::Xml(draft.xml.clone()),
    }
}

/// The fields of the Filter window for a view.
pub(super) fn draft_of(fields: Option<&Filter>, xml: &str) -> FilterDraft {
    match fields {
        Some(fields) => FilterDraft::from_filter(fields),
        None => FilterDraft { manual_xml: true, xml_text: xml.to_owned(), ..Default::default() },
    }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// A name that Windows accepts for a file.
fn safe_name(name: &str) -> String {
    let forbidden = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let safe: String = name
        .chars()
        .map(|c| if c.is_control() || forbidden.contains(&c) { '_' } else { c })
        .take(80)
        .collect();
    let safe = safe.trim_matches([' ', '.']);
    if safe.is_empty() { "view".into() } else { safe.into() }
}

/// Where the choosers of Windows start. Not looked at on the disk: Windows falls back by itself.
fn documents() -> PathBuf {
    std::env::var_os("USERPROFILE").map_or_else(PathBuf::new, |home| PathBuf::from(home).join("Documents"))
}

impl EventLogs {
    pub(super) fn number(&mut self) -> u64 {
        self.next_number += 1;
        self.next_number
    }

    /// Runs when the window is free: to open or close its dialogs from where there is no window.
    pub(super) fn later(
        &self,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let (window, view) = (self.window, cx.weak_entity());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |this, cx| run(this, window, cx)).ok();
            });
        });
    }

    pub(super) fn view_of(&self, log: &LogName) -> Option<&View> {
        let Place::View(id) = log.place() else { return None };
        self.library.ready()?.views.iter().find(|view| &*view.id.0 == id)
    }

    fn saved_of(&self, id: &ItemId) -> Option<&SavedLog> {
        self.library.ready()?.saved.iter().find(|log| log.id == *id)
    }

    /// As it is called in the tree: never `view:…` nor `file://…`.
    pub(crate) fn place_name(&self, log: &LogName) -> String {
        match log.place() {
            Place::Log(name) => name.to_owned(),
            Place::View(PROBLEMS_VIEW) => words::PROBLEMS.into(),
            Place::View(_) => {
                self.view_of(log).map_or_else(|| words::VIEWS.into(), |view| view.draft.name.clone())
            }
            Place::File(path) => {
                let saved = self
                    .library
                    .ready()
                    .and_then(|library| library.saved.iter().find(|saved| saved.log_name() == *log));
                saved.map_or_else(|| file_name(path), |saved| saved.draft.name.clone())
            }
        }
    }

    fn infos_known(&self) -> bool {
        self.loaded && !self.listing && self.logs.iter().all(|log| !log.info.is_pending())
    }

    /// The question of a view, without the temporary filter.
    pub(super) fn view_query(&self, id: &str) -> Result<Arc<Query>, NotYet> {
        if id == PROBLEMS_VIEW {
            if let Some(problem) = &self.list_error {
                return Err(NotYet::Cannot(crate::event_logs::words::list_failed(problem)));
            }
            if !self.infos_known() {
                return Err(NotYet::Waiting);
            }
            let filter = event_library::problems(&self.logs);
            if filter.logs.is_empty() {
                return Err(NotYet::Cannot(words::NO_ADMIN_LOG.into()));
            }
            return Ok(Arc::new(Query::Fields(filter)));
        }
        match &self.library {
            Loadable::Pending => Err(NotYet::Waiting),
            Loadable::Ready(library) => {
                let view = library.views.iter().find(|view| &*view.id.0 == id);
                let view = view.ok_or_else(|| NotYet::Cannot(words::VIEW_GONE.into()))?;
                Ok(Arc::new(question_of(&view.draft)))
            }
            Loadable::Denied | Loadable::Failed(_) => Err(NotYet::Cannot(words::LIBRARY_UNKNOWN.into())),
        }
    }

    /// What the open place is asked with: the filter, if Windows accepts it, else for a view its own question.
    pub(super) fn effective_query(&self, log: &LogName) -> Option<Arc<Query>> {
        if let Some(filter) = self.filters.get(log).filter(|filter| filter.refused.is_none()) {
            return Some(filter.query.clone());
        }
        match log.place() {
            Place::View(id) => self.view_query(id).ok(),
            Place::Log(_) | Place::File(_) => None,
        }
    }

    /// The fields of the Filter window when there is no temporary filter.
    pub(super) fn base_draft(&self, log: &LogName) -> FilterDraft {
        match log.place() {
            Place::View(PROBLEMS_VIEW) => FilterDraft::from_filter(&event_library::problems(&self.logs)),
            Place::View(_) => self.view_of(log).map_or_else(FilterDraft::default, |view| {
                draft_of(view.draft.fields.as_ref(), &view.draft.xml)
            }),
            Place::Log(_) | Place::File(_) => FilterDraft::default(),
        }
    }

    pub(super) fn draft_now(&self, log: &LogName) -> FilterDraft {
        self.filters.get(log).map_or_else(|| self.base_draft(log), |filter| filter.draft.clone())
    }

    /// Opened by the user, not read again: it is remembered among the places seen.
    pub(super) fn open_place(&mut self, log: LogName, cx: &mut Context<Self>) {
        self.notice = None;
        self.open(log.clone(), false, cx);
        let change = self.number();
        let seen = Seen {
            name: self.place_name(&log).into(),
            log,
            when: EventTime { time: clock::now(), second: 0 },
        };
        (self.ask)(LogJob::Change { change, what: LibraryChange::Seen(seen) });
    }

    /// Asks the view that was waiting for the logs or for the library, if now it can.
    pub(super) fn open_waiting(&mut self, cx: &mut Context<Self>) {
        let (Some(keep_selection), Some(log)) = (self.waiting, self.open_log.clone()) else { return };
        let Place::View(id) = log.place() else { return };
        if self.view_query(id) != Err(NotYet::Waiting) {
            self.open(log, keep_selection, cx);
        }
    }

    /// Nothing is open any more.
    fn close_place(&mut self, cx: &mut Context<Self>) {
        self.opened += 1;
        self.open_log = None;
        self.waiting = None;
        self.cannot_open = None;
        self.refused.clear();
        self.pane_open = false;
        self.lead = None;
        self.lead_read = None;
        self.new_events = 0;
        self.not_watched = None;
        self.stop_find(crate::event_logs::find::FindState::Idle);
        let empty = self.empty_state();
        self.table.update(cx, |table, cx| {
            table.delegate_mut().clear(empty);
            table.clear_selection(cx);
            crate::event_logs::table::refresh(table, cx);
            cx.notify();
        });
        cx.notify();
    }

    fn log_of_item(&self, item: &Item) -> Option<LogName> {
        match item {
            Item::Log(log) => Some(log.clone()),
            Item::Problems => Some(LogName::view(PROBLEMS_VIEW)),
            Item::View(id) => Some(LogName::view(&id.0)),
            Item::Saved(id) => self.saved_of(id).map(SavedLog::log_name),
            Item::Summary | Item::Folder(..) => None,
        }
    }

    /// The row chosen in the tree.
    pub(super) fn activate(&mut self, item: &Item, cx: &mut Context<Self>) {
        match item {
            Item::Summary => {
                if !self.is_summary {
                    self.show_summary(cx);
                }
            }
            item => {
                if let Some(log) = self.log_of_item(item)
                    && (self.is_summary || self.open_log.as_ref() != Some(&log))
                {
                    self.open_place(log, cx);
                }
            }
        }
    }

    /// The row of the tree of what is shown.
    pub(super) fn shown_item_id(&self, cx: &App) -> Option<SharedString> {
        if self.is_summary {
            return Some(library_tree::summary_item_id());
        }
        let log = self.open_log.as_ref()?;
        Some(match log.place() {
            Place::Log(_) => tree::leaf_item_id(log),
            Place::View(PROBLEMS_VIEW) => library_tree::problems_item_id(),
            Place::View(id) => library_tree::view_item_id(&ItemId(id.into())),
            Place::File(_) => {
                // The same file can be in the list twice: the one already chosen stays.
                let chosen = self.chosen_item(cx);
                let is_this = |item: &Item| self.log_of_item(item).as_ref() == Some(log);
                let id = match chosen {
                    Some(Item::Saved(id)) if is_this(&Item::Saved(id.clone())) => id,
                    _ => {
                        let saved = &self.library.ready()?.saved;
                        saved.iter().find(|saved| saved.log_name() == *log)?.id.clone()
                    }
                };
                library_tree::saved_item_id(&id)
            }
        })
    }

    pub(super) fn chosen_item(&self, cx: &App) -> Option<Item> {
        let tree = self.tree.read(cx);
        tree.selected_entry().and_then(|entry| library_tree::item_of(&entry.item().id))
    }

    /// Sends a change of the files, and keeps what to do when it is made.
    pub(super) fn submit(&mut self, what: LibraryChange, after: After) -> u64 {
        let change = self.number();
        self.changes.insert(change, after);
        (self.ask)(LogJob::Change { change, what });
        change
    }

    pub(super) fn on_changed(
        &mut self,
        change: u64,
        result: Result<(), SourceError>,
        cx: &mut Context<Self>,
    ) {
        // Not among them: a place remembered as seen, about which there is nothing to say.
        let Some(after) = self.changes.remove(&change) else { return };
        let editor = self.editor.clone().filter(|editor| editor.read(cx).waiting == Some(change));
        match result {
            Ok(()) => {
                if editor.is_some() {
                    self.editor = None;
                    self.later(cx, |_, window, cx| window.close_dialog(cx));
                }
                match after {
                    After::Nothing => {}
                    After::Open(follow) => self.follow = Some(follow),
                    After::Saved(log, follow) => {
                        self.filters.remove(&log);
                        std::rc::Rc::make_mut(&mut self.filtered_logs).remove(&log);
                        self.follow = Some(follow);
                    }
                }
            }
            Err(error) => {
                let why = words::change_failed(&Problem::from(error));
                match editor {
                    Some(editor) => editor.update(cx, |editor, cx| editor.failed(why, cx)),
                    None => self.notice = Some((why, true)),
                }
            }
        }
    }

    /// The library was read again.
    pub(super) fn on_library(&mut self, result: Result<Library, SourceError>, cx: &mut Context<Self>) {
        let open_view =
            self.open_log.clone().filter(|log| matches!(log.place(), Place::View(id) if id != PROBLEMS_VIEW));
        let before = open_view.as_ref().and_then(|log| self.view_of(log)).cloned();
        self.library = Loadable::from(result);
        let seen = self.library.ready().map(|library| library.seen.clone()).unwrap_or_default();
        self.summary.update(cx, |page, cx| page.set_seen(&seen, cx));

        let followed = self.follow.take().and_then(|follow| match follow {
            Follow::File(file) => Some(LogName::file(&file.to_string_lossy())),
            Follow::View { folder, name } => {
                let views = &self.library.ready()?.views;
                let found = views.iter().find(|view| view.folder == folder && view.draft.name == name);
                found.map(View::log_name)
            }
        });
        if let Some(log) = followed {
            self.open_place(log, cx);
        } else if let (Some(log), Some(before)) = (open_view, before)
            && let Some(library) = self.library.ready()
        {
            match library.views.iter().find(|view| view.id == before.id) {
                Some(now) => {
                    if now.draft.xml != before.draft.xml {
                        self.filters.remove(&log);
                        std::rc::Rc::make_mut(&mut self.filtered_logs).remove(&log);
                        self.open(log, false, cx);
                    }
                }
                // Moved, for example because its folder has another name now.
                None => match library.views.iter().find(|view| view.draft == before.draft).cloned() {
                    Some(moved) => {
                        let moved = moved.log_name();
                        self.open(moved, false, cx);
                    }
                    None => {
                        self.close_place(cx);
                        self.notice = Some((words::VIEW_GONE.into(), false));
                    }
                },
            }
        }
        self.open_waiting(cx);
        self.rebuild_tree(cx);
    }

    pub(super) fn on_library_answer(&mut self, answer: LogAnswer, cx: &mut Context<Self>) {
        match answer {
            LogAnswer::Library(result) => self.on_library(result, cx),
            LogAnswer::Changed { change, result } => self.on_changed(change, result, cx),
            LogAnswer::ViewRead { read, result } => {
                let Some((_, file)) = self.importing.take_if(|(number, _)| *number == read) else { return };
                match result {
                    Ok(view) => {
                        self.later(cx, move |this, window, cx| this.confirm_import(*view, &file, window, cx))
                    }
                    Err(error) => {
                        self.notice = Some((words::import_failed(&Problem::from(error)), true));
                    }
                }
            }
            LogAnswer::ViewWritten { write, result } => {
                let Some((_, file)) = self.exporting.take_if(|(number, _)| *number == write) else { return };
                self.notice = Some(match result {
                    Ok(()) => (words::exported(&file), false),
                    Err(error) => (words::export_failed(&Problem::from(error)), true),
                });
            }
            _ => {}
        }
    }

    /// The user confirms the name and the folder of a view read from a file.
    fn confirm_import(&mut self, view: ViewDraft, file: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let name = if view.name.trim().is_empty() {
            file.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
        } else {
            view.name.clone()
        };
        let prefill = Prefill {
            name,
            description: view.description,
            question: Some((view.xml, view.fields)),
            ..Default::default()
        };
        self.show_editor(Form::View { id: None }, prefill, window, cx);
    }

    /// "Problems of this PC" as a view, to copy or export it.
    fn problems_draft(&self) -> Option<ViewDraft> {
        let Ok(query) = self.view_query(PROBLEMS_VIEW) else { return None };
        let Query::Fields(fields) = &*query else { return None };
        Some(ViewDraft {
            name: words::PROBLEMS.into(),
            description: words::PROBLEMS_ABOUT.into(),
            xml: fields.to_xml(&LogName::view(PROBLEMS_VIEW)),
            fields: Some(fields.clone()),
        })
    }

    fn view_item(&self, item: &Item) -> Option<(ViewDraft, Folder)> {
        match item {
            Item::Problems => Some((self.problems_draft()?, root_folder())),
            Item::View(id) => {
                let view = self.library.ready()?.views.iter().find(|view| view.id == *id)?;
                Some((view.draft.clone(), view.folder.clone()))
            }
            _ => None,
        }
    }

    /// What can be done with a row of the tree, and why the rest cannot.
    pub(super) fn menu_lines(&self, item: &Item) -> (Vec<MenuLine>, Option<&'static str>) {
        match item {
            Item::Summary | Item::Log(_) => (Vec::new(), None),
            Item::Problems => {
                let is_known = self.problems_draft().is_some();
                let lines = vec![
                    line_if(words::COPY_VIEW, is_known, Action::Copy(item.clone())),
                    line_if(words::EXPORT, is_known, Action::Export(item.clone())),
                ];
                (lines, Some(words::PROBLEMS_NOTE))
            }
            Item::View(id) => {
                let view =
                    self.library.ready().and_then(|library| library.views.iter().find(|view| view.id == *id));
                let Some(view) = view else { return (Vec::new(), None) };
                let own = !view.folder.is_shared;
                let lines = vec![
                    line_if(words::EDIT, own, Action::Edit(item.clone())),
                    line(words::COPY_VIEW, Action::Copy(item.clone())),
                    line(words::EXPORT, Action::Export(item.clone())),
                    line_if(words::DELETE_VIEW, own, Action::Remove(item.clone())),
                ];
                (lines, (!own).then_some(words::SHARED_NOTE))
            }
            Item::Saved(id) => {
                let Some(saved) = self.saved_of(id) else { return (Vec::new(), None) };
                let own = !saved.folder.is_shared;
                let mut lines = vec![line_if(words::EDIT_LOG, own, Action::Edit(item.clone()))];
                if !own {
                    lines.push(line(words::COPY_TO_MINE, Action::Copy(item.clone())));
                }
                lines.push(line_if(words::REMOVE_LOG, own, Action::Remove(item.clone())));
                (lines, (!own).then_some(words::SHARED_NOTE))
            }
            Item::Folder(shelf, folder) => {
                let (shelf, own) = (*shelf, !folder.is_shared);
                let mut lines = match shelf {
                    Shelf::Views => vec![line_if(words::NEW_VIEW, own, Action::NewView(folder.clone()))],
                    Shelf::SavedLogs => {
                        vec![line_if(words::OPEN_LOG_FILE, own, Action::OpenFile(folder.clone()))]
                    }
                };
                if shelf == Shelf::Views && folder.path.is_empty() && own {
                    lines.push(line(words::IMPORT_VIEW, Action::ImportView));
                }
                lines.push(line_if(words::NEW_FOLDER, own, Action::NewFolder(shelf, folder.clone())));
                if !folder.path.is_empty() {
                    let rename = Action::RenameFolder(shelf, folder.clone());
                    let remove = Action::RemoveFolder(shelf, folder.clone());
                    lines.push(line_if(words::RENAME_FOLDER, own, rename));
                    lines.push(line_if(words::REMOVE_FOLDER, own, remove));
                }
                (lines, (!own).then_some(words::SHARED_NOTE))
            }
        }
    }

    pub(super) fn run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        match action {
            Action::NewView(folder) => {
                let prefill = Prefill { folder: folder.path, ..Default::default() };
                self.show_editor(Form::View { id: None }, prefill, window, cx);
            }
            Action::ImportView => self.choose_view_file(cx),
            Action::OpenFile(folder) => self.choose_log_file(folder, cx),
            Action::NewFolder(shelf, parent) => {
                let form = Form::NewFolder { shelf, parent };
                self.show_editor(form, Prefill::default(), window, cx);
            }
            Action::RenameFolder(shelf, folder) => {
                let name = folder.path.last().map_or_else(String::new, |name| name.to_string());
                let form = Form::RenameFolder { shelf, folder };
                self.show_editor(form, Prefill { name, ..Default::default() }, window, cx);
            }
            Action::RemoveFolder(shelf, folder) => {
                let name = folder.path.last().map_or_else(String::new, |name| name.to_string());
                let message = match shelf {
                    Shelf::Views => words::remove_view_folder(&name),
                    Shelf::SavedLogs => words::remove_log_folder(&name),
                };
                let form = Form::Remove {
                    what: LibraryChange::RemoveFolder(shelf, folder),
                    title: words::TITLE_REMOVE_FOLDER,
                    button: words::REMOVE,
                    message,
                };
                self.show_editor(form, Prefill::default(), window, cx);
            }
            Action::Edit(item) => self.edit_item(&item, window, cx),
            Action::Copy(item) => self.copy_item(&item, window, cx),
            Action::Export(item) => {
                if let Some((draft, _)) = self.view_item(&item) {
                    self.export_view(draft, cx);
                }
            }
            Action::Remove(item) => self.remove_item(&item, window, cx),
        }
    }

    fn edit_item(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        match item {
            Item::View(id) => {
                let Some((view, folder)) = self.view_item(item) else { return };
                let prefill = Prefill {
                    name: view.name,
                    description: view.description,
                    folder: folder.path,
                    question: Some((view.xml, view.fields)),
                    title: None,
                };
                self.show_editor(Form::View { id: Some(id.clone()) }, prefill, window, cx);
            }
            Item::Saved(id) => {
                let Some(saved) = self.saved_of(id).cloned() else { return };
                let prefill = Prefill {
                    name: saved.draft.name,
                    description: saved.draft.description,
                    folder: saved.folder.path,
                    ..Default::default()
                };
                let form = Form::Log { id: Some(saved.id), file: saved.draft.file };
                self.show_editor(form, prefill, window, cx);
            }
            _ => {}
        }
    }

    fn copy_item(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        if let Item::Saved(id) = item {
            let Some(saved) = self.saved_of(id).cloned() else { return };
            let prefill = Prefill {
                name: saved.draft.name,
                description: saved.draft.description,
                ..Default::default()
            };
            let form = Form::Log { id: None, file: saved.draft.file };
            self.show_editor(form, prefill, window, cx);
            return;
        }
        let Some((view, folder)) = self.view_item(item) else { return };
        let prefill = Prefill {
            name: words::copy_name(&view.name),
            description: view.description,
            folder: if folder.is_shared { Vec::new() } else { folder.path },
            question: Some((view.xml, view.fields)),
            title: None,
        };
        self.show_editor(Form::View { id: None }, prefill, window, cx);
    }

    fn remove_item(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let (id, title, button, message) = match item {
            Item::View(id) => {
                let Some((view, _)) = self.view_item(item) else { return };
                (id, words::TITLE_DELETE_VIEW, words::DELETE, words::delete_view(&view.name))
            }
            Item::Saved(id) => {
                let Some(saved) = self.saved_of(id) else { return };
                (id, words::TITLE_REMOVE_LOG, words::REMOVE, words::remove_log(&saved.draft.name))
            }
            _ => return,
        };
        let form = Form::Remove { what: LibraryChange::Remove(id.clone()), title, button, message };
        self.show_editor(form, Prefill::default(), window, cx);
    }

    fn export_view(&mut self, view: ViewDraft, cx: &mut Context<Self>) {
        let suggested = format!("{}.xml", safe_name(&view.name));
        let receiver = cx.prompt_for_new_path(&documents(), Some(&suggested));
        cx.spawn(async move |this, cx| {
            let answer = receiver.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(Ok(Some(file))) => {
                        let write = this.number();
                        this.exporting = Some((write, file_name(&file.to_string_lossy())));
                        (this.ask)(LogJob::WriteView { write, view: Box::new(view), file });
                    }
                    Ok(Err(error)) => {
                        this.notice = Some((words::chooser_failed(&error.to_string()), true));
                    }
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks Windows for one file, and gives it to `chosen`.
    pub(super) fn choose_file(
        &mut self,
        chosen: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let receiver = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let answer = receiver.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(Ok(Some(files))) => {
                        if let Some(file) = files.into_iter().next() {
                            chosen(this, file, cx);
                        }
                    }
                    Ok(Err(error)) => {
                        this.notice = Some((words::chooser_failed(&error.to_string()), true));
                    }
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_view_file(&mut self, cx: &mut Context<Self>) {
        self.choose_file(
            |this, file, _| {
                let read = this.number();
                this.importing = Some((read, file.clone()));
                (this.ask)(LogJob::ReadView { read, file });
            },
            cx,
        );
    }

    fn choose_log_file(&mut self, folder: Folder, cx: &mut Context<Self>) {
        self.choose_file(
            move |this, file, cx| {
                let is_log = file.extension().is_some_and(|extension| {
                    LOG_EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known))
                });
                if !is_log {
                    this.notice = Some((words::WRONG_FILE.into(), true));
                    return;
                }
                let prefill = Prefill {
                    name: file.file_stem().map_or_else(String::new, |it| it.to_string_lossy().into_owned()),
                    folder: folder.path,
                    ..Default::default()
                };
                let form = Form::Log { id: None, file };
                this.later(cx, move |this, window, cx| this.show_editor(form, prefill, window, cx));
            },
            cx,
        );
    }

    /// Whether the temporary filter of this view is being saved.
    pub(super) fn is_saving(&self, log: &LogName) -> bool {
        self.changes.values().any(|after| matches!(after, After::Saved(saving, _) if saving == log))
    }

    /// The filter of the open place as the question of a view.
    fn question_from_filter(&self, log: &LogName) -> Result<(String, Option<Filter>), String> {
        let mut draft = self.draft_now(log);
        if !draft.manual_xml && draft.logs.is_empty() && !matches!(log.place(), Place::View(_)) {
            draft.logs = vec![log.clone()];
        }
        draft.view_question(&LogName::view("new"))
    }

    pub(super) fn save_as_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else { return };
        self.notice = None;
        match self.question_from_filter(&log) {
            Ok(question) => {
                let prefill = Prefill {
                    question: Some(question),
                    title: Some(words::TITLE_SAVE_AS_VIEW),
                    ..Default::default()
                };
                self.show_editor(Form::View { id: None }, prefill, window, cx);
            }
            Err(why) => self.notice = Some((why, true)),
        }
        cx.notify();
    }

    /// Puts the temporary filter in the open view.
    pub(super) fn save_view(&mut self, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else { return };
        let Some(view) = self.view_of(&log).cloned() else { return };
        if view.folder.is_shared || self.is_saving(&log) {
            return;
        }
        self.notice = None;
        match self.question_from_filter(&log) {
            Ok((xml, fields)) => {
                let follow = Follow::View { folder: view.folder.clone(), name: view.draft.name.clone() };
                let draft = ViewDraft { xml, fields, ..view.draft };
                let what =
                    LibraryChange::SaveView { id: Some(view.id), folder: view.folder, view: Box::new(draft) };
                self.submit(what, After::Saved(log, follow));
            }
            Err(why) => self.notice = Some((why, true)),
        }
        cx.notify();
    }

    /// What the menu of a row holds, but for the logs.
    pub(super) fn fill_library_menu(
        menu: PopupMenu,
        lines: Vec<MenuLine>,
        note: Option<&'static str>,
        view: &WeakEntity<Self>,
    ) -> PopupMenu {
        let menu = lines.into_iter().fold(menu, |menu, line| {
            let item = PopupMenuItem::new(line.label).disabled(line.action.is_none());
            let Some(action) = line.action else { return menu.item(item) };
            let view = view.clone();
            menu.item(item.on_click(move |_, window, cx| {
                let action = action.clone();
                view.update(cx, |this, cx| this.run(action, window, cx)).ok();
            }))
        });
        match note {
            Some(note) => menu.separator().item(PopupMenuItem::label(note)),
            None => menu,
        }
    }

    /// What could not be read of the views and saved logs, under the tree: never shown as if there were none.
    pub(super) fn render_library_notes(&self, cx: &App) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let column = div().w_full().flex_none().p_2().debug_selector(|| "library-note".into());
        match &self.library {
            Loadable::Pending => Some(column.text_xs().text_color(muted).child(words::READING_LIBRARY)),
            Loadable::Ready(library) if library.unreadable.is_empty() => None,
            Loadable::Ready(library) => {
                let count = library.unreadable.len();
                let named = library.unreadable.iter().take(UNREADABLE_SHOWN);
                let mut text = words::unreadable(count);
                for (file, problem) in named {
                    text.push_str(&format!("\n{}: {problem}", file_name(file)));
                }
                if count > UNREADABLE_SHOWN {
                    text.push_str(&format!("\n{}", words::and_more(count - UNREADABLE_SHOWN)));
                }
                Some(column.child(look::notice("library-unreadable", text, true, cx)))
            }
            unreadable => {
                let why = crate::text::loadable(unreadable, |_| String::new());
                Some(column.child(look::notice("library-failed", words::library_failed(&why), true, cx)))
            }
        }
    }

    pub(super) fn refresh_info(&self, log: &LogName) {
        // A view is not a log: Windows says nothing about it.
        if !matches!(log.place(), Place::View(_)) {
            (self.send)(LogRequest::Info(log.clone()));
        }
    }
}
