//! The "Event logs" tab: tree of logs on the left, events table and complete event pane on the right.

mod about;
pub mod changes;
pub mod columns;
mod copy;
mod event;
mod filter;
mod filter_bar;
mod find;
use find::Way;
mod library;
mod library_dialogs;
mod library_tree;
mod library_words;
mod log_properties;
mod news;
mod refused;
mod save;
mod summary;
mod table;
mod tree;
pub mod words;

#[cfg(test)]
mod about_tests;
#[cfg(test)]
mod changes_tests;
#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod tests;

use crate::{
    icons,
    link::{LoadColumns, LogWorkLink, OpenPage, SaveColumns},
    look,
    sized_panel::{Edge, SizedPanel, Usual},
};
use async_channel::Receiver;
use copy::{CopyFormat, CopyState, StartCopy};
use event::{EventTab, XmlLines};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, SelectionChange, Sizable as _,
    WindowExt as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    menu::{ContextMenuExt as _, DropdownMenu as _},
    resizable::{h_resizable, resizable_panel, v_resizable},
    table::{DataTable, TableEvent, TableState},
    tree::{TreeEvent, TreeState, tree as tree_view},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    event_filter::{FilterLevel, Query, SourceDetails},
    event_library::{self, Folder, ItemId, Library, Shelf},
    event_view::{self, Arranged, EventColumn, EventSort},
    log_event::{EventRead, Field},
    logs::{self, EventLine, Log, LogInfo, LogKind, LogName, Node, Place, WINDOWS_FOLDER},
    model::Loadable,
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_engine::{LogAnswer, LogJob, LogRequest, LogUpdate, Reading};
use rsvc_platform::browser::Page;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use table::EventTable;

struct LogFilter {
    query: Arc<Query>,
    draft: filter::FilterDraft,
    /// When Windows refused `query`, its reason: the log is shown whole, and the filter waits to be corrected.
    refused: Option<Arc<str>>,
}

/// 260 pixels, whatever the window: from 200 to 420.
const TREE_WIDTH: Usual = Usual { share: 0.26, opens_from: px(260.), least: px(200.), most: 0.42 };
const TREE_ROOM: Pixels = px(1000.);
/// Of the narrow column that takes its place: a button and what is around it.
const COLUMN_WIDTH: Pixels = px(45.);
const PANE_HEIGHT: Usual = Usual { share: 0.6, opens_from: px(180.), least: px(180.), most: 0.8 };
/// Between what the list of the logs can be made: the events keep most of the narrowest window.
/// How long the event before stays on screen while the chosen one is read: longer, and "Reading…" is shown.
const HOLD_DELAY: Duration = Duration::from_millis(600);
/// Wait after selection stops moving before asking Windows for the full event.
const EVENT_DELAY: Duration = Duration::from_millis(80);
/// Wait after the last column change before saving the columns file.
const SAVE_COLUMNS_DELAY: Duration = Duration::from_secs(1);

const CONTEXT: &str = "EventLogs";
const IN_TABLE: &str = "EventLogs > DataTable";
const IN_FILTER: &str = "EventLogs > Input";

actions!(
    event_logs,
    [
        CloseEvent,
        PreviousEvent,
        NextEvent,
        CopyEvents,
        ToggleGroup,
        ExpandGroup,
        CollapseGroup,
        OpenFind,
        FindNext,
        FindPrevious,
        EnterNext,
        EnterPrevious,
        LogProperties
    ]
);

/// To be called after `MainWindow`'s own bindings so Event logs shortcuts take precedence inside the tab.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseEvent, Some(CONTEXT)),
        KeyBinding::new("escape", CloseEvent, Some(IN_TABLE)),
        KeyBinding::new("escape", CloseEvent, Some(IN_FILTER)),
        KeyBinding::new("alt-up", PreviousEvent, Some(CONTEXT)),
        KeyBinding::new("alt-down", NextEvent, Some(CONTEXT)),
        KeyBinding::new("alt-up", PreviousEvent, Some(event::DIALOG_CONTEXT)),
        KeyBinding::new("alt-down", NextEvent, Some(event::DIALOG_CONTEXT)),
        KeyBinding::new("ctrl-f", OpenFind, Some(CONTEXT)),
        KeyBinding::new("ctrl-f", OpenFind, Some(IN_FILTER)),
        // The window gives another meaning to Enter in a box.
        KeyBinding::new("enter", EnterNext, Some(IN_FILTER)),
        KeyBinding::new("shift-enter", EnterPrevious, Some(IN_FILTER)),
        KeyBinding::new("f3", FindNext, Some(CONTEXT)),
        KeyBinding::new("shift-f3", FindPrevious, Some(CONTEXT)),
        KeyBinding::new("alt-enter", LogProperties, Some(CONTEXT)),
        // The window has another meaning for it in a list.
        KeyBinding::new("alt-enter", LogProperties, Some(IN_TABLE)),
        KeyBinding::new("ctrl-c", CopyEvents, Some(IN_TABLE)),
        KeyBinding::new("enter", ToggleGroup, Some(IN_TABLE)),
        KeyBinding::new("right", ExpandGroup, Some(IN_TABLE)),
        KeyBinding::new("left", CollapseGroup, Some(IN_TABLE)),
    ]);
}

pub struct EventLogs {
    tree_hidden: bool,
    /// The width of the details of an event, as the user left it.
    pane_height: SizedPanel,
    /// The width of the list of the logs, as the user left it.
    tree_width: SizedPanel,
    tree: Entity<TreeState>,
    filter: Entity<InputState>,
    table: Entity<TableState<EventTable>>,
    send: Rc<dyn Fn(LogRequest)>,
    open_page: OpenPage,
    save_columns: SaveColumns,
    save_delay: Duration,
    columns_dirty: bool,
    pending_save: Task<()>,
    _load_columns: Task<()>,
    /// Whether the list of logs has been requested at least once.
    loaded: bool,
    listing: bool,
    list_error: Option<Problem>,
    logs: Vec<Log>,
    /// Shared with the tree row renderer so arriving infos do not clone the map.
    infos: Rc<HashMap<LogName, Loadable<LogInfo>>>,
    /// Folders currently expanded by the user (by pure `Node::Folder` id).
    expanded: HashSet<String>,
    /// A log opened from elsewhere, to bring into sight in the tree.
    to_reveal: Option<LogName>,
    properties: log_properties::Shown,
    /// What can be chosen in the window of the properties.
    form: Option<Entity<log_properties::LogForm>>,
    engine: changes::FromEngine,
    show_direct: bool,
    /// Logs in the tree, without the search.
    offered: usize,
    /// Currently open log and its generation number, to discard late answers.
    open_log: Option<LogName>,
    open_kind: LogKind,
    /// Whether the currently open log was requested with extra columns (`MoreFields`).
    open_more: bool,
    opened: u64,
    reading: Reading,
    /// True after the user pressed Pause until the reader thread confirms or finishes.
    pause_requested: bool,
    unreadable: usize,
    /// Active ordering and grouping.
    sort: Option<EventSort>,
    group_by: Option<EventColumn>,
    /// Generation of the current background ordering task so stale results are discarded.
    view_gen: u64,
    pending_view: Task<()>,
    /// Complete event pane state.
    pane_open: bool,
    event_tab: EventTab,
    lead: Option<EventLine>,
    lead_read: Option<(u64, EventRead)>,
    /// `lead_read` is of the event chosen before, shown until that of this one arrives, so that nothing flashes.
    holding: bool,
    _holding: Task<()>,
    /// Generation in which `lead` was last requested, to re-request after F5.
    requested_lead: Option<(u64, u64)>,
    xml_lines: Rc<XmlLines>,
    xml_scroll: UniformListScrollHandle,
    dialog_xml_scroll: UniformListScrollHandle,
    dialog_focus: FocusHandle,
    event_delay: Duration,
    pending_event: Task<()>,
    copy: CopyState,
    /// A page or a program that Windows could not open.
    help_error: Option<String>,
    find: find::FindBar,
    /// How many Windows wrote in the open log after it was read.
    new_events: usize,
    not_watched: Option<Problem>,
    /// Per-log active or refused filter, kept in memory until the app closes.
    filters: HashMap<LogName, LogFilter>,
    /// Shared with the tree renderer to mark filtered logs without cloning the map.
    filtered_logs: Rc<HashSet<LogName>>,
    publishers: Loadable<Arc<[Arc<str>]>>,
    publishers_requested: bool,
    publisher_details: HashMap<Arc<str>, Loadable<Arc<SourceDetails>>>,
    wanted_source: Option<Arc<str>>,
    filter_dialog: Option<WeakEntity<filter::FilterDialog>>,
    /// The long or occasional work: views, saved logs, saving, summary.
    ask: Rc<dyn Fn(LogJob)>,
    library: Loadable<Library>,
    /// The logs of the open view that Windows refused.
    refused: Vec<(LogName, Problem)>,
    summary: Entity<summary::SummaryPage>,
    /// The page "Summary" is in place of the events.
    is_summary: bool,
    saver: Entity<save::Saver>,
    /// Where the views and the saved logs open and close their windows from, when nothing was clicked.
    window: AnyWindowHandle,
    /// The window of a view, of a saved log or of a folder.
    editor: Option<Entity<library_dialogs::Editor>>,
    /// The last number given to a job.
    next_number: u64,
    /// What to do when each change of the files is made.
    changes: HashMap<u64, library::After>,
    /// What to open when the library has been read again.
    follow: Option<library::Follow>,
    importing: Option<(u64, PathBuf)>,
    exporting: Option<(u64, String)>,
    /// The open view waits to be asked, and whether the chosen events are to be kept.
    waiting: Option<bool>,
    /// Why the open view cannot be asked.
    cannot_open: Option<String>,
    /// What happened to a view or to a file, and whether it went wrong.
    notice: Option<(String, bool)>,
    /// The computer of the events of the open file, when one has been read.
    file_computer: Option<Arc<str>>,
    /// The event asked only to know it.
    computer_asked: Option<u64>,
    _receiver: Task<()>,
    _answers: Task<()>,
    _subscriptions: [Subscription; 7],
}

impl EventLogs {
    pub fn new(
        (updates, send): (Receiver<LogUpdate>, Rc<dyn Fn(LogRequest)>),
        work: LogWorkLink,
        open_page: OpenPage,
        load_columns: LoadColumns,
        save_columns: SaveColumns,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(words::FIND_LOG));
        let ask = {
            let send = send.clone();
            Rc::new(move |numbers| send(LogRequest::Sentences(numbers)))
        };
        let view = cx.weak_entity();
        let table = cx.new(|cx| {
            TableState::new(EventTable::new(ask, view), window, cx)
                .col_selectable(false)
                .loop_selection(false)
                .multiple(true)
        });
        let selection_events = table.read(cx).selection_events().clone();

