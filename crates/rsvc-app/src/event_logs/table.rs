//! The table of events of the chosen log: customizable, movable, resizable columns, sortable headers,
//! collapsible group headings, lazy sentence loading for visible rows, and keyed selection.

use crate::event_logs::{
    EventLogs,
    changes::EmptyOffer,
    columns,
    words::{self, EmptyState},
};
use crate::look;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, SelectionKey, Sizable as _,
    button::Button,
    h_flex,
    menu::{PopupMenu, PopupMenuItem},
    skeleton::Skeleton,
    table::{Column, ColumnSort, TableDelegate, TableState},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    event_view::{
        self, Arranged, ColumnSpec, EventColumn, EventSort, GroupHeading, MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH,
        ViewRow,
    },
    logs::{EventLine, Level, Sentence},
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// Maximum number of formatted sentences kept in memory at once.
const MAX_SENTENCES: usize = 2_000;
/// Wait after scrolling stops before asking for sentences of visible rows.
const SENTENCE_DELAY: Duration = Duration::from_millis(80);

/// Preserves user-resized column widths across refreshes when the column list has not changed.
pub fn refresh(table: &mut TableState<EventTable>, cx: &mut Context<TableState<EventTable>>) {
    sync_widths(table);
    table.refresh(cx);
}

/// Refreshes the table after columns were toggled, reordered, loaded or restored to defaults.
pub fn refresh_columns(table: &mut TableState<EventTable>, cx: &mut Context<TableState<EventTable>>) {
    table.delegate_mut().sync_shown_columns();
    table.refresh(cx);
}

/// Copies the widget's live column widths into the delegate when the column list still matches.
pub fn sync_widths(table: &mut TableState<EventTable>) {
    let matches = table.delegate().shown_columns.len() == table.delegate().columns.len()
        && table
            .delegate()
            .shown_columns
            .iter()
            .zip(&table.delegate().columns)
            .all(|(shown, spec)| *shown == spec.column);
    if !matches {
        return;
    }
    let count = table.delegate().columns.len();
    for col_ix in 0..count {
        if let Some(width) = table.col_width(col_ix) {
            table.delegate_mut().columns[col_ix].width = f32::from(width);
        }
    }
}

pub struct EventTable {
    lines: Arc<Vec<EventLine>>,
    /// The order and the groups of all the lines. `None` when there are none: that of `lines`.
    base: Option<Arranged>,
    /// The events that have the text searched. `None`: nothing is searched, and all are shown.
    found: Option<HashSet<u64>>,
    /// What is shown of them: `None` when there is no order, group or search, and rows are `lines` directly.
    arranged: Option<Arranged>,
    rows: Vec<ViewRow>,
    /// Pre-built keys for headings so `row_key` is O(1) and allocation-free.
    heading_keys: Vec<SharedString>,
    /// Row indices of headings in `rows`, for O(headings) selected-event counting.
    heading_rows: Vec<usize>,
    closed_groups: HashSet<Arc<str>>,
    columns: Vec<ColumnSpec>,
    shown_columns: Vec<EventColumn>,
    sort: Option<EventSort>,
    /// Event record number -> (visible row index or `usize::MAX`, formatted sentence).
    sentences: HashMap<u64, (usize, Sentence)>,
    visible: Range<usize>,
    empty: EmptyState,
    offer: Option<EmptyOffer>,
    ask: Rc<dyn Fn(Vec<u64>)>,
    view: WeakEntity<EventLogs>,
    last_asked: Vec<u64>,
    sentence_delay: Duration,
    pending_ask: Task<()>,
}

impl EventTable {
    pub fn new(ask: Rc<dyn Fn(Vec<u64>)>, view: WeakEntity<EventLogs>) -> Self {
        let columns = event_view::default_columns();
        let shown_columns = columns.iter().map(|spec| spec.column).collect();
        Self {
            lines: Arc::new(Vec::new()),
            base: None,
            found: None,
            arranged: None,
            rows: Vec::new(),
            heading_keys: Vec::new(),
            heading_rows: Vec::new(),
            closed_groups: HashSet::new(),
            columns,
            shown_columns,
            sort: None,
            sentences: HashMap::new(),
            visible: 0..0,
            empty: EmptyState::NoLog,
            offer: None,
            ask,
            view,
            last_asked: Vec::new(),
            sentence_delay: SENTENCE_DELAY,
            pending_ask: Task::ready(()),
        }
    }

