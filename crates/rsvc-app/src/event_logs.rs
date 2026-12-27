//! The "Event logs" tab: tree of logs on the left, events table and complete event pane on the right.

mod copy;
mod event;
mod table;
mod tree;
pub mod words;

#[cfg(test)]
mod tests;

use crate::{link::OpenPage, look};
use async_channel::Receiver;
use copy::{CopyFormat, CopyState, StartCopy};
use event::{EventTab, XmlLines};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, SelectionChange, Sizable as _, WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    resizable::{resizable_panel, v_resizable},
    table::{DataTable, TableEvent, TableState},
    tree::{TreeEvent, TreeState, tree as tree_view},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    log_event::EventRead,
    logs::{self, EventLine, Log, LogInfo, LogKind, LogName, Node, WINDOWS_FOLDER},
    model::Loadable,
    source::Problem,
    time::LocalTime,
};
use rsvc_engine::{LogRequest, LogUpdate, Reading};
use rsvc_platform::browser::Page;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};
use table::EventTable;

const TREE_WIDTH: Pixels = px(260.);
/// Wait after selection stops moving before asking Windows for the full event.
const EVENT_DELAY: Duration = Duration::from_millis(80);

const CONTEXT: &str = "EventLogs";
const IN_TABLE: &str = "EventLogs > DataTable";
const IN_FILTER: &str = "EventLogs > Input";

actions!(event_logs, [CloseEvent, PreviousEvent, NextEvent, CopyEvents]);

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
        KeyBinding::new("ctrl-c", CopyEvents, Some(IN_TABLE)),
    ]);
}

pub struct EventLogs {
    tree: Entity<TreeState>,
    filter: Entity<InputState>,
    table: Entity<TableState<EventTable>>,
    send: Rc<dyn Fn(LogRequest)>,
    open_page: OpenPage,
    /// Whether the list of logs has been requested at least once.
    loaded: bool,
    listing: bool,
    list_error: Option<Problem>,
    logs: Vec<Log>,
    /// Shared with the tree row renderer so arriving infos do not clone the map.
    infos: Rc<HashMap<LogName, Loadable<LogInfo>>>,
    /// Folders currently expanded by the user (by pure `Node::Folder` id).
    expanded: HashSet<String>,
    show_direct: bool,
    /// Logs in the tree, without the search.
    offered: usize,
    /// Currently open log and its generation number, to discard late answers.
    open_log: Option<LogName>,
    open_kind: LogKind,
    opened: u64,
    reading: Reading,
    unreadable: usize,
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
    help_error: Option<String>,
    _receiver: Task<()>,
    _subscriptions: [Subscription; 5],
}

impl EventLogs {
    pub fn new(
        updates: Receiver<LogUpdate>,
        send: Rc<dyn Fn(LogRequest)>,
        open_page: OpenPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(words::FIND_LOG));
        let ask = {
            let send = send.clone();
            Rc::new(move |numbers| send(LogRequest::Sentences(numbers)))
        };
        let table = cx.new(|cx| {
            TableState::new(EventTable::new(ask), window, cx)
                .col_selectable(false)
                .loop_selection(false)
                .multiple(true)
        });
        let selection_events = table.read(cx).selection_events().clone();

        let subscriptions = [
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

        let mut expanded = HashSet::new();
        expanded.insert(WINDOWS_FOLDER.into());

        Self {
            tree,
            filter,
            table,
            send,
            open_page,
            loaded: false,
            listing: false,
            list_error: None,
            logs: Vec::new(),
            infos: Rc::new(HashMap::new()),
            expanded,
            show_direct: false,
            offered: 0,
            open_log: None,
            open_kind: LogKind::Operational,
            opened: 0,
            reading: Reading::Ended,
            unreadable: 0,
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
            _receiver: receiver,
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
            cx.notify();
        }
    }

    /// F5: reloads the list of logs and re-reads the open log, keeping the selected event if still there.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.loaded = true;
        self.listing = true;
        self.list_error = None;
        (self.send)(LogRequest::List);
        if let Some(log) = self.open_log.clone() {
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

    pub fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |filter, cx| filter.focus(window, cx));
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

    pub(crate) fn navigation_state(&self, cx: &App) -> (bool, bool, usize) {
        let table = self.table.read(cx);
        let total = table.delegate().lines().len();
        let count = table.selected_row_count(cx);
        let row = self.lead_row(table, cx);
        let has_prev = row.is_some_and(|ix| ix > 0);
        let has_next = row.is_some_and(|ix| ix + 1 < total);
        (has_prev, has_next, count)
    }

