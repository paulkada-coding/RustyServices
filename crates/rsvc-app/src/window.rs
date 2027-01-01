//! The main window: a tab for each kind of entry, search and filters, the list, the details and a status bar.

#[path = "bulk.rs"]
mod bulk;
#[path = "filters.rs"]
mod filters;
#[path = "panel.rs"]
pub mod panel;
#[path = "rail.rs"]
mod rail;
#[path = "settings.rs"]
mod settings;
#[path = "task_editor.rs"]
mod task_editor;
#[path = "updates.rs"]
mod updates;

use crate::{
    actions::{self, Action, Actions, Actor},
    details::Details,
    event_logs::{self, EventLogs, changes::LogsEvent},
    history, icons,
    link::{Link, Replace, SaveEnglish},
    look,
    preview::{self, Goal, Preview},
    properties::{self, Properties},
    records,
    registry::{self, Registry},
    sized_panel::{Edge, SizedPanel, Usual},
    status_bar,
    table::{self, EntryList},
    text,
};
use gpui_kit::base::SelectionChange;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, TitleBar,
    button::{Button, ButtonGroup, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    resizable::{h_resizable, resizable_panel},
    table::{DataTable, TableEvent, TableState},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    change::{Change, Offers},
    english::EnglishServices,
    logs::LogName,
    model::{Changes, Progress, Snapshot},
    outline::View,
    row::{EntryId, EntryKind, start_text},
    source::Problem,
    task_event::EventKind,
    time::LocalTime,
    view::{Filter, Query},
};
use rsvc_engine::Request;
use rsvc_platform::{
    approval::let_others_come_forward,
    clock, console,
    console::Console,
    instance::Show,
    replacement::{Consoles, Replacement},
    shell::show_in_folder,
};
use std::{collections::HashSet, rc::Rc};
use task_editor::TaskEditor;
use updates::Updater;

/// Above the dialogs, which have less than this: the window can be moved and closed while one is open.
const TITLE_BAR_PRIORITY: usize = 1_000_000;

const CONTEXT: &str = "MainWindow";
/// The context names are those of the widgets of `gpui-component`.
const IN_LIST: &str = "MainWindow > DataTable";
const IN_SEARCH: &str = "MainWindow > Input";

actions!(
    main_window,
    [
        FocusSearch,
        FocusList,
        Back,
        ShowServices,
        ShowTasks,
        ShowStartup,
        ShowEventLogs,
        ShowRegistry,
        SwitchKind,
        ToggleHideWindows,
        ToggleDetails,
        ShowProperties,
        NewTask,
        GoIn,
        GoOut,
        RefreshAll,
        UndoLast
    ]
);

/// To be called after `gpui_kit::init`: the last binding wins, and some keys already mean something to the widgets.
/// As wide as the window allows: in one of usual size, what the longest line of buttons needs.
const DETAILS_WIDTH: Usual = Usual { share: 0.25, opens_from: px(400.), least: px(300.), most: 0.5 };
/// Of the height of the window, for all that Windows recorded.
const RECORDS_OPEN: f32 = 0.35;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-f", FocusSearch, Some(CONTEXT)),
        KeyBinding::new("ctrl-1", ShowServices, Some(CONTEXT)),
        KeyBinding::new("ctrl-2", ShowTasks, Some(CONTEXT)),
        KeyBinding::new("ctrl-3", ShowStartup, Some(CONTEXT)),
        KeyBinding::new("ctrl-4", ShowEventLogs, Some(CONTEXT)),
        KeyBinding::new("ctrl-5", ShowRegistry, Some(CONTEXT)),
        KeyBinding::new("ctrl-tab", SwitchKind, Some(CONTEXT)),
        KeyBinding::new("ctrl-h", ToggleHideWindows, Some(CONTEXT)),
        KeyBinding::new("ctrl-h", ToggleHideWindows, Some(IN_SEARCH)),
        KeyBinding::new("f5", RefreshAll, Some(CONTEXT)),
        // In the search box these keys undo the typing.
        KeyBinding::new("ctrl-z", UndoLast, Some(CONTEXT)),
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("escape", Back, Some(IN_LIST)),
        KeyBinding::new("escape", Back, Some(IN_SEARCH)),
        KeyBinding::new("enter", ToggleDetails, Some(IN_LIST)),
        // As in the windows of Windows.
        KeyBinding::new("alt-enter", ShowProperties, Some(CONTEXT)),
        KeyBinding::new("alt-enter", ShowProperties, Some(IN_LIST)),
        KeyBinding::new("ctrl-n", NewTask, Some(CONTEXT)),
        KeyBinding::new("right", GoIn, Some(IN_LIST)),
        KeyBinding::new("left", GoOut, Some(IN_LIST)),
        KeyBinding::new("enter", FocusList, Some(IN_SEARCH)),
        KeyBinding::new("down", FocusList, Some(IN_SEARCH)),
    ]);
    event_logs::bind_keys(cx);
    registry::bind_keys(cx);
}

pub struct MainWindow {
    pub(crate) history_filter: history::Filter,
    /// The width of the details, as the user left it.
    details_width: SizedPanel,
    /// Of the selected entry in the event logs. While it is being read, as for the entry before.
    has_events: bool,
    /// As above: whether something was recorded besides the summary.
    has_more: bool,
    /// Whether all that was recorded is shown, for every entry, or only the summary.
    records_open: bool,
    table: Entity<TableState<EntryList>>,
    search: Entity<InputState>,
    /// The tab whose hint the search box has.
    search_hint_for: EntryKind,
    event_logs: Entity<EventLogs>,
    logs_shown: bool,
    registry: Entity<Registry>,
    registry_shown: bool,
    /// Deferred focus to the table when `set_kind` left the registry tab without a window handle.
    focus_table_next: bool,
    /// What is shown: `arrived`, or the same with the services in English.
    snapshot: Snapshot,
    arrived: Snapshot,
    english_services: EnglishServices,
    english: bool,
    save_english: SaveEnglish,
    /// When the last read of everything ended.
    read_at: Option<LocalTime>,
    selected: Option<EntryId>,
    /// What was selected in each of the other tabs.
    selected_before: [Option<EntryId>; EntryKind::COUNT],
    /// The user wants the details, whenever there is a selected entry.
    details_open: bool,
    /// The recorded problem whose times are shown.
    open_record: Option<records::Open>,
    /// Something the user asked for that did not work.
    notice: Option<String>,
    /// Alive while its dialog is open.
    preview: Option<WeakEntity<Preview>>,
    properties: Option<WeakEntity<Properties>>,
    editor: Option<WeakEntity<TaskEditor>>,
    /// The change whose new task was selected: only once, then the user chooses.
    selected_creation: Option<u64>,
    send: Rc<dyn Fn(Request)>,
    /// Otherwise the changes can only be previewed.
    can_change: bool,
    replace: Replace,
    /// Whether the app opens in place of the Windows consoles. `None`: not known.
    replacement: Option<Replacement>,
    updates: Updater,
    /// The last change whose result the user has closed.
    closed_change: Option<u64>,
    /// The changes for several tasks, still to make.
    bulk: bulk::Queue,
    _receiver: Task<()>,
    _registry_receiver: Task<()>,
    _registry_long_receiver: Task<()>,
    _registry_remembered_receiver: Option<Task<()>>,
    _subscriptions: [Subscription; 7],
}

impl MainWindow {
    pub fn new(link: Link, window: &mut Window, cx: &mut Context<Self>) -> Self {
        look::apply(window, cx);
        let Link {
            snapshots,
            send,
            log_updates,
            send_log,
            log_work,
            open_page,
            load_columns,
            save_columns,
            english,
            save_english,
            registry_answers,
            ask_registry,
            registry_long_answers,
            ask_registry_long,
            registry_remembered,
            new_registry,
            can_change,
            replace,
            updates,
            is_new,
        } = link;
        let event_logs = cx.new(|cx| {
            let reading = (log_updates, send_log);
            EventLogs::new(reading, log_work, open_page, load_columns, save_columns, window, cx)
        });
        let mut list = EntryList::new(send.clone());
        let view = cx.weak_entity();
        let open_regedit: registry::OpenEditor = {
            let view = view.clone();
            Rc::new(move |_, cx| {
                view.update(cx, |this, cx| this.open_outside(console::open_registry_editor, cx)).ok();
            })
        };
        let (remembered_send, remembered_flush, remembered_events) = match registry_remembered {
            Some(rem) => (Some(rem.send), Some(rem.flush), Some(rem.events)),
            None => (None, None, None),
        };
        let new_window_cb =
            new_registry.map(|make_link| registry::window::opener(make_link, open_regedit.clone()));
        let registry = cx.new(|cx| {
            let mut reg =
                Registry::new(ask_registry, ask_registry_long, window, cx).on_open_editor(open_regedit);
            if let (Some(send), Some(flush)) = (remembered_send, remembered_flush) {
                reg = reg.on_remembered(send, flush, cx);
            }
            if let Some(open) = new_window_cb {
                reg = reg.on_new_window(open);
            }
            reg
        });
        let registry_remembered_receiver = remembered_events.map(|events| {
            let rem_entity = registry.downgrade();
            window.spawn(cx, async move |cx| {
                while let Ok(event) = events.recv().await {
                    let ok = cx.update(|window, cx| {
                        rem_entity.update(cx, |reg, cx| reg.receive_remembered(event, window, cx)).is_ok()
                    });
                    if !ok.unwrap_or(false) {
                        break;
                    }
                }
            })
        });
        let registry_entity = registry.downgrade();
        let registry_receiver = window.spawn(cx, async move |cx| {
            while let Ok(answer) = registry_answers.recv().await {
                let ok = cx.update(|window, cx| {
                    registry_entity.update(cx, |reg, cx| reg.receive(answer, window, cx)).is_ok()
                });
                if !ok.unwrap_or(false) {
                    break;
                }
            }
        });
        let long_entity = registry.downgrade();
        let registry_long_receiver = window.spawn(cx, async move |cx| {
            while let Ok(answer) = registry_long_answers.recv().await {
                let ok = cx.update(|window, cx| {
                    long_entity.update(cx, |reg, cx| reg.receive_long(answer, window, cx)).is_ok()
                });
                if !ok.unwrap_or(false) {
                    break;
                }
            }
        });
        list.menu = Some(Rc::new(move |entry, menu, cx| match view.upgrade() {
            Some(this) => {
                let act = Self::actor(view.clone(), entry.clone());
                actions::menu(&this.read(cx).snapshot, entry, menu, act)
            }
            None => menu,
        }));
        let table = cx.new(|cx| {
            TableState::new(list, window, cx).col_selectable(false).loop_selection(false).multiple(true)
        });
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(text::search_hint(EntryKind::Service)));
        // From the start the arrows move in the list, and typing searches.
        table.focus_handle(cx).focus(window, cx);