        let LogWorkLink { answers, ask } = work;
        let summary = cx.new(|cx| summary::SummaryPage::new(ask.clone(), window, cx));
        let saver = cx.new(|cx| save::Saver::new(ask.clone(), cx));
        let subscriptions = [
            cx.subscribe_in(&summary, window, |this, _, event, window, cx| {
                this.on_summary(event, window, cx)
            }),
            // The strip of a running saving.
            cx.observe(&saver, |_, _, cx| cx.notify()),
            cx.subscribe(&filter, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.rebuild_tree(cx);
                }
            }),
            cx.subscribe(&tree, |this, _, event: &TreeEvent, _| match event {
                TreeEvent::Expanded(id) => {
                    if let Some(folder) = tree::folder_id_of(id) {
                        this.expanded.insert(folder.to_owned());
                    }
                }
                TreeEvent::Collapsed(id) => {
                    if let Some(folder) = tree::folder_id_of(id) {
                        this.expanded.remove(folder);
                    }
                }
            }),
            cx.observe(&tree, |this, tree, cx| {
                let is_folder = tree.read(cx).selected_entry().is_none_or(|entry| entry.is_folder());
                if let Some(item) = this.chosen_item(cx).filter(|_| !is_folder) {
                    this.activate(&item, cx);
                }
                // The menu of the list is about the chosen row.
                cx.notify();
            }),
            cx.subscribe(&table, Self::on_table_event),
            cx.subscribe(&selection_events, |this, _, _: &SelectionChange, cx| {
                this.sync_selection(false, cx);
            }),
        ];

        let receiver = cx.spawn(async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this.update(cx, |this, cx| this.apply(update, cx)).is_err() {
                    break;
                }
            }
        });

        let answers = cx.spawn(async move |this, cx| {
            while let Ok(answer) = answers.recv().await {
                if this.update(cx, |this, cx| this.on_answer(answer, cx)).is_err() {
                    break;
                }
            }
        });

        // Read the saved columns file off the UI thread.
        let load_task = cx.background_executor().spawn(async move { load_columns() });
        let load_columns_task = cx.spawn(async move |this, cx| {
            if let Some(text) = load_task.await {
                let parsed = event_view::parse_columns(&text);
                let _ = this.update(cx, |this, cx| {
                    if this.columns_dirty {
                        return;
                    }
                    this.table.update(cx, |table, cx| {
                        table.delegate_mut().set_columns(parsed);
                        table::refresh_columns(table, cx);
                        cx.notify();
                    });
                    this.maybe_reopen_for_more(cx);
                    cx.notify();
                });
            }
        });

        let find = find::FindBar::new(window, cx);
        let mut expanded = HashSet::new();
        expanded.insert(WINDOWS_FOLDER.into());
        for shelf in [Shelf::Views, Shelf::SavedLogs] {
            expanded.insert(library_tree::folder_key(shelf, &Folder::default()));
        }

        Self {
            tree_hidden: false,
            pane_height: SizedPanel::new(Edge::Bottom, PANE_HEIGHT, cx),
            tree_width: SizedPanel::new(Edge::Left, TREE_WIDTH, cx),
            tree,
            filter,
            table,
            send,
            open_page,
            save_columns,
            save_delay: SAVE_COLUMNS_DELAY,
            columns_dirty: false,
            pending_save: Task::ready(()),
            _load_columns: load_columns_task,
            loaded: false,
            listing: false,
            list_error: None,
            logs: Vec::new(),
            infos: Rc::new(HashMap::new()),
            expanded,
            to_reveal: None,
            properties: None,
            form: None,
            engine: changes::FromEngine::default(),
            show_direct: false,
            offered: 0,
            open_log: None,
            open_kind: LogKind::Operational,
            open_more: false,
            opened: 0,
            reading: Reading::Ended,
            pause_requested: false,
            unreadable: 0,
            sort: None,
            group_by: None,
            view_gen: 0,
            pending_view: Task::ready(()),
            pane_open: false,
            event_tab: EventTab::General,
            lead: None,
            lead_read: None,
            holding: false,
            _holding: Task::ready(()),
            requested_lead: None,
            xml_lines: Rc::default(),
            xml_scroll: UniformListScrollHandle::new(),
            dialog_xml_scroll: UniformListScrollHandle::new(),
            dialog_focus: cx.focus_handle(),
            event_delay: EVENT_DELAY,
            pending_event: Task::ready(()),
            copy: CopyState::default(),
            help_error: None,
            find,
            new_events: 0,
            not_watched: None,
            filters: HashMap::new(),
            filtered_logs: Rc::new(HashSet::new()),
            publishers: Loadable::Pending,
            publishers_requested: false,
            publisher_details: HashMap::new(),
            wanted_source: None,
            filter_dialog: None,
            ask,
            library: Loadable::Pending,
            refused: Vec::new(),
            summary,
            is_summary: false,
            saver,
            window: window.window_handle(),
            editor: None,
            next_number: 0,
            changes: HashMap::new(),
            follow: None,
            importing: None,
            exporting: None,
            waiting: None,
            cannot_open: None,
            notice: None,
            file_computer: None,
            computer_asked: None,
            _receiver: receiver,
            _answers: answers,
            _subscriptions: subscriptions,
        }
    }

    /// Called when the user switches to the Event logs tab. Lists logs only on the first visit.
    pub fn on_show(&mut self, cx: &mut Context<Self>) {
        if !self.loaded {
            self.loaded = true;
            self.listing = true;
            self.list_error = None;
            (self.send)(LogRequest::List);
            (self.ask)(LogJob::Library);
            cx.notify();
        }
    }

    /// F5: reloads the list of logs and re-reads the open log, keeping the selected event if still there.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.loaded = true;
        self.listing = true;
        self.list_error = None;
        (self.send)(LogRequest::List);
        (self.ask)(LogJob::Library);
        if self.is_summary {
            self.summary.update(cx, |page, cx| page.refresh(cx));
        } else if let Some(log) = self.open_log.clone()
            && !self.read_again(cx)
        {
            self.open(log, true, cx);
        }
        cx.notify();
    }

    /// The tree, where a log is chosen, or the summary or the events if they are already open.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_summary {
            self.summary.update(cx, |page, cx| page.focus(window, cx));
        } else if self.open_log.is_some() {
            self.table.update(cx, |table, cx| table.focus_handle(cx).focus(window, cx));
        } else {
            self.tree.update(cx, |tree, cx| tree.focus(window, cx));
        }
    }

    /// Ctrl+F.
    pub fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // With a log open the keys find in the events; without one, in the logs, which have to be seen.
        self.tree_hidden &= self.open_log.is_some();
        self.open_find(window, cx);
    }

    pub(crate) fn current_log(&self) -> Option<&LogName> {
        self.open_log.as_ref()
    }

    pub(crate) fn current_lead(&self) -> Option<&EventLine> {
        self.lead.as_ref()
    }

    pub(crate) fn current_read(&self) -> Option<&EventRead> {
        let lead = self.lead.as_ref()?;
        self.lead_read
            .as_ref()
            .filter(|(number, _)| self.holding || *number == lead.number)
            .map(|(_, read)| read)
    }

    pub(crate) fn xml_lines(&self) -> Rc<XmlLines> {
        self.xml_lines.clone()
    }

    pub(crate) fn xml_scroll(&self) -> UniformListScrollHandle {
        self.xml_scroll.clone()
    }

    pub(crate) fn dialog_xml_scroll(&self) -> UniformListScrollHandle {
        self.dialog_xml_scroll.clone()
    }

    pub(crate) fn event_tab(&self) -> EventTab {
        self.event_tab
    }

    pub(crate) fn set_event_tab(&mut self, tab: EventTab, cx: &mut Context<Self>) {
        self.event_tab = tab;
        cx.notify();
    }

    fn nav_anchor(&self, table: &TableState<EventTable>, cx: &App) -> Option<usize> {
        let delegate = table.delegate();
        let lead = self.lead_row(table, cx);
        lead.filter(|&ix| delegate.event_at(ix).is_some())
            .or_else(|| self.lead.as_ref().and_then(|lead| delegate.row_of_event(lead.number)))
            .or(lead)
    }

    pub(crate) fn navigation_state(&self, cx: &App) -> (bool, bool, usize) {
        let table = self.table.read(cx);
        let delegate = table.delegate();
        let count = delegate.selected_event_count(table, cx);
        let row = self.nav_anchor(table, cx);
        let has_prev = row.and_then(|ix| delegate.prev_event_row(ix)).is_some();
        let has_next = row.and_then(|ix| delegate.next_event_row(ix)).is_some();
        (has_prev, has_next, count)
    }

    pub(crate) fn select_prev(&mut self, cx: &mut Context<Self>) {
        let target = {
            let table = self.table.read(cx);
            let delegate = table.delegate();
            self.nav_anchor(table, cx).and_then(|ix| delegate.prev_event_row(ix))
        };
        if let Some(row) = target {
            self.table.update(cx, |table, cx| {
                table.set_selected_row(row, cx);
                table.scroll_to_row(row, cx);
            });
        }
    }

    pub(crate) fn select_next(&mut self, cx: &mut Context<Self>) {
        let target = {
            let table = self.table.read(cx);
            let delegate = table.delegate();
            self.nav_anchor(table, cx).and_then(|ix| delegate.next_event_row(ix))
        };
        if let Some(row) = target {
            self.table.update(cx, |table, cx| {
                table.set_selected_row(row, cx);
                table.scroll_to_row(row, cx);
            });
        }
    }

    fn focus_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Move focus back to the table, which is always drawn, so keyboard shortcuts keep working.
        self.table.update(cx, |table, cx| table.focus_handle(cx).focus(window, cx));
    }

    pub(crate) fn close_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pane_open = false;
        self.focus_table(window, cx);
        cx.notify();
    }

    pub(crate) fn enlarge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lead.is_none() {
            return;
        }
        let view = cx.entity();
        let dialog_focus = self.dialog_focus.clone();
        window.defer(cx, move |window, cx| {
            let focus_on_open = dialog_focus.clone();
            window.open_dialog(cx, move |dialog, window, cx| {
                let on_close_view = view.downgrade();
                let title = view
                    .read(cx)
                    .current_lead()
                    .map(|line| format!("{} · {}", line.source, words::event_id_badge(line.id)))
                    .unwrap_or_default();
                let viewport = window.viewport_size();
                let width = (viewport.width - px(48.)).max(px(640.));
                let height = (look::dialog_room(window) + px(30.)).max(px(200.));
                dialog
                    .title(look::dialog_title(title, cx))
                    .close_button(false)
                    .w(width)
                    .margin_top(look::DIALOG_TOP)
                    .bg(cx.theme().popover)
                    .on_ok(|_, _, _| false)
                    .on_close(move |_, window, cx| {
                        on_close_view.update(cx, |this, cx| this.focus_table(window, cx)).ok();
                    })
                    .child(event::render_dialog(&view, dialog_focus.clone(), height, cx))
            });
            focus_on_open.focus(window, cx);
        });
    }

    pub(crate) fn start_copy(&mut self, format: CopyFormat, cx: &mut Context<Self>) {
        let numbers: Vec<u64> = {
            let table = self.table.read(cx);
            let delegate = table.delegate();
            table
                .selected_rows(cx)
                .into_iter()
                .filter_map(|ix| delegate.event_at(ix).map(|line| line.number))
                .collect()
        };
        let cached = (numbers.len() == 1)
            .then(|| match &self.lead_read {
                Some((number, EventRead::Ready(full))) if Some(*number) == numbers.first().copied() => {
                    Some(full.as_ref())
                }
                _ => None,
            })
            .flatten();
        match self.copy.start(format, numbers, cached) {
            StartCopy::Nothing => {}
            StartCopy::TooMany { cancel_old } => {
                if cancel_old {
                    (self.send)(LogRequest::CancelCopy);
                }
            }
            StartCopy::Ready { text, cancel_old } => {
                if cancel_old {
                    (self.send)(LogRequest::CancelCopy);
                }
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            StartCopy::Request { copy, numbers } => {
                (self.send)(LogRequest::Copy { number_of_copy: copy, numbers });
            }
        }
        cx.notify();
    }

    pub(crate) fn open_help(&mut self, page: Page, cx: &mut Context<Self>) {
        self.help_error = None;
        let open = self.open_page.clone();
        // Windows may take some time to start the browser.
        let result = cx.background_executor().spawn(async move { open(page) });
        cx.spawn(async move |this, cx| {
            if let Err(problem) = result.await {
                this.update(cx, |this, cx| {
                    this.help_error = Some(words::cannot_open(&problem));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn toggle_column(&mut self, column: EventColumn, cx: &mut Context<Self>) {
        let changed = self.table.update(cx, |table, cx| {
            table::sync_widths(table);
            if event_view::toggle_column(table.delegate_mut().columns_mut(), column) {
                table::refresh_columns(table, cx);
                cx.notify();
                true
            } else {
                false
            }
        });
        if changed {
            self.schedule_save_columns(cx);
            self.drop_hidden_sort(cx);
            self.maybe_reopen_for_more(cx);
            cx.notify();
        }
    }

    pub(crate) fn restore_default_columns(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_columns(event_view::default_columns());
            table::refresh_columns(table, cx);
            cx.notify();
        });
        self.schedule_save_columns(cx);
        self.drop_hidden_sort(cx);
        cx.notify();
    }

    /// An order by a column that is no longer there could not be seen.
    fn drop_hidden_sort(&mut self, cx: &mut Context<Self>) {
        let columns = self.table.read(cx).delegate().columns();
        if self.sort.is_some_and(|sort| columns.iter().all(|spec| spec.column != sort.column)) {
            self.set_sort(None, cx);
        }
    }

    pub(crate) fn toggle_sort(&mut self, column: EventColumn, cx: &mut Context<Self>) {
        self.set_sort(event_view::next_sort(self.sort, column), cx);
    }

    pub(crate) fn set_sort(&mut self, next: Option<EventSort>, cx: &mut Context<Self>) {
        if next == self.sort {
            return;
        }
        self.sort = next;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_sort(next);
            table::refresh(table, cx);
            cx.notify();
        });
        if !self.maybe_reopen_for_more(cx) {
            self.arrange_view(cx);
        }
        cx.notify();
    }

    pub(crate) fn set_group_by(&mut self, group_by: Option<EventColumn>, cx: &mut Context<Self>) {
        if self.group_by == group_by {
            return;
        }
        self.group_by = group_by;
        self.table.update(cx, |table, _| {
            table.delegate_mut().clear_closed_groups();
        });
        if !self.maybe_reopen_for_more(cx) {
            self.arrange_view(cx);
        }
        cx.notify();
    }

    pub(crate) fn expand_all_groups(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            if table.delegate_mut().expand_all_groups() {
                table::refresh(table, cx);
                if !table.delegate().missing_visible().is_empty() {
                    table.delegate_mut().schedule_sentences(cx);
                }
                cx.notify();
            }
        });
    }

    pub(crate) fn collapse_all_groups(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            if table.delegate_mut().collapse_all_groups() {
                table::refresh(table, cx);
                cx.notify();
            }
        });
    }

    fn pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading != Reading::Going {
            return;
        }
        self.pause_requested = true;
        self.reading = Reading::UserPaused;
        (self.send)(LogRequest::Pause);
        let empty = self.empty_state();
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_empty(empty);
            cx.notify();
        });
        if self.sort.is_some() || self.group_by.is_some() {
            self.arrange_view(cx);
        }
        self.focus_table(window, cx);
        self.start_find(cx);
        cx.notify();
    }

    fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.reading, Reading::Paused | Reading::UserPaused) {
            return;
        }
        self.pause_requested = false;
        self.reading = Reading::Going;
        (self.send)(LogRequest::More);
        if self.needs_whole_log() {
            self.view_gen += 1;
            self.pending_view = Task::ready(());
            self.table.update(cx, |table, cx| {
                table.delegate_mut().clear_view();
                table::refresh(table, cx);
                cx.notify();
            });
        }
        self.focus_table(window, cx);
        cx.notify();
    }

    fn needs_more(&self, cx: &App) -> bool {
        let columns = self.table.read(cx).delegate().columns();
        event_view::needs_more(columns, self.sort, self.group_by)
    }

    fn needs_whole_log(&self) -> bool {
        event_view::needs_whole_log(self.sort, self.group_by, self.open_kind.is_direct())
    }

    /// Reopens the open log when the first extra column is needed, keeping chosen events. Turning extra
    /// columns off reopens nothing.
    fn maybe_reopen_for_more(&mut self, cx: &mut Context<Self>) -> bool {
        if self.open_more {
            return false;
        }
        if let Some(log) = self.open_log.clone()
            && self.needs_more(cx)
        {
            self.open(log, true, cx);
            return true;
        }
        false
    }

    fn schedule_save_columns(&mut self, cx: &mut Context<Self>) {
        self.columns_dirty = true;
        let text = event_view::format_columns(self.table.read(cx).delegate().columns());
        let save = self.save_columns.clone();
        let delay = self.save_delay;
        self.pending_save = cx.spawn(async move |_, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            cx.background_executor().spawn(async move { save(text) }).await;
        });
    }

    fn arrange_view(&mut self, cx: &mut Context<Self>) {
        self.view_gen += 1;
        let generation = self.view_gen;
        if self.sort.is_none() && self.group_by.is_none() {
            self.pending_view = Task::ready(());
            self.table.update(cx, |table, cx| {
                table.delegate_mut().clear_view();
                table::refresh(table, cx);
                if let Some(row) = table.selected_row() {
                    table.scroll_to_row(row, cx);
                }
                if !table.delegate().missing_visible().is_empty() {
                    table.delegate_mut().schedule_sentences(cx);
                }
                cx.notify();
            });
            return;
        }
        // While reading goes on, keep showing lines in arrival order without sorting on each block.
        if self.reading == Reading::Going {
            self.pending_view = Task::ready(());
            self.table.update(cx, |table, cx| {
                table.delegate_mut().clear_view();
                table::refresh(table, cx);
                cx.notify();
            });
            return;
        }
        let opened = self.opened;
        let sort = self.sort;
        let group_by = self.group_by;
        let lines = self.table.read(cx).delegate().shared_lines();
        let work = cx.background_executor().spawn(async move { event_view::arrange(&lines, sort, group_by) });
        self.pending_view = cx.spawn(async move |this, cx| {
            let arranged = work.await;
            let _ = this.update(cx, |this, cx| this.apply_arranged(opened, generation, arranged, cx));
        });
    }

    fn apply_arranged(&mut self, opened: u64, generation: u64, arranged: Arranged, cx: &mut Context<Self>) {
        if opened != self.opened || generation != self.view_gen {
            return;
        }
        let lead_number = self.lead.as_ref().map(|line| line.number);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_arranged(arranged);
            table::refresh(table, cx);
            let target =
                table.selected_row().or_else(|| lead_number.and_then(|n| table.delegate().row_of_event(n)));
            if let Some(row) = target {
                table.scroll_to_row(row, cx);
            }
            if !table.delegate().missing_visible().is_empty() {
                table.delegate_mut().schedule_sentences(cx);
            }
            cx.notify();
        });
        self.reconcile_lead_after_load(cx);
        cx.notify();
    }

    pub(crate) fn open_filter_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else {
            return;
        };
        let mode = filter::FilterMode::of(&log);
        let name = self.place_name(&log);
        let setup = filter::Setup {
            title: match mode {
                filter::FilterMode::Log => words::filter_dialog_title(&name),
                _ => library_words::view_filter_title(&name),
            },
            mode,
            draft: self.draft_now(&log),
            base: self.base_draft(&log),
            log: log.clone(),
        };
        self.show_filter(
            setup,
            move |this, draft, query, window, cx| {
                this.apply_filter(log.clone(), draft, query, window, cx);
            },
            |this, window, cx| this.focus_table(window, cx),
            window,
            cx,
        );
    }

    /// The Filter window, of a log or of a view.
    fn show_filter(
        &mut self,
        setup: filter::Setup,
        on_apply: impl Fn(&mut Self, filter::FilterDraft, Option<Query>, &mut Window, &mut Context<Self>)
        + 'static,
        on_close: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.publishers_requested || self.publishers.is_unreadable() {
            self.publishers_requested = true;
            self.publishers = Loadable::Pending;
            (self.send)(LogRequest::Publishers);
        }
        let draft = &setup.draft;
        let initial_single = (draft.sources.len() == 1).then(|| Arc::<str>::from(draft.sources[0].as_str()));
        let initial_details = initial_single.as_ref().map(|src| {
            let state = self.request_source_details(src.clone());
            (src.clone(), state)
        });
        self.wanted_source = initial_single;
        let publishers = self.publishers.clone();
        let available: Rc<[LogName]> = self.logs.iter().map(|log| log.name.clone()).collect();
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let single_view = view.clone();
            let apply_view = view.clone();
            let close_view = view.clone();
            let dialog = filter::open(
                setup,
                available,
                publishers,
                initial_details,
                move |source, cx| {
                    // The answer goes back to the dialog, which is still being changed here.
                    let view = single_view.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |this, cx| this.on_filter_single_source(source, cx)).ok();
                    });
                },
                move |draft, query, window, cx| {
                    apply_view.update(cx, |this, cx| on_apply(this, draft, query, window, cx)).ok();
                },
                move |window, cx| {
                    close_view
                        .update(cx, |this, cx| {
                            this.wanted_source = None;
                            this.filter_dialog = None;
                            on_close(this, window, cx);
                        })
                        .ok();
                },
                window,
                cx,
            );
            view.update(cx, |this, _| this.filter_dialog = Some(dialog.downgrade())).ok();
        });
    }

    fn request_source_details(&mut self, source: Arc<str>) -> Loadable<Arc<SourceDetails>> {
        if let Some(cached) = self.publisher_details.get(&source)
            && cached.ready().is_some()
        {
            return cached.clone();
        }
        self.publisher_details.insert(source.clone(), Loadable::Pending);
        (self.send)(LogRequest::PublisherDetails(source));
        Loadable::Pending
    }

    fn on_filter_single_source(&mut self, source: Option<Arc<str>>, cx: &mut Context<Self>) {
        self.wanted_source = source.clone();
        let Some(source) = source else {
            return;
        };
        let state = self.request_source_details(source.clone());
        if let Some(dialog) = self.filter_dialog.as_ref().and_then(WeakEntity::upgrade) {
            dialog.update(cx, |d, cx| d.set_source_details(source, state, cx));
        }
    }

    pub(crate) fn apply_filter(
        &mut self,
        log: LogName,
        draft: filter::FilterDraft,
        query: Option<Query>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_log = self.open_log.as_ref() == Some(&log);
        // A view as it is needs no filter; a filter of a view that asks nothing still says which logs.
        let is_view = matches!(log.place(), Place::View(_));
        let is_own_question = is_view && draft == self.base_draft(&log);
        match query {
            Some(query) if !is_own_question && (is_view || !query.is_empty()) => {
                self.filters.insert(log.clone(), LogFilter { query: Arc::new(query), draft, refused: None });
                Rc::make_mut(&mut self.filtered_logs).insert(log.clone());
            }
            _ => {
                self.filters.remove(&log);
                Rc::make_mut(&mut self.filtered_logs).remove(&log);
            }
        }
        if same_log {
            self.open(log, false, cx);
            self.focus_table(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else {
            return;
        };
        self.filters.remove(&log);
        Rc::make_mut(&mut self.filtered_logs).remove(&log);
        self.open(log, false, cx);
        self.focus_table(window, cx);
        cx.notify();
    }

    fn is_filtered(&self) -> bool {
        self.open_log
            .as_ref()
            .and_then(|log| self.filters.get(log))
            .is_some_and(|filter| filter.refused.is_none())
    }

    #[cfg(test)]
    pub(crate) fn filter_dialog(&self) -> Option<Entity<filter::FilterDialog>> {
        self.filter_dialog.as_ref().and_then(WeakEntity::upgrade)
    }

    #[cfg(test)]
    pub(crate) fn open_filter_for(&self, log: &LogName) -> Option<(Arc<Query>, Option<Arc<str>>)> {
        self.filters.get(log).map(|f| (f.query.clone(), f.refused.clone()))
    }

    #[cfg(test)]
    pub(crate) fn tree_state(&self) -> &Entity<TreeState> {
        &self.tree
    }

    #[cfg(test)]
    pub(crate) fn table_state(&self) -> &Entity<TableState<EventTable>> {
        &self.table
    }

    #[cfg(test)]
    pub(crate) fn open_log(&self) -> Option<&LogName> {
        self.open_log.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn opened_id(&self) -> u64 {
        self.opened
    }

    #[cfg(test)]
    pub(crate) fn view_gen(&self) -> u64 {
        self.view_gen
    }

    #[cfg(test)]
    pub(crate) fn apply_arranged_for_test(
        &mut self,
        opened: u64,
        generation: u64,
        arranged: Arranged,
        cx: &mut Context<Self>,
    ) {
        self.apply_arranged(opened, generation, arranged, cx);
    }

    #[cfg(test)]
    pub(crate) fn pane_open(&self) -> bool {
        self.pane_open
    }

    #[cfg(test)]
    pub(crate) fn set_show_direct(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_direct = show;
        self.rebuild_tree(cx);
    }

    #[cfg(test)]
    pub(crate) fn set_event_delay(&mut self, delay: Duration) {
        self.event_delay = delay;
    }

    #[cfg(test)]
    pub(crate) fn set_save_delay(&mut self, delay: Duration) {
        self.save_delay = delay;
    }

    fn lead_row(&self, table: &TableState<EventTable>, cx: &App) -> Option<usize> {
        if table.selected_row_count(cx) == 0 {
            return None;
        }
        table.selected_row().or_else(|| {
            let delegate = table.delegate();
            table.selected_rows(cx).into_iter().rev().find(|&ix| delegate.event_at(ix).is_some())
        })
    }

    fn on_table_event(
        &mut self,
        _: Entity<TableState<EventTable>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::SelectRow(_) => self.sync_selection(true, cx),
            TableEvent::ClearSelection => self.sync_selection(false, cx),
            TableEvent::ColumnWidthsChanged(widths) => {
                let widths = widths.clone();
                self.table.update(cx, |table, _| table.delegate_mut().apply_widths(&widths));
                self.schedule_save_columns(cx);
            }
            TableEvent::MoveColumn(_, _) => self.schedule_save_columns(cx),
            _ => {}
        }
    }

    fn sync_selection(&mut self, reopen: bool, cx: &mut Context<Self>) {
        let (chosen, on_heading, lead_hidden) = {
            let table = self.table.read(cx);
            let delegate = table.delegate();
            let row = self.lead_row(table, cx);
            let chosen = row.and_then(|ix| delegate.event_at(ix).cloned());
            let on_heading = row.is_some_and(|ix| delegate.heading_at(ix).is_some());
            let lead_hidden = self.pane_open
                && self.lead.as_ref().is_some_and(|lead| delegate.is_event_hidden(lead.number));
            (chosen, on_heading, lead_hidden)
        };
        let Some(line) = chosen else {
            // A heading never opens the pane, and collapsing the lead's group keeps the pane as it is.
            if on_heading || lead_hidden {
                cx.notify();
                return;
            }
            // Keep the lead while reloading on F5 or while telling the user it is gone.
            let showing_gone = self.pane_open && matches!(self.current_read(), Some(EventRead::Gone));
            if self.reading != Reading::Going && !showing_gone {
                self.pane_open = false;
                self.lead = None;
                self.lead_read = None;
                self.xml_lines = Rc::default();
                self.pending_event = Task::ready(());
            }
            cx.notify();
            return;
        };

        let changed = self.lead.as_ref().map(|prev| prev.number) != Some(line.number);
        self.lead = Some(line.clone());
        if reopen || changed {
            self.pane_open = true;
        }
        if changed {
            if matches!(self.lead_read, Some((_, EventRead::Ready(_)))) {
                self.hold(line.number, cx);
            } else {
                self.holding = false;
                self.lead_read = None;
                self.xml_lines = Rc::default();
            }
            self.requested_lead = None;
            self.copy.forget();
            self.help_error = None;
        }
        if self.pane_open && self.requested_lead != Some((self.opened, line.number)) {
            self.schedule_event_read(line.number, cx);
        }
        cx.notify();
    }

    /// Keeps what is shown until `number` has been read, or for a moment only if that takes long.
    fn hold(&mut self, number: u64, cx: &mut Context<Self>) {
        self.holding = true;
        self._holding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.holding && this.lead.as_ref().is_some_and(|lead| lead.number == number) {
                    this.holding = false;
                    this.xml_lines = Rc::default();
                    cx.notify();
                }
            });
        });
    }

    fn schedule_event_read(&mut self, number: u64, cx: &mut Context<Self>) {
        let opened = self.opened;
        let delay = self.event_delay;
        self.requested_lead = Some((opened, number));
        self.pending_event = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let _ = this.update(cx, |this, _| {
                if this.opened == opened && this.lead.as_ref().map(|l| l.number) == Some(number) {
                    (this.send)(LogRequest::Event { number });
                }
            });
        });
    }

    fn on_close_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_typing_to_find(window, cx) {
            self.close_find(window, cx);
        } else if self.pane_open {
            self.close_pane(window, cx);
        } else if !self.close_find(window, cx) {
            cx.propagate();
        }
    }

    fn on_toggle_group(&mut self, cx: &mut Context<Self>) {
        let toggled = self.table.update(cx, |table, cx| {
            let Some(row) = table.selected_row() else {
                return false;
            };
            let Some(key) = table.delegate().heading_at(row).map(|h| h.key.clone()) else {
                return false;
            };
            if table.delegate_mut().toggle_group(&key) {
                table::refresh(table, cx);
                if !table.delegate().missing_visible().is_empty() {
                    table.delegate_mut().schedule_sentences(cx);
                }
                cx.notify();
                return true;
            }
            false
        });
        if !toggled {
            cx.propagate();
        }
    }

    fn on_expand_group(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            let Some(row) = table.selected_row() else {
                return;
            };
            let Some((key, open)) = table
                .delegate()
                .heading_at(row)
                .map(|h| (h.key.clone(), table.delegate().is_group_open(&h.key)))
            else {
                return;
            };
            if !open {
                if table.delegate_mut().set_group_open(&key, true) {
                    table::refresh(table, cx);
                    if !table.delegate().missing_visible().is_empty() {
                        table.delegate_mut().schedule_sentences(cx);
                    }
                    cx.notify();
                }
            } else if row + 1 < table.delegate().row_count() {
                table.set_selected_row(row + 1, cx);
                table.scroll_to_row(row + 1, cx);
            }
        });
    }

    fn on_collapse_group(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            let Some(row) = table.selected_row() else {
                return;
            };
            if let Some((key, open)) = table
                .delegate()
                .heading_at(row)
                .map(|h| (h.key.clone(), table.delegate().is_group_open(&h.key)))
            {
                if open && table.delegate_mut().set_group_open(&key, false) {
                    table::refresh(table, cx);
                    cx.notify();
                }
                return;
            }
            if let Some(parent) = table.delegate().parent_heading_of(row) {
                table.set_selected_row(parent, cx);
                table.scroll_to_row(parent, cx);
            }
        });
    }

    fn open(&mut self, log: LogName, keep_selection: bool, cx: &mut Context<Self>) {
        self.is_summary = false;
        self.refused.clear();
        self.waiting = None;
        self.cannot_open = None;
        self.file_computer = None;
        self.computer_asked = None;
        self.opened += 1;
        let opened = self.opened;
        let kind =
            self.infos.get(&log).and_then(Loadable::ready).map_or(LogKind::Operational, |info| info.kind);
        let more = self.needs_more(cx);
        let mut query = self.filters.get(&log).filter(|f| f.refused.is_none()).map(|f| f.query.clone());
        // A view is always asked with its question: without one Windows would not know what to read.
        let mut not_yet = None;
        if query.is_none()
            && let Place::View(id) = log.place()
        {
            match self.view_query(id) {
                Ok(question) => query = Some(question),
                Err(why) => not_yet = Some(why),
            }
        }
        self.to_reveal.take_if(|revealed| *revealed != log);
        self.open_log = Some(log.clone());
        self.open_kind = if self.is_copy(&log) { LogKind::Operational } else { kind };
        self.open_more = more;
        self.reading = Reading::Going;
        match &not_yet {
            Some(library::NotYet::Waiting) => self.waiting = Some(keep_selection),
            Some(library::NotYet::Cannot(why)) => {
                self.cannot_open = Some(why.clone());
                self.reading = Reading::Ended;
            }
            None => {}
        }
        self.pause_requested = false;
        self.unreadable = 0;
        self.view_gen += 1;
        self.pending_view = Task::ready(());
        self.requested_lead = None;
        self.pending_event = Task::ready(());
        self.lead_read = None;
        self.xml_lines = Rc::default();
        self.copy.cancel();
        // The reader forgets the search with the log it was about. What is written is looked for in the new lines.
        self.stop_find(find::FindState::Idle);
        self.new_events = 0;
        self.not_watched = None;
        if !keep_selection {
            self.pane_open = false;
            self.lead = None;
        }

        let empty = self.empty_state();
        self.table.update(cx, |table, cx| {
            table.delegate_mut().clear(empty);
            if !keep_selection {
                table.delegate_mut().clear_closed_groups();
                table.clear_selection(cx);
                table.scroll_to_row(0, cx);
            }
            table::refresh(table, cx);
            cx.notify();
        });
        let is_asked = not_yet.is_none();
        if is_asked {
            let (log, kind, query) = self.source_of(&log, kind, query);
            (self.send)(LogRequest::Open { opened, log: log.clone(), kind, more, query });
            // Which kind of file it is, and how many events it holds.
            if matches!(log.place(), Place::File(_)) {
                self.refresh_info(&log);
            }
        }
        // By its number, without waiting for its line: that may be beyond the limit of what is read.
        if let Some(lead) = self.lead.as_ref().filter(|_| self.pane_open && is_asked) {
            self.schedule_event_read(lead.number, cx);
        }
        cx.notify();
    }

    pub(crate) fn show_summary(&mut self, cx: &mut Context<Self>) {
        self.is_summary = true;
        self.summary.update(cx, |page, cx| page.on_show(cx));
        self.rebuild_tree(cx);
        cx.notify();
    }

    fn on_summary(&mut self, event: &summary::SummaryEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            summary::SummaryEvent::Open(log) => self.open_place(log.clone(), cx),
            summary::SummaryEvent::OpenKind { log, filter } => {
                let draft = filter::FilterDraft {
                    levels: filter.levels.clone(),
                    keywords: filter.keywords,
                    sources: filter.sources.clone(),
                    event_ids: filter.event_ids.format(),
                    ..Default::default()
                };
                let query = Query::Fields((**filter).clone());
                self.apply_filter(log.clone(), draft, Some(query), window, cx);
                self.open_place(log.clone(), cx);
            }
        }
        self.rebuild_tree(cx);
        self.focus_table(window, cx);
    }

    fn on_answer(&mut self, answer: LogAnswer, cx: &mut Context<Self>) {
        match answer {
            LogAnswer::Library(_)
            | LogAnswer::Changed { .. }
            | LogAnswer::ViewRead { .. }
            | LogAnswer::ViewWritten { .. } => self.on_library_answer(answer, cx),
            LogAnswer::Saving { .. } | LogAnswer::SaveDone { .. } => {
                self.saver.update(cx, |saver, cx| saver.apply(answer, cx));
            }
            LogAnswer::Summing { .. } | LogAnswer::SummaryDone { .. } | LogAnswer::Sizes { .. } => {
                self.summary.update(cx, |page, cx| page.apply(answer, cx));
            }
        }
        cx.notify();
    }

    fn save_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else { return };
        let table = self.table.read(cx);
        let chosen = table.selected_rows(cx).into_iter();
        let chosen = chosen.filter_map(|ix| table.delegate().event_at(ix).map(|line| line.number)).collect();
        let name = self.place_name(&log);
        let (log, kind, query) = self.source_of(&log, self.open_kind, self.effective_query(&log));
        let what = save::ToSave {
            name,
            kind,
            query,
            chosen,
            columns: table.delegate().columns().iter().map(|spec| spec.column).collect(),
            log,
        };
        self.saver.update(cx, |saver, cx| saver.open(what, window, cx));
    }

    fn reconcile_lead_after_load(&mut self, cx: &mut Context<Self>) {
        if !self.pane_open {
            return;
        }
        let Some(lead) = self.lead.clone() else {
            return;
        };
        let found = self.table.read(cx).delegate().row_of_event(lead.number);
        if let Some(row) = found {
            // The widget keeps what is chosen, but forgets from where the arrows go on.
            self.table.update(cx, |table, cx| {
                if table.selected_row().is_none() && table.selected_row_count(cx) == 1 {
                    table.set_selected_row(row, cx);
                }
            });
            if self.requested_lead != Some((self.opened, lead.number)) {
                self.schedule_event_read(lead.number, cx);
            }
        } else if self.reading == Reading::Ended
            && self.lead_read.is_none()
            && !self.table.read(cx).delegate().is_event_hidden(lead.number)
        {
            self.lead_read = Some((lead.number, EventRead::Gone));
        }
    }

    fn apply(&mut self, update: LogUpdate, cx: &mut Context<Self>) {
        match update {
            LogUpdate::Names(result) => {
                self.listing = false;
                match result {
                    Ok(names) => {
                        self.list_error = None;
                        // What was known stays until it is read again, or the tree would blink.
                        let known =
                            |name: &LogName| self.infos.get(name).cloned().unwrap_or(Loadable::Pending);
                        self.logs = names.into_iter().map(|name| Log { info: known(&name), name }).collect();
                        let map: HashMap<LogName, Loadable<LogInfo>> =
                            self.logs.iter().map(|log| (log.name.clone(), log.info.clone())).collect();
                        self.infos = Rc::new(map);
                        self.rebuild_tree(cx);
                    }
                    Err(error) => {
                        self.list_error = Some(error.into());
                    }
                }
                self.open_waiting(cx);
                cx.notify();
            }
            LogUpdate::Infos(group) => {
                let mut structure_changed = false;
                let mut reopen_as = None;
                let map = Rc::make_mut(&mut self.infos);
                for (name, result) in group {
                    let info = Loadable::from(result);
                    if !self.show_direct && info.ready().is_some_and(|ready| ready.kind.is_direct()) {
                        structure_changed = true;
                    }
                    if self.open_log.as_ref() == Some(&name)
                        && let Some(ready) = info.ready()
                        && ready.kind.is_direct() != self.open_kind.is_direct()
                        && !self.engine.is_copy(&name)
                    {
                        reopen_as = Some((name.clone(), ready.kind));
                    }
                    map.insert(name, info);
                }
                for log in &mut self.logs {
                    if let Some(info) = self.infos.get(&log.name) {
                        log.info = info.clone();
                    }
                }
                if let Some((log, kind)) = reopen_as {
                    self.open_kind = kind;
                    self.open(log, true, cx);
                } else {
                    let empty = self.empty_state();
                    self.table.update(cx, |table, cx| {
                        table.delegate_mut().set_empty(empty);
                        cx.notify();
                    });
                }
                self.open_waiting(cx);
                if structure_changed {
                    self.rebuild_tree(cx);
                }
                self.forget_revealed();
                self.summary.update(cx, |page, cx| page.set_logs(&self.logs, cx));
                cx.notify();
            }
            LogUpdate::Lines { opened, lines, unreadable, state } => {
                if opened != self.opened {
                    return;
                }
                // Only a filter can be taken away: the question of a view that is refused stays as it is.
                if let Reading::Failed(SourceError::InvalidQuery(reason)) = &state
                    && let Some(log) = self.open_log.clone()
                    && let Some(entry) = self.filters.get_mut(&log).filter(|filter| filter.refused.is_none())
                {
                    entry.refused = Some(reason.clone());
                    Rc::make_mut(&mut self.filtered_logs).remove(&log);
                    self.open(log, false, cx);
                    cx.notify();
                    return;
                }
                self.unreadable += unreadable;
                self.note_computer(lines.first());
                if state == Reading::Going && self.pause_requested {
                    self.reading = Reading::UserPaused;
                } else {
                    self.pause_requested = false;
                    self.reading = state;
                }
                let empty = self.empty_state();
                let had_new = !lines.is_empty();
                let should_arrange =
                    self.reading != Reading::Going && (self.sort.is_some() || self.group_by.is_some());
                self.table.update(cx, |table, cx| {
                    let delegate = table.delegate_mut();
                    let reaches_visible = delegate.row_count() < delegate.visible_end();
                    delegate.append(lines);
                    delegate.set_empty(empty);
                    if !should_arrange {
                        // The blocks after the visible lines must not put off their sentences.
                        if had_new && reaches_visible {
                            delegate.schedule_sentences(cx);
                        }
                        table::refresh(table, cx);
                    }
                    cx.notify();
                });
                if should_arrange {
                    self.arrange_view(cx);
                } else {
                    self.reconcile_lead_after_load(cx);
                }
                // Stopped by the user: it stays so.
                if self.find_state_allows_restart() {
                    self.restart_find(cx);
                }
                cx.notify();
            }
            LogUpdate::Sentences { opened, sentences } => {
                if opened != self.opened {
                    return;
                }
                self.table.update(cx, |table, cx| {
                    table.delegate_mut().add_sentences(sentences);
                    cx.notify();
                });
            }
            LogUpdate::Event { opened, number, read } => {
                if opened == self.opened
                    && self.computer_asked == Some(number)
                    && let EventRead::Ready(full) = &read
                    && let Field::Value(computer) = &full.computer
                {
                    self.file_computer = Some(computer.as_str().into());
                    cx.notify();
                }
                if opened != self.opened || self.lead.as_ref().map(|line| line.number) != Some(number) {
                    return;
                }
                self.xml_lines = match &read {
                    EventRead::Ready(full) => Rc::new(XmlLines::new(&full.xml)),
                    _ => Rc::default(),
                };
                self.xml_scroll.scroll_to_item(0, ScrollStrategy::Top);
                self.dialog_xml_scroll.scroll_to_item(0, ScrollStrategy::Top);
                self.lead_read = Some((number, read));
                self.holding = false;
                cx.notify();
            }
            LogUpdate::Copied { opened, copy, events, is_end } => {
                if opened != self.opened {
                    return;
                }
                if let Some(text) = self.copy.receive(copy, events, is_end) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                cx.notify();
            }
            LogUpdate::Find { opened, find, looked, unreadable, state } => {
                if opened == self.opened {
                    self.on_find(find, looked, unreadable, state, cx);
                }
            }
            LogUpdate::NewEvents { opened, count } => {
                if opened == self.opened {
                    self.new_events = count;
                    cx.notify();
                }
            }
            LogUpdate::NotWatched { opened, problem } => {
                if opened == self.opened {
                    self.not_watched = Some(problem);
                    cx.notify();
                }
            }
            LogUpdate::Refused { opened, logs } => {
                if opened == self.opened {
                    self.refused = logs;
                    cx.notify();
                }
            }
            LogUpdate::Properties { log, properties } => self.on_properties(log, properties, cx),
            LogUpdate::Publishers(result) => {
                self.publishers = Loadable::from(result.map(Arc::<[Arc<str>]>::from));
                if let Some(dialog) = self.filter_dialog.as_ref().and_then(WeakEntity::upgrade) {
                    let publishers = self.publishers.clone();
                    dialog.update(cx, |d, cx| d.set_publishers(publishers, cx));
                }
                cx.notify();
            }
            LogUpdate::PublisherDetails { source, details } => {
                let loadable = Loadable::from(details.map(Arc::new));
                self.publisher_details.insert(source.clone(), loadable.clone());
                if self.wanted_source.as_ref() == Some(&source)
                    && let Some(dialog) = self.filter_dialog.as_ref().and_then(WeakEntity::upgrade)
                {
                    dialog.update(cx, |d, cx| d.set_source_details(source, loadable, cx));
                }
                cx.notify();
            }
        }
    }

    fn rebuild_tree(&mut self, cx: &mut Context<Self>) {
        self.summary.update(cx, |page, cx| page.set_logs(&self.logs, cx));
        let query = self.filter.read(cx).value().to_string();
        let all = logs::tree(&self.logs, self.show_direct);
        self.offered = count_logs(&all);
        let has_to_scroll = self.reveal(&all);
        let filtered = tree::filter_nodes(&all, &query);
        let expand_all = !query.trim().is_empty();
        let (mut items, saved) = library_tree::branches(self.library.ready(), &query, &self.expanded);
        items.extend(tree::to_items(&filtered, &self.expanded, expand_all));
        items.extend(saved);
        let selected = self.shown_item_id(cx);
        self.tree.update(cx, |tree, cx| {
            tree.set_items(items, cx);
            if let Some(id) = selected
                && let Some(ix) = tree.index_of(&id)
            {
                tree.set_selected_index(Some(ix), cx);
                if has_to_scroll {
                    tree.scroll_to_item(ix, ScrollStrategy::Center);
                }
            }
        });
        cx.notify();
    }

    /// From which computer the events of a saved log are: that of the first one read.
    fn note_computer(&mut self, first: Option<&EventLine>) {
        let Some(line) = first else { return };
        if self.file_computer.is_some() || self.computer_asked.is_some() {
            return;
        }
        if !self.open_log.as_ref().is_some_and(|log| matches!(log.place(), Place::File(_))) {
            return;
        }
        if let Some(computer) = line.more.as_ref().and_then(|more| more.computer.clone()) {
            self.file_computer = Some(computer);
        } else {
            // The lines say it only with the extra columns.
            self.computer_asked = Some(line.number);
            (self.send)(LogRequest::Event { number: line.number });
        }
    }

    fn open_info(&self) -> Option<&LogInfo> {
        self.open_log.as_ref().and_then(|log| self.infos.get(log)?.ready())
    }

    fn open_total(&self) -> Option<u64> {
        self.open_info().and_then(|info| info.events.ready().copied())
    }

    /// Whether the open log is off or on: a view and a file are neither.
    fn open_is_on(&self) -> Option<bool> {
        self.open_log.as_ref().filter(|log| log.is_log())?;
        self.open_info().map(|info| info.is_on)
    }

    fn empty_state(&self) -> words::EmptyState {
        if let Some(why) = &self.cannot_open {
            return words::EmptyState::Failed(why.clone());
        }
        let is_on = self.open_is_on();
        let state = words::empty_state(
            self.open_log.is_some(),
            &self.reading,
            is_on,
            self.unreadable,
            self.is_filtered(),
        );
        let is_view = match self.open_log.as_ref().map(LogName::place) {
            Some(Place::View(_)) => true,
            Some(Place::File(_)) => false,
            Some(Place::Log(_)) | None => {
                return if state == words::EmptyState::NoMatchOff && self.is_history() {
                    words::EmptyState::NoHistory
                } else {
                    state
                };
            }
        };
        let of =
            |view: &str, file: &str| words::EmptyState::Failed((if is_view { view } else { file }).into());
        match state {
            words::EmptyState::EmptyOn => of(library_words::EMPTY_VIEW, library_words::EMPTY_FILE),
            words::EmptyState::Denied => of(library_words::DENIED_VIEW, library_words::DENIED_FILE),
            words::EmptyState::Failed(message) => words::EmptyState::Failed(match &self.reading {
                Reading::Failed(error) if is_view => library_words::view_failed(&error.clone().into()),
                Reading::Failed(error) => library_words::file_failed(&error.clone().into()),
                _ => message,
            }),
            state => state,
        }
    }

    /// Left side of the window status bar while this tab is shown.
    pub fn status(&self, cx: &App) -> Vec<(String, bool)> {
        let mut parts = if self.is_summary { self.summary.read(cx).status() } else { self.events_status(cx) };
        parts.extend(self.saver.read(cx).status());
        parts.extend(self.notice.clone());
        parts
    }

    fn events_status(&self, cx: &App) -> Vec<(String, bool)> {
        if self.cannot_open.is_some() {
            return Vec::new();
        }
        let Some(open) = &self.open_log else {
            if let Some(problem) = &self.list_error {
                return vec![(words::list_failed(problem), true)];
            }
            if self.listing {
                return vec![(words::READING_LOGS.into(), false)];
            }
            let mut parts = vec![(words::logs_count(self.offered), false)];
            if self.logs.iter().any(|log| log.info.is_pending()) {
                parts.push((words::READING.into(), false));
            }
            return parts;
        };

        let table = self.table.read(cx);
        let lines = table.delegate().lines();
        if lines.is_empty() {
            match &self.reading {
                Reading::Failed(rsvc_core::source::SourceError::Denied) => {
                    return vec![(words::DENIED_SHORT.into(), true)];
                }
                Reading::Failed(error) => {
                    return vec![(words::status_failed(&error.clone().into()), true)];
                }
                _ => {}
            }
        }
        let total = self.infos.get(open).and_then(Loadable::ready).and_then(|i| i.events.ready().copied());
        let since: Option<LocalTime> = if self.open_kind.is_direct() {
            lines.first().map(|line| line.time)
        } else {
            lines.last().map(|line| line.time)
        };
        let count_text = if self.is_filtered() {
            words::status_matching(lines.len(), since)
        } else {
            words::status_events(lines.len(), total, since)
        };
        let mut parts = vec![(count_text, false)];
        if self.unreadable > 0 {
            parts.push((words::status_unreadable(self.unreadable), false));
        }
        match &self.reading {
            // In the status bar: above the list it would push it down and back at every log.
            Reading::Going if self.needs_whole_log() => {
                parts.push((words::reading_to_order(lines.len(), total), false));
            }
            Reading::Going => parts.push((words::READING.into(), false)),
            Reading::UserPaused => parts.push((words::PAUSED.into(), false)),
            Reading::Failed(error) => parts.push((words::status_failed(&error.clone().into()), true)),
            Reading::Paused | Reading::Ended => {}
        }
        if !self.refused.is_empty() {
            parts.push((library_words::refused_short(self.refused.len()), true));
        }
        if let Some(problem) = &self.not_watched {
            parts.push((words::not_watched(problem), false));
        }
        if let Some(feedback) = self.copy.status() {
            parts.push(feedback.clone());
        }
        if let Some(error) = &self.help_error {
            parts.push((error.clone(), true));
        }
        parts
    }

    fn render_tree_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let options = self.render_direct_toggle(cx);
        let toggle = self.render_tree_toggle(cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let infos = self.infos.clone();
        let infos_of_menu = infos.clone();
        let filtered = self.filtered_logs.clone();
        let query = self.filter.read(cx).value();
        let view = cx.weak_entity();
        let marked = Rc::new(self.marked_rows());
        let has_tree_rows = self.tree.read(cx).entry(0).is_some();
        let actions = self.render_library_actions(cx);
        let notes = self.render_library_notes(cx);

        // The tree is always drawn, also without lines: it may have the keyboard, and the shortcuts go through it.
        let nothing = match &self.list_error {
            Some(problem) => {
                Some(look::notice("list-error", words::list_failed(problem), true, cx).into_any_element())
            }
            None if has_tree_rows => None,
            None if self.listing => Some(look::skeleton(16).into_any_element()),
            None if !query.trim().is_empty() => Some(words::NO_MATCHING_ITEMS.into_any_element()),
            None => None,
        };
        let nothing = nothing.map(|message| div().p_3().text_sm().text_color(muted).child(message));
        let tree_body = v_flex().flex_1().min_h_0().w_full().children(nothing).child(
            div().id("event-logs-tree").aria_label(words::LOGS_TREE).flex_1().min_h_0().w_full().child(
                tree_view(&self.tree, move |ix, entry, is_selected, _, cx| {
                    tree::render_item(ix, entry, is_selected, &infos, &filtered, &marked, cx)
                })
                .context_menu(move |_, entry, menu, _, cx| {
                    match library_tree::item_of(&entry.item().id) {
                        Some(library_tree::Item::Log(log)) => {
                            let info = infos_of_menu.get(&log).and_then(Loadable::ready);
                            log_properties::fill_menu(menu, log, info.map(|info| info.is_on), view.clone())
                        }
                        Some(item) => {
                            let Some(this) = view.upgrade() else { return menu };
                            let (lines, note) = this.read(cx).menu_lines(&item);
                            Self::fill_library_menu(menu, lines, note, &view)
                        }
                        None => menu,
                    }
                }),
            ),
        );

        v_flex()
            .size_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                h_flex()
                    .px_2()
                    .py_3()
                    .gap_1()
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.filter)
                                .aria_label(words::FIND_LOG)
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small().text_color(muted)),
                        ),
                    )
                    .child(options)
                    .child(toggle),
            )
            .child(actions)
            .child(tree_body)
            .children(notes)
            .when(self.show_direct, |this| {
                this.child(
                    div()
                        .p_2()
                        .border_t_1()
                        .border_color(theme.sidebar_border)
                        .debug_selector(|| "direct-order-note".into())
                        .child(
                            Label::new(words::DIRECT_ORDER_NOTE)
                                .id("direct-order-note")
                                .text_xs()
                                .text_color(muted),
                        ),
                )
            })
    }

    /// The rows of views and saved logs that have a temporary filter.
    fn marked_rows(&self) -> HashSet<SharedString> {
        let mut marked = HashSet::new();
        for log in self.filtered_logs.iter() {
            match log.place() {
                Place::Log(_) => {}
                Place::View(event_library::PROBLEMS_VIEW) => {
                    marked.insert(library_tree::problems_item_id());
                }
                Place::View(id) => {
                    marked.insert(library_tree::view_item_id(&ItemId(id.into())));
                }
                Place::File(_) => {
                    let saved = self.library.ready().map_or(&[][..], |library| &library.saved);
                    let same = saved.iter().filter(|saved| saved.log_name() == *log);
                    marked.extend(same.map(|saved| library_tree::saved_item_id(&saved.id)));
                }
            }
        }
        marked
    }

    /// Under the search: the buttons of the views and of the saved logs, which the menu of the rows repeats.
    fn render_library_actions(&self, cx: &Context<Self>) -> Div {
        use library::Action;
        let (lines, note) = self.chosen_item(cx).map_or_else(Default::default, |item| self.menu_lines(&item));
        // What the menu of the chosen item offers. `None`: nothing of this kind.
        let offered = |is_it: fn(&Action) -> bool| {
            let mut lines = lines.iter().filter_map(|line| Some((line.label, line.action.clone()?)));
            lines.find(|(_, action)| is_it(action))
        };
        let button = |id: &'static str, icon, name: &'static str, action: Option<Action>| {
            let hint = match note.filter(|_| action.is_none()) {
                Some(note) => format!("{name}. {note}"),
                None => name.to_owned(),
            };
            Button::new(id)
                .debug_selector(move || id.into())
                .icon(Icon::new(icon))
                .accessibility_label(name)
                .tooltip(hint)
                .disabled(action.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(action) = action.clone() {
                        this.run(action, window, cx);
                    }
                }))
        };
        // In the chosen folder, if one is and can be changed.
        let new = |id, icon, name, is_it: fn(&Action) -> bool, otherwise: Action| {
            let action = offered(is_it).map_or(otherwise, |(_, action)| action);
            button(id, icon, name, Some(action))
        };
        // Always there, so that nothing moves: off when the chosen item cannot do it.
        let change = |id, icon, name, is_it: fn(&Action) -> bool| match offered(is_it) {
            Some((label, action)) => button(id, icon, label, Some(action)),
            None => button(id, icon, name, None),
        };
        let add = ButtonGroup::new("library-add")
            .flex_none()
            .outline()
            .child(new(
                "library-new-view",
                icons::NEW_VIEW,
                library_words::NEW_VIEW,
                |action| matches!(action, Action::NewView(_)),
                Action::NewView(Folder::default()),
            ))
            .child(button(
                "library-import-view",
                icons::IMPORT_VIEW,
                library_words::IMPORT_VIEW,
                Some(Action::ImportView),
            ))
            .child(new(
                "library-new-folder",
                icons::NEW_FOLDER,
                library_words::NEW_VIEW_FOLDER,
                |action| matches!(action, Action::NewFolder(Shelf::Views, _)),
                Action::NewFolder(Shelf::Views, Folder::default()),
            ))
            .child(new(
                "library-open-log",
                icons::OPEN_LOG_FILE,
                library_words::OPEN_LOG_FILE,
                |action| matches!(action, Action::OpenFile(_)),
                Action::OpenFile(Folder::default()),
            ))
            .child(new(
                "library-new-log-folder",
                icons::NEW_LOG_FOLDER,
                library_words::NEW_SAVED_FOLDER,
                |action| matches!(action, Action::NewFolder(Shelf::SavedLogs, _)),
                Action::NewFolder(Shelf::SavedLogs, Folder::default()),
            ));
        let chosen = ButtonGroup::new("library-chosen")
            .flex_none()
            .outline()
            .child(change("library-edit", icons::EDIT, library_words::EDIT, |action| {
                matches!(action, Action::Edit(_) | Action::RenameFolder(..))
            }))
            .child(change("library-copy", icons::COPY, library_words::COPY_VIEW, |action| {
                matches!(action, Action::Copy(_))
            }))
            .child(change("library-export", icons::EXPORT, library_words::EXPORT, |action| {
                matches!(action, Action::Export(_))
            }))
            .child(change("library-remove", icons::DELETE, library_words::DELETE, |action| {
                matches!(action, Action::Remove(_) | Action::RemoveFolder(..))
            }));
        h_flex()
            .w_full()
            .flex_none()
            .flex_wrap()
            .px_2()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().sidebar_border)
            .child(add)
            .child(chosen)
    }

    /// As the button that hides the services of Windows: pressed while the others are in the list too.
    fn render_direct_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.show_direct;
        let name = if shown { words::HIDE_DIRECT } else { words::SHOW_DIRECT };
        let icon = Icon::new(icons::DIRECT_LOGS);
        Button::new("show-direct-logs")
            .debug_selector(|| "show-direct-logs".into())
            .outline()
            .icon(if shown { icon.text_color(cx.theme().primary) } else { icon })
            .accessibility_label(words::ANALYTIC_AND_DEBUG)
            .tooltip(name)
            .selected(shown)
            .toggled(shown)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.show_direct = !shown;
                this.rebuild_tree(cx);
            }))
    }

    fn render_tree_toggle(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (icon, name) = if self.tree_hidden {
            (icons::SHOW_TREE, words::SHOW_TREE)
        } else {
            (icons::HIDE_TREE, words::HIDE_TREE)
        };
        Button::new("toggle-tree")
            .debug_selector(|| "toggle-tree".into())
            .ghost()
            .icon(Icon::new(icon))
            .accessibility_label(name)
            .tooltip(name)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_tree(window, cx)))
    }

    /// The narrow column in place of the list: the logs of Windows, one icon each.
    fn render_tree_column(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let logs = icons::WINDOWS_LOGS.into_iter().enumerate().map(|(ix, (name, icon))| {
            let log = LogName(name.into());
            let selected = self.open_log.as_ref() == Some(&log);
            Button::new(("column-log", ix))
                .debug_selector(move || format!("column-log-{ix}"))
                .ghost()
                .icon(Icon::new(icon))
                .accessibility_label(name)
                .tooltip(name)
                .selected(selected)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.is_summary || this.open_log.as_ref() != Some(&log) {
                        this.open_place(log.clone(), cx);
                        this.rebuild_tree(cx);
                    }
                }))
        });
        let logs: Vec<_> = logs.collect();
        // The others are too many for a column: their button brings the list back, with them open.
        let others = Button::new("column-apps")
            .debug_selector(|| "column-apps".into())
            .ghost()
            .icon(Icon::new(icons::APP_LOGS))
            .accessibility_label(words::APP_LOGS)
            .tooltip(words::APP_LOGS)
            .on_click(cx.listener(|this, _, window, cx| {
                this.expanded.insert(rsvc_core::logs::APPS_FOLDER.to_owned());
                this.rebuild_tree(cx);
                this.toggle_tree(window, cx);
            }));
        let summary = Button::new("column-summary")
            .debug_selector(|| "column-summary".into())
            .ghost()
            .icon(Icon::new(icons::SUMMARY))
            .accessibility_label(library_words::SUMMARY)
            .tooltip(library_words::SUMMARY)
            .selected(self.is_summary)
            .on_click(cx.listener(|this, _, window, cx| {
                this.show_summary(cx);
                this.focus(window, cx);
            }));
        // As for the others, their button brings the list back with them open.
        let shelves = [
            ("column-views", icons::VIEW, library_words::VIEWS, Shelf::Views),
            ("column-saved", icons::SAVED_LOG, library_words::SAVED_LOGS, Shelf::SavedLogs),
        ];
        let shelves: Vec<_> = shelves
            .into_iter()
            .map(|(id, icon, name, shelf)| {
                Button::new(id)
                    .debug_selector(move || id.into())
                    .ghost()
                    .icon(Icon::new(icon))
                    .accessibility_label(name)
                    .tooltip(name)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.expanded.insert(library_tree::folder_key(shelf, &Folder::default()));
                        this.rebuild_tree(cx);
                        this.toggle_tree(window, cx);
                    }))
            })
            .collect();
        let theme = cx.theme();
        v_flex()
            .h_full()
            .flex_none()
            .px_1p5()
            .py_3()
            .gap_1()
            .items_center()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(self.render_tree_toggle(cx))
            .child(div().w_6().h(px(1.)).my_1().bg(cx.theme().sidebar_border))
            .child(summary)
            .children(shelves)
            .children(logs)
            .child(others)
    }

    /// As the filters of the lists: one icon for each level, more than one at a time.
    fn render_levels(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let log = self.open_log.as_ref()?;
        let draft = self.draft_now(log);
        // A query written by hand cannot be changed from here.
        let by_hand = draft.manual_xml;
        let chosen = draft.levels;
        let buttons: Vec<_> = FilterLevel::ALL
            .into_iter()
            .enumerate()
            .map(|(ix, level)| {
                let selected = chosen.contains(&level);
                let icon = Icon::new(icons::level(level));
                let name = level.label();
                Button::new(("event-level", ix))
                    .debug_selector(move || format!("event-level-{ix}"))
                    .icon(if selected { icon.text_color(cx.theme().primary) } else { icon })
                    .accessibility_label(name)
                    .selected(selected)
                    .toggled(selected)
                    .disabled(by_hand)
                    .tooltip(words::level_hint(name, by_hand))
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle_level(level, window, cx)))
            })
            .collect();
        Some(ButtonGroup::new("event-levels").flex_none().outline().children(buttons))
    }

    fn toggle_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tree_hidden = !self.tree_hidden;
        // The keyboard must not stay on what is no longer there.
        if self.tree_hidden {
            self.focus_table(window, cx);
        }
        cx.notify();
    }

    fn render_list_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let visible = self.table.read(cx).delegate().columns().to_vec();
        let has_groups = !self.table.read(cx).delegate().headings().is_empty();
        let group_by = self.group_by;
        let group_label = words::group_by_button(group_by);
        let sort = self.sort;

        let columns_button = {
            let view = view.clone();
            Button::new("event-columns")
                .debug_selector(|| "event-columns".into())
                .outline()
                .icon(Icon::new(icons::COLUMNS))
                .accessibility_label(words::COLUMNS)
                .tooltip(words::COLUMNS_HINT)
                .dropdown_menu(move |menu, window, cx| {
                    columns::fill_columns_menu(menu, &visible, sort, view.clone(), window, cx)
                })
        };

        // The name of the column is written out only while there are groups.
        let group_button = Button::new("event-group-by")
            .debug_selector(|| "event-group-by".into())
            .outline()
            .icon(Icon::new(icons::GROUP))
            .when(group_by.is_some(), |button| button.label(group_label.clone()))
            .accessibility_label(group_label.clone())
            .tooltip(group_label)
            .dropdown_menu(move |menu, _, _| {
                columns::fill_group_menu(menu, group_by, has_groups, view.clone())
            });

        let filtered = self.is_filtered();
        // Without its question there is nothing to filter, save or pause.
        let asked = self.open_log.as_ref().filter(|_| self.waiting.is_none() && self.cannot_open.is_none());
        let filter_button = asked.map(|_| {
            Button::new("event-filter")
                .debug_selector(|| "event-filter".into())
                .icon(icons::FILTER)
                .map(|button| if filtered { look::evident(button, cx) } else { button.outline() })
                .accessibility_label(words::FILTER)
                .tooltip(words::FILTER)
                .on_click(cx.listener(|this, _, window, cx| this.open_filter_dialog(window, cx)))
        });

        let save_button = asked.map(|_| {
            Button::new("events-save")
                .debug_selector(|| "events-save".into())
                .outline()
                .icon(icons::SAVE)
                .accessibility_label(words::SAVE_EVENTS)
                .tooltip(words::SAVE_EVENTS)
                .on_click(cx.listener(|this, _, window, cx| this.save_events(window, cx)))
        });

        let pause_resume = asked.and_then(|_| match self.reading {
            Reading::Going => Some(
                Button::new("pause-reading")
                    .debug_selector(|| "pause-reading".into())
                    .outline()
                    .icon(Icon::new(icons::PAUSE))
                    .accessibility_label(words::PAUSE)
                    .tooltip(words::PAUSE)
                    .on_click(cx.listener(|this, _, window, cx| this.pause(window, cx))),
            ),
            Reading::UserPaused => Some(
                Button::new("resume-reading")
                    .debug_selector(|| "resume-reading".into())
                    .outline()
                    .icon(Icon::new(icons::PLAY))
                    .accessibility_label(words::RESUME)
                    .tooltip(words::RESUME)
                    .on_click(cx.listener(|this, _, window, cx| this.resume(window, cx))),
            ),
            _ => None,
        });

        // The same surface and height as the toolbar of the lists.
        h_flex()
            .w_full()
            .flex_none()
            .px_3()
            .py_3()
            .flex_wrap()
            .gap_2()
            .items_center()
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .children(self.render_levels(cx))
            .children(filter_button)
            .child(columns_button)
            .child(group_button)
            .children(self.render_properties_button(cx))
            .children(save_button)
            .child(match self.render_find(cx) {
                Some(find) => find,
                None => div().flex_1(),
            })
            .children(pause_resume)
            .children(self.render_refused(cx))
            .children(self.render_refresh(cx))
    }

    /// Changes the levels of the filter of the open log, keeping the rest of it.
    pub(crate) fn toggle_level(&mut self, level: FilterLevel, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else {
            return;
        };
        let mut draft = self.draft_now(&log);
        if draft.manual_xml {
            return;
        }
        let checked = !draft.levels.contains(&level);
        draft.set_level(level, checked);
        if let Some(query) = draft.build(&log) {
            self.apply_filter(log, draft, query, window, cx);
        }
    }

    fn render_filter_strip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let log = self.open_log.as_ref()?;
        let entry = self.filters.get(log)?;
        let details = match entry.query.as_ref() {
            Query::Fields(f) if f.sources.len() == 1 => {
                self.publisher_details.get(f.sources[0].as_str()).and_then(Loadable::ready).map(Arc::as_ref)
            }
            _ => None,
        };
        let is_view = matches!(log.place(), Place::View(_));
        let message = is_view.then(|| match &entry.refused {
            Some(reason) => library_words::view_refused(reason),
            None => {
                let summary = words::filter_strip_summary(&entry.query, details);
                let logs = entry.draft.logs.len();
                if entry.draft.manual_xml || entry.draft.logs == self.base_draft(log).logs {
                    summary
                } else {
                    format!("{summary} · {}", library_words::filtered_by_logs(logs))
                }
            }
        });
        let extra = if entry.refused.is_none() { self.render_save_view(log, cx) } else { Vec::new() };
        Some(filter_bar::render_strip(
            &entry.query,
            entry.refused.as_deref(),
            details,
            message,
            extra,
            cx.weak_entity(),
            cx,
        ))
    }

    /// The buttons that keep the temporary filter of a view.
    fn render_save_view(&self, log: &LogName, cx: &Context<Self>) -> Vec<Button> {
        let own = self.view_of(log).is_some_and(|view| !view.folder.is_shared);
        let save = own.then(|| {
            Button::new("strip-save-view")
                .debug_selector(|| "strip-save-view".into())
                .outline()
                .xsmall()
                .label(library_words::SAVE_VIEW)
                .accessibility_label(library_words::SAVE_VIEW)
                .disabled(self.is_saving(log))
                .on_click(cx.listener(|this, _, _, cx| this.save_view(cx)))
        });
        let save_as = Button::new("strip-save-as-view")
            .debug_selector(|| "strip-save-as-view".into())
            .outline()
            .xsmall()
            .label(library_words::SAVE_AS_VIEW)
            .accessibility_label(library_words::SAVE_AS_VIEW)
            .on_click(cx.listener(|this, _, window, cx| this.save_as_view(window, cx)));
        save.into_iter().chain([save_as]).collect()
    }

    fn render_banners(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lines_len = self.table.read(cx).delegate().lines().len();
        let is_on = self.open_is_on();
        let total = (!self.is_filtered()).then(|| self.open_total()).flatten();
        let banners = words::banners(
            lines_len,
            total,
            &self.reading,
            is_on,
            self.open_kind.is_direct(),
            self.needs_whole_log(),
            self.unreadable,
        );
        let theme = cx.theme();
        let action_label = if self.reading == Reading::UserPaused { words::RESUME } else { words::READ_MORE };
        let limit_bar = banners.limit_reached.map(|message| {
            h_flex()
                .w_full()
                .px_3()
                .py_2()
                .gap_2()
                .items_center()
                .bg(theme.muted)
                .border_b_1()
                .border_color(theme.border)
                .child(Icon::new(IconName::Info).small().text_color(theme.muted_foreground))
                .child(div().flex_1().min_w_0().child(
                    Label::new(message).id("limit-reached").text_sm().text_color(theme.muted_foreground),
                ))
                .child(
                    Button::new("read-more")
                        .debug_selector(|| "read-more".into())
                        .outline()
                        .xsmall()
                        .label(action_label)
                        .accessibility_label(action_label)
                        .on_click(cx.listener(|this, _, window, cx| this.resume(window, cx))),
                )
        });
        let saved_note = self.open_log.as_ref().and_then(|log| match log.place() {
            Place::File(path) => Some(library_words::saved_log_note(path, self.file_computer.as_deref())),
            Place::Log(_) | Place::View(_) => None,
        });
        let copy_note = self.render_copy_note(cx);
        let has_any = banners.off_with_events.is_some()
            || saved_note.is_some()
            || copy_note.is_some()
            || banners.direct_on.is_some()
            || banners.failed_halfway.is_some()
            || limit_bar.is_some()
            || banners.unreadable.is_some();

        v_flex()
            .w_full()
            .when(has_any, |this| this.gap_1())
            .children(copy_note)
            .children(saved_note.map(|message| {
                div().px_3().pt_2().debug_selector(|| "saved-log-note".into()).child(look::notice(
                    "saved-log-note",
                    message,
                    false,
                    cx,
                ))
            }))
            .children(banners.off_with_events.map(|message| {
                let notice = look::notice("log-off-events", message, false, cx);
                let notice = div().flex_1().min_w_0().child(notice);
                h_flex().px_3().pt_2().gap_2().child(notice).children(self.render_turn_on(cx))
            }))
            .children(
                banners.direct_on.map(|message| {
                    div().px_3().pt_2().child(look::notice("log-direct-on", message, false, cx))
                }),
            )
            .children(banners.failed_halfway.map(|message| {
                div().px_3().pt_2().child(look::notice("log-failed-halfway", message, true, cx))
            }))
            .children(
                banners.unreadable.map(|message| {
                    div().px_3().pt_2().child(look::notice("log-unreadable", message, false, cx))
                }),
            )
            .children(limit_bar)
    }
}

