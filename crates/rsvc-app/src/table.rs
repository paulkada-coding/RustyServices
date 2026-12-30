//! The list: tells the table widget what to draw for each cell.

use crate::{heat, icons, look, text};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, SelectionKey, Sizable as _, h_flex,
    menu::{PopupMenu, PopupMenuItem},
    table::{Column, ColumnSort, TableDelegate, TableState},
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    model::{Loadable, Snapshot},
    outline::{Branch, Layout, Line, Outline, View},
    row::{EntryId, EntryKind, EntryState, Row, Rows},
    view::{Counts, Lines, Query, Sort, SortKey, arrange, arrange_in_place},
};
use rsvc_engine::Request;
use std::{ops::Range, rc::Rc};

const COLUMNS: usize = 5;

/// In the order of [`EntryKind::ALL`]: each kind has the columns that make sense for it.
const TABS: [[(SortKey, &str, f32); COLUMNS]; EntryKind::COUNT] = [
    [
        (SortKey::Name, text::COLUMN_NAME, 340.),
        (SortKey::State, text::COLUMN_STATE, 115.),
        (SortKey::Starts, text::COLUMN_STARTS, 185.),
        (SortKey::Memory, text::COLUMN_MEMORY, 85.),
        (SortKey::Cpu, text::COLUMN_CPU, 65.),
    ],
    [
        (SortKey::Name, text::COLUMN_NAME, 300.),
        (SortKey::State, text::COLUMN_STATE, 105.),
        (SortKey::Starts, text::COLUMN_STARTS, 185.),
        (SortKey::LastRun, text::COLUMN_LAST_RUN, 130.),
        (SortKey::NextRun, text::COLUMN_NEXT_RUN, 130.),
    ],
    [
        (SortKey::Name, text::COLUMN_NAME, 300.),
        (SortKey::State, text::COLUMN_STATE, 115.),
        (SortKey::Starts, text::COLUMN_STARTS, 105.),
        (SortKey::Who, text::COLUMN_WHO, 90.),
        (SortKey::MadeBy, text::COLUMN_MADE_BY, 240.),
    ],
];

/// The column of the names gets narrower down to this, to leave the others in sight.
const NAME_LEAST: Pixels = px(200.);

/// How much further in the lines are for each level; also the room of the arrow that opens and closes.
const LEVEL: f32 = 20.;

/// As that of the table, for the cells that have it inside.
const CELL_MARGIN: Pixels = px(8.);

/// To be called after every change of the list, instead of the function of the widget: that one asks for the columns again,
/// and would put them back to their first width, even while the user is dragging one.
pub fn refresh(table: &mut TableState<EntryList>, cx: &mut Context<TableState<EntryList>>) {
    // Until the next line but one the widget has the columns of the tab it was showing.
    let shown = table.delegate().shown_tab;
    let mut now = table.delegate().given;
    for (column, width) in now.iter_mut().enumerate() {
        *width = table.col_width(column).unwrap_or(*width);
    }
    let list = table.delegate_mut();
    if now != list.given {
        list.widths[shown] = now;
        list.by_user[shown] = true;
    }
    list.shown_tab = list.tab();
    list.given = list.fitted(list.shown_tab);
    table.refresh(cx);
}