    pub fn lines(&self) -> &[EventLine] {
        &self.lines
    }

    pub fn shared_lines(&self) -> Arc<Vec<EventLine>> {
        self.lines.clone()
    }

    pub fn row_count(&self) -> usize {
        match &self.arranged {
            Some(_) => self.rows.len(),
            None => self.lines.len(),
        }
    }

    pub fn view_row(&self, row_ix: usize) -> Option<ViewRow> {
        match &self.arranged {
            Some(_) => self.rows.get(row_ix).copied(),
            None => (row_ix < self.lines.len()).then_some(ViewRow::Event(row_ix as u32)),
        }
    }

    /// Event at `row_ix`, or `None` if `row_ix` is a group heading or out of range.
    pub fn event_at(&self, row_ix: usize) -> Option<&EventLine> {
        match self.view_row(row_ix)? {
            ViewRow::Event(ix) => self.lines.get(ix as usize),
            ViewRow::Heading(_) => None,
        }
    }

    pub fn heading_at(&self, row_ix: usize) -> Option<&GroupHeading> {
        match self.view_row(row_ix)? {
            ViewRow::Heading(ix) => self.arranged.as_ref()?.headings.get(ix as usize),
            ViewRow::Event(_) => None,
        }
    }

    pub fn headings(&self) -> &[GroupHeading] {
        self.arranged.as_ref().map_or(&[], |arranged| &arranged.headings)
    }

    pub fn is_group_open(&self, key: &Arc<str>) -> bool {
        !self.closed_groups.contains(key)
    }

    pub fn columns(&self) -> &[ColumnSpec] {
        &self.columns
    }

    pub fn columns_mut(&mut self) -> &mut Vec<ColumnSpec> {
        &mut self.columns
    }

    pub fn set_columns(&mut self, columns: Vec<ColumnSpec>) {
        self.columns = columns;
    }

    pub fn sync_shown_columns(&mut self) {
        self.shown_columns = self.columns.iter().map(|spec| spec.column).collect();
    }

    pub fn apply_widths(&mut self, widths: &[Pixels]) {
        for (spec, &width) in self.columns.iter_mut().zip(widths) {
            spec.width = f32::from(width).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        }
    }

    pub fn set_sort(&mut self, sort: Option<EventSort>) {
        self.sort = sort;
    }

    pub fn set_empty(&mut self, empty: EmptyState) {
        self.empty = empty;
    }

    pub fn set_offer(&mut self, offer: Option<EmptyOffer>) {
        self.offer = offer;
    }

    #[cfg(test)]
    pub fn empty(&self) -> &EmptyState {
        &self.empty
    }

    #[cfg(test)]
    pub fn set_sentence_delay(&mut self, delay: Duration) {
        self.sentence_delay = delay;
    }

    pub fn clear(&mut self, empty: EmptyState) {
        self.lines = Arc::new(Vec::new());
        self.found = None;
        self.clear_view();
        self.sentences.clear();
        self.last_asked.clear();
        self.pending_ask = Task::ready(());
        self.empty = empty;
    }

    pub fn clear_view(&mut self) {
        self.base = None;
        self.show();
    }

    pub fn clear_closed_groups(&mut self) {
        self.closed_groups.clear();
    }

    /// Appends a block of lines without copying previous blocks while `lines` is uniquely owned.
    pub fn append(&mut self, mut lines: Vec<EventLine>) {
        Arc::make_mut(&mut self.lines).append(&mut lines);
    }

    pub fn set_arranged(&mut self, arranged: Arranged) {
        self.base = Some(arranged);
        self.show();
    }

    /// Leaves only these events, `None` for all.
    pub fn set_found(&mut self, found: Option<HashSet<u64>>) {
        self.found = found;
        self.show();
    }

    pub fn is_searched(&self) -> bool {
        self.found.is_some()
    }

