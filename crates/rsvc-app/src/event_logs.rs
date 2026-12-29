//! The "Event logs" tab: tree of logs on the left, events table and complete event pane on the right.

mod about;
pub mod columns;
mod copy;
mod event;
mod filter;
mod filter_bar;
mod find;
mod log_properties;
mod news;
mod save;
mod summary;
mod table;
mod tree;
pub mod words;

#[cfg(test)]
mod about_tests;
#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod tests;

use crate::{
    icons,
    link::{LoadColumns, LogWorkLink, OpenPage, SaveColumns},
    look,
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
    resizable::{ResizableState, h_resizable, resizable_panel},
    table::{DataTable, TableEvent, TableState},
    tree::{TreeEvent, TreeState, tree as tree_view},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    event_filter::{FilterLevel, Query, SourceDetails},
    event_find::Way,
    event_library::Library,
    event_view::{self, Arranged, EventColumn, EventSort},
    log_event::EventRead,
    logs::{self, EventLine, Log, LogInfo, LogKind, LogName, Node, WINDOWS_FOLDER},
    model::Loadable,
    source::{Problem, SourceError},
    time::LocalTime,
};
use rsvc_engine::{LogAnswer, LogJob, LogRequest, LogUpdate, Reading};
use rsvc_platform::browser::Page;
use std::{
    collections::{HashMap, HashSet},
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

const TREE_WIDTH: Pixels = px(260.);
const PANE_WIDTH: Pixels = px(380.);
const PANE_WIDTHS: std::ops::Range<Pixels> = px(300.)..px(640.);
/// Between what the list of the logs can be made: the events keep most of the narrowest window.
const TREE_WIDTHS: std::ops::Range<Pixels> = px(200.)..px(420.);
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
    pane_width: Entity<ResizableState>,
    /// The width of the list of the logs, as the user left it.
    tree_width: Entity<ResizableState>,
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
    _receiver: Task<()>,
    _answers: Task<()>,
    _subscriptions: [Subscription; 6],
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
                let selected = tree
                    .read(cx)
                    .selected_entry()
                    .filter(|entry| !entry.is_folder())
                    .and_then(tree::log_of_entry);
                if let Some(log) = selected
                    && this.open_log.as_ref() != Some(&log)
                {
                    this.open(log, false, cx);
                }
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

        Self {
            tree_hidden: false,
            pane_width: cx.new(|_| ResizableState::default()),
            tree_width: cx.new(|_| ResizableState::default()),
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
        } else if let Some(log) = self.open_log.clone() {
            self.open(log, true, cx);
        }
        cx.notify();
    }

    /// The tree, where a log is chosen, or the events if one is already open.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_log.is_some() {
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
        self.lead_read.as_ref().filter(|(number, _)| *number == lead.number).map(|(_, read)| read)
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
        self.stop_find_in_old_order();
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
            self.start_find(cx);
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
        self.start_find(cx);
        cx.notify();
    }

    pub(crate) fn open_filter_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else {
            return;
        };
        if !self.publishers_requested || self.publishers.is_unreadable() {
            self.publishers_requested = true;
            self.publishers = Loadable::Pending;
            (self.send)(LogRequest::Publishers);
        }
        let draft = self.filters.get(&log).map(|f| f.draft.clone()).unwrap_or_default();
        let initial_single = (draft.sources.len() == 1).then(|| Arc::<str>::from(draft.sources[0].as_str()));
        let initial_details = initial_single.as_ref().map(|src| {
            let state = self.request_source_details(src.clone());
            (src.clone(), state)
        });
        self.wanted_source = initial_single;
        let publishers = self.publishers.clone();
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let single_view = view.clone();
            let apply_view = view.clone();
            let close_view = view.clone();
            let log_for_apply = log.clone();
            let dialog = filter::open(
                log,
                draft,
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
                    apply_view
                        .update(cx, |this, cx| {
                            this.apply_filter(log_for_apply.clone(), draft, query, window, cx);
                        })
                        .ok();
                },
                move |window, cx| {
                    close_view
                        .update(cx, |this, cx| {
                            this.wanted_source = None;
                            this.filter_dialog = None;
                            this.focus_table(window, cx);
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
        match query {
            Some(query) if !query.is_empty() => {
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
            self.lead_read = None;
            self.xml_lines = Rc::default();
            self.requested_lead = None;
            self.copy.forget();
            self.help_error = None;
        }
        if self.pane_open && self.requested_lead != Some((self.opened, line.number)) {
            self.schedule_event_read(line.number, cx);
        }
        cx.notify();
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
        self.opened += 1;
        let opened = self.opened;
        let kind =
            self.infos.get(&log).and_then(Loadable::ready).map_or(LogKind::Operational, |info| info.kind);
        let more = self.needs_more(cx);
        let query = self.filters.get(&log).filter(|f| f.refused.is_none()).map(|f| f.query.clone());
        self.to_reveal.take_if(|revealed| *revealed != log);
        self.open_log = Some(log.clone());
        self.open_kind = kind;
        self.open_more = more;
        self.reading = Reading::Going;
        self.pause_requested = false;
        self.unreadable = 0;
        self.view_gen += 1;
        self.pending_view = Task::ready(());
        self.requested_lead = None;
        self.pending_event = Task::ready(());
        self.lead_read = None;
        self.xml_lines = Rc::default();
        self.copy.cancel();
        // The reader forgets the search with the log it was about.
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
        (self.send)(LogRequest::Open { opened, log, kind, more, query });
        // By its number, without waiting for its line: that may be beyond the limit of what is read.
        if let Some(lead) = self.lead.as_ref().filter(|_| self.pane_open) {
            self.schedule_event_read(lead.number, cx);
        }
        cx.notify();
    }

    pub(crate) fn show_summary(&mut self, cx: &mut Context<Self>) {
        self.is_summary = true;
        self.summary.update(cx, |page, cx| page.on_show(cx));
        cx.notify();
    }

    fn on_summary(&mut self, event: &summary::SummaryEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            summary::SummaryEvent::Open(log) => self.open(log.clone(), false, cx),
            summary::SummaryEvent::OpenKind { log, filter } => {
                let draft = filter::FilterDraft {
                    levels: filter.levels.clone(),
                    sources: filter.sources.clone(),
                    event_ids: filter.event_ids.format(),
                    ..Default::default()
                };
                let query = Query::Fields((**filter).clone());
                self.apply_filter(log.clone(), draft, Some(query), window, cx);
                self.open(log.clone(), false, cx);
            }
        }
        self.rebuild_tree(cx);
        self.focus_table(window, cx);
    }

    fn on_answer(&mut self, answer: LogAnswer, cx: &mut Context<Self>) {
        match answer {
            LogAnswer::Library(result) => {
                self.library = Loadable::from(result);
                let seen = self.library.ready().map(|library| library.seen.clone()).unwrap_or_default();
                self.summary.update(cx, |page, cx| page.set_seen(&seen, cx));
                self.rebuild_tree(cx);
            }
            LogAnswer::Changed { .. } | LogAnswer::ViewRead { .. } | LogAnswer::ViewWritten { .. } => {}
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
        let what = save::ToSave {
            name: log.0.to_string(),
            kind: self.open_kind,
            query: self.filters.get(&log).filter(|f| f.refused.is_none()).map(|f| f.query.clone()),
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
                if let Reading::Failed(SourceError::InvalidQuery(reason)) = &state
                    && let Some(log) = self.open_log.clone()
                {
                    if let Some(entry) = self.filters.get_mut(&log) {
                        entry.refused = Some(reason.clone());
                    }
                    Rc::make_mut(&mut self.filtered_logs).remove(&log);
                    self.open(log, false, cx);
                    cx.notify();
                    return;
                }
                self.unreadable += unreadable;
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
                    self.start_find(cx);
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
        let items = tree::to_items(&filtered, &self.expanded, expand_all);
        let selected = self.open_log.as_ref().map(tree::leaf_item_id);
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

    fn open_info(&self) -> Option<&LogInfo> {
        self.open_log.as_ref().and_then(|log| self.infos.get(log)?.ready())
    }

    fn open_total(&self) -> Option<u64> {
        self.open_info().and_then(|info| info.events.ready().copied())
    }

    fn empty_state(&self) -> words::EmptyState {
        let is_on = self.open_info().map(|info| info.is_on);
        let state = words::empty_state(
            self.open_log.is_some(),
            &self.reading,
            is_on,
            self.unreadable,
            self.is_filtered(),
        );
        if state == words::EmptyState::NoMatchOff && self.is_history() {
            words::EmptyState::NoHistory
        } else {
            state
        }
    }

    /// Left side of the window status bar while this tab is shown.
    pub fn status(&self, cx: &App) -> Vec<(String, bool)> {
        let mut parts = if self.is_summary { self.summary.read(cx).status() } else { self.events_status(cx) };
        parts.extend(self.saver.read(cx).status());
        parts
    }

    fn events_status(&self, cx: &App) -> Vec<(String, bool)> {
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
            Reading::Going => parts.push((words::READING.into(), false)),
            Reading::UserPaused => parts.push((words::PAUSED.into(), false)),
            Reading::Failed(error) => parts.push((words::status_failed(&error.clone().into()), true)),
            Reading::Paused | Reading::Ended => {}
        }
        for (log, problem) in &self.refused {
            parts.push((format!("{log}: {problem}"), true));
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
        let filtered = self.filtered_logs.clone();
        let query = self.filter.read(cx).value();
        let view = cx.weak_entity();
        let has_tree_rows = self.tree.read(cx).entry(0).is_some();

        // The tree is always drawn, also without lines: it may have the keyboard, and the shortcuts go through it.
        let nothing = match &self.list_error {
            Some(problem) => {
                Some(look::notice("list-error", words::list_failed(problem), true, cx).into_any_element())
            }
            None if has_tree_rows => None,
            None if self.listing => Some(look::skeleton(16).into_any_element()),
            None if !query.trim().is_empty() => Some(words::NO_MATCHING_LOGS.into_any_element()),
            None => None,
        };
        let nothing = nothing.map(|message| div().p_3().text_sm().text_color(muted).child(message));
        let tree_body = v_flex().flex_1().min_h_0().w_full().children(nothing).child(
            div().id("event-logs-tree").aria_label(words::LOGS_TREE).flex_1().min_h_0().w_full().child(
                tree_view(&self.tree, move |ix, entry, _, _, cx| {
                    tree::render_item(ix, entry, &infos, &filtered, cx)
                })
                .context_menu(move |_, entry, menu, _, _| {
                    log_properties::fill_menu(menu, tree::log_of_entry(entry), view.clone())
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
                    .child(
                        Button::new("event-summary-open")
                            .debug_selector(|| "event-summary-open".into())
                            .outline()
                            .icon(icons::SUMMARY)
                            .accessibility_label(words::SUMMARY)
                            .tooltip(words::SUMMARY)
                            .on_click(cx.listener(|this, _, _, cx| this.show_summary(cx))),
                    )
                    .child(options)
                    .child(toggle),
            )
            .child(tree_body)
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
                    if this.open_log.as_ref() != Some(&log) {
                        this.open(log.clone(), false, cx);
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
            .children(logs)
            .child(others)
    }

    /// As the filters of the lists: one icon for each level, more than one at a time.
    fn render_levels(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let log = self.open_log.as_ref()?;
        let draft = self.filters.get(log).map(|filter| &filter.draft);
        // A query written by hand cannot be changed from here.
        let by_hand = draft.is_some_and(|draft| draft.manual_xml);
        let chosen = draft.map(|draft| draft.levels.clone()).unwrap_or_default();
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
        let filter_button = self.open_log.as_ref().map(|_| {
            Button::new("event-filter")
                .debug_selector(|| "event-filter".into())
                .icon(icons::FILTER)
                .map(|button| if filtered { look::evident(button, cx) } else { button.outline() })
                .accessibility_label(words::FILTER)
                .tooltip(words::FILTER)
                .on_click(cx.listener(|this, _, window, cx| this.open_filter_dialog(window, cx)))
        });

        let save_button = self.open_log.as_ref().map(|_| {
            Button::new("events-save")
                .debug_selector(|| "events-save".into())
                .outline()
                .icon(icons::SAVE)
                .accessibility_label(words::SAVE_EVENTS)
                .tooltip(words::SAVE_EVENTS)
                .on_click(cx.listener(|this, _, window, cx| this.save_events(window, cx)))
        });

        let pause_resume = self.open_log.as_ref().and_then(|_| match self.reading {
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
            .children(self.render_refresh(cx))
    }

    /// Changes the levels of the filter of the open log, keeping the rest of it.
    pub(crate) fn toggle_level(&mut self, level: FilterLevel, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else {
            return;
        };
        let mut draft = self.filters.get(&log).map(|filter| filter.draft.clone()).unwrap_or_default();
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
        Some(filter_bar::render_strip(&entry.query, entry.refused.as_deref(), details, cx.weak_entity(), cx))
    }

    fn render_banners(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lines_len = self.table.read(cx).delegate().lines().len();
        let is_on = self.open_info().map(|info| info.is_on);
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
        let has_any = banners.off_with_events.is_some()
            || banners.direct_on.is_some()
            || banners.failed_halfway.is_some()
            || banners.reading_to_order.is_some()
            || limit_bar.is_some()
            || banners.unreadable.is_some();

        v_flex()
            .w_full()
            .when(has_any, |this| this.gap_1())
            .children(
                banners.off_with_events.map(|message| {
                    div().px_3().pt_2().child(look::notice("log-off-events", message, false, cx))
                }),
            )
            .children(
                banners.direct_on.map(|message| {
                    div().px_3().pt_2().child(look::notice("log-direct-on", message, false, cx))
                }),
            )
            .children(banners.failed_halfway.map(|message| {
                div().px_3().pt_2().child(look::notice("log-failed-halfway", message, true, cx))
            }))
            .children(banners.reading_to_order.map(|message| {
                div().px_3().pt_2().debug_selector(|| "reading-to-order".into()).child(look::notice(
                    "reading-to-order",
                    message,
                    false,
                    cx,
                ))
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let visible = self.table.read(cx).delegate().columns().to_vec();
        let sort = self.sort;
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
        let pane = self.lead.as_ref().filter(|_| self.pane_open);
        let pane = pane.map(|line| event::render_pane(self, line, cx));
        let main = h_resizable("event-logs-split")
            .with_state(&self.pane_width)
            .child(resizable_panel().child(table))
            .child(
                resizable_panel()
                    .size(PANE_WIDTH)
                    .size_range(PANE_WIDTHS)
                    .fixed()
                    .visible(pane.is_some())
                    .children(pane),
            );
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
            .children(self.tree_hidden.then(|| self.render_tree_column(cx)))
            .child(
                div().flex_1().min_w_0().h_full().child(
                    h_resizable("event-logs-columns")
                        // Kept here, so that the width stays while another tab is shown.
                        .with_state(&self.tree_width)
                        .child(
                            resizable_panel()
                                .size(TREE_WIDTH)
                                .size_range(TREE_WIDTHS)
                                .fixed()
                                .visible(!self.tree_hidden)
                                .child(self.render_tree_pane(cx)),
                        )
                        .child(resizable_panel().child(if self.is_summary {
                            self.summary.clone().into_any_element()
                        } else {
                            v_flex()
                                .size_full()
                                .min_w_0()
                                .child(self.render_list_bar(cx))
                                .children(self.render_filter_strip(cx))
                                .children(self.render_news(cx))
                                .child(self.render_banners(cx))
                                .child(div().flex_1().min_h_0().w_full().child(main))
                                .into_any_element()
                        })),
                ),
            )
    }
}