pub struct EntryList {
    rows: Rows,
    lines: Lines,
    /// What is really shown: `lines` with their headings and folders, without what is closed.
    outline: Outline,
    layout: Layout,
    counts: Counts,
    query: Query,
    /// One for each tab, like the widths.
    sorts: [Sort; EntryKind::COUNT],
    /// The pointer is over the list: no line may move under it.
    pointed: bool,
    /// Some names are still missing.
    incomplete: bool,
    /// The tabs whose names are still on their way.
    loading: [bool; EntryKind::COUNT],
    /// Who made each entry has been read once: until then those of Windows are among the others.
    sorted_out: bool,
    /// Names, or who made each entry, are still on their way: entries would move between the sections.
    settling: bool,
    visible: Range<usize>,
    /// As they are with enough room, or as the user has made them.
    widths: [[Pixels; COLUMNS]; EntryKind::COUNT],
    /// The user has changed the widths of the tab: from then on they are left alone.
    by_user: [bool; EntryKind::COUNT],
    /// What the widget was given, to know what the user has changed.
    given: [Pixels; COLUMNS],
    /// The width of the part of the list that can be seen. `None`: not drawn yet.
    room: Option<Pixels>,
    /// The tab whose columns the widget has.
    shown_tab: usize,
    send: Rc<dyn Fn(Request)>,
    /// For the right mouse button. The window gives it, because it knows what can be done with each entry.
    pub menu: Option<EntryMenu>,
}

pub type EntryMenu = Rc<dyn Fn(&EntryId, PopupMenu, &App) -> PopupMenu>;

impl EntryList {
    pub fn new(send: Rc<dyn Fn(Request)>) -> Self {
        Self {
            rows: Rows::default(),
            lines: Lines::default(),
            outline: Outline::default(),
            layout: Layout::default(),
            counts: Counts::default(),
            query: Query::default(),
            sorts: Default::default(),
            pointed: false,
            incomplete: true,
            loading: [true; EntryKind::COUNT],
            sorted_out: false,
            settling: true,
            visible: 0..0,
            widths: TABS.map(|columns| columns.map(|(_, _, width)| px(width))),
            by_user: [false; EntryKind::COUNT],
            given: TABS[0].map(|(_, _, width)| px(width)),
            room: None,
            shown_tab: 0,
            send,
            menu: None,
        }
    }

    /// Whether the widths change with it: then the table has to be refreshed.
    pub fn set_room(&mut self, room: Pixels) -> bool {
        self.room = Some(room);
        self.fitted(self.shown_tab) != self.given
    }

    /// The names give up their room, so that the details do not cover the last columns.
    fn fitted(&self, tab: usize) -> [Pixels; COLUMNS] {
        let mut widths = self.widths[tab];
        if let Some(room) = self.room.filter(|_| !self.by_user[tab]) {
            let others = widths[1..].iter().fold(px(0.), |sum, width| sum + *width);
            widths[0] = widths[0].min((room - others).max(NAME_LEAST));
        }
        widths
    }

    pub fn update(&mut self, snapshot: &Snapshot) {
        let shown: Vec<u64> = self.lines.order.iter().map(|&ix| self.rows.list()[ix].key).collect();
        self.rows.update(snapshot);
        let progress = [&snapshot.services_progress, &snapshot.tasks_progress, &snapshot.startup_progress];
        self.incomplete = progress.iter().any(|progress| !progress.listed);
        // A list that failed is not on its way: the status bar says why.
        self.loading = progress.map(|progress| !progress.listed && progress.problem.is_none());
        self.counts = Counts::new(self.rows.list(), &self.query);
        let origins = &snapshot.origins_progress;
        // A list that failed and a check that is stuck may never end: what there is, is shown.
        self.settling = self.loading.contains(&true) || (origins.reading && !origins.stalled);
        let sorted_out = !self.incomplete && !snapshot.origins_progress.reading;
        // Only once, and even under the pointer: the window often opens there, and the sections would stay wrong.
        let first_time = sorted_out && !self.sorted_out;
        self.sorted_out |= sorted_out;
        if self.pointed && !first_time {
            self.lines = arrange_in_place(self.rows.list(), &self.query, self.sort(), &shown);
            self.update_outline(true);
        } else {
            self.arrange();
        }
    }

    fn tab(&self) -> usize {
        self.query.kind as usize
    }

    fn sort(&self) -> Sort {
        self.sorts[self.tab()]
    }