    /// Puts together the order, the groups and the search.
    fn show(&mut self) {
        self.arranged = match &self.found {
            None => self.base.clone(),
            Some(found) => {
                let has =
                    |ix: u32| self.lines.get(ix as usize).is_some_and(|line| found.contains(&line.number));
                Some(match &self.base {
                    Some(base) => base.keeping(has),
                    None => Arranged {
                        order: (0..self.lines.len() as u32).filter(|ix| has(*ix)).collect(),
                        headings: Vec::new(),
                    },
                })
            }
        };
        self.heading_keys = self
            .arranged
            .iter()
            .flat_map(|arranged| &arranged.headings)
            .map(|h| SharedString::from(format!("g:{}", h.key)))
            .collect();
        self.rows.clear();
        self.heading_rows.clear();
        self.rebuild_rows();
        self.last_asked.clear();
    }

    fn rebuild_rows(&mut self) {
        let Some(arranged) = &self.arranged else {
            self.rows.clear();
            self.heading_rows.clear();
            return;
        };
        self.rows = arranged.rows(&self.closed_groups);
        self.heading_rows.clear();
        if !arranged.headings.is_empty() {
            for (row_ix, row) in self.rows.iter().enumerate() {
                if matches!(row, ViewRow::Heading(_)) {
                    self.heading_rows.push(row_ix);
                }
            }
        }
        self.last_asked.clear();
    }

    pub fn toggle_group(&mut self, key: &Arc<str>) -> bool {
        let open = !self.closed_groups.contains(key);
        self.set_group_open(key, !open)
    }

    pub fn set_group_open(&mut self, key: &Arc<str>, open: bool) -> bool {
        let changed =
            if open { self.closed_groups.remove(key) } else { self.closed_groups.insert(key.clone()) };
        if changed {
            self.rebuild_rows();
        }
        changed
    }

    pub fn expand_all_groups(&mut self) -> bool {
        if self.closed_groups.is_empty() {
            return false;
        }
        self.closed_groups.clear();
        self.rebuild_rows();
        true
    }

    pub fn collapse_all_groups(&mut self) -> bool {
        let Some(arranged) = &self.arranged else {
            return false;
        };
        if arranged.headings.is_empty() {
            return false;
        }
        let before = self.closed_groups.len();
        for heading in &arranged.headings {
            self.closed_groups.insert(heading.key.clone());
        }
        let changed = self.closed_groups.len() != before;
        if changed {
            self.rebuild_rows();
        }
        changed
    }

    /// The order of every event, also of those in closed groups and of those the search leaves out. `None`: that
    /// of the lines.
    pub fn order(&self) -> Option<Vec<u32>> {
        self.base.as_ref().map(|arranged| arranged.order.clone())
    }

    pub fn parent_heading_of(&self, row_ix: usize) -> Option<usize> {
        let end = row_ix.min(self.row_count());
        (0..end).rev().find(|&ix| self.heading_at(ix).is_some())
    }

    pub fn prev_event_row(&self, row_ix: usize) -> Option<usize> {
        let end = row_ix.min(self.row_count());
        (0..end).rev().find(|&ix| self.event_at(ix).is_some())
    }

    pub fn next_event_row(&self, row_ix: usize) -> Option<usize> {
        let start = row_ix.saturating_add(1);
        let count = self.row_count();
        (start..count).find(|&ix| self.event_at(ix).is_some())
    }

    pub fn row_of_event(&self, number: u64) -> Option<usize> {
        (0..self.row_count()).find(|&ix| self.event_at(ix).is_some_and(|line| line.number == number))
    }

    /// True if `number` exists in the log but is currently hidden inside a closed group.
    pub fn is_event_hidden(&self, number: u64) -> bool {
        (self.found.is_some() || (!self.closed_groups.is_empty() && !self.headings().is_empty()))
            && self.row_of_event(number).is_none()
            && self.lines.iter().any(|line| line.number == number)
    }

    /// Count of selected event rows, excluding group headings in O(headings).
    pub fn selected_event_count(&self, table: &TableState<Self>, cx: &App) -> usize {
        let total = table.selected_row_count(cx);
        if total == 0 || self.heading_rows.is_empty() {
            return total;
        }
        let headings = self.heading_rows.iter().filter(|&&row_ix| table.is_row_selected(row_ix, cx)).count();
        total.saturating_sub(headings)
    }

