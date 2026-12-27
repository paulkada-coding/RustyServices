//! The "Event logs" tab: tree of logs on the left, events table on the right.

mod table;
mod tree;
pub mod words;

#[cfg(test)]
mod tests;

use crate::look;
use async_channel::Receiver;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::Button,
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    table::{DataTable, TableState},
    tree::{TreeEvent, TreeState, tree as tree_view},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    logs::{self, Log, LogInfo, LogKind, LogName, Node, WINDOWS_FOLDER},
    model::Loadable,
    source::Problem,
    time::LocalTime,
};
use rsvc_engine::{LogRequest, LogUpdate, Reading};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use table::EventTable;

const TREE_WIDTH: Pixels = px(260.);

pub struct EventLogs {
    tree: Entity<TreeState>,
    filter: Entity<InputState>,
    table: Entity<TableState<EventTable>>,
    send: Rc<dyn Fn(LogRequest)>,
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
    _receiver: Task<()>,
    _subscriptions: [Subscription; 3],
}

impl EventLogs {
    pub fn new(
        updates: Receiver<LogUpdate>,
        send: Rc<dyn Fn(LogRequest)>,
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
            TableState::new(EventTable::new(ask), window, cx).col_selectable(false).loop_selection(false)
        });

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
    pub(crate) fn set_show_direct(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_direct = show;
        self.rebuild_tree(cx);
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
        h_flex().size_full().items_stretch().child(self.render_tree_pane(cx)).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(self.render_banners(cx))
                .child(div().flex_1().min_h_0().w_full().child(table)),
        )
    }
}
