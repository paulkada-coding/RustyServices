//! The list: tells the table widget what to draw for each cell.

use crate::text;
use gpui_kit::component::{
    ActiveTheme as _, SelectionKey, h_flex,
    table::{Column, ColumnSort, TableDelegate, TableState},
};
use gpui_kit::*;
use rsvc_core::{
    model::{Loadable, Snapshot},
    row::{EntryId, EntryState, Row, Rows},
    view::{Counts, Lines, Query, Sort, SortKey, arrange, arrange_in_place},
};
use rsvc_engine::Request;
use std::{ops::Range, rc::Rc};

const COLUMNS: [(SortKey, &str, f32); 4] = [
    (SortKey::Name, text::COLUMN_NAME, 330.),
    (SortKey::Kind, text::COLUMN_KIND, 80.),
    (SortKey::State, text::COLUMN_STATE, 130.),
    (SortKey::Starts, text::COLUMN_STARTS, 220.),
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
        }
    }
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
        if key == SortKey::Name { column.ascending() } else { column.sortable() }
    }

    fn perform_sort(
        &mut self,
        column: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort = match sort {
            ColumnSort::Default => Sort::default(),
            _ => Sort { key: COLUMNS[column].0, descending: matches!(sort, ColumnSort::Descending) },
        };
        self.arrange();
        // The selection has to find its entry in the new order; the table is busy until this call ends.
        let table = cx.weak_entity();
        cx.defer(move |cx| {
            table.update(cx, |table, cx| table.refresh(cx)).ok();
        });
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
        Some(self.cell(line, column))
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