    pub fn add_sentences(&mut self, sentences: Vec<(u64, Sentence)>) {
        let end = self.visible.end.min(self.row_count());
        let start = self.visible.start.min(end);
        for (number, sentence) in sentences {
            let row_ix = (start..end)
                .find(|&ix| self.event_at(ix).is_some_and(|line| line.number == number))
                .unwrap_or(usize::MAX);
            self.sentences.insert(number, (row_ix, sentence));
        }
        evict_far(&mut self.sentences, self.visible.clone(), MAX_SENTENCES);
    }

    pub fn visible_end(&self) -> usize {
        self.visible.end
    }

    /// Numbers of the currently visible event rows that do not yet have a sentence in memory.
    pub fn missing_visible(&self) -> Vec<u64> {
        let end = self.visible.end.min(self.row_count());
        let start = self.visible.start.min(end);
        (start..end)
            .filter_map(|row_ix| self.event_at(row_ix).map(|line| line.number))
            .filter(|number| !self.sentences.contains_key(number))
            .collect()
    }

    pub fn schedule_sentences(&mut self, cx: &mut Context<TableState<Self>>) {
        let delay = self.sentence_delay;
        self.pending_ask = cx.spawn(async move |table, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let _ = table.update(cx, |table, _| table.delegate_mut().ask_missing());
        });
    }

    fn ask_missing(&mut self) {
        let missing = self.missing_visible();
        if !missing.is_empty() && missing != self.last_asked {
            self.last_asked = missing.clone();
            (self.ask)(missing);
        }
    }

    fn sentence_of(&self, number: u64) -> Option<&Sentence> {
        self.sentences.get(&number).map(|(_, sentence)| sentence)
    }
}

/// Drops sentences farthest from `visible` so at most `limit` remain in memory.
fn evict_far(sentences: &mut HashMap<u64, (usize, Sentence)>, visible: Range<usize>, limit: usize) {
    if sentences.len() <= limit {
        return;
    }
    let center = visible.start.saturating_add(visible.end) / 2;
    let mut ranked: Vec<(u64, usize)> =
        sentences.iter().map(|(&number, &(row_ix, _))| (number, row_ix.abs_diff(center))).collect();
    ranked.sort_unstable_by_key(|&(_, distance)| distance);
    for (number, _) in &ranked[limit..] {
        sentences.remove(number);
    }
}

pub(crate) fn level_color(level: Level, cx: &App) -> Hsla {
    let theme = cx.theme();
    match level {
        Level::Critical | Level::Error | Level::AuditFailure => theme.danger,
        Level::Warning => theme.warning,
        Level::AuditSuccess => theme.success,
        Level::Information | Level::Verbose | Level::Other(_) => theme.muted_foreground,
    }
}