        let subscriptions = [
            cx.subscribe_in(&event_logs, window, |this, _, event, window, cx| {
                this.on_logs(event, window, cx)
            }),
            cx.subscribe(&table, Self::on_table_event),
            // A row added to the selection or taken from it.
            cx.subscribe(&table.read(cx).selection_events().clone(), |this, _, _: &SelectionChange, cx| {
                this.on_selection_change(cx)
            }),
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = search.read(cx).value();
                    this.change_query(cx, |query| query.set_search(&value));
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                look::apply(window, cx);
            }),
            cx.observe_window_visibility(window, |this, visibility, _, _| {
                (this.send)(Request::Visible(visibility.is_visible()));
            }),
            cx.observe_window_activation(window, |this, window, _| {
                let is_active = window.is_window_active();
                // The request for a password closed, but another one follows if the password was wrong.
                if is_active && this.snapshot.changes.running.is_some() {
                    let_others_come_forward();
                }
                (this.send)(Request::Active(is_active));
            }),
        ];
        let updates = Updater::new(updates, is_new, cx);
        let early = snapshots.try_recv().ok();
        let receiver = cx.spawn(async move |this, cx| {
            while let Ok(mut snapshot) = snapshots.recv().await {
                // Only the last one matters, if several arrived while the window was busy.
                while let Ok(newer) = snapshots.try_recv() {
                    snapshot = newer;
                }
                if this.update(cx, |this, cx| this.show(snapshot, cx)).is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            details_width: SizedPanel::new(Edge::Right, DETAILS_WIDTH, cx),
            has_events: true,
            has_more: false,
            records_open: false,
            history_filter: history::Filter::default(),
            table,
            search,
            search_hint_for: EntryKind::Service,
            event_logs,
            logs_shown: false,
            registry,
            registry_shown: false,
            focus_table_next: false,
            snapshot: Snapshot::default(),
            arrived: Snapshot::default(),
            english_services: EnglishServices::default(),
            english,
            save_english,
            read_at: None,
            selected: None,
            selected_before: Default::default(),
            details_open: true,
            open_record: None,
            notice: None,
            preview: None,
            properties: None,
            editor: None,
            selected_creation: None,
            send,
            can_change,
            replace,
            replacement: None,
            updates,
            closed_change: None,
            bulk: Default::default(),
            _receiver: receiver,
            _registry_receiver: registry_receiver,
            _registry_long_receiver: registry_long_receiver,
            _registry_remembered_receiver: registry_remembered_receiver,
            _subscriptions: subscriptions,
        };
        // The engine started before the window, so the first frame already has something to show.
        if let Some(snapshot) = early {
            this.show(snapshot, cx);
        }
        this.replace_consoles(None, cx);
        this
    }

    #[cfg(any(test, feature = "bench"))]
    pub fn table(&self) -> &Entity<TableState<EntryList>> {
        &self.table
    }

    #[cfg(test)]
    pub fn registry(&self) -> &Entity<Registry> {
        &self.registry
    }

    #[cfg(test)]
    pub fn registry_shown(&self) -> bool {
        self.registry_shown
    }

    #[cfg(test)]
    pub fn event_logs(&self) -> &Entity<EventLogs> {
        &self.event_logs
    }

    #[cfg(test)]
    pub fn logs_shown(&self) -> bool {
        self.logs_shown
    }

    #[cfg(feature = "bench")]
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn show(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let is_complete = |snapshot: &Snapshot| {
            let complete =
                |progress: &Progress| progress.listed && !progress.reading && progress.problem.is_none();
            [&snapshot.services_progress, &snapshot.tasks_progress, &snapshot.startup_progress]
                .into_iter()
                .all(complete)
        };
        if is_complete(&snapshot) && !is_complete(&self.snapshot) {
            self.read_at = Some(clock::now());
        }
        self.english_services.update(&snapshot);
        self.event_logs.update(cx, |logs, cx| logs.on_snapshot(&snapshot, cx));
        self.arrived = snapshot;
        self.put_in_words(cx);
        self.select_created(cx);
        self.continue_update(cx);
        self.continue_bulk(cx);
        if let Some(preview) = self.preview.as_ref().and_then(WeakEntity::upgrade) {
            preview.update(cx, |preview, cx| {
                preview.update(&self.snapshot);
                cx.notify();
            });
        }
    }

    /// Shows what arrived, in the language that was chosen.
    fn put_in_words(&mut self, cx: &mut Context<Self>) {
        self.snapshot = self.arrived.clone();
        if self.english {
            self.english_services.apply(&mut self.snapshot);
        }
        self.change_list(cx, |list, snapshot| list.update(snapshot));
    }

    fn toggle_english(&mut self, cx: &mut Context<Self>) {
        self.english = !self.english;
        self.put_in_words(cx);
        let (save, english) = (self.save_english.clone(), self.english);
        cx.background_spawn(async move { save(english) }).detach();
    }

    pub fn change_query(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Query)) {
        self.change_list(cx, |list, _| list.change_query(change));
    }

    fn change_list(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut EntryList, &Snapshot)) {
        self.table.update(cx, |table, cx| {
            change(table.delegate_mut(), &self.snapshot);
            table::refresh(table, cx);
            cx.notify();
        });
        cx.notify();
    }

    fn on_table_event(
        &mut self,
        table: Entity<TableState<EntryList>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::SelectRow(line) => {
                // Headings and folders can be selected, for the keyboard, but there is nothing to say or do about them.
                self.selected = table.read(cx).delegate().row(*line).map(|row| row.id.clone());
            }
            TableEvent::DoubleClickedRow(line) if table.read(cx).delegate().row(*line).is_some() => {
                self.details_open = true;
            }
            TableEvent::ClearSelection => self.selected = None,
            _ => return,
        }
        self.details_changed(cx);
    }

    /// With Ctrl a line can be taken away, and the table still calls it the current one.
    fn on_selection_change(&mut self, cx: &mut Context<Self>) {
        let table = self.table.read(cx);
        let lines = table.selected_rows(cx);
        if lines.len() < 2 {
            let selected = lines.first().and_then(|&line| Some(table.delegate().row(line)?.id.clone()));
            if self.selected != selected {
                self.selected = selected;
                self.details_changed(cx);
            }
        }
        cx.notify();
    }

    /// The selected entry is read often only while its details can be seen.
    fn details_changed(&mut self, cx: &mut Context<Self>) {
        (self.send)(Request::Select(self.selected.clone().filter(|_| self.details_open)));
        cx.notify();
    }

    fn details(&self, cx: &App) -> Option<Details> {
        // Also while they close.
        let selected =
            self.selected.as_ref().filter(|_| self.details_open || self.details_width.is_seen())?;
        Details::new(&self.snapshot, selected, self.table.read(cx).delegate().find(selected))
    }

    fn kind(&self, cx: &App) -> EntryKind {
        self.table.read(cx).delegate().query().kind
    }

    /// The tab that was asked for by who opened the app.
    pub fn show_kind(&mut self, show: Show, window: &mut Window, cx: &mut Context<Self>) {
        match show {
            Show::Window => {}
            Show::Services => self.open_kind(EntryKind::Service, window, cx),
            Show::Tasks => self.open_kind(EntryKind::Task, window, cx),
            Show::EventLogs => self.show_event_logs(window, cx),
        }
    }

    /// Each tab finds again the entry that was selected there.
    fn set_kind(&mut self, kind: EntryKind, cx: &mut Context<Self>) {
        let was_elsewhere = !self.list_shown();
        if was_elsewhere {
            self.leave_page(cx);
            self.focus_table_next = true;
        }
        let before = self.kind(cx);
        if before == kind {
            if was_elsewhere {
                self.details_changed(cx);
            }
            return;
        }
        self.change_query(cx, |query| query.set_kind(kind));
        self.selected_before[before as usize] = self.selected.take();
        self.selected = self.selected_before[kind as usize].take();
        let line = self.selected.as_ref().and_then(|id| self.table.read(cx).delegate().line_of(id));
        self.table.update(cx, |table, cx| {
            table.clear_selection(cx);
            if let Some(line) = line {
                table.set_selected_row(line, cx);
            }
            table.scroll_to_row(line.unwrap_or(0), cx);
        });
        if line.is_none() {
            self.selected = None;
        }
        self.details_changed(cx);
    }

    /// Choosing the active filter again removes it.
    fn toggle_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.change_query(cx, |query| query.filter = (query.filter != Some(filter)).then_some(filter));
    }

    fn toggle_hide_windows(&mut self, cx: &mut Context<Self>) {
        self.change_query(cx, |query| query.hide_windows = !query.hide_windows);
    }

    /// Whether one of the lists is open, and not the logs or the registry.
    fn list_shown(&self) -> bool {
        !self.logs_shown && !self.registry_shown
    }

    /// Closes the logs or the registry, if one of them is open.
    fn leave_page(&mut self, cx: &mut Context<Self>) {
        self.logs_shown = false;
        if std::mem::take(&mut self.registry_shown) {
            self.registry.update(cx, |reg, cx| reg.leave(cx));
        }
    }

    /// As [`Self::set_kind`]; the keyboard comes back from the logs or the registry, which are no longer drawn.
    fn open_kind(&mut self, kind: EntryKind, window: &mut Window, cx: &mut Context<Self>) {
        let was_elsewhere = !self.list_shown();
        self.set_kind(kind, cx);
        if was_elsewhere {
            self.focus_table_next = false;
            self.table.update(cx, |table, cx| table.focus_handle(cx).focus(window, cx));
        }
    }

    fn show_event_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logs_shown {
            return;
        }
        self.leave_page(cx);
        self.logs_shown = true;
        self.focus_table_next = false;
        (self.send)(Request::Select(None));
        self.event_logs.update(cx, |logs, cx| {
            logs.on_show(cx);
            logs.focus(window, cx);
        });
        cx.notify();
    }

    fn show_events_of_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.selected.as_ref();
        if let Some(about) = entry.and_then(|entry| records::about(&self.snapshot, entry)) {
            self.show_event_logs(window, cx);
            self.event_logs.update(cx, |logs, cx| logs.show_about(about, window, cx));
        }
    }

    fn show_registry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.registry_shown {
            return;
        }
        self.leave_page(cx);
        self.registry_shown = true;
        self.focus_table_next = false;
        (self.send)(Request::Select(None));
        self.registry.update(cx, |reg, cx| reg.show(window, cx));
        cx.notify();
    }

    fn show_in_registry(
        &mut self,
        target: rsvc_core::registry::target::RegistryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.logs_shown = false;
        self.registry_shown = true;
        self.focus_table_next = false;
        (self.send)(Request::Select(None));
        self.registry.update(cx, |reg, cx| reg.show_target(target, window, cx));
        cx.notify();
    }

    fn switch_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.registry_shown {
            self.open_kind(EntryKind::Service, window, cx);
        } else if self.logs_shown {
            self.show_registry(window, cx);
        } else if self.kind(cx) == EntryKind::Startup {
            self.show_event_logs(window, cx);
        } else {
            self.open_kind(self.kind(cx).following(), window, cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.registry_shown {
            self.registry.update(cx, |reg, cx| reg.refresh(cx));
            return;
        }
        if self.logs_shown {
            self.event_logs.update(cx, |logs, cx| logs.refresh(cx));
            return;
        }
        self.notice = None;
        (self.send)(Request::Refresh);
        cx.notify();
    }

    fn focus_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.focus_handle(cx).focus(window, cx);
            if table.selected_row().is_none()
                && let Some(line) = table.delegate().first_entry()
            {
                table.set_selected_row(line, cx);
                table.scroll_to_row(line, cx);
            }
        });
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.change_list(cx, |list, _| list.set_view(view));
        self.table.update(cx, |table, cx| {
            if let Some(line) = table.selected_row() {
                table.scroll_to_row(line, cx);
            }
        });
    }

    /// Opens or closes the selected line, or moves to the one that `go` says.
    fn go(&mut self, cx: &mut Context<Self>, go: impl FnOnce(&mut EntryList, usize) -> Option<usize>) {
        self.table.update(cx, |table, cx| {
            let Some(selected) = table.selected_row() else {
                return;
            };
            if let Some(line) = go(table.delegate_mut(), selected) {
                table.set_selected_row(line, cx);
                table.scroll_to_row(line, cx);
            }
            table::refresh(table, cx);
            cx.notify();
        });
    }

    /// On a heading or a folder, opens or closes it.
    fn toggle_details(&mut self, cx: &mut Context<Self>) {
        let list = self.table.read(cx);
        let heading = list.selected_row().filter(|line| list.delegate().row(*line).is_none());
        if let Some((branch, _)) = heading.and_then(|line| list.delegate().branch(line)) {
            self.change_list(cx, |list, _| list.toggle(&branch));
            return;
        }
        self.details_open = !self.details_open;
        self.details_changed(cx);
    }

    /// Clears the search; if there is none, closes the details.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).value().is_empty() {
            self.details_open = false;
            self.details_changed(cx);
        } else {
            self.search.update(cx, |search, cx| search.set_value("", window, cx));
            self.change_query(cx, |query| query.set_search(""));
        }
    }

    /// Typing anywhere goes to the search.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.list_shown() {
            return;
        }
        let keystroke = &event.keystroke;
        // AltGr, needed for some characters, arrives as Ctrl and Alt together.
        let is_shortcut =
            keystroke.modifiers.platform || keystroke.modifiers.control != keystroke.modifiers.alt;
        let typed = keystroke.key_char.as_deref().filter(|typed| {
            // The space bar presses the buttons.
            !typed.trim().is_empty() && !typed.chars().any(char::is_control)
        });
        let Some(typed) = typed.filter(|_| !is_shortcut) else {
            return;
        };
        if self.search.focus_handle(cx).is_focused(window) {
            return;
        }
        let typed = typed.to_owned();
        self.search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.insert(typed, window, cx);
        });
        cx.stop_propagation();
    }

    /// All that can be chosen about an entry, if something can.
    fn open_properties(&mut self, entry: &EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let name = match entry {
            EntryId::Service(name) => name,
            EntryId::Task(path) => {
                if let Some(choices) = task_editor::Choices::edit(&self.snapshot, path, clock::now()) {
                    self.open_editor(choices, window, cx);
                }
                return;
            }
            EntryId::Startup(_) | EntryId::Log(_) => return,
        };
        let Some(properties) = Properties::new(&self.snapshot, name) else { return };
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let preview = {
                let view = view.clone();
                move |entry, changes, window: &mut Window, cx: &mut App| {
                    let goal = Goal::Change(entry, changes);
                    view.update(cx, |this, cx| this.open_goal(goal, 1, window, cx)).ok();
                }
            };
            let form = properties::open(properties, preview, window, cx);
            view.update(cx, |this, _| this.properties = Some(form.downgrade())).ok();
        });
    }

    fn open_editor(&mut self, choices: task_editor::Choices, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let preview = {
                let view = view.clone();
                move |entry, change, window: &mut Window, cx: &mut App| {
                    let goal = Goal::Change(entry, vec![change]);
                    view.update(cx, |this, cx| this.open_goal(goal, 1, window, cx)).ok();
                }
            };
            let form = task_editor::open(choices, preview, window, cx);
            view.update(cx, |this, _| this.editor = Some(form.downgrade())).ok();
        });
    }

    /// Only in the tab of the tasks: elsewhere it would not be seen where the new one goes.
    fn new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind(cx) == EntryKind::Task {
            self.open_editor(task_editor::Choices::create(), window, cx);
        }
    }

    /// The form of a new task that starts when this event happens again, from any tab. The rest is still to be chosen, and nothing
    /// is changed without the preview.
    pub(crate) fn open_task_on_event(
        &mut self,
        event: EventKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_editor(task_editor::Choices::for_event(event, clock::now()), window, cx);
    }

    /// The task that was just created, as soon as it is known.
    fn select_created(&mut self, cx: &mut Context<Self>) {
        let Some((change, entry)) = task_editor::created(self.changes()) else { return };
        let is_known = self.snapshot.tasks.iter().any(|task| EntryId::Task(task.path.clone()) == entry);
        if !is_known || self.selected_creation == Some(change) {
            return;
        }
        self.selected_creation = Some(change);
        if self.kind(cx) != EntryKind::Task {
            self.selected_before[EntryKind::Task as usize] = Some(entry);
            return;
        }
        // A search or a filter can hide it.
        if let Some(line) = self.table.read(cx).delegate().line_of(&entry) {
            self.table.update(cx, |table, cx| {
                table.set_selected_row(line, cx);
                table.scroll_to_row(line, cx);
            });
        }
    }

    /// Shows what undoing a change of the history would do.
    pub fn open_undo(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let record = self.changes().history.records.iter().find(|record| record.id == id);
        if let Some(record) = record.cloned() {
            self.open_goal(Goal::Undo(record), 0, window, cx);
        }
    }

    fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = history::last_undoable(&self.changes().history).map(|record| record.id) {
            self.open_undo(id, window, cx);
        }
    }

    pub fn changes(&self) -> &Changes {
        &self.snapshot.changes
    }

    pub fn close_last(&mut self, id: u64, cx: &mut Context<Self>) {
        self.closed_change = Some(id);
        cx.notify();
    }

    fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        // The dialog reads this window, which is busy until the end of the click.
        window.defer(cx, move |window, cx| history::open(view, window, cx));
    }

    /// What the tab of the logs asks for.
    fn on_logs(&mut self, event: &LogsEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            LogsEvent::Know(log) => (self.send)(Request::Log(log.clone())),
            LogsEvent::Read(what) => (self.send)(Request::ReadLog(what.clone())),
            LogsEvent::Wait(event) => self.open_task_on_event(event.clone(), window, cx),
            LogsEvent::Change(log, change, below) => {
                let goal = Goal::Change(EntryId::Log(log.clone()), vec![change.clone()]);
                self.open_goal(goal, *below, window, cx);
            }
        }
    }

    /// The events of a log as they were before clearing it.
    pub fn open_copy(&mut self, file: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_event_logs(window, cx);
        self.event_logs.update(cx, |logs, cx| logs.show_copy(file, window, cx));
    }

    fn open_goal(&mut self, goal: Goal, below: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Nobody reads the logs until something is asked about them.
        let logs: HashSet<LogName> = match &goal {
            Goal::Change(EntryId::Log(log), _) => [log.clone()].into(),
            Goal::Change(..) => HashSet::new(),
            Goal::Undo(record) => record
                .commands
                .iter()
                .filter_map(|command| match command.entry() {
                    EntryId::Log(log) => Some(log),
                    _ => None,
                })
                .collect(),
        };
        for log in logs {
            (self.send)(Request::Log(log));
        }
        let view = cx.weak_entity();
        let send = self.send.clone();
        let confirm: preview::Confirm =
            self.can_change.then(|| Rc::new(move |request| send(Request::Change(request))) as _);
        // The dialog reads this window, which is busy until the end of the click.
        window.defer(cx, move |window, cx| {
            let snapshot = {
                let view = view.clone();
                move |cx: &App| Some(view.upgrade()?.read(cx).snapshot.clone())
            };
            let preview = preview::open(snapshot, goal, confirm, below, window, cx);
            view.update(cx, |this, _| this.preview = preview.map(|preview| preview.downgrade())).ok();
        });
    }

    /// What can be done with an entry, from the details or from the menu of the right button.
    fn act(&mut self, entry: &EntryId, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Change(change) => {
                self.open_goal(Goal::Change(entry.clone(), vec![change]), 0, window, cx);
            }
            Action::Properties => self.open_properties(entry, window, cx),
            Action::CopyName => {
                let name = match entry {
                    EntryId::Service(name) => name.0.to_string(),
                    EntryId::Task(path) => path.0.to_string(),
                    EntryId::Startup(id) => id.name.to_string(),
                    EntryId::Log(name) => name.to_string(),
                };
                cx.write_to_clipboard(ClipboardItem::new_string(name));
            }
            Action::OpenFolder => {
                if let Some(file) = actions::file_of(&self.snapshot, entry) {
                    self.open_outside(move || show_in_folder(&file), cx);
                }
            }
            Action::OpenConsole => self.open_windows(entry.kind().unwrap_or_default(), cx),
        }
    }

    #[cfg(test)]
    fn preview_selected(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.selected.clone().unwrap();
        self.act(&entry, Action::Change(change), window, cx);
    }

    /// For the menus, which outlive the frame in which they are drawn.
    fn actor(view: WeakEntity<Self>, entry: EntryId) -> Actor {
        Rc::new(move |action, window, cx| {
            view.update(cx, |this, cx| this.act(&entry, action, window, cx)).ok();
        })
    }

    /// What can be done with the selected entry, and why the rest cannot.
    fn render_offers(
        &self,
        entry: &EntryId,
        offers: &Offers,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let actions = Actions::new(&self.snapshot, entry, offers);
        let act = Self::actor(cx.weak_entity(), entry.clone());
        let icon_button = |id: &'static str, icon, hint: SharedString, action: Action| {
            let act = act.clone();
            Button::new(id)
                .ghost()
                .icon(Icon::new(icon))
                .tooltip(hint)
                .accessibility_label(id)
                .on_click(move |_, window, cx| act(action.clone(), window, cx))
        };
        let main = actions.main.into_iter().map(|(change, possible)| {
            let (label, icon) = (change.label(), icons::change(&change));
            icon_button(label, icon, label.into(), Action::Change(change)).disabled(!possible)
        });
        let start_types = actions.start_types;
        let present = actions.start_type.filter(|_| !start_types.is_empty()).map(|start_type| {
            let act = act.clone();
            Button::new("start-type")
                .ghost()
                .icon(Icon::new(icons::start_type(start_type)))
                .label(start_text(start_type, false))
                .tooltip(text::START_TYPE)
                .accessibility_label(text::START_TYPE)
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    let possible = start_types.iter().filter(|(_, possible)| *possible);
                    possible.fold(menu, |menu, (to, _)| {
                        let (act, change) = (act.clone(), Change::SetStartType(*to));
                        let item = PopupMenuItem::new(change.label()).icon(Icon::new(icons::change(&change)));
                        menu.item(item.on_click(move |_, window, cx| {
                            act(Action::Change(change.clone()), window, cx);
                        }))
                    })
                })
        });
        // For a task it is always there, like the others.
        let properties =
            actions.properties.filter(|possible| *possible || entry.kind() == Some(EntryKind::Task));
        let properties = properties.map(|possible| {
            let (label, hint, icon) = actions::properties_of(entry);
            icon_button(label, icon, hint.into(), Action::Properties)
                .disabled(!possible)
                .debug_selector(|| "properties".into())
        });
        let folder = actions.folder.map(|possible| {
            let (label, icon) = (text::OPEN_FOLDER, icons::FOLDER);
            icon_button(label, icon, label.into(), Action::OpenFolder).disabled(!possible)
        });
        // Windows keeps no task there that can be shown.
        let in_registry = (entry.kind() != Some(EntryKind::Task)).then(|| {
            let target = rsvc_core::registry::target::of_entry(entry);
            let name = registry::words::SHOW_IN_REGISTRY;
            Button::new("show-in-registry")
                .debug_selector(|| "show-in-registry".into())
                .ghost()
                .icon(Icon::new(icons::REGISTRY))
                .accessibility_label(name)
                .tooltip(if target.is_some() { name } else { registry::words::NOT_IN_REGISTRY })
                .disabled(target.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(target) = target.clone() {
                        this.show_in_registry(target, window, cx);
                    }
                }))
        });
        let line = || div().w(px(1.)).h_4().mx_1().flex_none().bg(cx.theme().border);
        let reasons = offers.refused.iter().enumerate().map(|(ix, refusal)| {
            Label::new(refusal.to_string())
                .id(("refusal", ix))
                .text_sm()
                .text_color(cx.theme().muted_foreground)
        });
        let more = present.is_some() || properties.is_some() || folder.is_some() || in_registry.is_some();
        v_flex()
            .px_4()
            .pb_3()
            .gap_2()
            .child(
                h_flex()
                    // The icons, and not their invisible edges, are in line with the texts.
                    .ml(px(-8.))
                    .flex_wrap()
                    .gap_0p5()
                    .children(main)
                    .children(more.then(line))
                    .children(present)
                    .children(properties)
                    .children(folder)
                    .children(in_registry),
            )
            .children(reasons)
    }

    /// Where Windows itself shows this kind.
    fn open_windows(&mut self, kind: EntryKind, cx: &mut Context<Self>) {
        let open = match kind {
            EntryKind::Service => || console::open(Console::Services),
            EntryKind::Task => || console::open(Console::TaskScheduler),
            EntryKind::Startup => console::open_startup_settings,
        };
        self.open_outside(open, cx);
    }

    fn open_outside(
        &mut self,
        open: impl FnOnce() -> Result<(), Problem> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        let (sender, result) = async_channel::bounded(1);
        // It can wait for the user to answer the permission prompt, so it gets a thread of its own.
        std::thread::spawn(move || {
            let _ = sender.send_blocking(open());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(problem)) = result.recv().await {
                this.update(cx, |this, cx| {
                    this.notice = Some(text::cannot_open(&problem));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    /// With `None` it only reads whether it is so.
    fn replace_consoles(&mut self, wanted: Option<Consoles>, cx: &mut Context<Self>) {
        if wanted.is_some() {
            self.notice = None;
            // Switched off until the answer to the permission prompt.
            self.replacement = None;
        }
        let replace = self.replace.clone();
        let result = cx.background_spawn(async move {
            let result = replace(wanted);
            let state = if result.is_err() && wanted.is_some() { replace(None) } else { result.clone() };
            (state.ok(), result.err().filter(|_| wanted.is_some()))
        });
        cx.spawn(async move |this, cx| {
            let (state, problem) = result.await;
            this.update(cx, |this, cx| {
                this.replacement = state;
                if let Some(problem) = problem {
                    this.notice = Some(text::cannot_replace(&problem));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// What choosing one in the menu asks: the others stay as they are. Turning one off is always possible.
    fn can_replace(&self, console: Console) -> Option<Consoles> {
        let now = match self.replacement? {
            Replacement::On(now) => now,
            Replacement::Off => Consoles::NONE,
            Replacement::Other | Replacement::NotInstalled => return None,
        };
        let is_on = now.has(console);
        (is_on || self.can_change).then(|| now.with(console, !is_on))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let hide_windows = self.table.read(cx).delegate().query().hide_windows;
        let new_task = (self.kind(cx) == EntryKind::Task).then(|| {
            Button::new("new-task")
                .debug_selector(|| "new-task".into())
                .outline()
                .icon(Icon::new(icons::NEW))
                .label(text::NEW_TASK)
                .tooltip(text::NEW_TASK_HINT)
                .on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx)))
        });
        let english = (self.kind(cx) == EntryKind::Service).then(|| {
            let (is_on, can) = (self.english, self.english_services.has_any());
            let icon = Icon::new(icons::ENGLISH);
            Button::new("services-in-english")
                .debug_selector(|| "services-in-english".into())
                .outline()
                .icon(if is_on { icon.text_color(cx.theme().primary) } else { icon })
                .accessibility_label(text::ENGLISH)
                .toggled(is_on)
                .disabled(!is_on && !can)
                .tooltip(match (is_on, can) {
                    (true, _) => text::ENGLISH_ON,
                    (false, true) => text::ENGLISH_OFF,
                    (false, false) => text::ENGLISH_NONE,
                })
                .on_click(cx.listener(|this, _, _, cx| this.toggle_english(cx)))
        });
        h_flex()
            .w_full()
            .px_3()
            .py_3()
            .gap_2()
            // One surface with the title bar and the bar on the left.
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .child(
                div().w(look::SEARCH_WIDTH).min_w(px(120.)).child(
                    Input::new(&self.search)
                        .aria_label(text::search_hint(self.kind(cx)))
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground)),
                ),
            )
            .child(self.render_views(cx))
            .child(self.render_filters(cx))
            .child(div().flex_1())
            .children(new_task)
            .children(english)
            .child(
                Button::new("hide-windows")
                    // Entries are missing from the list: it has to be evident.
                    .icon(icons::hide_windows())
                    .map(|button| if hide_windows { look::evident(button, cx) } else { button.outline() })
                    .accessibility_label(text::HIDE_WINDOWS)
                    .toggled(hide_windows)
                    .tooltip(text::HIDE_WINDOWS_HINT)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_hide_windows(cx))),
            )
            .child(
                Button::new("refresh")
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip(text::REFRESH)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(self.render_open_windows(cx))
    }

    /// One choice among three, not three actions.
    fn render_views(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self.table.read(cx).delegate().view();
        let buttons = View::ALL.map(|view| {
            Button::new(text::view(view))
                .debug_selector(move || format!("view-{view:?}"))
                .icon(Icon::new(icons::view(view)))
                .accessibility_label(text::view(view))
                .selected(view == chosen)
                .tooltip(format!("{}: {}", text::view(view), text::view_hint(view)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx)))
        });
        ButtonGroup::new("views").flex_none().outline().children(buttons)
    }

    /// The numbers are not drawn: a screen reader says them, during a search those of what matches.
    fn render_tabs(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = self.table.read(cx).delegate();
        let counts = if list.query().is_search() { list.counts().found } else { list.counts().all };
        let open = list.query().kind;
        let lines = EntryKind::ALL.map(|kind| {
            let count = counts[kind as usize];
            let line = rail::Line {
                id: match kind {
                    EntryKind::Service => "tab-services",
                    EntryKind::Task => "tab-tasks",
                    EntryKind::Startup => "tab-startup",
                },
                name: text::kind(kind),
                icon: Icon::new(icons::kind(kind)),
                in_words: text::kind_in_words(kind, count),
                selected: self.list_shown() && kind == open,
            };
            let selected = line.selected;
            let button = line.button(narrow, cx).role(Role::Tab).aria_selected(selected);
            let button =
                button.on_click(cx.listener(move |this, _, window, cx| this.open_kind(kind, window, cx)));
            div().relative().child(button).children(selected.then(|| look::mark(cx)))
        });
        let other = |line: rail::Line, cx: &App| {
            let selected = line.selected;
            let button = line.button(narrow, cx).role(Role::Tab).aria_selected(selected);
            (button, selected.then(|| look::mark(cx)))
        };
        let logs = rail::Line {
            id: "tab-event-logs",
            name: event_logs::words::TAB,
            icon: Icon::new(icons::EVENT_LOGS),
            in_words: event_logs::words::TAB.into(),
            selected: self.logs_shown,
        };
        let (logs, mark) = other(logs, cx);
        let logs = logs.on_click(cx.listener(|this, _, window, cx| this.show_event_logs(window, cx)));
        let logs = div().relative().child(logs).children(mark);
        let registry = rail::Line {
            id: "tab-registry",
            name: registry::words::TAB,
            icon: Icon::new(icons::REGISTRY),
            in_words: registry::words::TAB.into(),
            selected: self.registry_shown,
        };
        let (registry, mark) = other(registry, cx);
        let registry = registry.on_click(cx.listener(|this, _, window, cx| this.show_registry(window, cx)));
        let registry = div().relative().child(registry).children(mark);
        v_flex().id("kinds").role(Role::TabList).gap(px(2.)).children(lines).child(logs).child(registry)
    }

    /// The bar on the left.
    fn render_side(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let line = |id, name, in_words: &str, icon| rail::Line {
            id,
            name,
            icon: Icon::new(icon),
            in_words: in_words.into(),
            selected: false,
        };
        let history = line("history", text::HISTORY_SHORT, text::HISTORY, icons::HISTORY).button(narrow, cx);
        let settings = line("settings", text::SETTINGS, text::SETTINGS, icons::SETTINGS).button(narrow, cx);
        v_flex()
            .w(if narrow { rail::ICONS_ONLY } else { rail::WIDE })
            .h_full()
            .flex_none()
            .p_2()
            .gap(px(2.))
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(self.render_tabs(narrow, cx))
            .child(div().flex_1())
            .child(history.on_click(cx.listener(|this, _, window, cx| this.open_history(window, cx))))
            .child(settings.on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))))
    }

    /// `height`: that of the window.
    fn render_details(&self, details: Details, height: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let kind = self.selected.as_ref().and_then(EntryId::kind).unwrap_or_else(|| self.kind(cx));
        let offers = self.selected.clone().map(|entry| self.render_offers(&entry, &details.offers, cx));
        let records = self.selected.as_ref().and_then(|entry| records::Section::new(&self.snapshot, entry));
        let records = records.map(|section| self.render_records(section, cx));
        let (above, below) = match &self.selected {
            Some(entry) => records::around(details.fields, &self.snapshot, entry),
            None => (Vec::new(), details.fields),
        };
        // The description says what it is: before everything else, without a box.
        let (description, below): (Vec<_>, Vec<_>) =
            below.into_iter().partition(|(name, _)| *name == text::FIELD_DESCRIPTION);
        let description = description
            .into_iter()
            .map(|(name, value)| Label::new(value).id(name).selectable(true).text_sm().text_color(muted));
        // What goes above what Windows recorded has to stay there.
        let above = (!above.is_empty()).then(|| panel::titled(text::BOX_SCHEDULE, above, cx));
        let boxes =
            panel::boxes(kind, below).into_iter().map(|(title, fields)| panel::titled(title, fields, cx));
        let boxes = above.into_iter().chain(boxes);
        // Always in sight under the rest, which scrolls, and as high for every entry.
        let records = records.map(|records| {
            let (line, ground) = (cx.theme().border, cx.theme().title_bar);
            let place = v_flex().debug_selector(|| "records".into()).flex_none().w_full().px_4().py_3();
            let place = place.when(self.records_open, |place| place.h(height * RECORDS_OPEN));
            place.border_t_1().border_color(line).bg(ground).child(records)
        });
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .items_start()
                    .p_4()
                    .pb_3()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(Label::new(details.title).text_base().font_weight(FontWeight::SEMIBOLD))
                            .child(panel::badge(details.summary, cx)),
                    )
                    .child(look::close_button("close-details", cx).tooltip(text::CLOSE_DETAILS).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.details_open = false;
                            this.details_changed(cx);
                        }),
                    )),
            )
            .children(offers)
            .child(
                v_flex()
                    .id("fields")
                    .flex_1()
                    .min_h_0()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .overflow_y_scroll()
                    .children(description)
                    .children(boxes),
            )
            .children(records)
    }

    fn render_records(&self, section: records::Section, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.weak_entity();
        let toggle = move |record: records::Open, _: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.open_record = Some(record).filter(|record| this.open_record.as_ref() != Some(record));
                cx.notify();
            })
            .ok();
        };
        let show_logs =
            cx.listener(|this, _: &ClickEvent, window, cx| this.show_events_of_selected(window, cx));
        let is_task = matches!(self.selected, Some(EntryId::Task(_)));
        let turn = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.records_open = !this.records_open;
            cx.notify();
        });
        let view = cx.weak_entity();
        let wait_for = move |event: EventKind, window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.open_task_on_event(event, window, cx)).ok();
        };
        let shown = records::Shown {
            open: self.open_record.as_ref(),
            is_task,
            has_events: self.has_events,
            has_more: self.has_more,
            is_open: self.records_open,
        };
        records::render(section, toggle, show_logs, turn, wait_for, shown, cx)
    }

    /// What the status bar says, and whether it is about something that went wrong.
    fn status(&self, cx: &App) -> Vec<(String, bool)> {
        let list = self.table.read(cx).delegate();
        let (counts, lines) = (list.counts(), list.lines());
        let kind = list.query().kind;
        let total = counts.all[kind as usize];
        let progress = [
            (EntryKind::Service, &self.snapshot.services_progress),
            (EntryKind::Task, &self.snapshot.tasks_progress),
            (EntryKind::Startup, &self.snapshot.startup_progress),
        ];
        let reading = progress.iter().any(|(_, progress)| progress.reading || !progress.listed);
        let mut parts = vec![(text::shown(lines.order.len(), total), false)];
        if lines.hidden > 0 {
            parts.push((text::hidden(lines.hidden), false));
        }
        if counts.unreadable > 0 {
            parts.push((text::unreadable(counts.unreadable), false));
        }
        // While reading, entries are missing only for a moment.
        if lines.undecided > 0 && !reading {
            parts.push((text::undecided(lines.undecided), false));
        }
        if self.english && kind == EntryKind::Service && self.english_services.missing() > 0 {
            parts.push((text::without_english(self.english_services.missing()), false));
        }
        let folders = self.snapshot.tasks_progress.unreadable_folders.len();
        if folders > 0 && kind == EntryKind::Task {
            parts.push((text::unreadable_folders(folders), false));
        }
        let places = self.snapshot.startup_progress.unreadable_places.len();
        if places > 0 && kind == EntryKind::Startup {
            parts.push((text::unreadable_places(places), false));
        }
        let tasks = &self.snapshot.tasks_progress;
        if kind == EntryKind::Startup && tasks.listed && !tasks.reading {
            let count = self.snapshot.tasks_at_sign_in();
            if count > 0 {
                parts.push((text::tasks_at_sign_in(count), false));
            }
        }
        parts.extend(
            progress.iter().filter_map(|(kind, progress)| Some((text::trouble(*kind, progress)?, true))),
        );
        let changes = self.changes();
        parts.extend(changes.not_started.as_ref().map(|problem| (text::not_started(problem), true)));
        parts.extend(changes.problem.as_ref().map(|problem| (text::history_problem(problem), true)));
        parts.extend(self.snapshot.own.problem.as_ref().map(|problem| (text::switch_problem(problem), true)));
        parts.extend(self.notice.clone().map(|notice| (notice, true)));
        parts.extend(self.updates.status());
        parts.extend(self.bulk.status().map(|status| (status, false)));
        let origins = &self.snapshot.origins_progress;
        if origins.stalled {
            parts.push((text::CHECKING_SLOW.into(), true));
        }
        if reading {
            parts.push((text::READING.into(), false));
        } else if origins.reading {
            parts.push((text::CHECKING.into(), false));
        } else if let Some(time) = self.read_at {
            parts.push((text::read_at(time), false));
        }
        parts
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_table_next) && self.list_shown() {
            self.table.focus_handle(cx).focus(window, cx);
        }
        let kind = self.kind(cx);
        if std::mem::replace(&mut self.search_hint_for, kind) != kind {
            self.search.update(cx, |search, cx| search.set_placeholder(text::search_hint(kind), window, cx));
        }
        let narrow = window.viewport_size().width < rail::NARROW_BELOW;
        let list = DataTable::new(&self.table)
            .bordered(false)
            .stripe(true)
            .accessibility_label(text::kind(self.kind(cx)));
        let known = self.selected.as_ref().and_then(|entry| records::has_events(&self.snapshot, entry));
        self.has_events = known.unwrap_or(self.has_events);
        let more = self.selected.as_ref().and_then(|entry| records::has_more(&self.snapshot, entry));
        self.has_more = more.unwrap_or(self.has_more);
        let several = self.selected_tasks(cx);
        let are_open = self.details_open || !several.is_empty();
        let details = if several.is_empty() {
            let height = window.viewport_size().height;
            self.details(cx).map(|details| self.render_details(details, height, cx).into_any_element())
        } else {
            Some(self.render_bulk(several, cx).into_any_element())
        };
        let last_change = history::render_last(&self.snapshot.changes, self.closed_change, cx);
        let update = self.render_update(cx);
        let theme = cx.theme();
        let status_parts = if self.logs_shown {
            self.event_logs.read(cx).status(cx)
        } else if self.registry_shown {
            self.registry.read(cx).status(cx)
        } else {
            self.status(cx)
        };
        let status = status_parts.into_iter().enumerate().map(|(ix, (part, is_trouble))| {
            let color = if is_trouble { theme.danger } else { theme.muted_foreground };
            h_flex()
                .flex_none()
                .gap_1()
                .text_color(color)
                .children(is_trouble.then(|| Icon::new(IconName::TriangleAlert).xsmall()))
                .child(Label::new(part).id(("status", ix)).text_color(color))
        });
        let registry_action = self
            .registry_shown
            .then(|| self.registry.read(cx).render_status_action(&self.registry, cx))
            .flatten();
        let status = h_flex()
            .w_full()
            .px_3()
            .h(px(26.))
            .flex_none()
            .gap_4()
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .text_xs()
            // A long message does not push away what is on the right.
            .child(h_flex().flex_1().min_w_0().gap_4().overflow_hidden().children(status))
            .children(registry_action)
            .children(update)
            .child(status_bar::render(
                &self.snapshot.own,
                self.changes().running.is_some(),
                self.can_change,
                self.send.clone(),
                cx,
            ));
        let title_bar = TitleBar::new().bg(theme.title_bar).border_b_0().child(
            h_flex()
                .gap_2()
                .child(look::logo())
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(text::APP_NAME)),
        );
        // The events have the whole room next to the bar: the tools of the lists are of no use there.
        let page = if self.logs_shown {
            div().flex_1().min_w_0().h_full().child(self.event_logs.clone())
        } else if self.registry_shown {
            div().flex_1().min_w_0().h_full().child(self.registry.clone())
        } else {
            let list = div()
                .id("list")
                .size_full()
                .on_hover(cx.listener(|this, hovered, _, cx| {
                    this.change_list(cx, |list, _| list.set_pointed(*hovered));
                }))
                .child(list);
            // Without an entry there is nothing to see go.
            let is_open = are_open && details.is_some();
            self.details_width.place(is_open, details.is_none(), window.viewport_size().width, window, cx);
            let details = details.filter(|_| self.details_width.is_seen());
            let bar = if narrow { rail::ICONS_ONLY } else { rail::WIDE };
            let taken = if is_open { self.details_width.size(cx) } else { px(0.) };
            let room = window.viewport_size().width - bar - taken;
            self.table.update(cx, |table, cx| {
                if table.delegate_mut().set_room(room) {
                    table::refresh(table, cx);
                }
            });
            let split = h_resizable("list-split")
                .with_state(self.details_width.state())
                .child(resizable_panel().child(list))
                .child(self.details_width.panel(details));
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(self.render_toolbar(cx))
                .child(div().w_full().flex_1().min_h_0().child(split))
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if this.registry_shown {
                    this.registry.update(cx, |reg, cx| reg.open_find(window, cx));
                } else if this.logs_shown {
                    this.event_logs.update(cx, |logs, cx| logs.focus_filter(window, cx));
                } else {
                    this.search.update(cx, |search, cx| search.focus(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &FocusList, window, cx| {
                if this.list_shown() {
                    this.focus_list(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Back, window, cx| {
                if this.list_shown() {
                    this.go_back(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowServices, window, cx| {
                this.open_kind(EntryKind::Service, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowTasks, window, cx| {
                this.open_kind(EntryKind::Task, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowStartup, window, cx| {
                this.open_kind(EntryKind::Startup, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowEventLogs, window, cx| this.show_event_logs(window, cx)))
            .on_action(cx.listener(|this, _: &ShowRegistry, window, cx| this.show_registry(window, cx)))
            .on_action(cx.listener(|this, _: &SwitchKind, window, cx| this.switch_tab(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleHideWindows, _, cx| {
                if this.list_shown() {
                    this.toggle_hide_windows(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &UndoLast, window, cx| {
                if this.list_shown() {
                    this.undo_last(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RefreshAll, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &ToggleDetails, _, cx| {
                if this.list_shown() {
                    this.toggle_details(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowProperties, window, cx| {
                if this.list_shown()
                    && let Some(entry) = this.selected.clone()
                {
                    this.open_properties(&entry, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewTask, window, cx| {
                if this.list_shown() {
                    this.new_task(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoIn, _, cx| {
                if this.list_shown() {
                    this.go(cx, EntryList::go_in);
                }
            }))
            .on_action(cx.listener(|this, _: &GoOut, _, cx| {
                if this.list_shown() {
                    this.go(cx, EntryList::go_out);
                }
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            // Without `occlude` Windows would find the dialog under the buttons.
            .child(deferred(div().occlude().child(title_bar)).with_priority(TITLE_BAR_PRIORITY))
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(self.render_side(narrow, cx))
                    .child(page),
            )
            .children(last_change)
            .child(status)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{
        EntryId, EntryKind, EntryList, Filter, Goal, Link, MainWindow, Request, TaskEditor, bind_keys,
        properties, task_editor, text,
    };
    use gpui_kit::component::{
        WindowExt as _,
        table::{ColumnSort, TableDelegate as _, TableState},
    };
    use gpui_kit::{
        App, AppContext as _, Entity, Focusable as _, Modifiers, MouseButton, TestAppContext,
        VisualTestContext, base::Root, point, px,
    };
    use rsvc_core::source::Problem;
    use rsvc_core::{
        account::AccountKind,
        change::{self, Change, Command, Plan, Refusal},
        demo::Demo,
        events::{Group, Records, What},
        history::{Outcome, Record},
        model::{
            Dependency, Helper, Loadable, Own, Recorded, RecoveryAction, Service, ServiceState, Snapshot,
            StartType, Switch, SwitchProblem, Task, TaskPath,
        },
        outline::View,
        task_draft::{Program, RunAs, Schedule, TaskDraft, Uneditable},
        task_event::{EventKind, EventQuestion, EventStart, Subject},
        time::LocalTime,
    };
    use rsvc_engine::ChangeRequest;
    use rsvc_platform::{
        console::Console,
        instance::Show,
        replacement::{Consoles, Replacement},
    };
    use std::{
        cell::RefCell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    const STATE_COLUMN: usize = 1;
    const SERVICES: usize = 60;
    const TASKS: usize = 40;
    const STARTUP: usize = 22;

    type Replaced = (Vec<Consoles>, Result<Replacement, Problem>);

    struct Test {
        view: Entity<MainWindow>,
        table: Entity<TableState<EntryList>>,
        snapshots: async_channel::Sender<Snapshot>,
        requests: Rc<RefCell<Vec<Request>>>,
        registry_asks: Rc<RefCell<Vec<rsvc_engine::registry::Ask>>>,
        demo: Demo,
        /// What was asked about the consoles, and what is answered.
        replace: Arc<Mutex<Replaced>>,
    }

    fn open(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
        open_with(true, cx)
    }

    fn open_with(can_change: bool, cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let demo = Demo::new(SERVICES, TASKS, 2026).with_startup(STARTUP);
        let (snapshots, receiver) = async_channel::unbounded();
        snapshots.try_send(demo.snapshot()).unwrap();
        let requests = Rc::new(RefCell::new(Vec::new()));
        let send = {
            let requests = requests.clone();
            Rc::new(move |request| requests.borrow_mut().push(request))
        };
        let replace = Arc::new(Mutex::new((Vec::new(), Ok(Replacement::Off))));
        let answer = {
            let replace = replace.clone();
            Arc::new(move |wanted: Option<Consoles>| {
                let mut replace = replace.lock().unwrap();
                replace.0.extend(wanted);
                match wanted {
                    // A problem is about the change: the state can still be read.
                    None => Ok(replace.1.clone().unwrap_or(Replacement::Off)),
                    Some(_) => replace.1.clone(),
                }
            })
        };
        let (_, log_updates) = async_channel::unbounded();
        let (_, registry_answers) = async_channel::unbounded();
        let (_, registry_long_answers) = async_channel::unbounded();
        let registry_asks = Rc::new(RefCell::new(Vec::new()));
        let ask_registry = {
            let registry_asks = registry_asks.clone();
            Rc::new(move |ask| registry_asks.borrow_mut().push(ask))
        };
        let link = Link {
            snapshots: receiver,
            send,
            registry_answers,
            ask_registry,
            registry_long_answers,
            ask_registry_long: Rc::new(|_| {}),
            registry_remembered: None,
            new_registry: None,
            log_updates,
            send_log: Rc::new(|_| {}),
            log_work: crate::link::LogWorkLink::none(),
            open_page: Arc::new(|_| Ok(())),
            load_columns: Arc::new(|| None),
            save_columns: Arc::new(|_| {}),
            english: false,
            save_english: Arc::new(|_| {}),
            can_change,
            replace: answer,
            updates: None,
            is_new: false,
        };
        // As in the real app: the dialogs live in the root of the window.
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let main = cx.new(|cx| MainWindow::new(link, window, cx));
            view = Some(main.clone());
            Root::new(main, window, cx)
        });
        let view = view.unwrap();
        let table = view.read_with(cx, |view, _| view.table().clone());
        draw(cx);
        (Test { view, table, snapshots, requests, registry_asks, demo, replace }, cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui_kit::test]
    fn a_list_on_its_way_shows_lines_in_its_place(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        assert!(cx.debug_bounds("loading").is_none());

        test.snapshots.try_send(Snapshot::default()).unwrap();
        draw(cx);
        assert!(cx.debug_bounds("loading").is_some());
        // The other lists too, and back to the services.
        for keys in ["ctrl-2", "ctrl-3", "ctrl-1"] {
            cx.simulate_keystrokes(keys);
            draw(cx);
            assert!(cx.debug_bounds("loading").is_some(), "{keys}");
        }

        // One that failed is not on its way.
        let mut failed = Snapshot::default();
        failed.services_progress.problem = Some(rsvc_core::source::SourceError::Denied);
        test.snapshots.try_send(failed).unwrap();
        draw(cx);
        assert!(cx.debug_bounds("loading").is_none());
    }

    impl Test {
        /// Without headings and folders.
        fn ids(&self, cx: &mut VisualTestContext) -> Vec<EntryId> {
            self.lines(cx).into_iter().flatten().collect()
        }

        /// `None` for a heading or a folder.
        fn lines(&self, cx: &mut VisualTestContext) -> Vec<Option<EntryId>> {
            self.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                (0..list.rows_count(cx)).map(|line| list.row(line).map(|row| row.id.clone())).collect()
            })
        }

        fn select(&self, id: &EntryId, cx: &mut VisualTestContext) {
            let line = self.lines(cx).iter().position(|other| other.as_ref() == Some(id)).unwrap();
            self.table.update(cx, |table, cx| table.set_selected_row(line, cx));
            draw(cx);
        }

        /// What a screen reader says for the selected line.
        fn selected(&self, cx: &mut VisualTestContext) -> Option<String> {
            self.table.read_with(cx, |table, cx| {
                Some(table.delegate().cell_label(table.selected_row()?, 0, cx).unwrap().to_string())
            })
        }

        fn set_view(&self, view: View, cx: &mut VisualTestContext) {
            self.view.update(cx, |this, cx| this.set_view(view, cx));
            draw(cx);
        }

        /// The names of the lines that are not entries.
        fn headings(&self, cx: &mut VisualTestContext) -> Vec<String> {
            let labels = self.labels(cx);
            let lines = self.lines(cx);
            labels.into_iter().zip(lines).filter(|(_, id)| id.is_none()).map(|(label, _)| label).collect()
        }

        fn status(&self, cx: &mut VisualTestContext) -> String {
            self.view.read_with(cx, |view, cx| view.status(cx)[0].0.clone())
        }

        fn labels(&self, cx: &mut VisualTestContext) -> Vec<String> {
            self.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                (0..list.rows_count(cx)).map(|line| list.row_label(line, cx).unwrap().to_string()).collect()
            })
        }

        fn sort_by_state(&self, cx: &mut VisualTestContext) {
            cx.update(|window, cx| {
                self.table.update(cx, |table, cx| {
                    table.delegate_mut().perform_sort(STATE_COLUMN, ColumnSort::Ascending, window, cx);
                });
            });
            draw(cx);
        }

        fn tick(&mut self, cx: &mut VisualTestContext) {
            self.demo.tick();
            self.snapshots.try_send(self.demo.snapshot()).unwrap();
            draw(cx);
        }

        fn point(&self, pointed: bool, cx: &mut VisualTestContext) {
            self.view.update(cx, |view, cx| view.change_list(cx, |list, _| list.set_pointed(pointed)));
            draw(cx);
        }

        fn search(&self, cx: &mut VisualTestContext) -> String {
            self.view.read_with(cx, |view, cx| view.search.read(cx).value().to_string())
        }

        fn has_details(&self, cx: &mut VisualTestContext) -> bool {
            self.view.read_with(cx, |view, cx| view.details(cx).is_some())
        }
    }

    #[gpui_kit::test]
    fn the_first_frame_already_shows_the_list(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        assert_eq!(test.ids(cx).len(), SERVICES);
        assert!(
            test.requests
                .borrow()
                .iter()
                .any(|request| matches!(request, Request::Show(ids) if !ids.is_empty()))
        );
    }

    #[gpui_kit::test]
    fn a_refresh_moves_no_row_under_the_pointer(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        test.sort_by_state(cx);
        test.point(true, cx);
        let (order, labels) = (test.ids(cx), test.labels(cx));
        test.tick(cx);
        assert_eq!(test.ids(cx), order);
        assert_ne!(test.labels(cx), labels);
        test.point(false, cx);
        assert_ne!(test.ids(cx), order, "once the pointer leaves, the list is in order again");
    }

    #[gpui_kit::test]
    fn the_selection_follows_the_entry_when_sorting(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let selected = test.ids(cx)[3].clone();
        test.select(&selected, cx);
        let before = test.table.read_with(cx, |table, _| table.selected_row()).unwrap();
        assert!(test.requests.borrow().contains(&Request::Select(Some(selected.clone()))));
        test.sort_by_state(cx);
        let line = test.table.read_with(cx, |table, _| table.selected_row()).expect("still selected");
        assert_ne!(line, before, "the sort was expected to move the entry");
        assert_eq!(test.lines(cx)[line], Some(selected));
    }

    #[gpui_kit::test]
    fn the_same_column_again_reverses_the_order(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        test.set_view(View::List, cx);
        let by_name = test.ids(cx);
        test.sort_by_state(cx);
        let icons = |test: &Test, cx: &mut VisualTestContext| {
            test.table.read_with(cx, |table, cx| {
                [0, STATE_COLUMN].map(|column| table.delegate().column(column, cx).sort)
            })
        };
        assert_eq!(icons(&test, cx), [Some(ColumnSort::Default), Some(ColumnSort::Ascending)]);
        // New data must not make the list forget its order.
        test.tick(cx);
        test.sort_by_state(cx);
        assert_eq!(icons(&test, cx), [Some(ColumnSort::Default), Some(ColumnSort::Descending)]);
        for descending in [false, true] {
            cx.update(|window, cx| {
                test.table.update(cx, |table, cx| {
                    table.delegate_mut().perform_sort(0, ColumnSort::Default, window, cx);
                });
            });
            draw(cx);
            let mut expected = by_name.clone();
            if descending {
                expected.reverse();
            }
            assert_eq!(test.ids(cx), expected);
        }
    }

    #[gpui_kit::test]
    fn typing_in_the_list_searches_and_escape_goes_back(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        // The first line is a heading.
        cx.simulate_keystrokes("down down");
        draw(cx);
        assert!(test.has_details(cx));
        cx.simulate_input("contoso up");
        draw(cx);
        assert_eq!(test.search(cx), "contoso up");
        let found = test.labels(cx);
        assert!(!found.is_empty() && found.len() < SERVICES);

        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(test.search(cx), "");
        assert_eq!(test.ids(cx).len(), SERVICES);
        assert!(test.has_details(cx), "the first Esc only clears the search");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!test.has_details(cx));
        assert_eq!(test.requests.borrow().last(), Some(&Request::Select(None)));
    }

    #[gpui_kit::test]
    fn from_the_search_to_the_list_with_the_keyboard(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("updater");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(test.table.read_with(cx, |table, _| table.selected_row()), Some(1));
        assert!(test.has_details(cx));
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(!test.has_details(cx), "in the list, Enter closes the details");
        cx.simulate_keystrokes("enter escape");
        draw(cx);
        assert!(test.has_details(cx) && test.search(cx).is_empty());
    }

    #[gpui_kit::test]
    fn each_kind_has_its_tab(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let ids = test.ids(cx);
        assert_eq!(ids.len(), SERVICES);
        assert!(ids.iter().all(|id| id.kind() == Some(EntryKind::Service)));
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        assert_eq!(test.ids(cx).len(), TASKS);
        test.view.update(cx, |view, cx| view.toggle_filter(Filter::Failed, cx));
        draw(cx);
        let failed = test.ids(cx).len();
        assert!(failed > 0 && failed < TASKS);
        let status = test.view.read_with(cx, |view, cx| view.status(cx));
        assert_eq!(status[0].0, format!("{failed} of {TASKS} entries"));
        test.view.update(cx, |view, cx| view.toggle_filter(Filter::Failed, cx));
        cx.simulate_keystrokes("ctrl-tab");
        draw(cx);
        assert_eq!(test.ids(cx).len(), STARTUP);
        cx.simulate_keystrokes("ctrl-tab");
        draw(cx);
        assert!(test.view.read_with(cx, |view, _| view.logs_shown()));
        cx.simulate_keystrokes("ctrl-tab");
        draw(cx);
        assert!(test.view.read_with(cx, |view, _| view.registry_shown()));
        cx.simulate_keystrokes("ctrl-tab");
        draw(cx);
        assert_eq!(test.ids(cx), ids);
    }

    #[gpui_kit::test]
    fn nothing_is_asked_of_the_registry_before_its_tab_opens(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-2 ctrl-3 ctrl-1 f5");
        draw(cx);
        assert!(test.registry_asks.borrow().is_empty());
        assert!(test.view.read_with(cx, |view, cx| view.registry().read(cx).status(cx).is_empty()));
    }

    #[gpui_kit::test]
    fn the_tab_of_the_startup_apps(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-3");
        draw(cx);
        let ids = test.ids(cx);
        assert_eq!(ids.len(), STARTUP);
        assert!(ids.iter().all(|id| id.kind() == Some(EntryKind::Startup)));
        test.select(&ids[0], cx);
        assert!(test.has_details(cx));
        // The keys that change the others do nothing here.
        cx.simulate_keystrokes("alt-enter ctrl-n");
        draw(cx);
        assert!(test.view.read_with(cx, |view, _| view.properties.is_none() && view.editor.is_none()));
        test.view.update(cx, |view, cx| view.toggle_filter(Filter::Missing, cx));
        draw(cx);
        let missing = test.ids(cx).len();
        assert!(missing > 0 && missing < STARTUP);
        // The services do not have that filter.
        cx.simulate_keystrokes("ctrl-1");
        draw(cx);
        assert_eq!(test.ids(cx).len(), SERVICES);
    }

    #[gpui_kit::test]
    fn who_opens_the_app_again_chooses_the_tab(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let mut kind_after = |show| {
            test.view.update_in(cx, |view, window, cx| {
                view.show_kind(show, window, cx);
                view.kind(cx)
            })
        };
        assert_eq!(kind_after(Show::Tasks), EntryKind::Task);
        assert_eq!(kind_after(Show::Window), EntryKind::Task, "it stays as it was");
        assert_eq!(kind_after(Show::Services), EntryKind::Service);
        let _ = kind_after(Show::EventLogs);
        assert!(test.view.read_with(cx, |view, _| view.logs_shown));
    }

    #[gpui_kit::test]
    fn each_tab_keeps_its_selection_order_and_columns(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        test.set_view(View::List, cx);
        let service = test.ids(cx)[5].clone();
        test.select(&service, cx);
        test.sort_by_state(cx);
        let services = test.ids(cx);
        let columns = |test: &Test, cx: &mut VisualTestContext| {
            test.table.read_with(cx, |table, cx| {
                [3, 4].map(|column| table.delegate().column(column, cx).name.to_string())
            })
        };
        assert_eq!(columns(&test, cx), ["Memory", "CPU"]);

        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        assert_eq!(columns(&test, cx), ["Last run", "Next run"]);
        assert!(!test.has_details(cx), "nothing was selected here");
        assert_eq!(test.requests.borrow().last(), Some(&Request::Select(None)));
        let sort = test.table.read_with(cx, |table, cx| table.delegate().column(0, cx).sort);
        assert_eq!(sort, Some(ColumnSort::Ascending), "still by name");
        let task = test.ids(cx)[7].clone();
        test.select(&task, cx);
        test.tick(cx);

        for (key, id) in [("ctrl-1", &service), ("ctrl-2", &task)] {
            cx.simulate_keystrokes(key);
            draw(cx);
            assert_eq!(test.view.read_with(cx, |view, _| view.selected.clone()).as_ref(), Some(id));
            let line = test.table.read_with(cx, |table, _| table.selected_row()).unwrap();
            assert_eq!(test.lines(cx)[line].as_ref(), Some(id));
            assert_eq!(test.requests.borrow().last(), Some(&Request::Select(Some(id.clone()))));
        }
        cx.simulate_keystrokes("ctrl-1");
        draw(cx);
        assert_eq!(test.ids(cx).len(), services.len());
        let sort = test.table.read_with(cx, |table, cx| table.delegate().column(STATE_COLUMN, cx).sort);
        assert_eq!(sort, Some(ColumnSort::Ascending));
    }

    #[gpui_kit::test]
    fn windows_can_be_hidden(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let windows = |cx: &mut VisualTestContext| {
            test.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                (0..list.rows_count(cx))
                    .filter(|&line| list.row(line).is_some_and(|row| row.is_windows))
                    .count()
            })
        };
        let count = windows(cx);
        assert!(count > 0);
        // From the search box too, where the key could mean "delete a letter".
        cx.simulate_keystrokes("ctrl-f ctrl-h");
        draw(cx);
        assert_eq!((windows(cx), test.ids(cx).len()), (0, SERVICES - count));
        let status = test.view.read_with(cx, |view, cx| view.status(cx));
        assert_eq!(status[0].0, format!("{} entries", SERVICES - count));
        assert_eq!(status[1].0, format!("{count} of Windows hidden"));
        cx.simulate_keystrokes("ctrl-h");
        draw(cx);
        assert_eq!(windows(cx), count);
    }

    #[gpui_kit::test]
    fn a_preview_follows_the_state_of_the_pc(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let mut snapshot = test.demo.snapshot();
        let running = |service: &&std::sync::Arc<Service>| {
            let start_type = service.config.ready().unwrap().start_type;
            service.status.state == ServiceState::Running && start_type == StartType::Automatic
        };
        let name = snapshot.services.iter().find(running).unwrap().status.name.clone();
        let id = EntryId::Service(name.clone());
        test.select(&id, cx);
        let offers = test.view.read_with(cx, |view, cx| view.details(cx).unwrap().offers);
        assert_eq!(offers.possible[..2], [Change::Stop, Change::Restart]);

        let requests = test.requests.borrow().len();
        test.view.update_in(cx, |view, window, cx| view.preview_selected(Change::Stop, window, cx));
        draw(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        let preview = test.view.read_with(cx, |view, _| view.preview.clone().unwrap().upgrade().unwrap());
        let changes = |cx: &mut VisualTestContext| {
            preview.read_with(cx, |it, _| it.plan().clone().map(|it| it.changes))
        };
        assert_eq!(changes(cx), Ok(vec![Change::Stop]));
        preview.update(cx, |preview, _| preview.set_also(true, &snapshot));
        assert_eq!(changes(cx), Ok(vec![Change::Stop, Change::SetStartType(StartType::Manual)]));

        // Somebody else stops it while the preview is open.
        let service = snapshot.services.iter_mut().find(|service| service.status.name == name).unwrap();
        std::sync::Arc::make_mut(service).status.state = ServiceState::Stopped;
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        assert_eq!(changes(cx), Err(Refusal::NothingToDo));

        cx.simulate_keystrokes("enter");
        let asked = test.requests.borrow()[requests..].to_vec();
        // The list says which rows can be seen, as always.
        let only_reads = asked.iter().all(|request| matches!(request, Request::Show(_)));
        assert!(only_reads, "a preview asks for nothing: {asked:?}");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(test.has_details(cx), "Esc closes only the preview");
    }

    /// A service that is running and starts with Windows.
    fn select_running(test: &Test, cx: &mut VisualTestContext) -> std::sync::Arc<Service> {
        let snapshot = test.demo.snapshot();
        let service = snapshot.services.iter().find(|service| {
            let start_type = service.config.ready().unwrap().start_type;
            service.status.state == ServiceState::Running && start_type == StartType::Automatic
        });
        let service = service.unwrap().clone();
        let id = EntryId::Service(service.status.name.clone());
        test.select(&id, cx);
        service
    }

    fn asked(test: &Test) -> Vec<ChangeRequest> {
        let requests = test.requests.borrow();
        let changes = requests.iter().filter_map(|request| match request {
            Request::Change(request) => Some(request.clone()),
            _ => None,
        });
        changes.collect()
    }

    fn press_confirm(cx: &mut VisualTestContext) {
        // The dialog slides in: the button is where it was drawn last.
        draw(cx);
        let button = cx.debug_bounds("confirm").expect("the preview is open").center();
        cx.simulate_click(button, Modifiers::default());
        draw(cx);
    }

    #[gpui_kit::test]
    fn a_startup_app_is_turned_off_from_its_preview(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-3");
        draw(cx);
        let snapshot = test.demo.snapshot();
        for for_everyone in [false, true] {
            let entry = snapshot.startup.iter().find(|entry| {
                let is_on = entry.state.ready().is_some_and(|state| state.is_on() == Some(true));
                entry.can_change() && is_on && entry.id.place.is_for_everyone() == for_everyone
            });
            let entry = entry.unwrap();
            test.select(&EntryId::Startup(entry.id.clone()), cx);
            test.view.update_in(cx, |view, window, cx| view.preview_selected(Change::TurnOff, window, cx));
            draw(cx);
            let preview = test.view.read_with(cx, |it, _| it.preview.clone().unwrap().upgrade().unwrap());
            let permission = preview.read_with(cx, |preview, _| preview.permission());
            let expected = if for_everyone { text::NEEDS_PERMISSION } else { text::NO_PERMISSION_STARTUP };
            assert_eq!(permission, expected);
            press_confirm(cx);
            let request = asked(&test).pop().unwrap();
            assert!(matches!(&request.commands[..],
                [Command::SetStartup { id, from: true, to: false, .. }] if *id == entry.id));
        }
    }

    #[gpui_kit::test]
    fn a_version_that_only_shows_previews_never_asks_for_a_change(cx: &mut TestAppContext) {
        let (test, cx) = open_with(false, cx);
        select_running(&test, cx);
        test.view.update_in(cx, |view, window, cx| view.preview_selected(Change::Stop, window, cx));
        draw(cx);
        press_confirm(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(asked(&test), []);
    }

    #[gpui_kit::test]
    fn a_change_from_the_preview_to_its_undo(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let service = select_running(&test, cx);
        test.view.update_in(cx, |view, window, cx| view.preview_selected(Change::Stop, window, cx));
        draw(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(asked(&test), [], "only the button confirms");
        press_confirm(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        let [request] = &asked(&test)[..] else { panic!("exactly one") };
        assert!(matches!(&request.commands[..],
            [Command::StopService { name, .. }] if *name == service.status.name));
        assert_eq!(request.undoes, None);

        // It is being made: nothing else can be confirmed.
        let mut snapshot = test.demo.snapshot();
        let mut record = Record {
            id: 7,
            time: LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 },
            name: request.name.clone(),
            commands: request.commands.clone(),
            outcome: Outcome::Pending,
            undoes: None,
        };
        std::sync::Arc::make_mut(&mut snapshot.changes.history).put(record.clone());
        snapshot.changes.running = Some(7);
        test.snapshots.try_send(snapshot.clone()).unwrap();
        test.view.update_in(cx, |view, window, cx| view.preview_selected(Change::Restart, window, cx));
        draw(cx);
        press_confirm(cx);
        assert_eq!(asked(&test).len(), 1);
        cx.simulate_keystrokes("escape");

        // Done: the undo is a change like the others, with its preview.
        record.outcome = Outcome::Done;
        let changes = &mut snapshot.changes;
        std::sync::Arc::make_mut(&mut changes.history).put(record);
        (changes.running, changes.last) = (None, Some(7));
        let stopped: Vec<_> =
            request.commands[0].dependents().unwrap().iter().chain([&service.status.name]).collect();
        for service in &mut snapshot.services {
            if stopped.contains(&&service.status.name) {
                std::sync::Arc::make_mut(service).status.state = ServiceState::Stopped;
            }
        }
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        cx.simulate_keystrokes("ctrl-z");
        draw(cx);
        assert_eq!(asked(&test).len(), 1, "Ctrl+Z only opens the preview");
        press_confirm(cx);
        let undo = asked(&test).pop().unwrap();
        assert_eq!(undo.undoes, Some(7));
        assert!(matches!(&undo.commands[..],
            [Command::StartService { name, .. }] if *name == service.status.name));

        test.view.update_in(cx, |view, window, cx| view.open_history(window, cx));
        draw(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    }

    #[gpui_kit::test]
    fn from_the_properties_to_the_change(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let service = select_running(&test, cx);
        cx.simulate_keystrokes("alt-enter");
        draw(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        click("continue".into(), cx);
        assert!(test.view.read_with(cx, |view, _| view.preview.is_none()), "nothing was chosen");

        let form = test.view.read_with(cx, |view, _| view.properties.clone().unwrap().upgrade().unwrap());
        // What was chosen in a page is kept while the other is shown.
        form.update(cx, |form, cx| form.show(properties::Page::Failure, cx));
        form.update(cx, |form, cx| {
            form.choose(StartType::Manual, 0, RecoveryAction::Restart);
            cx.notify();
        });
        draw(cx);
        click("continue".into(), cx);
        let preview = |cx: &mut VisualTestContext| {
            let preview = test.view.read_with(cx, |view, _| view.preview.clone().unwrap().upgrade().unwrap());
            preview.read_with(cx, |it, _| it.plan().clone().unwrap())
        };
        assert_eq!(preview(cx).commands.len(), 2);
        assert_eq!(asked(&test), []);
        // Back to the choices, which are still there.
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(form.read_with(cx, |form, _| form.changes().len()), 2);
        click("continue".into(), cx);
        press_confirm(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)), "both close");
        let [request] = &asked(&test)[..] else { panic!("exactly one") };
        assert!(matches!(&request.commands[..],
            [Command::SetStartType { name, to: StartType::Manual, .. }, Command::SetOnFailure { to, .. }]
                if *name == service.status.name && to.actions[0] == (RecoveryAction::Restart, 60_000)));
    }

    fn right_click(selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).expect("it is on the screen").center();
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        draw(cx);
        draw(cx);
    }

    /// The entry and the change of the preview on the screen.
    fn previewed(test: &Test, cx: &mut VisualTestContext) -> (EntryId, Vec<Change>) {
        let preview = test.view.read_with(cx, |view, _| view.preview.clone().unwrap().upgrade().unwrap());
        match preview.read_with(cx, |preview, _| preview.goal().clone()) {
            Goal::Change(entry, changes) => (entry, changes),
            Goal::Undo(_) => panic!("it is not an undo"),
        }
    }

    #[gpui_kit::test]
    fn the_right_button_shows_what_can_be_done(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        select_running(&test, cx);
        let selected =
            |cx: &mut VisualTestContext| test.view.read_with(cx, |view, _| view.selected.clone().unwrap());
        let before = selected(cx);
        // The first line is a heading.
        let line = test.lines(cx).into_iter().skip(1).take(10).position(|line| {
            let Some(id) = &line else { return false };
            let offers = change::offers(&test.demo.snapshot(), id);
            *id != before && offers.possible.first() == Some(&Change::Stop)
        });
        let line = line.expect("one that is running") + 1;
        right_click(format!("line-{line}").leak(), cx);
        let entry = test.lines(cx)[line].clone().unwrap();
        assert_eq!(selected(cx), entry, "the menu is about the entry under the pointer");
        assert!(test.view.read_with(cx, |view, _| view.preview.is_none()));
        // "Start" is there but switched off.
        cx.simulate_keystrokes("down enter");
        draw(cx);
        assert_eq!(previewed(&test, cx), (entry, vec![Change::Stop]));
        assert_eq!(asked(&test), [], "only its preview");
        cx.simulate_keystrokes("escape");
        draw(cx);

        // Without a mouse; the last choice is that of the properties.
        cx.update(|window, cx| test.table.focus_handle(cx).focus(window, cx));
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        cx.simulate_keystrokes("up enter");
        draw(cx);
        assert!(test.view.read_with(cx, |view, _| view.properties.is_some()));
    }

    const SERVICES_ONLY: Consoles = Consoles { services: true, ..Consoles::NONE };
    const TASKS_ONLY: Consoles = Consoles { tasks: true, ..Consoles::NONE };
    const EVENTS_ONLY: Consoles = Consoles { events: true, ..Consoles::NONE };
    const BOTH: Consoles = Consoles { services: true, tasks: true, events: false };

    fn asked_to_replace(test: &Test) -> Vec<Consoles> {
        test.replace.lock().unwrap().0.clone()
    }

    /// Only while every switch can be used, and with the settings open.
    fn choose_replace(test: &Test, console: Console, cx: &mut VisualTestContext) {
        let is_possible = |console| test.view.read_with(cx, |view, _| view.can_replace(console).is_some());
        assert!(Console::ALL.into_iter().all(is_possible));
        let selector = match console {
            Console::Services => "replace-services",
            Console::TaskScheduler => "replace-tasks",
            Console::EventViewer => "replace-events",
        };
        click(selector.into(), cx);
    }

    #[gpui_kit::test]
    fn each_console_is_replaced_and_restored_from_the_settings(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let state = |cx: &mut VisualTestContext| test.view.read_with(cx, |view, _| view.replacement);
        assert_eq!(state(cx), Some(Replacement::Off));
        assert!(asked_to_replace(&test).is_empty(), "opening the app only reads");
        click("settings".into(), cx);
        draw(cx);
        assert!(asked_to_replace(&test).is_empty(), "opening the settings too");

        let steps = [
            (Console::Services, SERVICES_ONLY),
            (Console::TaskScheduler, BOTH),
            (Console::Services, TASKS_ONLY),
            (Console::EventViewer, TASKS_ONLY.with(Console::EventViewer, true)),
            (Console::TaskScheduler, EVENTS_ONLY),
            (Console::EventViewer, Consoles::NONE),
        ];
        for (console, wanted) in steps {
            let after = if wanted == Consoles::NONE { Replacement::Off } else { Replacement::On(wanted) };
            test.replace.lock().unwrap().1 = Ok(after);
            choose_replace(&test, console, cx);
            assert_eq!(asked_to_replace(&test).last(), Some(&wanted), "the others stay as they were");
            assert_eq!(state(cx), Some(after));
        }
        assert_eq!(asked_to_replace(&test).len(), steps.len());

        test.replace.lock().unwrap().1 = Err(Problem { code: 5, message: "Access denied".into() });
        choose_replace(&test, Console::Services, cx);
        assert_eq!(state(cx), Some(Replacement::Off), "read again");
        let notice = test.view.read_with(cx, |view, _| view.notice.clone().unwrap());
        assert!(notice.contains("was not changed: Access denied"), "{notice}");
    }

    #[gpui_kit::test]
    fn the_consoles_are_replaced_only_when_it_is_possible(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let mut can_replace = |can_change, state| {
            test.view.update(cx, |view, _| {
                (view.can_change, view.replacement) = (can_change, state);
                Console::ALL.map(|console| view.can_replace(console))
            })
        };
        assert_eq!(
            can_replace(true, Some(Replacement::Off)),
            [Some(SERVICES_ONLY), Some(TASKS_ONLY), Some(EVENTS_ONLY)]
        );
        assert_eq!(can_replace(false, Some(Replacement::Off)), [None; 3], "it only shows previews");
        for state in [Some(Replacement::Other), Some(Replacement::NotInstalled), None] {
            assert_eq!(can_replace(true, state), [None; 3], "{state:?}");
        }
        let restored = [Some(Consoles::NONE), None, None];
        assert_eq!(can_replace(false, Some(Replacement::On(SERVICES_ONLY))), restored, "always possible");
    }

    #[gpui_kit::test]
    fn the_bar_on_the_left_and_the_icons_of_the_filters(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        click("tab-tasks".into(), cx);
        assert_eq!(test.view.read_with(cx, |view, cx| view.kind(cx)), EntryKind::Task);
        assert!(cx.debug_bounds("filter-Running").is_some());
        click("tab-startup".into(), cx);
        assert!(cx.debug_bounds("filter-Running").is_none(), "they are those of the tab");
        click("filter-Missing".into(), cx);
        let filter = |cx: &mut VisualTestContext| {
            test.view.read_with(cx, |view, cx| view.table.read(cx).delegate().query().filter)
        };
        assert_eq!(filter(cx), Some(Filter::Missing));
        click("filter-Missing".into(), cx);
        assert_eq!(filter(cx), None);
        assert!(cx.debug_bounds("open-windows").is_some(), "not pressed: it would open the real one");

        // In a narrow window the bar has only the icons, and is still used.
        let wide = cx.debug_bounds("tab-services").unwrap().size.width;
        cx.simulate_resize(gpui_kit::size(px(800.), px(600.)));
        draw(cx);
        assert!(cx.debug_bounds("tab-services").unwrap().size.width < wide / 2.);
        click("tab-services".into(), cx);
        assert_eq!(test.view.read_with(cx, |view, cx| view.kind(cx)), EntryKind::Service);
    }

    #[gpui_kit::test]
    fn a_task_has_its_own_choices(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let snapshot = test.demo.snapshot();
        let task = snapshot.tasks.iter().map(|task| EntryId::Task(task.path.clone()));
        let task = task
            .into_iter()
            .find(|id| change::offers(&snapshot, id).possible.first() == Some(&Change::RunTask));
        let task = task.unwrap();
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        test.select(&task, cx);
        cx.update(|window, cx| test.table.focus_handle(cx).focus(window, cx));
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        cx.simulate_keystrokes("down enter");
        draw(cx);
        assert_eq!(previewed(&test, cx), (task, vec![Change::RunTask]));
    }

    fn has_dialog(cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| window.has_active_dialog(cx))
    }

    fn editor(test: &Test, cx: &mut VisualTestContext) -> Entity<TaskEditor> {
        test.view.read_with(cx, |view, _| view.editor.clone().unwrap().upgrade().unwrap())
    }

    /// What the preview on the screen shows, and whether the app makes it without administrator permission.
    fn planned(test: &Test, cx: &mut VisualTestContext) -> (Result<Plan, Refusal>, bool) {
        let preview = test.view.read_with(cx, |view, _| view.preview.clone().unwrap().upgrade().unwrap());
        preview.read_with(cx, |preview, _| (preview.plan().clone(), preview.is_ordinary()))
    }

    const EXAMPLE: &str = r"C:\Program Files\Example\example.exe";

    fn example(arguments: &str) -> Program {
        Program { command: EXAMPLE.into(), arguments: arguments.into(), folder: String::new() }
    }

    fn draft(run_as: RunAs) -> TaskDraft {
        let mut choices = task_editor::Choices::create();
        choices.set("My copy", run_as, example(""));
        let Ok((_, Change::CreateTask(draft))) = choices.change() else { panic!("it is complete") };
        draft
    }

    /// Adds "My copy" to the tasks of the demo.
    fn add_task(snapshot: &mut Snapshot, draft: Result<TaskDraft, Uneditable>) -> EntryId {
        let path = TaskPath(r"\My copy".into());
        let mut task = Task::clone(&snapshot.tasks[0]);
        task.path = path.clone();
        let Loadable::Ready(definition) = &mut task.definition else { panic!("the demo is all read") };
        definition.is_ordinary = draft.as_ref().is_ok_and(|draft| !draft.run_as.has_full_rights());
        definition.kept = Vec::new();
        definition.draft = draft;
        snapshot.tasks.push(Arc::new(task));
        EntryId::Task(path)
    }

    /// Selected in its tab.
    fn open_with_task(
        draft: Result<TaskDraft, Uneditable>,
        cx: &mut TestAppContext,
    ) -> (Test, EntryId, &mut VisualTestContext) {
        let (test, cx) = open(cx);
        let mut snapshot = test.demo.snapshot();
        let task = add_task(&mut snapshot, draft);
        test.snapshots.try_send(snapshot).unwrap();
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        test.select(&task, cx);
        cx.update(|window, cx| test.table.focus_handle(cx).focus(window, cx));
        draw(cx);
        (test, task, cx)
    }

    #[gpui_kit::test]
    fn from_an_empty_form_to_a_new_task(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        assert!(cx.debug_bounds("new-task").is_none());
        cx.simulate_keystrokes("ctrl-n");
        draw(cx);
        assert!(!has_dialog(cx), "a service cannot be created");
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        assert!(cx.debug_bounds("new-task").is_some());
        cx.simulate_keystrokes("ctrl-n");
        draw(cx);
        // The name comes first, ready to be written.
        cx.simulate_input("My copy");
        cx.simulate_keystrokes("enter");
        draw(cx);
        click("continue".into(), cx);
        assert!(test.view.read_with(cx, |view, _| view.preview.is_none()), "it has no program yet");

        let form = editor(&test, cx);
        form.update(cx, |form, cx| form.show(task_editor::Page::Program, cx));
        draw(cx);
        click("task-program".into(), cx);
        cx.simulate_input(&format!("\"{EXAMPLE}\""));
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(test.view.read_with(cx, |view, _| view.preview.is_none()), "only the button goes on");
        click("continue".into(), cx);
        let path = TaskPath(r"\My copy".into());
        let expected = Change::CreateTask(draft(RunAs::Me));
        assert_eq!(previewed(&test, cx), (EntryId::Task(path.clone()), vec![expected]));
        assert!(planned(&test, cx).1, "Windows asks no permission for it");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(asked(&test), []);

        // Back to the choices, which are still there.
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(has_dialog(cx));
        assert!(form.read_with(cx, |form, _| form.choices().change().is_ok()));
        click("continue".into(), cx);
        press_confirm(cx);
        assert!(!has_dialog(cx), "both close");
        let [request] = &asked(&test)[..] else { panic!("exactly one") };
        assert_eq!(request.commands, [Command::CreateTask { path, draft: draft(RunAs::Me) }]);
    }

    #[gpui_kit::test]
    fn a_start_is_written_and_removed(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        click("new-task".into(), cx);
        let form = editor(&test, cx);
        form.update(cx, |form, cx| {
            form.choose(|choices| choices.set("My copy", RunAs::Me, example("")), cx);
            form.show(task_editor::Page::Starts, cx);
        });
        draw(cx);
        click("add-start".into(), cx);
        let start = |cx: &mut VisualTestContext| match form.read_with(cx, |form, _| form.choices().change()) {
            Ok((_, Change::CreateTask(draft))) => draft.starts.first().cloned(),
            _ => None,
        };
        let is_daily = |every| Schedule::Daily { every };
        assert_eq!(start(cx).unwrap().schedule, is_daily(1));
        for (selector, text) in [("start-every", "3"), ("start-day", "2030-02-28"), ("start-hour", "7:30")] {
            click(selector.into(), cx);
            cx.simulate_keystrokes("ctrl-a backspace");
            draw(cx);
            assert_eq!(start(cx), None, "{selector} is empty");
            cx.simulate_input(text);
        }
        draw(cx);
        let written = start(cx).unwrap();
        assert_eq!(written.schedule, is_daily(3));
        assert_eq!(written.from.unwrap().to_string(), "2030-02-28T07:30:00");
        click("remove-start-0".into(), cx);
        assert_eq!(start(cx), None);
        assert!(form.read_with(cx, |form, _| form.choices().change().is_ok()), "it runs only when asked");
        assert_eq!(asked(&test), []);
    }

    fn questions(form: &Entity<TaskEditor>, cx: &mut VisualTestContext) -> Option<Vec<EventQuestion>> {
        form.read_with(cx, |form, _| match form.choices().change() {
            Ok((_, Change::CreateTask(draft) | Change::EditTask(draft))) => {
                Some(draft.questions().cloned().collect())
            }
            _ => None,
        })
    }

    #[gpui_kit::test]
    fn an_event_is_written_in_the_form(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        test.view.update_in(cx, |view, window, cx| {
            view.open_task_on_event(EventKind::new("Application", "Example", Some(7)), window, cx);
        });
        draw(cx);
        let form = editor(&test, cx);
        form.update(cx, |form, cx| {
            form.choose(|choices| choices.set("My copy", RunAs::Me, example("")), cx);
            form.show(task_editor::Page::Starts, cx);
        });
        draw(cx);
        let kind = |log, source, id| Some(vec![EventQuestion::Kind(EventKind::new(log, source, id))]);
        assert_eq!(questions(&form, cx), kind("Application", "Example", Some(7)));
        assert!(cx.debug_bounds("similar-log-0").is_none(), "it is a log of this PC");
        let write = |selector: &'static str, text: &str, cx: &mut VisualTestContext| {
            click(selector.into(), cx);
            cx.simulate_keystrokes("ctrl-a backspace");
            cx.simulate_input(text);
            draw(cx);
        };
        write("event-log", "cont", cx);
        assert_eq!(questions(&form, cx), kind("cont", "Example", Some(7)));
        assert!(cx.debug_bounds("similar-log-1").is_none(), "Windows starts no task from a debug log");
        click("similar-log-0".into(), cx);
        assert_eq!(questions(&form, cx), kind("Contoso/Admin", "Example", Some(7)));
        assert!(cx.debug_bounds("similar-log-0").is_none(), "it is chosen");
        write("event-source", "contoso", cx);
        click("similar-source-1".into(), cx);
        write("event-number", "12", cx);
        assert_eq!(questions(&form, cx), kind("Contoso/Admin", "Contoso Backup", Some(12)));
        write("event-number", "a", cx);
        assert_eq!(questions(&form, cx), None);
        write("event-number", " ", cx);
        assert_eq!(questions(&form, cx), kind("Contoso/Admin", "Contoso Backup", None));
        write("event-log", " ", cx);
        assert_eq!(questions(&form, cx), None);
        assert_eq!(asked(&test), []);
    }

    #[gpui_kit::test]
    fn a_question_of_others_is_shown_and_kept(cx: &mut TestAppContext) {
        let question =
            "<QueryList>\n  <Query Path='System'>\n    <Select>*</Select>\n  </Query>\n</QueryList>";
        let question = EventQuestion::Written(question.into());
        let schedule = Schedule::Event(EventStart::new(question.clone()));
        let mut before = draft(RunAs::Me);
        before.starts = vec![rsvc_core::task_draft::Start {
            schedule,
            enabled: true,
            from: None,
            until: None,
            repeat: None,
            delay: None,
            random_delay: None,
            time_limit: None,
        }];
        let (test, _, cx) = open_with_task(Ok(before), cx);
        cx.simulate_keystrokes("alt-enter");
        draw(cx);
        let form = editor(&test, cx);
        form.update(cx, |form, cx| form.show(task_editor::Page::Starts, cx));
        draw(cx);
        assert!(cx.debug_bounds("event-question").is_some() && cx.debug_bounds("event-log").is_none());
        form.update(cx, |form, cx| form.show(task_editor::Page::General, cx));
        draw(cx);
        click("task-description".into(), cx);
        cx.simulate_input("Another");
        assert_eq!(questions(&form, cx), Some(vec![question]), "the rest changes, and it does not");
        form.update(cx, |form, cx| form.show(task_editor::Page::Starts, cx));
        draw(cx);
        click("event-question".into(), cx);
        cx.simulate_keystrokes("ctrl-end");
        cx.simulate_input("x");
        draw(cx);
        assert_eq!(questions(&form, cx), None, "it is no longer a question");
    }

    #[gpui_kit::test]
    fn a_task_is_edited(cx: &mut TestAppContext) {
        let before = draft(RunAs::Me);
        let (test, task, cx) = open_with_task(Ok(before.clone()), cx);
        cx.simulate_keystrokes("alt-enter");
        draw(cx);
        let form = editor(&test, cx);
        for page in [
            task_editor::Page::Starts,
            task_editor::Page::Program,
            task_editor::Page::Options,
            task_editor::Page::General,
        ] {
            form.update(cx, |form, cx| form.show(page, cx));
            draw(cx);
        }
        click("continue".into(), cx);
        assert!(test.view.read_with(cx, |view, _| view.preview.is_none()), "nothing was chosen");
        click("task-description".into(), cx);
        cx.simulate_input("Every evening");
        draw(cx);
        click("continue".into(), cx);
        let after = TaskDraft { description: "Every evening".into(), ..before.clone() };
        let EntryId::Task(path) = task else { panic!() };
        let expected = Command::EditTask { path, from: before, to: after };
        let (plan, is_ordinary) = planned(&test, cx);
        assert_eq!((plan.unwrap().commands, is_ordinary), (vec![expected.clone()], true));
        press_confirm(cx);
        let [request] = &asked(&test)[..] else { panic!("exactly one") };
        assert_eq!(request.commands, [expected]);
    }

    #[gpui_kit::test]
    fn a_task_that_cannot_be_edited_says_why(cx: &mut TestAppContext) {
        let (test, _, cx) = open_with_task(Err(Uneditable::Password), cx);
        let offers = test.view.read_with(cx, |view, cx| view.details(cx).unwrap().offers);
        assert!(!offers.edit);
        assert!(offers.refused.contains(&Refusal::Uneditable(Uneditable::Password)));
        cx.simulate_keystrokes("alt-enter");
        draw(cx);
        // The icon is in its place, switched off.
        click("properties".into(), cx);
        assert!(!has_dialog(cx));
    }

    #[gpui_kit::test]
    fn a_task_is_deleted_only_from_the_preview(cx: &mut TestAppContext) {
        let (test, task, cx) = open_with_task(Ok(draft(RunAs::Me)), cx);
        cx.simulate_keystrokes("delete");
        draw(cx);
        assert!(!has_dialog(cx), "the key does nothing by itself");
        test.view.update_in(cx, |view, window, cx| view.preview_selected(Change::DeleteTask, window, cx));
        draw(cx);
        assert_eq!(previewed(&test, cx), (task, vec![Change::DeleteTask]));
        cx.simulate_keystrokes("enter delete");
        draw(cx);
        assert_eq!(asked(&test), []);
        press_confirm(cx);
        let [request] = &asked(&test)[..] else { panic!("exactly one") };
        assert!(matches!(&request.commands[..], [Command::DeleteTask { .. }]));
    }

    #[gpui_kit::test]
    fn the_preview_says_what_is_refused(cx: &mut TestAppContext) {
        let (test, _, cx) = open_with_task(Ok(draft(RunAs::Me)), cx);
        cx.simulate_keystrokes("ctrl-n");
        draw(cx);
        let form = editor(&test, cx);
        let choose = |name: &str, run_as, cx: &mut VisualTestContext| {
            form.update(cx, |form, cx| {
                form.choose(|choices| choices.set(name, run_as, example(&"long ".repeat(90))), cx);
            });
            draw(cx);
            click("continue".into(), cx);
        };
        choose("my COPY", RunAs::Me, cx);
        assert_eq!(planned(&test, cx).0, Err(Refusal::Exists));
        press_confirm(cx);
        assert_eq!(asked(&test), []);
        cx.simulate_keystrokes("escape");
        draw(cx);

        choose("Another copy", RunAs::System, cx);
        let (plan, is_ordinary) = planned(&test, cx);
        assert!(plan.is_ok() && !is_ordinary, "it needs administrator permission");
        // Texts as long as they can be leave the button where it can be pressed.
        press_confirm(cx);
        assert_eq!(asked(&test).len(), 1);
    }

    #[gpui_kit::test]
    fn a_new_task_is_selected_once(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        let selected = |cx: &mut VisualTestContext| test.view.read_with(cx, |view, _| view.selected.clone());
        let show = |snapshot: &Snapshot, cx: &mut VisualTestContext| {
            test.snapshots.try_send(snapshot.clone()).unwrap();
            draw(cx);
        };
        let mut snapshot = test.demo.snapshot();
        let path = TaskPath(r"\My copy".into());
        let record = Record {
            id: 3,
            time: LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 },
            name: "My copy".into(),
            commands: vec![Command::CreateTask { path, draft: draft(RunAs::Me) }],
            outcome: Outcome::Done,
            undoes: None,
        };
        Arc::make_mut(&mut snapshot.changes.history).put(record);
        snapshot.changes.last = Some(3);
        show(&snapshot, cx);
        assert_eq!(selected(cx), None, "it is not in the list yet");
        let task = add_task(&mut snapshot, Ok(draft(RunAs::Me)));
        show(&snapshot, cx);
        assert_eq!(selected(cx), Some(task.clone()));
        let other = test.ids(cx).into_iter().find(|id| *id != task).unwrap();
        test.select(&other, cx);
        show(&snapshot, cx);
        assert_eq!(selected(cx), Some(other), "then the user chooses");
    }

    #[gpui_kit::test]
    fn a_user_is_written_by_name(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        select_running(&test, cx);
        cx.simulate_keystrokes("alt-enter");
        draw(cx);
        let form = test.view.read_with(cx, |view, _| view.properties.clone().unwrap().upgrade().unwrap());
        let changes = |cx: &mut VisualTestContext| form.read_with(cx, |form, _| form.changes());
        form.update(cx, |form, cx| {
            form.choose_account(AccountKind::User, "");
            cx.notify();
        });
        draw(cx);
        assert_eq!(changes(cx), [], "there is no name yet");
        click("user".into(), cx);
        cx.simulate_input("Ann");
        assert_eq!(changes(cx), [Change::SetAccount(r".\Ann".into())]);
        form.update(cx, |form, _| form.choose_account(AccountKind::User, "a|b"));
        assert_eq!(changes(cx), [], "Windows has no such names");
        form.update(cx, |form, _| form.choose_account(AccountKind::System, ""));
        assert_eq!(changes(cx), [], "it is the present one");
        form.update(cx, |form, _| form.choose_account(AccountKind::LocalService, ""));
        draw(cx);
        click("continue".into(), cx);
        press_confirm(cx);
        let [request] = &asked(&test)[..] else { panic!("exactly one") };
        assert!(matches!(&request.commands[..], [Command::SetAccount { to, .. }]
            if to == r"NT AUTHORITY\LocalService"));
    }

    #[gpui_kit::test]
    fn f5_reads_everything_again(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("f5");
        assert_eq!(test.requests.borrow().last(), Some(&Request::Refresh));
    }

    #[gpui_kit::test]
    fn every_cell_can_be_read_by_a_screen_reader(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        for view in View::ALL {
            test.set_view(view, cx);
            test.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                for line in 0..list.rows_count(cx) {
                    // A heading has only its name.
                    let columns = if list.row(line).is_some() { list.columns_count(cx) } else { 1 };
                    for column in 0..columns {
                        assert!(list.cell_label(line, column, cx).is_some_and(|text| !text.is_empty()));
                    }
                }
            });
        }
    }

    /// The second and the third service need the first, whose name is returned by [`parent`].
    fn open_tree(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
        let (test, cx) = open(cx);
        let mut snapshot = test.demo.snapshot();
        let name = snapshot.services[0].status.name.clone();
        for service in &mut snapshot.services[1..3] {
            let service = std::sync::Arc::make_mut(service);
            let Loadable::Ready(config) = &mut service.config else { panic!() };
            config.depends_on = vec![Dependency::Service(name.clone())];
        }
        test.snapshots.try_send(snapshot).unwrap();
        test.set_view(View::Tree, cx);
        (test, cx)
    }

    fn parent(test: &Test) -> (EntryId, String) {
        let status = test.demo.snapshot().services[0].status.clone();
        (EntryId::Service(status.name), status.display_name.to_string())
    }

    fn click(selector: String, cx: &mut VisualTestContext) {
        let selector: &'static str = selector.leak();
        let at = cx.debug_bounds(selector).expect("it is on the screen").center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }

    /// What was asked about the administrator rights.
    fn switches(test: &Test) -> Vec<Request> {
        let is_switch = |request: &&Request| matches!(request, Request::Unlock | Request::Lock);
        test.requests.borrow().iter().filter(is_switch).cloned().collect()
    }

    #[gpui_kit::test]
    fn the_rights_are_unlocked_and_locked_from_the_status_bar(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        click("access".into(), cx);
        assert_eq!(switches(&test), [Request::Unlock]);

        // The prompt is open: nothing more can be asked.
        let mut snapshot = test.demo.snapshot();
        snapshot.own.switch = Some(Switch::Unlock);
        test.snapshots.try_send(snapshot.clone()).unwrap();
        draw(cx);
        click("access".into(), cx);
        assert_eq!(switches(&test).len(), 1);

        snapshot.own.switch = None;
        snapshot.own.helper = Some(Helper { process: 7, until_locked: true });
        test.snapshots.try_send(snapshot.clone()).unwrap();
        draw(cx);
        click("access".into(), cx);
        assert_eq!(switches(&test), [Request::Unlock, Request::Lock]);

        snapshot.own = Own { problem: Some(SwitchProblem::Ended), ..Own::default() };
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        let says = test.view.read_with(cx, |view, cx| view.status(cx));
        assert!(says.iter().any(|(text, is_trouble)| *is_trouble && text.contains("has ended")), "{says:?}");
    }

    #[gpui_kit::test]
    fn the_preview_says_whether_windows_will_ask_for_a_permission(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        select_running(&test, cx);
        test.view.update_in(cx, |view, window, cx| view.preview_selected(Change::Stop, window, cx));
        draw(cx);
        let permission = |cx: &mut VisualTestContext| {
            let preview = test.view.read_with(cx, |view, _| view.preview.clone().unwrap().upgrade().unwrap());
            preview.read_with(cx, |preview, _| preview.permission())
        };
        assert_eq!(permission(cx), text::NEEDS_PERMISSION);
        let mut snapshot = test.demo.snapshot();
        snapshot.own.helper = Some(Helper { process: 7, until_locked: false });
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        assert_eq!(permission(cx), text::PERMISSION_GIVEN, "also while the preview is open");
    }

    #[gpui_kit::test]
    fn a_long_message_does_not_hide_the_rights(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        test.view.update(cx, |view, cx| {
            view.notice = Some("A very long message. ".repeat(40));
            cx.notify();
        });
        draw(cx);
        let button = cx.debug_bounds("access").expect("it is there");
        let window = cx.update(|window, _| window.viewport_size());
        assert!(button.right() <= window.width && button.size.width > px(20.), "{button:?} in {window:?}");
    }

    #[gpui_kit::test]
    fn sections_close_with_a_click_and_stay_closed(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        let headings = test.headings(cx);
        let names = ["Services, ", "Windows services, "];
        assert_eq!(headings.len(), 2);
        assert!(headings.iter().zip(names).all(|(it, name)| it.starts_with(name) && it.ends_with("open")));
        let all = test.ids(cx).len();
        assert_eq!(all, SERVICES);

        click("line-0".into(), cx);
        let left = test.ids(cx).len();
        assert!(left < all);
        assert!(test.headings(cx)[0].ends_with("closed"));
        assert_eq!(test.status(cx), format!("{all} entries"), "what is closed is still in the list");
        assert!(!test.has_details(cx));
        test.tick(cx);
        test.set_view(View::List, cx);
        assert_eq!((test.ids(cx).len(), test.headings(cx).len()), (all, 0));
        test.set_view(View::Sections, cx);
        assert_eq!(test.ids(cx).len(), left);
        click("line-0".into(), cx);
        assert_eq!(test.ids(cx).len(), all);
    }

    #[gpui_kit::test]
    fn the_sections_are_right_even_if_the_window_opens_under_the_pointer(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let known = test.demo.snapshot();
        let mut unknown = known.clone();
        unknown.origins_progress.reading = true;
        for service in &mut unknown.services {
            std::sync::Arc::make_mut(service).provenance = Loadable::Pending;
        }
        for task in &mut unknown.tasks {
            std::sync::Arc::make_mut(task).provenance = Loadable::Pending;
        }
        // As if the app had just started.
        let mut list = EntryList::new(std::rc::Rc::new(|_| {}));
        let headings = |list: &EntryList, cx: &App| {
            (0..list.rows_count(cx)).filter(|&line| list.row(line).is_none()).count()
        };
        list.update(&unknown);
        list.set_pointed(true);
        list.update(&unknown);
        cx.update(|_, cx| assert_eq!(headings(&list, cx), 1));
        list.update(&known);
        cx.update(|_, cx| assert_eq!(headings(&list, cx), 2));
        // From now on nothing moves under the pointer.
        list.update(&unknown);
        list.update(&known);
        list.update(&unknown);
        cx.update(|_, cx| assert_eq!(headings(&list, cx), 2));
    }

    /// With the mouse, as the user does: a refresh arrives while the button is still down.
    #[gpui_kit::test]
    fn a_column_keeps_the_width_given_by_the_user(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        let width = |test: &Test, cx: &mut VisualTestContext| {
            test.table.read_with(cx, |table, _| f32::from(table.col_width(0).unwrap()))
        };
        let before = width(&test, cx);
        let title = cx.debug_bounds("title-0").expect("it is on the screen");
        let next = cx.debug_bounds("title-1").expect("it is on the screen");
        // The border is in the middle of the margins between the two titles.
        let edge = point(next.left() - px(9.), title.center().y);
        let by = |x: f32| point(edge.x + px(x), edge.y);
        cx.simulate_mouse_down(edge, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(by(20.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(by(60.), MouseButton::Left, Modifiers::default());
        assert_eq!(width(&test, cx), before + 60.);
        test.tick(cx);
        assert_eq!(width(&test, cx), before + 60., "still dragging");
        cx.simulate_mouse_move(by(80.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(by(80.), MouseButton::Left, Modifiers::default());
        test.tick(cx);
        test.sort_by_state(cx);
        test.set_view(View::List, cx);
        assert_eq!(width(&test, cx), before + 80.);
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        assert_ne!(width(&test, cx), before + 80., "the other tab has its own");
        cx.simulate_keystrokes("ctrl-1");
        draw(cx);
        assert_eq!(width(&test, cx), before + 80.);
    }

    /// The size of the window in the first picture of the README.
    #[gpui_kit::test]
    fn the_details_do_not_cover_the_memory_and_the_cpu(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let name =
            |cx: &mut VisualTestContext| test.table.read_with(cx, |table, _| table.col_width(0).unwrap());
        let last = |cx: &mut VisualTestContext| {
            let title = cx.debug_bounds("title-4").expect("it is on the screen");
            title.right()
        };
        cx.simulate_resize(gpui_kit::size(px(1280.), px(748.)));
        draw(cx);
        select_running(&test, cx);
        draw(cx);
        assert_eq!(name(cx), px(238.), "1280, without the bar, the details and the other columns");
        assert!(last(cx) <= px(880.), "{:?}", last(cx));

        // Also when there is less room than the names need: they are never too narrow to be read.
        cx.simulate_resize(gpui_kit::size(px(1000.), px(748.)));
        draw(cx);
        assert_eq!(name(cx), px(200.));

        // With enough room, all as it was.
        cx.simulate_resize(gpui_kit::size(px(1900.), px(748.)));
        draw(cx);
        assert_eq!(name(cx), px(340.));
    }

    #[gpui_kit::test]
    fn a_search_finds_what_is_closed(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_input("contoso");
        draw(cx);
        let found = test.ids(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        for _ in 0..2 {
            let line = test.headings(cx).iter().position(|heading| heading.ends_with("open")).unwrap();
            // Those before it are closed: each one takes one line.
            click(format!("line-{line}"), cx);
        }
        assert_eq!((test.ids(cx).len(), test.headings(cx).len()), (0, 2));
        cx.simulate_input("contoso");
        draw(cx);
        assert_eq!(test.ids(cx), found);
        click("line-0".into(), cx);
        assert_eq!(test.ids(cx), found, "during a search nothing closes");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(test.ids(cx), []);
    }

    #[gpui_kit::test]
    fn the_keyboard_opens_closes_and_goes_past_headings(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("down");
        draw(cx);
        assert!(test.selected(cx).unwrap().starts_with("Services, "));
        assert!(!test.has_details(cx), "a heading has no details");
        assert_eq!(test.requests.borrow().last(), Some(&Request::Select(None)));
        cx.simulate_keystrokes("left");
        draw(cx);
        assert!(test.selected(cx).unwrap().ends_with("closed"));
        cx.simulate_keystrokes("enter enter left down");
        draw(cx);
        assert!(test.selected(cx).unwrap().starts_with("Windows services, "));
        cx.simulate_keystrokes("right");
        draw(cx);
        assert!(!test.selected(cx).unwrap().starts_with("Windows services, "), "already open: it goes in");
        assert!(test.has_details(cx));
    }

    #[gpui_kit::test]
    fn arrows_reach_every_line(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        let count = test.lines(cx).len();
        let line = |cx: &mut VisualTestContext| test.table.read_with(cx, |table, _| table.selected_row());
        for expected in 0..count {
            cx.simulate_keystrokes("down");
            assert_eq!(line(cx), Some(expected));
        }
        for expected in (0..count - 1).rev() {
            cx.simulate_keystrokes("up");
            assert_eq!(line(cx), Some(expected));
        }
    }

    #[gpui_kit::test]
    fn services_in_the_tree_open_and_close(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        let all = test.ids(cx).len();
        assert_eq!(all, SERVICES);
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        assert!(test.headings(cx).iter().any(|heading| heading.starts_with("Contoso, folder, ")));
        cx.simulate_keystrokes("ctrl-1");
        draw(cx);
        let (id, name) = parent(&test);
        test.select(&id, cx);
        assert_eq!(test.selected(cx), Some(format!("{name}, open")));
        assert!(test.has_details(cx), "a parent is an entry like the others");

        cx.simulate_keystrokes("right");
        draw(cx);
        let child = test.view.read_with(cx, |view, _| view.selected.clone()).unwrap();
        assert_ne!(child, id);
        cx.simulate_keystrokes("left");
        draw(cx);
        assert_eq!(test.selected(cx), Some(format!("{name}, open")), "from a child to its parent");
        cx.simulate_keystrokes("left");
        draw(cx);
        assert_eq!(test.selected(cx), Some(format!("{name}, closed")));
        assert_eq!(test.ids(cx).len(), all - 2);
        cx.simulate_keystrokes("left");
        draw(cx);
        assert_eq!(test.selected(cx), Some(format!("{name}, closed")), "nothing holds it");

        // The arrow does not touch the selection.
        let line = test.lines(cx).iter().position(|other| other.as_ref() == Some(&id)).unwrap();
        test.table.update(cx, |table, cx| table.scroll_to_row(line, cx));
        draw(cx);
        click(format!("arrow-{line}"), cx);
        assert_eq!(test.ids(cx).len(), all);
        assert_eq!(test.selected(cx), Some(format!("{name}, open")));
    }

    #[gpui_kit::test]
    fn the_selection_follows_the_entry_from_view_to_view(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        let (id, _) = parent(&test);
        test.select(&id, cx);
        for view in View::ALL {
            test.set_view(view, cx);
            let line = test.table.read_with(cx, |table, _| table.selected_row()).unwrap();
            assert_eq!(test.lines(cx)[line], Some(id.clone()));
            assert!(test.has_details(cx));
        }
    }

    #[gpui_kit::test]
    fn no_row_moves_under_the_pointer_in_any_view(cx: &mut TestAppContext) {
        let (mut test, cx) = open_tree(cx);
        test.sort_by_state(cx);
        for view in View::ALL {
            test.set_view(view, cx);
            test.point(true, cx);
            let lines = test.lines(cx);
            // `demo` does not have the dependencies: the parents change too.
            test.tick(cx);
            assert_eq!(test.lines(cx), lines, "{view:?}");
            test.point(false, cx);
            assert_ne!(test.lines(cx), lines, "{view:?}");
        }
    }

    #[gpui_kit::test]
    fn only_entries_are_asked_to_the_engine(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let shown = |test: &Test| {
            let requests = test.requests.borrow();
            let last = requests.iter().rev().find_map(|request| match request {
                Request::Show(ids) => Some(ids.clone()),
                _ => None,
            });
            last.unwrap()
        };
        let first = shown(&test);
        assert_eq!(first[..], test.ids(cx)[..first.len()]);
        click("line-0".into(), cx);
        assert_eq!(shown(&test)[0], test.ids(cx)[0], "what is closed is not read first");
    }

    #[gpui_kit::test]
    fn the_buttons_choose_the_view(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        for view in [View::Tree, View::List, View::Sections] {
            click(format!("view-{view:?}"), cx);
            assert_eq!(test.table.read_with(cx, |table, _| table.delegate().view()), view);
        }
    }

    #[gpui_kit::test]
    fn the_services_can_be_shown_in_english(cx: &mut TestAppContext) {
        use crate::records;
        use rsvc_core::{english::InEnglish, event_about::About};
        let (test, cx) = open(cx);
        let shown = |cx: &mut VisualTestContext| {
            test.view.read_with(cx, |view, _| view.snapshot.services[0].status.display_name.to_string())
        };
        let before = shown(cx);
        click("services-in-english".into(), cx);
        assert!(!test.view.read_with(cx, |view, _| view.english), "there is no English text");

        let mut snapshot = test.demo.snapshot();
        let Loadable::Ready(config) = &mut Arc::make_mut(&mut snapshot.services[0]).config else { panic!() };
        config.english.name = InEnglish::Found("Print Spooler".into());
        let entry = EntryId::Service(snapshot.services[0].status.name.clone());
        test.snapshots.try_send(snapshot.clone()).unwrap();
        test.select(&entry, cx);
        assert_eq!(shown(cx), before);
        click("services-in-english".into(), cx);
        assert_eq!(shown(cx), "Print Spooler");
        // The logs have the name of Windows.
        let about = test.view.read_with(cx, |view, _| records::about(&view.snapshot, &entry));
        let About::Service { display_name, .. } = about.unwrap() else { panic!() };
        assert_eq!(display_name.as_deref(), Some(&*before));
        // Also in what arrives later.
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        assert_eq!(shown(cx), "Print Spooler");
        click("services-in-english".into(), cx);
        assert_eq!(shown(cx), before);
        click("tab-tasks".into(), cx);
        assert!(cx.debug_bounds("services-in-english").is_none());
    }

    #[gpui_kit::test]
    fn what_windows_recorded_is_in_the_details(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let mut snapshot = test.demo.snapshot();
        let entry = EntryId::Service(snapshot.services[0].status.name.clone());
        test.select(&entry, cx);
        assert!(cx.debug_bounds("text-loading").is_some(), "nothing has arrived yet");
        let time = |hour| LocalTime { year: 2026, month: 12, day: 24, hour, minute: 5 };
        let group = |what, times: &[u32]| Group {
            what,
            why: None,
            crash: None,
            times: times.iter().map(|hour| time(*hour)).collect(),
            event: 7031,
        };
        let groups = vec![group(What::StoppedByItself, &[9, 8]), group(What::HungAtStart, &[7])];
        let records = Records { groups, since: Some(time(1)), ..Default::default() };
        snapshot.recorded =
            Some(Recorded { entry: entry.clone(), records: Loadable::Ready(Arc::new(records)) });
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        assert!(cx.debug_bounds("text-loading").is_none());
        assert!(cx.debug_bounds("record-times-0").is_none(), "only the summary");
        let height = |cx: &mut VisualTestContext| cx.debug_bounds("records").unwrap().size.height;
        let closed = height(cx);
        click("records-turn".into(), cx);
        let all = height(cx);
        assert!(all > closed);
        assert!(cx.debug_bounds("record-times-1").is_none(), "of what happened once there is no list");
        let is_open =
            |cx: &mut VisualTestContext| test.view.read_with(cx, |view, _| view.open_record.is_some());
        for expected in [true, false] {
            click("record-times-0".into(), cx);
            assert_eq!(is_open(cx), expected);
        }
        // A task for the next time: the form has the event, and the rest is to be chosen.
        click("record-again-0".into(), cx);
        let form = editor(&test, cx);
        form.update(cx, |form, cx| {
            form.choose(|choices| choices.set("My copy", RunAs::Me, example("")), cx);
        });
        draw(cx);
        click("continue".into(), cx);
        let (task, changes) = previewed(&test, cx);
        assert_eq!(task, EntryId::Task(TaskPath(r"\My copy".into())));
        let [Change::CreateTask(draft)] = &changes[..] else { panic!("{changes:?}") };
        let [EventStart { question: EventQuestion::Kind(kind), .. }] =
            &draft.events().collect::<Vec<_>>()[..]
        else {
            panic!("{draft:?}")
        };
        assert_eq!((&*kind.log, kind.id), ("System", Some(7031)));
        assert!(
            matches!(&kind.about, Some(Subject::Service { name, .. }) if entry == EntryId::Service(rsvc_core::model::ServiceName(name.as_str().into())))
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!has_dialog(cx));
        assert_eq!(asked(&test), []);
        // It is about another entry: nothing of the first one stays on the screen.
        let other = EntryId::Service(test.demo.snapshot().services[1].status.name.clone());
        test.select(&other, cx);
        assert!(cx.debug_bounds("record-times-0").is_none());
        assert!(cx.debug_bounds("text-loading").is_some());
        assert_eq!(height(cx), all, "nothing moves from one entry to the other");
        click("records-turn".into(), cx);
        assert_eq!(height(cx), closed);
        test.select(&entry, cx);
        assert_eq!(height(cx), closed);
    }

    #[gpui_kit::test]
    fn several_tasks_are_changed_one_at_a_time(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        let line = test.table.read_with(cx, |table, _| table.delegate().first_entry()).unwrap();
        test.table.update(cx, |table, cx| {
            let lines =
                (line..table.delegate().rows_count(cx)).filter(|&line| table.delegate().row(line).is_some());
            let lines: Vec<_> = lines.take(6).collect();
            table.set_selected_rows(lines, cx);
        });
        draw(cx);
        assert_eq!(test.view.read_with(cx, |view, cx| view.selected_tasks(cx).len()), 6);

        // Some of the six can be disabled: the dialog asks once, for all of them.
        click("bulk-Disable".into(), cx);
        assert!(asked(&test).is_empty());
        cx.simulate_keystrokes("enter");
        assert!(asked(&test).is_empty(), "only the button confirms");
        click("bulk-confirm".into(), cx);
        assert_eq!(asked(&test).len(), 1, "the next one waits for this one");

        let mut snapshot = test.demo.snapshot();
        let answer = |snapshot: &mut Snapshot, outcome, cx: &mut VisualTestContext| {
            let request = asked(&test).pop().unwrap();
            let history = Arc::make_mut(&mut snapshot.changes.history);
            let id = history.next_id();
            let time = LocalTime { year: 2026, month: 12, day: 27, hour: 10, minute: 0 };
            let ChangeRequest { name, commands, undoes } = request;
            history.put(Record { id, time, name, commands, outcome, undoes });
            test.snapshots.try_send(snapshot.clone()).unwrap();
            draw(cx);
        };
        answer(&mut snapshot, Outcome::Done, cx);
        assert_eq!(asked(&test).len(), 2);
        assert_ne!(asked(&test)[0].commands, asked(&test)[1].commands);

        // Whoever says no to Windows is not asked again for the others.
        answer(&mut snapshot, Outcome::NotDone, cx);
        assert_eq!(asked(&test).len(), 2);
        assert!(
            test.view.read_with(cx, |view, _| view.notice.clone().unwrap().starts_with("Stopped after 1 of"))
        );
    }
}