fn count_logs(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|node| match node {
            Node::Folder { children, .. } => count_logs(children),
            Node::Leaf { .. } => 1,
        })
        .sum()
}

impl Render for EventLogs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let saving = self.saver.read(cx).render_strip(&self.saver, cx);
        let visible = self.table.read(cx).delegate().columns().to_vec();
        let sort = self.sort;
        let offer = self.empty_offer();
        self.table.update(cx, |table, _| table.delegate_mut().set_offer(offer));
        let table = div()
            .id("event-table-wrap")
            .size_full()
            .context_menu(move |menu, window, cx| {
                columns::fill_columns_menu(menu, &visible, sort, view.clone(), window, cx)
            })
            .child(
                DataTable::new(&self.table)
                    .bordered(false)
                    .stripe(true)
                    .accessibility_label(words::EVENTS_TABLE),
            );
        let (is_open, height) = (self.pane_open && self.lead.is_some(), window.viewport_size().height);
        self.pane_height.place(is_open, self.lead.is_none(), height, window, cx);
        self.tree_width.place(!self.tree_hidden, false, TREE_ROOM, window, cx);
        let pane = self.lead.as_ref().filter(|_| self.pane_height.is_seen());
        let pane = pane.map(|line| event::render_pane(self, line, cx).into_any_element());
        let tree = self.tree_width.is_seen().then(|| self.render_tree_pane(cx).into_any_element());
        // One takes the place of the other.
        let column = Some(self.tree_width.hidden()).filter(|hidden| *hidden > 0.).map(|hidden| {
            let column = div().h_full().w(COLUMN_WIDTH).child(self.render_tree_column(cx));
            div().h_full().flex_none().w(COLUMN_WIDTH * hidden).overflow_hidden().child(column)
        });
        let main = v_resizable("event-logs-split")
            .with_state(self.pane_height.state())
            .child(resizable_panel().child(table))
            .child(self.pane_height.panel(pane));
        h_flex()
            .size_full()
            .items_stretch()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &CloseEvent, window, cx| this.on_close_event(window, cx)))
            .on_action(cx.listener(|this, _: &PreviousEvent, _, cx| this.select_prev(cx)))
            .on_action(cx.listener(|this, _: &NextEvent, _, cx| this.select_next(cx)))
            .on_action(cx.listener(|this, _: &OpenFind, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &EnterNext, window, cx| this.on_enter(Way::Next, window, cx)))
            .on_action(cx.listener(|this, _: &EnterPrevious, window, cx| {
                this.on_enter(Way::Previous, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| this.find_or_open(Way::Next, window, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| {
                this.find_or_open(Way::Previous, window, cx);
            }))
            .on_action(cx.listener(|this, _: &LogProperties, window, cx| {
                this.show_open_log_properties(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyEvents, _, cx| this.start_copy(CopyFormat::Text, cx)))
            .on_action(cx.listener(|this, _: &ToggleGroup, _, cx| this.on_toggle_group(cx)))
            .on_action(cx.listener(|this, _: &ExpandGroup, _, cx| this.on_expand_group(cx)))
            .on_action(cx.listener(|this, _: &CollapseGroup, _, cx| this.on_collapse_group(cx)))
            .children(column)
            .child(
                div().flex_1().min_w_0().h_full().child(
                    h_resizable("event-logs-columns")
                        // Kept here, so that the width stays while another tab is shown.
                        .with_state(self.tree_width.state())
                        .child(self.tree_width.panel(tree))
                        .child(resizable_panel().child(
                            v_flex().size_full().min_w_0().children(saving).child(
                                div().flex_1().min_h_0().w_full().child(if self.is_summary {
                                    self.summary.clone().into_any_element()
                                } else {
                                    v_flex()
                                        .size_full()
                                        .min_w_0()
                                        .child(self.render_list_bar(cx))
                                        .children(self.render_filter_strip(cx))
                                        .child(self.render_banners(cx))
                                        .child(div().flex_1().min_h_0().w_full().child(main))
                                        .into_any_element()
                                }),
                            ),
                        )),
                ),
            )
    }
}
