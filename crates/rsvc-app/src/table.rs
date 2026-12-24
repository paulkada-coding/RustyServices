//! The list: tells the table widget what to draw for each cell.

use crate::text;
use gpui_kit::component::{
    ActiveTheme as _, SelectionKey, h_flex,
    table::{Column, ColumnSort, TableDelegate, TableState},
};
use gpui_kit::*;
use rsvc_core::{
    row::{EntryState, Row, memory_text},
    sort::{SortKey, sorted},
};

const COLUMNS: [(SortKey, &str, f32); 5] = [
    (SortKey::Name, text::COLUMN_NAME, 330.),
    (SortKey::Kind, text::COLUMN_KIND, 90.),
    (SortKey::State, text::COLUMN_STATE, 130.),
    (SortKey::Starts, text::COLUMN_STARTS, 190.),
    (SortKey::Memory, text::COLUMN_MEMORY, 110.),
];

pub struct EntryList {
    rows: Vec<Row>,
    /// Position in `rows` of each line shown.
    order: Vec<usize>,
}

impl EntryList {
    pub fn new(rows: &[Row]) -> Self {
        Self { rows: rows.to_vec(), order: sorted(rows, SortKey::Name, false) }
    }

    /// Replaces the values without moving any line: rows must not jump while the user is reading.
    pub fn update(&mut self, rows: &[Row]) {
        debug_assert_eq!(rows.len(), self.rows.len());
        self.rows.clear();
        self.rows.extend_from_slice(rows);
    }

    pub fn row(&self, line: usize) -> &Row {
        &self.rows[self.order[line]]
    }

    fn sort(&mut self, column: usize, sort: ColumnSort) {
        self.order = match sort {
            ColumnSort::Default => sorted(&self.rows, SortKey::Name, false),
            _ => sorted(&self.rows, COLUMNS[column].0, matches!(sort, ColumnSort::Descending)),
        };
    }

    fn cell(&self, line: usize, column: usize) -> SharedString {
        let row = self.row(line);
        match COLUMNS[column].0 {
            SortKey::Name => row.name.clone().into(),
            SortKey::Kind => row.kind.label().into(),
            SortKey::State => row.state.label().into(),
            SortKey::Starts => row.starts.clone().into(),
            SortKey::Memory => memory_text(row.memory).into(),
        }
    }
}

impl TableDelegate for EntryList {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.order.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let (key, name, width) = COLUMNS[ix];
        let column = Column::new(name, name).width(px(width)).movable(false);
        match key {
            SortKey::Name => column.ascending(),
            SortKey::Memory => column.sortable().text_right(),
            _ => column.sortable(),
        }
    }

    fn perform_sort(
        &mut self,
        column: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort(column, sort);
        // The selection has to find its entry in the new order; the table is busy until this call ends.
        cx.defer_self_refresh();
    }

    /// What a screen reader says for the cell.
    fn cell_label(&self, line: usize, column: usize, _: &App) -> Option<SharedString> {
        Some(self.cell(line, column))
    }

    /// Lets the selection follow the entry instead of its position.
    fn row_key(&self, line: usize, _: &App) -> Option<SelectionKey> {
        Some(self.row(line).id.0.into())
    }

    fn render_td(
        &mut self,
        line: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let label = self.cell(line, column);
        if COLUMNS[column].0 != SortKey::State {
            return div().truncate().child(label).into_any_element();
        }
        let state = self.row(line).state;
        let theme = cx.theme();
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

/// `TableState::refresh` cannot run while the table is calling the delegate.
trait DeferRefresh {
    fn defer_self_refresh(&mut self);
}

impl DeferRefresh for Context<'_, TableState<EntryList>> {
    fn defer_self_refresh(&mut self) {
        let table = self.weak_entity();
        self.defer(move |cx| {
            table.update(cx, |table, cx| table.refresh(cx)).ok();
        });
    }
}