    fn key(&self, column: usize) -> SortKey {
        TABS[self.tab()][column].0
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    pub fn change_query(&mut self, change: impl FnOnce(&mut Query)) {
        change(&mut self.query);
        self.layout.all_open = self.query.is_search();
        self.counts = Counts::new(self.rows.list(), &self.query);
        self.arrange();
    }

    pub fn set_pointed(&mut self, pointed: bool) {
        self.pointed = pointed;
        if !pointed {
            self.arrange();
        }
    }

    pub fn counts(&self) -> &Counts {
        &self.counts
    }

    pub fn lines(&self) -> &Lines {
        &self.lines
    }

    /// `None` if the line is a heading or a folder, which are not entries.
    pub fn row(&self, line: usize) -> Option<&Row> {
        Some(&self.rows.list()[self.outline.lines.get(line)?.entry?])
    }

    /// Where an entry is now, if it can be seen.
    pub fn line_of(&self, id: &EntryId) -> Option<usize> {
        (0..self.outline.lines.len()).find(|&line| self.row(line).is_some_and(|row| row.id == *id))
    }

    pub fn first_entry(&self) -> Option<usize> {
        self.outline.lines.iter().position(|line| line.entry.is_some())
    }

    pub fn view(&self) -> View {
        self.layout.view
    }

    pub fn set_view(&mut self, view: View) {
        self.layout.view = view;
        self.arrange();
    }

    /// Where the selection goes with Right, if it has to move: a closed line opens instead.
    pub fn go_in(&mut self, line: usize) -> Option<usize> {
        let (branch, open) = self.branch(line)?;
        if open {
            return Some(line + 1);
        }
        self.set_open(&branch, true);
        None
    }

    /// Where the selection goes with Left, if it has to move: an open line closes instead.
    pub fn go_out(&mut self, line: usize) -> Option<usize> {
        match self.branch(line) {
            Some((branch, true)) if !self.layout.all_open => {
                self.set_open(&branch, false);
                None
            }
            _ => self.outline.parent(line),
        }
    }

    pub fn toggle(&mut self, branch: &Branch) {
        self.set_open(branch, self.layout.closed.contains(branch));
    }

    /// What closes with this line, and whether it is open.
    pub fn branch(&self, line: usize) -> Option<(Branch, bool)> {
        let line = self.outline.lines.get(line)?;
        Some((line.branch.clone()?, line.open))
    }

    /// During a search everything is open, and stays so.
    fn set_open(&mut self, branch: &Branch, open: bool) {
        if self.layout.all_open {
            return;
        }
        if open {
            self.layout.closed.remove(branch);
        } else {
            self.layout.closed.insert(branch.clone());
        }
        self.update_outline(true);
    }

    pub fn find(&self, id: &EntryId) -> Option<&Row> {
        self.rows.list().iter().find(|row| row.id == *id)
    }

    fn arrange(&mut self) {
        self.lines = arrange(self.rows.list(), &self.query, self.sort());
        self.update_outline(false);
    }

    /// `in_place`: the entries already shown stay in their section and under their parent.
    fn update_outline(&mut self, in_place: bool) {
        let before = in_place.then_some(&self.outline);
        self.outline = Outline::new(self.rows.list(), &self.lines.order, self.sort(), &self.layout, before);
        self.tell_visible();
    }

    /// The engine reads first what the user is looking at.
    fn tell_visible(&self) {
        let entries = self.visible.clone().filter_map(|line| Some(self.row(line)?.id.clone()));
        (self.send)(Request::Show(entries.collect()));
    }

    fn cell(&self, row: &Row, column: usize) -> SharedString {
        match self.key(column) {
            SortKey::Name => row.name.clone().into(),
            SortKey::State => text::loadable(&row.state, |state| state.label().into()).into(),
            SortKey::Starts => match &row.starts {
                Loadable::Ready(starts) => starts.clone().into(),
                starts => text::loadable(starts, |starts| starts.to_string()).into(),
            },
            SortKey::Memory => text::load(&row.load, |load| text::memory(load.memory)).into(),
            SortKey::Cpu => text::load(&row.load, |load| text::cpu(load.cpu)).into(),
            SortKey::LastRun => {
                text::loadable(&row.last_run, |time| text::time_or(*time, text::NEVER)).into()
            }
            SortKey::NextRun => {
                text::loadable(&row.next_run, |time| text::time_or(*time, text::NOTHING)).into()
            }
            SortKey::Who => row.who.unwrap_or(text::NOTHING).into(),
            SortKey::MadeBy => match &row.made_by {
                Loadable::Ready(name) => name.clone().into(),
                name => text::loadable(name, |name| name.to_string()).into(),
            },
        }
    }
}

/// Moves the text in by its level, with an arrow if there is something under it. `leaf_gap`: without an arrow, its place
/// stays empty.
fn indent(line: &Line, leaf_gap: bool) -> Div {
    let icon = if line.open { IconName::ChevronDown } else { IconName::ChevronRight };
    let arrow = div().w(px(LEVEL)).h_full().flex().flex_none().items_center();
    h_flex()
        .size_full()
        .pl(px(line.depth as f32 * LEVEL))
        .when(line.branch.is_some(), |this| this.child(arrow.child(Icon::new(icon).xsmall())))
        .when(line.branch.is_none() && leaf_gap, |this| this.child(div().w(px(LEVEL)).flex_none()))
}

fn is_number(key: SortKey) -> bool {
    matches!(key, SortKey::Memory | SortKey::Cpu)
}

fn toggle(table: &mut TableState<EntryList>, branch: &Branch, cx: &mut Context<TableState<EntryList>>) {
    table.delegate_mut().toggle(branch);
    // The selection has to find its entry again.
    refresh(table, cx);
    cx.notify();
}

fn render_heading(line: &Line, column: usize, cx: &App) -> AnyElement {
    let Some(branch) = line.branch.as_ref().filter(|_| column == 0) else {
        return div().into_any_element();
    };
    let muted = cx.theme().muted_foreground;
    let is_folder = matches!(branch, Branch::Folder(_));
    let icon = match branch {
        Branch::Section(section) => Icon::new(icons::section(*section)),
        _ => Icon::new(IconName::Folder),
    };
    indent(line, false)
        .child(icon.small().flex_none().mr_2().text_color(muted))
        .child(
            div()
                .truncate()
                .when(!is_folder, |this| this.font_weight(FontWeight::SEMIBOLD))
                .child(SharedString::from(text::branch(branch).to_owned())),
        )
        .child(div().flex_none().ml_1().text_color(muted).child(line.count.to_string()))
        .into_any_element()
}

/// The same column again reverses the order. Numbers start from the largest and runs from the last one, which is what one
/// looks for.
fn next_sort(now: Sort, key: SortKey) -> Sort {
    Sort {
        key,
        descending: if now.key == key { !now.descending } else { is_number(key) || key == SortKey::LastRun },
    }
}

impl TableDelegate for EntryList {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS
    }

