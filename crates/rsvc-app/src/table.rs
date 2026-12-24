//! The list: tells the table widget what to draw for each cell.

use crate::text;
use gpui_kit::component::{
    ActiveTheme as _, SelectionKey, h_flex,
    table::{Column, ColumnSort, TableDelegate, TableState},
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    model::{Loadable, Snapshot},
    row::{EntryId, EntryState, Row, Rows},
    view::{Counts, Lines, Query, Sort, SortKey, arrange, arrange_in_place},
};
use rsvc_engine::Request;
use std::{ops::Range, rc::Rc};

const COLUMNS: [(SortKey, &str, f32); 6] = [
    (SortKey::Name, text::COLUMN_NAME, 300.),
    (SortKey::Kind, text::COLUMN_KIND, 75.),
    (SortKey::State, text::COLUMN_STATE, 115.),
    (SortKey::Starts, text::COLUMN_STARTS, 185.),
    (SortKey::Memory, text::COLUMN_MEMORY, 85.),
    (SortKey::Cpu, text::COLUMN_CPU, 65.),
];

pub struct EntryList {
    rows: Rows,
    lines: Lines,
    counts: Counts,
    query: Query,
    sort: Sort,
    /// The pointer is over the list: no line may move under it.
    pointed: bool,
    /// Some names are still missing.
    incomplete: bool,
    visible: Range<usize>,
    send: Rc<dyn Fn(Request)>,
}

impl EntryList {
    pub fn new(send: Rc<dyn Fn(Request)>) -> Self {
        Self {
            rows: Rows::default(),
            lines: Lines::default(),
            counts: Counts::default(),
            query: Query::default(),
            sort: Sort::default(),
            pointed: false,
            incomplete: true,
            visible: 0..0,
            send,
        }
    }

    pub fn update(&mut self, snapshot: &Snapshot) {
        let shown: Vec<u64> = self.lines.order.iter().map(|&ix| self.rows.list()[ix].key).collect();
        self.rows.update(snapshot);
        self.incomplete = !snapshot.services_progress.listed || !snapshot.tasks_progress.listed;
        self.counts = Counts::new(self.rows.list(), &self.query);
        if self.pointed {
            self.lines = arrange_in_place(self.rows.list(), &self.query, self.sort, &shown);
            self.tell_visible();
        } else {
            self.arrange();
        }
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    pub fn change_query(&mut self, change: impl FnOnce(&mut Query)) {
        change(&mut self.query);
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

    pub fn row(&self, line: usize) -> &Row {
        &self.rows.list()[self.lines.order[line]]
    }

    pub fn find(&self, id: &EntryId) -> Option<&Row> {
        self.rows.list().iter().find(|row| row.id == *id)
    }

    fn arrange(&mut self) {
        self.lines = arrange(self.rows.list(), &self.query, self.sort);
        self.tell_visible();
    }

    /// The engine reads first what the user is looking at.
    fn tell_visible(&self) {
        let lines = self.lines.order.iter().skip(self.visible.start).take(self.visible.len());
        let entries: Vec<EntryId> = lines.map(|&ix| self.rows.list()[ix].id.clone()).collect();
        (self.send)(Request::Show(entries));
    }

    fn cell(&self, line: usize, column: usize) -> SharedString {
        let row = self.row(line);
        match COLUMNS[column].0 {
            SortKey::Name => row.name.clone().into(),
            SortKey::Kind => row.id.kind().label().into(),
            SortKey::State => text::loadable(&row.state, |state| state.label().into()).into(),
            SortKey::Starts => match &row.starts {
                Loadable::Ready(starts) => starts.clone().into(),
                starts => text::loadable(starts, |starts| starts.to_string()).into(),
            },
            SortKey::Memory => text::load(&row.load, |load| text::memory(load.memory)).into(),
            SortKey::Cpu => text::load(&row.load, |load| text::cpu(load.cpu)).into(),
        }
    }
}

fn is_number(key: SortKey) -> bool {
    matches!(key, SortKey::Memory | SortKey::Cpu)
}

/// The same column again reverses the order. Numbers start from the largest, which is what one looks for.
fn next_sort(now: Sort, key: SortKey) -> Sort {
    Sort { key, descending: if now.key == key { !now.descending } else { is_number(key) } }
}

impl TableDelegate for EntryList {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.lines.order.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let (key, name, width) = COLUMNS[ix];
        let column = Column::new(name, name).width(px(width)).movable(false);
        // The widget asks again at every refresh: without the real order it would forget it.
        let column = match self.sort {
            Sort { key: current, .. } if current != key => column.sortable(),
            Sort { descending: true, .. } => column.descending(),
            _ => column.ascending(),
        };
        if is_number(key) { column.text_right() } else { column }
    }

    fn perform_sort(
        &mut self,
        column: usize,
        _: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        // The order proposed by the widget goes through "none", which this list does not have.
        self.sort = next_sort(self.sort, COLUMNS[column].0);
        self.arrange();
        // The selection has to find its entry in the new order; the table is busy until this call ends.
        let table = cx.weak_entity();
        cx.defer(move |cx| {
            table.update(cx, |table, cx| table.refresh(cx)).ok();
        });
    }

    /// The whole title can be clicked, not only its icon.
    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (key, name, _) = COLUMNS[column];
        div()
            .id(("title", column))
            .flex_1()
            .when(is_number(key), |title| title.text_right())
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
        let load = &self.row(line).load;
        Some(match COLUMNS[column].0 {
            SortKey::Memory => text::load_in_words(load, |load| text::memory(load.memory)).into(),
            SortKey::Cpu => text::load_in_words(load, |load| text::cpu(load.cpu)).into(),
            _ => self.cell(line, column),
        })
    }

    /// Lets the selection follow the entry instead of its position.
    fn row_key(&self, line: usize, _: &App) -> Option<SelectionKey> {
        Some(self.row(line).key.into())
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let label = if self.incomplete { text::READING } else { text::NO_MATCH };
        h_flex().size_full().justify_center().text_color(cx.theme().muted_foreground).child(label)
    }

    fn render_td(
        &mut self,
        line: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let label = self.cell(line, column);
        let row = self.row(line);
        let theme = cx.theme();
        let known = match COLUMNS[column].0 {
            SortKey::Name | SortKey::Kind => true,
            SortKey::State => row.state.ready().is_some(),
            SortKey::Starts => row.starts.ready().is_some(),
            // Most services use no CPU at a given moment: the numbers that matter have to stand out.
            SortKey::Memory => row.load.ready().is_some_and(|load| load.is_some()),
            SortKey::Cpu => {
                row.load.ready().is_some_and(|load| load.is_some_and(|load| load.cpu >= Some(0.05)))
            }
        };
        if !known {
            return div().truncate().text_color(theme.muted_foreground).child(label).into_any_element();
        }
        let state = match row.state {
            Loadable::Ready(state) if COLUMNS[column].0 == SortKey::State => state,
            _ => return div().truncate().child(label).into_any_element(),
        };
        let color = match state {
            EntryState::Running => theme.success,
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