impl TableDelegate for EventTable {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.row_count()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let spec = self.columns[ix];
        let mut column = Column::new(spec.column.key(), spec.column.label())
            .min_width(px(MIN_COLUMN_WIDTH))
            .max_width(px(MAX_COLUMN_WIDTH))
            .width(px(spec.width))
            .movable(true);
        if spec.column.can_sort() {
            column = match self.sort {
                Some(sort) if sort.column == spec.column && !sort.descending => column.ascending(),
                Some(sort) if sort.column == spec.column && sort.descending => column.descending(),
                _ => column.sortable(),
            };
        }
        if spec.column.is_numeric() {
            column = column.text_right();
        }
        column
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        _: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let Some(column) = self.columns.get(col_ix).map(|spec| spec.column) else {
            return;
        };
        if !column.can_sort() {
            return;
        }
        let view = self.view.clone();
        cx.defer(move |cx| {
            view.update(cx, |this, cx| this.toggle_sort(column, cx)).ok();
        });
    }

    fn move_column(
        &mut self,
        col_ix: usize,
        to_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        if event_view::move_column(&mut self.columns, col_ix, to_ix) {
            self.sync_shown_columns();
        }
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(spec) = self.columns.get(col_ix).copied() else {
            return div().id(("event-col-head", col_ix));
        };
        div()
            .id(("event-col-head", col_ix))
            .debug_selector(move || format!("event-col-{col_ix}"))
            .flex_1()
            .min_w_0()
            .truncate()
            .when(spec.column.is_numeric(), |title| title.text_right())
            .child(spec.column.label())
            .when(spec.column.can_sort(), |title| {
                title.on_click(cx.listener(move |table, _, window, cx| {
                    table.delegate_mut().perform_sort(col_ix, ColumnSort::Default, window, cx);
                }))
            })
    }

    fn visible_rows_changed(
        &mut self,
        visible: Range<usize>,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.last_asked.clear();
        if !self.missing_visible().is_empty() {
            self.schedule_sentences(cx);
        }
    }

    /// Selection follows events by record number (`u64`) and headings by string key, so they never collide.
    fn row_key(&self, row_ix: usize, _: &App) -> Option<SelectionKey> {
        match self.view_row(row_ix)? {
            ViewRow::Event(ix) => Some(self.lines.get(ix as usize)?.number.into()),
            ViewRow::Heading(ix) => Some(self.heading_keys.get(ix as usize)?.clone().into()),
        }
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let row = div()
            .id(("event-row", row_ix))
            .debug_selector(move || format!("event-row-{row_ix}"))
            .relative()
            .child(look::row_mark(row_ix, cx));
        let Some(heading) = self.heading_at(row_ix) else {
            return row;
        };
        let key = heading.key.clone();
        let chevron = if self.is_group_open(&key) { IconName::ChevronDown } else { IconName::ChevronRight };
        let muted = cx.theme().muted_foreground;
        // Over the whole row: inside the first column, which can be narrow, the name would be cut.
        let title = h_flex()
            .absolute()
            .inset_0()
            .px_2()
            .gap_1()
            .child(Icon::new(chevron).xsmall().flex_none().text_color(muted))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(heading.label.clone())),
            )
            .child(div().flex_none().ml_1().text_color(muted).child(words::number(u64::from(heading.count))));
        row.child(title).on_click(cx.listener(move |table, _, _, cx| {
            if table.delegate_mut().toggle_group(&key) {
                refresh(table, cx);
                if !table.delegate().missing_visible().is_empty() {
                    table.delegate_mut().schedule_sentences(cx);
                }
                cx.notify();
            }
        }))
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        mut menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        if let Some(heading) = self.heading_at(row_ix) {
            let key = heading.key.clone();
            let open = self.is_group_open(&key);
            let (label, icon) = if open {
                (words::COLLAPSE, IconName::ChevronRight)
            } else {
                (words::EXPAND, IconName::ChevronDown)
            };
            let table = cx.weak_entity();
            menu = menu.item(PopupMenuItem::new(label).icon(icon).on_click(move |_, _, cx| {
                table
                    .update(cx, |table, cx| {
                        if table.delegate_mut().toggle_group(&key) {
                            refresh(table, cx);
                            if !table.delegate().missing_visible().is_empty() {
                                table.delegate_mut().schedule_sentences(cx);
                            }
                            cx.notify();
                        }
                    })
                    .ok();
            }));
            let expand_view = self.view.clone();
            let collapse_view = self.view.clone();
            menu = menu
                .item(PopupMenuItem::new(words::EXPAND_ALL).on_click(move |_, _, cx| {
                    expand_view.update(cx, |this, cx| this.expand_all_groups(cx)).ok();
                }))
                .item(PopupMenuItem::new(words::COLLAPSE_ALL).on_click(move |_, _, cx| {
                    collapse_view.update(cx, |this, cx| this.collapse_all_groups(cx)).ok();
                }))
                .separator();
        }
        let visible = self.columns.clone();
        let view = self.view.clone();
        let sort = self.sort;
        let columns_menu = PopupMenu::build(window, cx, move |sub, window, cx| {
            columns::fill_columns_menu(sub, &visible, sort, view, window, cx)
        });
        menu.item(PopupMenuItem::submenu(words::COLUMNS, columns_menu))
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        if let Some(heading) = self.heading_at(row_ix) {
            if col_ix != 0 {
                return None;
            }
            let open = self.is_group_open(&heading.key);
            return Some(words::group_heading_a11y(&heading.label, heading.count, open).into());
        }
        let line = self.event_at(row_ix)?;
        let col = self.columns.get(col_ix)?.column;
        Some(match col {
            EventColumn::Sentence => words::sentence(self.sentence_of(line.number)).to_owned().into(),
            _ => event_view::value(line, col).into_owned().into(),
        })
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let theme = cx.theme();
        // There are events, but the search leaves none.
        if self.found.is_some() && !self.lines.is_empty() {
            return v_flex().size_full().items_center().justify_center().child(
                div()
                    .debug_selector(|| "events-empty".into())
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(words::NO_MATCHING_EVENTS),
            );
        }
        let (icon, color) = match &self.empty {
            EmptyState::Denied => (Some(Icon::new(crate::icons::LOCK)), theme.muted_foreground),
            EmptyState::Failed(_) => (Some(Icon::new(IconName::TriangleAlert)), theme.danger),
            _ => (None, theme.muted_foreground),
        };
        let clear = self.empty.is_for_the_filter().then(|| {
            let view = self.view.clone();
            Button::new("empty-clear-filter")
                .debug_selector(|| "empty-clear-filter".into())
                .outline()
                .small()
                .label(words::CLEAR_FILTER)
                .accessibility_label(words::CLEAR_FILTER)
                .on_click(move |_, window, cx| {
                    view.update(cx, |this, cx| this.clear_filter(window, cx)).ok();
                })
        });
        let offer = self.offer.clone().map(|offer| {
            let (view, label, is_possible) = (self.view.clone(), offer.label, offer.is_possible);
            let note = offer.note.clone();
            let button = Button::new("empty-offer")
                .debug_selector(|| "empty-offer".into())
                .outline()
                .small()
                .label(label)
                .accessibility_label(label)
                .disabled(!is_possible)
                .on_click(move |_, _, cx| {
                    view.update(cx, |this, cx| this.accept(&offer, cx)).ok();
                });
            let note = note.map(|note| {
                let note = div().max_w(px(460.)).text_center().text_xs().child(note);
                note.debug_selector(|| "empty-offer-note".into()).text_color(theme.muted_foreground)
            });
            v_flex().items_center().gap_2().child(button).children(note)
        });
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .px_6()
            .children(icon.map(|icon| icon.size_6().text_color(color)))
            .child(
                div()
                    .debug_selector(|| "events-empty".into())
                    .text_sm()
                    .text_color(color)
                    .child(self.empty.message().to_owned()),
            )
            .children(clear)
            .children(offer)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(line) = self.event_at(row_ix) else {
            return div().into_any_element();
        };
        let Some(col) = self.columns.get(col_ix).map(|spec| spec.column) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let indent = col_ix == 0 && !self.headings().is_empty();
        match col {
            EventColumn::Level => h_flex()
                .gap_2()
                .when(indent, |el| el.pl(px(16.)))
                .child(
                    div()
                        .w(px(14.))
                        .text_color(level_color(line.level, cx))
                        .child(look::level_mark(line.level)),
                )
                .child(div().truncate().child(SharedString::from(line.level.label().into_owned())))
                .into_any_element(),
            EventColumn::Sentence => {
                let sentence = self.sentence_of(line.number);
                if sentence.is_none() {
                    // Not all of the same length, as sentences are.
                    let width = px([260., 190., 320.][row_ix % 3]);
                    return div()
                        .when(indent, |el| el.pl(px(16.)))
                        .child(Skeleton::new().w(width).h(px(10.)))
                        .into_any_element();
                }
                let is_muted = !matches!(sentence, Some(Sentence::Text(_)));
                let text = words::sentence(sentence).to_owned();
                div()
                    .truncate()
                    .when(indent, |el| el.pl(px(16.)))
                    .when(is_muted, |cell| cell.text_color(theme.muted_foreground))
                    .child(text)
                    .into_any_element()
            }
            other if other.is_numeric() => div()
                .w_full()
                .text_right()
                .truncate()
                .when(indent, |el| el.pl(px(16.)))
                .child(event_view::value(line, other).into_owned())
                .into_any_element(),
            other => div()
                .truncate()
                .when(indent, |el| el.pl(px(16.)))
                .child(event_view::value(line, other).into_owned())
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`.
    use super::{MAX_SENTENCES, Sentence, evict_far};
    use std::collections::HashMap;

    #[test]
    fn evict_far_keeps_closest_to_visible() {
        let mut cache: HashMap<u64, (usize, Sentence)> =
            (0..2_500usize).map(|ix| (ix as u64, (ix, Sentence::Text(format!("s{ix}").into())))).collect();
        evict_far(&mut cache, 1_200..1_240, MAX_SENTENCES);
        assert_eq!(cache.len(), MAX_SENTENCES);
        assert!(cache.contains_key(&1_220));
        assert!(!cache.contains_key(&0));
        assert!(!cache.contains_key(&2_499));
    }
}