    fn rows_count(&self, _: &App) -> usize {
        self.outline.lines.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let (key, name, _) = TABS[self.tab()][ix];
        // Never so narrow that it cannot be found again.
        let column =
            Column::new(name, name).min_width(px(50.)).width(self.fitted(self.tab())[ix]).movable(false);
        // The widget asks again at every refresh: without the real order it would forget it.
        let column = match self.sort() {
            Sort { key: current, .. } if current != key => column.sortable(),
            Sort { descending: true, .. } => column.descending(),
            _ => column.ascending(),
        };
        // A colour fills the whole cell, which therefore keeps its margins inside.
        if is_number(key) { column.text_right().p_0() } else { column }
    }

    fn perform_sort(
        &mut self,
        column: usize,
        _: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        // The order proposed by the widget goes through "none", which this list does not have.
        self.sorts[self.tab()] = next_sort(self.sort(), self.key(column));
        self.arrange();
        // The selection has to find its entry in the new order; the table is busy until this call ends.
        let table = cx.weak_entity();
        cx.defer(move |cx| {
            table.update(cx, refresh).ok();
        });
    }

    /// The whole title can be clicked, not only its icon.
    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (key, name, _) = TABS[self.tab()][column];
        div()
            .id(("title", column))
            .debug_selector(|| format!("title-{column}"))
            .flex_1()
            .when(is_number(key), |title| title.pl(CELL_MARGIN).text_right())
            .child(name)
            .on_click(cx.listener(move |table, _, window, cx| {
                table.delegate_mut().perform_sort(column, ColumnSort::Default, window, cx);
            }))
    }

    fn visible_rows_changed(
        &mut self,
        visible: Range<usize>,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        self.visible = visible;
        self.tell_visible();
    }

    /// What a screen reader says for the cell.
    fn cell_label(&self, line: usize, column: usize, _: &App) -> Option<SharedString> {
        let shown = self.outline.lines.get(line)?;
        let Some(row) = self.row(line) else {
            let branch = shown.branch.as_ref().filter(|_| column == 0)?;
            return Some(text::heading_in_words(branch, shown.count, shown.open).into());
        };
        let load = &row.load;
        Some(match self.key(column) {
            SortKey::Name if shown.branch.is_some() => text::parent_in_words(&row.name, shown.open).into(),
            SortKey::Memory => text::load_in_words(load, |load| text::memory(load.memory)).into(),
            SortKey::Cpu => text::load_in_words(load, |load| text::cpu(load.cpu)).into(),
            _ => self.cell(row, column),
        })
    }

    /// Lets the selection follow the entry instead of its position.
    fn row_key(&self, line: usize, _: &App) -> Option<SelectionKey> {
        if let Some(row) = self.row(line) {
            return Some(row.key.into());
        }
        Some(match self.outline.lines.get(line)?.branch.as_ref()? {
            // Its path starts with a slash, unlike the names of the others.
            Branch::Folder(path) => SharedString::from(path.clone()).into(),
            branch => SharedString::from(text::branch(branch).to_owned()).into(),
        })
    }

    /// A heading or a folder opens and closes with a click anywhere on it: there is nothing else to do with it.
    fn render_tr(
        &mut self,
        line: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let shown = self.outline.lines.get(line).filter(|shown| shown.entry.is_none());
        let branch = shown.and_then(|shown| shown.branch.clone());
        div()
            .id(("row", line))
            .debug_selector(|| format!("line-{line}"))
            .relative()
            .child(look::row_mark(line, cx))
            .when_some(branch, |row, branch| {
                row.on_click(cx.listener(move |table, _, _, cx| toggle(table, &branch, cx)))
            })
    }

    fn context_menu(
        &mut self,
        line: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        if let Some(entry) = self.row(line).map(|row| row.id.clone()) {
            // As in Windows, the menu is about what is selected. After it is made: until then the widget needs to know
            // which line was pressed, and a selection makes it forget.
            let table = cx.weak_entity();
            cx.defer(move |cx| {
                table.update(cx, |table, cx| table.set_selected_row(line, cx)).ok();
            });
            return match &self.menu {
                Some(fill) => fill(&entry, menu, cx),
                None => menu,
            };
        }
        let Some((branch, open)) = self.branch(line) else { return menu };
        let (label, icon) = if open {
            (text::COLLAPSE, IconName::ChevronRight)
        } else {
            (text::EXPAND, IconName::ChevronDown)
        };
        let table = cx.weak_entity();
        menu.item(PopupMenuItem::new(label).icon(icon).on_click(move |_, _, cx| {
            table.update(cx, |table, cx| toggle(table, &branch, cx)).ok();
        }))
    }

    fn loading(&self, _: &App) -> bool {
        // With sections, or with those of Windows hidden, entries would jump as soon as it is known who made them.
        let moves = self.layout.view == View::Sections || self.query.hide_windows;
        if moves && !self.sorted_out && self.settling {
            return true;
        }
        // What is already known is shown, also if the rest is not.
        self.loading[self.tab()] && self.outline.lines.is_empty()
    }

    fn render_loading(
        &mut self,
        _: gpui_kit::component::Size,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        look::skeleton(30)
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let found = self.counts.found;
        let other = EntryKind::ALL.into_iter().find(|&it| it != self.query.kind && found[it as usize] > 0);
        let label = match other {
            _ if self.incomplete => text::READING.into(),
            // The user may be looking for something of another kind.
            Some(other) if self.query.is_search() => text::found_elsewhere(other, found[other as usize]),
            _ => text::NO_MATCH.into(),
        };
        h_flex().size_full().justify_center().text_color(cx.theme().muted_foreground).child(label)
    }

    fn render_td(
        &mut self,
        line: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(shown) = self.outline.lines.get(line) else {
            return div().into_any_element();
        };
        let Some(row) = self.row(line) else {
            return render_heading(shown, column, cx);
        };
        let (key, label) = (self.key(column), self.cell(row, column));
        if key == SortKey::Name && self.layout.view != View::List {
            let arrow = shown.branch.clone().map(|branch| {
                // Over the arrow drawn by `indent`, as tall as the line to be easy to click.
                div()
                    .id(("arrow", line))
                    .debug_selector(|| format!("arrow-{line}"))
                    .absolute()
                    .left(px(shown.depth as f32 * LEVEL))
                    .w(px(LEVEL))
                    .h_full()
                    .on_click(cx.listener(move |table, _, _, cx| {
                        // It does not select the entry.
                        cx.stop_propagation();
                        toggle(table, &branch, cx);
                    }))
            });
            return indent(shown, self.layout.view == View::Tree)
                .relative()
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(arrow)
                .into_any_element();
        }
        let theme = cx.theme();
        let known = match key {
            SortKey::Name => true,
            SortKey::State => row.state.ready().is_some(),
            SortKey::Starts => row.starts.ready().is_some(),
            // Most services use no CPU at a given moment: the numbers that matter have to stand out.
            SortKey::Memory => row.load.ready().is_some_and(|load| load.is_some()),
            SortKey::Cpu => {
                row.load.ready().is_some_and(|load| load.is_some_and(|load| load.cpu >= Some(0.05)))
            }
            SortKey::LastRun => row.last_run.ready().is_some_and(Option::is_some),
            SortKey::NextRun => row.next_run.ready().is_some_and(Option::is_some),
            SortKey::Who => row.who.is_some(),
            SortKey::MadeBy => row.made_by.ready().is_some(),
        };
        let load = row.load.ready().copied().flatten();
        let heat = load.map_or(0., |load| match key {
            SortKey::Memory => heat::memory(load.memory),
            SortKey::Cpu => load.cpu.map_or(0., heat::cpu),
            _ => 0.,
        });
        if is_number(key) {
            return h_flex()
                .size_full()
                .justify_end()
                .px(CELL_MARGIN)
                .when_some(heat::fill(heat, theme.mode.is_dark()), |cell, color| cell.bg(color))
                .when(!known, |cell| cell.text_color(theme.muted_foreground))
                .child(label)
                .into_any_element();
        }
        if !known {
            return div().truncate().text_color(theme.muted_foreground).child(label).into_any_element();
        }
        let state = match row.state {
            Loadable::Ready(state) if key == SortKey::State => state,
            _ => return div().truncate().child(label).into_any_element(),
        };
        let color = match state {
            EntryState::Running | EntryState::On => theme.success,
            EntryState::Failed => theme.danger,
            _ => theme.muted_foreground,
        };
        h_flex()
            .gap_2()
            .child(div().w(px(14.)).text_color(color).child(state.symbol()))
            .child(label)
            .into_any_element()
    }
}