    pub(crate) fn select_prev(&mut self, cx: &mut Context<Self>) {
        let target = {
            let table = self.table.read(cx);
            self.lead_row(table, cx).and_then(|ix| ix.checked_sub(1))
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
            let total = table.delegate().lines().len();
            self.lead_row(table, cx).map(|ix| ix + 1).filter(|&ix| ix < total)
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
                let height = (viewport.height - px(140.)).max(px(320.));
                dialog
                    .title(title)
                    .w(width)
                    .margin_top(px(24.))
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
            let lines = table.delegate().lines();
            table
                .selected_rows(cx)
                .into_iter()
                .filter_map(|ix| lines.get(ix).map(|line| line.number))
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

    fn lead_row(&self, table: &TableState<EventTable>, cx: &App) -> Option<usize> {
        if table.selected_row_count(cx) == 0 {
            return None;
        }
        table.selected_row().or_else(|| table.selected_rows(cx).last().copied())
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
            _ => {}
        }
    }

    fn sync_selection(&mut self, reopen: bool, cx: &mut Context<Self>) {
        let chosen = {
            let table = self.table.read(cx);
            self.lead_row(table, cx).and_then(|ix| table.delegate().line(ix).cloned())
        };
        let Some(line) = chosen else {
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
        if self.pane_open {
            self.close_pane(window, cx);
        } else {
            cx.propagate();
        }
    }

    fn open(&mut self, log: LogName, keep_selection: bool, cx: &mut Context<Self>) {
        self.opened += 1;
        let opened = self.opened;
        let kind =
            self.infos.get(&log).and_then(Loadable::ready).map_or(LogKind::Operational, |info| info.kind);
        self.open_log = Some(log.clone());
        self.open_kind = kind;
        self.reading = Reading::Going;
        self.unreadable = 0;
        self.requested_lead = None;
        self.pending_event = Task::ready(());
        self.lead_read = None;
        self.xml_lines = Rc::default();
        self.copy.cancel();
        if !keep_selection {
            self.pane_open = false;
            self.lead = None;
        }

        let empty = self.empty_state();
        self.table.update(cx, |table, cx| {
            table.delegate_mut().clear(empty);
            if !keep_selection {
                table.clear_selection(cx);
                table.scroll_to_row(0, cx);
            }
            table::refresh(table, cx);
            cx.notify();
        });
        (self.send)(LogRequest::Open { opened, log, kind });
        // By its number, without waiting for its line: that may be beyond the limit of what is read.
        if let Some(lead) = self.lead.as_ref().filter(|_| self.pane_open) {
            self.schedule_event_read(lead.number, cx);
        }
        cx.notify();
    }

    fn read_more(&mut self, cx: &mut Context<Self>) {
        if self.reading != Reading::Paused {
            return;
        }
        self.reading = Reading::Going;
        (self.send)(LogRequest::More);
        cx.notify();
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
                cx.notify();
            }
            LogUpdate::Lines { opened, lines, unreadable, state } => {
                if opened != self.opened {
                    return;
                }
                self.unreadable += unreadable;
                self.reading = state;
                let empty = self.empty_state();
                let had_new = !lines.is_empty();
                self.table.update(cx, |table, cx| {
                    let delegate = table.delegate_mut();
                    let reaches_visible = delegate.lines().len() < delegate.visible_end();
                    delegate.append(lines);
                    delegate.set_empty(empty);
                    // The blocks after the visible lines must not put off their sentences.
                    if had_new && reaches_visible {
                        delegate.schedule_sentences(cx);
                    }
                    table::refresh(table, cx);
                    cx.notify();
                });
                // After F5, re-read the kept lead event once its line returns, or mark it gone at end of log.
                if self.pane_open
                    && let Some(lead) = self.lead.clone()
                {
                    let found = self
                        .table
                        .read(cx)
                        .delegate()
                        .lines()
                        .iter()
                        .position(|line| line.number == lead.number);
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
                    } else if self.reading == Reading::Ended && self.lead_read.is_none() {
                        self.lead_read = Some((lead.number, EventRead::Gone));
                    }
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
        }
    }

    fn rebuild_tree(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).value().to_string();
        let all = logs::tree(&self.logs, self.show_direct);
        self.offered = count_logs(&all);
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
            }
        });
        cx.notify();
    }

    fn open_info(&self) -> Option<&LogInfo> {
        self.open_log.as_ref().and_then(|log| self.infos.get(log)?.ready())
    }

    fn empty_state(&self) -> words::EmptyState {
        let is_on = self.open_info().map(|info| info.is_on);
        words::empty_state(self.open_log.is_some(), &self.reading, is_on, self.unreadable)
    }

    /// Left side of the window status bar while this tab is shown.
    pub fn status(&self, cx: &App) -> Vec<(String, bool)> {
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
        let mut parts = vec![(words::status_events(lines.len(), total, since), false)];
        if self.unreadable > 0 {
            parts.push((words::status_unreadable(self.unreadable), false));
        }
        match &self.reading {
            Reading::Going => parts.push((words::READING.into(), false)),
            Reading::Failed(error) => parts.push((words::status_failed(&error.clone().into()), true)),
            Reading::Paused | Reading::Ended => {}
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
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let infos = self.infos.clone();
        let query = self.filter.read(cx).value();
        let has_tree_rows = self.tree.read(cx).entry(0).is_some();

        // The tree is always drawn, also without lines: it may have the keyboard, and the shortcuts go through it.
        let nothing = match &self.list_error {
            Some(problem) => {
                Some(look::notice("list-error", words::list_failed(problem), true, cx).into_any_element())
            }
            None if has_tree_rows => None,
            None if self.listing => Some(words::READING_LOGS.into_any_element()),
            None if !query.trim().is_empty() => Some(words::NO_MATCHING_LOGS.into_any_element()),
            None => None,
        };
        let nothing = nothing.map(|message| div().p_3().text_sm().text_color(muted).child(message));
        let tree_body = v_flex().flex_1().min_h_0().w_full().children(nothing).child(
            div().id("event-logs-tree").aria_label(words::LOGS_TREE).flex_1().min_h_0().w_full().child(
                tree_view(&self.tree, move |ix, entry, _, _, cx| tree::render_item(ix, entry, &infos, cx)),
            ),
        );

        v_flex()
            .w(TREE_WIDTH)
            .h_full()
            .flex_none()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                div().p_2().border_b_1().border_color(theme.sidebar_border).child(
                    Input::new(&self.filter)
                        .small()
                        .aria_label(words::FIND_LOG)
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small().text_color(muted)),
                ),
            )
            .child(tree_body)
            .child(
                v_flex()
                    .p_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(theme.sidebar_border)
                    .child(
                        Checkbox::new("show-direct-logs")
                            .label(words::ANALYTIC_AND_DEBUG)
                            .checked(self.show_direct)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.show_direct = *checked;
                                this.rebuild_tree(cx);
                            })),
                    )
                    .when(self.show_direct, |this| {
                        this.child(
                            div().debug_selector(|| "direct-order-note".into()).child(
                                Label::new(words::DIRECT_ORDER_NOTE)
                                    .id("direct-order-note")
                                    .text_xs()
                                    .text_color(muted),
                            ),
                        )
                    }),
            )
    }

    fn render_banners(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lines_len = self.table.read(cx).delegate().lines().len();
        let is_on = self.open_info().map(|info| info.is_on);
        let banners = words::banners(
            lines_len > 0,
            lines_len,
            &self.reading,
            is_on,
            self.open_kind.is_direct(),
            self.unreadable,
        );
        let theme = cx.theme();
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
                        .label(words::READ_MORE)
                        .accessibility_label(words::READ_MORE)
                        .on_click(cx.listener(|this, _, _, cx| this.read_more(cx))),
                )
        });
        let has_any = banners.off_with_events.is_some()
            || banners.failed_halfway.is_some()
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let table =
            DataTable::new(&self.table).bordered(false).stripe(true).accessibility_label(words::EVENTS_TABLE);
        let main = if self.pane_open
            && let Some(line) = self.lead.as_ref()
        {
            let pane = event::render_pane(self, line, cx);
            v_resizable("event-logs-split")
                .child(resizable_panel().child(div().size_full().child(table)))
                .child(resizable_panel().size(px(280.)).size_range(px(140.)..px(600.)).child(pane))
                .into_any_element()
        } else {
            div().size_full().child(table).into_any_element()
        };
        h_flex()
            .size_full()
            .items_stretch()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &CloseEvent, window, cx| this.on_close_event(window, cx)))
            .on_action(cx.listener(|this, _: &PreviousEvent, _, cx| this.select_prev(cx)))
            .on_action(cx.listener(|this, _: &NextEvent, _, cx| this.select_next(cx)))
            .on_action(cx.listener(|this, _: &CopyEvents, _, cx| this.start_copy(CopyFormat::Text, cx)))
            .child(self.render_tree_pane(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.render_banners(cx))
                    .child(div().flex_1().min_h_0().w_full().child(main)),
            )
    }
}
