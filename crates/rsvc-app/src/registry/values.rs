//! The values table on the right side of the Registry tab: `(Default)` pinned first, sortable columns with
//! remembered widths, and exact formatting for copying.

use crate::{
    look,
    registry::{font::FontChoice, words},
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, SelectionKey, Sizable as _, h_flex,
    label::Label,
    menu::PopupMenu,
    table::{Column, ColumnSort, TableDelegate, TableState},
    tooltip::Tooltip,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::registry::{
    path::{Name, cmp_names},
    value::{Kind, Meaning, ValueSeen, meaning, summary},
};
use std::{fmt::Write as _, rc::Rc};

const COLUMNS: usize = 3;

const DEFAULT_WIDTHS: [f32; COLUMNS] = [220., 160., 360.];
const DATA_MIN_WIDTH: Pixels = px(200.);
/// Room for the table's trailing empty column (`w_3`) and scrollbar edge so filling the width does not
/// trigger horizontal scrolling.
const DATA_TRAIL_GAP: Pixels = px(16.);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueColumn {
    #[default]
    Name,
    Kind,
    Data,
}

impl ValueColumn {
    const ALL: [Self; COLUMNS] = [Self::Name, Self::Kind, Self::Data];

    fn title(self) -> &'static str {
        match self {
            Self::Name => words::COLUMN_NAME,
            Self::Kind => words::COLUMN_KIND,
            Self::Data => words::COLUMN_DATA,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ValueSort {
    pub column: ValueColumn,
    pub descending: bool,
}

/// One row of the values table. The `(Default)` row is always present at index 0, with `value: None` when
/// the key has no unnamed value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueRow {
    pub name: Name,
    pub value: Option<ValueSeen>,
    pub name_text: String,
    pub kind_text: String,
    pub kind_raw: String,
    pub data_text: String,
    row_id: u64,
}

impl ValueRow {
    fn unset_default() -> Self {
        Self {
            name: Name::default(),
            value: None,
            name_text: words::DEFAULT_NAME.to_owned(),
            kind_text: Kind::SZ.words(),
            kind_raw: Kind::SZ.name(),
            data_text: words::VALUE_NOT_SET.to_owned(),
            row_id: 0,
        }
    }

    fn from_seen(seen: ValueSeen) -> Self {
        let is_default = seen.name.is_empty();
        let name_text = words::value_name(&seen.name);
        let kind_text = seen.kind.words();
        let kind_raw = seen.kind.name();
        let data_text = summary(&seen);
        let row_id = if is_default { 0 } else { name_key(&seen.name) };
        Self { name: seen.name.clone(), value: Some(seen), name_text, kind_text, kind_raw, data_text, row_id }
    }

    pub fn is_default(&self) -> bool {
        self.name.is_empty()
    }

    pub fn is_unset(&self) -> bool {
        self.value.is_none()
    }

    /// Single-line `"name, kind, data"` for `Ctrl+C` in the values table.
    pub fn copy_line(&self) -> String {
        format!("{}, {}, {}", self.name_text, self.kind_text, self.data_text)
    }

    /// Exact name for "Copy name", not the visible-sign rendering.
    pub fn exact_name(&self) -> String {
        if self.is_default() {
            words::DEFAULT_NAME.to_owned()
        } else {
            String::from_utf16_lossy(self.name.units())
        }
    }
    fn cell_text(&self, column: usize) -> &str {
        match ValueColumn::ALL[column] {
            ValueColumn::Name => &self.name_text,
            ValueColumn::Kind => &self.kind_text,
            ValueColumn::Data => &self.data_text,
        }
    }
}

/// Formats the complete data of a value for "Copy data": exact text as-is, decimal numbers, comma-separated
/// hex bytes (`3f,00,a1`).
pub fn exact_data(value: &ValueSeen) -> String {
    match meaning(value.kind, &value.data, value.size) {
        Meaning::Text(units) => String::from_utf16_lossy(&units),
        Meaning::Texts(items) => {
            items.iter().map(|units| String::from_utf16_lossy(units)).collect::<Vec<_>>().join("\n")
        }
        Meaning::Number32(number) => number.to_string(),
        Meaning::Number64(number) => number.to_string(),
        Meaning::Bytes | Meaning::Invalid(_) => hex_csv(&value.data),
    }
}

fn hex_csv(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(3));
    for (ix, &byte) in bytes.iter().enumerate() {
        if ix > 0 {
            out.push(',');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Deterministic 64-bit FNV-1a key for `SelectionKey`, never returning `0` (reserved for `(Default)`).
fn name_key(name: &Name) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &unit in name.units() {
        for byte in unit.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    if hash == 0 { 1 } else { hash }
}

/// Preserves user-dragged column widths across table refreshes.
pub fn refresh(table: &mut TableState<ValueTable>, cx: &mut Context<TableState<ValueTable>>) {
    let data_resized = table.delegate().user_resized[2];
    for column in 0..COLUMNS {
        if column == 2 && !data_resized {
            continue;
        }
        if let Some(width) = table.col_width(column) {
            table.delegate_mut().widths[column] = width;
        }
    }
    table.delegate_mut().fit_data_column();
    table.refresh(cx);
}

pub type ValueMenu = Rc<dyn Fn(&ValueRow, PopupMenu, &App) -> PopupMenu>;

pub struct ValueTable {
    rows: Vec<ValueRow>,
    sort: ValueSort,
    widths: [Pixels; COLUMNS],
    /// Tracks which columns the user explicitly dragged (or restored as `Some`); `false` for Data means
    /// it keeps auto-filling the remaining table width.
    user_resized: [bool; COLUMNS],
    table_width: Pixels,
    /// Previous key's values are shown faint while the newly selected key is being read.
    stale: bool,
    /// When reading values failed, the reason is shown in the middle instead of an empty table.
    error: Option<String>,
    /// True before the very first content arrives.
    reading: bool,
    font: FontChoice,
    pub menu: Option<ValueMenu>,
}

impl Default for ValueTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ValueTable {
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            sort: ValueSort::default(),
            widths: DEFAULT_WIDTHS.map(px),
            user_resized: [false; COLUMNS],
            table_width: px(0.),
            stale: false,
            error: None,
            reading: true,
            font: FontChoice::default(),
            menu: None,
        }
    }

    /// Returns only the column widths explicitly chosen by the user (`None` for auto/default columns).
    pub fn remembered_widths(&self) -> [Option<f32>; COLUMNS] {
        [0, 1, 2].map(|ix| self.user_resized[ix].then(|| f32::from(self.widths[ix])))
    }

    /// Returns the currently rendered widths in logical pixels (including auto-fitted Data width).
    #[cfg(test)]
    pub fn effective_widths(&self) -> [f32; COLUMNS] {
        [0, 1, 2].map(|ix| f32::from(self.widths[ix]))
    }

    /// Applies column widths loaded from `registry.json`. Call `table.refresh(cx)` directly afterwards
    /// (not `values::refresh`, which would copy the table's old widths back into the delegate).
    pub fn apply_remembered_widths(&mut self, widths: [Option<f32>; COLUMNS]) {
        for (ix, saved) in widths.into_iter().enumerate() {
            match saved {
                Some(width) => {
                    self.widths[ix] = px(width);
                    self.user_resized[ix] = true;
                }
                None => {
                    self.widths[ix] = px(DEFAULT_WIDTHS[ix]);
                    self.user_resized[ix] = false;
                }
            }
        }
        if !self.user_resized[2] {
            self.fit_data_column();
        }
    }

    /// Updates the font override applied to value cells and row heights.
    pub fn set_font(&mut self, font: FontChoice) {
        self.font = font;
    }

    /// Updates the available table width and stretches the Data column if the user has not dragged it.
    pub fn set_table_width(&mut self, width: Pixels) -> bool {
        if (width - self.table_width).abs() <= px(1.) {
            return false;
        }
        self.table_width = width;
        self.fit_data_column()
    }

    /// Records user-dragged column widths; returns `(user_changed, need_refresh)` so window resizes or
    /// programmatic refreshes do not trigger saves and dragging Name leaves Data auto-filling (`None`).
    pub fn on_column_widths_changed(&mut self, widths: &[Pixels]) -> (bool, bool) {
        if widths.len() < COLUMNS {
            return (false, false);
        }
        let mut user_changed = false;
        for (ix, &width) in widths.iter().take(COLUMNS).enumerate() {
            if (width - self.widths[ix]).abs() > px(1.) {
                self.widths[ix] = width;
                self.user_resized[ix] = true;
                user_changed = true;
            }
        }
        let need_refresh = !self.user_resized[2] && self.fit_data_column();
        (user_changed, need_refresh)
    }

    fn fit_data_column(&mut self) -> bool {
        if self.user_resized[2] || self.table_width <= px(0.) {
            return false;
        }
        let target =
            (self.table_width - self.widths[0] - self.widths[1] - DATA_TRAIL_GAP).max(DATA_MIN_WIDTH);
        if (target - self.widths[2]).abs() <= px(1.) {
            return false;
        }
        self.widths[2] = target;
        true
    }

    pub fn rows(&self) -> &[ValueRow] {
        &self.rows
    }

    pub fn row(&self, ix: usize) -> Option<&ValueRow> {
        self.rows.get(ix)
    }

    pub fn row_of(&self, name: &Name) -> Option<usize> {
        self.rows.iter().position(|row| row.name == *name)
    }

    /// Marks the currently displayed rows as belonging to the previous key while the next key loads.
    pub fn mark_stale(&mut self) {
        if self.rows.is_empty() {
            self.reading = true;
            self.error = None;
        } else {
            self.stale = true;
        }
    }

    /// Restores full contrast when a speculative read fails and the previously shown key stays selected.
    pub fn clear_stale(&mut self) {
        self.stale = false;
    }

    /// Replaces the table with a newly read list of values, always pinning `(Default)` first.
    pub fn set_values(&mut self, values: Vec<ValueSeen>) {
        self.stale = false;
        self.reading = false;
        self.error = None;

        let mut default_row = None;
        let mut named = Vec::with_capacity(values.len());
        for value in values {
            if value.name.is_empty() {
                default_row = Some(ValueRow::from_seen(value));
            } else {
                named.push(ValueRow::from_seen(value));
            }
        }
        self.rows.clear();
        self.rows.push(default_row.unwrap_or_else(ValueRow::unset_default));
        self.rows.extend(named);
        self.apply_sort();
    }

    /// Shows why the values of the selected key could not be read, instead of an empty table.
    pub fn set_error(&mut self, message: String) {
        self.stale = false;
        self.reading = false;
        self.rows.clear();
        self.error = Some(message);
    }

    /// Drops all values when leaving the tab, keeping column widths and sort order.
    pub fn clear(&mut self) {
        self.rows.clear();
        self.stale = false;
        self.reading = false;
        self.error = None;
    }

    /// Updates a single row when its complete value arrives from `Ask::Value`.
    pub fn update_value(&mut self, seen: &ValueSeen) {
        let Some(ix) = self.rows.iter().position(|row| row.name == seen.name) else {
            return;
        };
        self.rows[ix] = ValueRow::from_seen(seen.clone());
    }

    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn apply_sort(&mut self) {
        if self.rows.len() <= 2 {
            return;
        }
        let sort = self.sort;
        // Row 0 is always `(Default)`, pinned at the top.
        self.rows[1..].sort_by(|a, b| {
            let order = match sort.column {
                ValueColumn::Name => cmp_names(&a.name, &b.name),
                ValueColumn::Kind => a.kind_text.cmp(&b.kind_text).then_with(|| cmp_names(&a.name, &b.name)),
                ValueColumn::Data => a
                    .data_text
                    .to_lowercase()
                    .cmp(&b.data_text.to_lowercase())
                    .then_with(|| cmp_names(&a.name, &b.name)),
            };
            if sort.descending { order.reverse() } else { order }
        });
    }
}

impl TableDelegate for ValueTable {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let col = ValueColumn::ALL[ix];
        let title = col.title();
        let min_width = if col == ValueColumn::Data { DATA_MIN_WIDTH } else { px(60.) };
        let column = Column::new(title, title)
            .min_width(min_width)
            .max_width(px(10_000.))
            .width(self.widths[ix])
            .movable(false);
        match self.sort {
            ValueSort { column: current, .. } if current != col => column.sortable(),
            ValueSort { descending: true, .. } => column.descending(),
            _ => column.ascending(),
        }
    }

    fn perform_sort(
        &mut self,
        column: usize,
        _: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let col = ValueColumn::ALL[column];
        self.sort = ValueSort {
            column: col,
            descending: if self.sort.column == col { !self.sort.descending } else { false },
        };
        self.apply_sort();
        let table = cx.weak_entity();
        cx.defer(move |cx| {
            table.update(cx, refresh).ok();
        });
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let title = ValueColumn::ALL[column].title();
        div()
            .id(("reg-val-title", column))
            .debug_selector(move || format!("reg-val-title-{column}"))
            .flex_1()
            .child(title)
            .on_click(cx.listener(move |table, _, window, cx| {
                table.delegate_mut().perform_sort(column, ColumnSort::Default, window, cx);
            }))
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        let row = self.rows.get(row_ix)?;
        Some(row.cell_text(col_ix).to_owned().into())
    }

    fn row_key(&self, row_ix: usize, _: &App) -> Option<SelectionKey> {
        self.rows.get(row_ix).map(|row| row.row_id.into())
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let height = self.font.table_row_height();
        div()
            .id(("reg-val-row", row_ix))
            .debug_selector(move || format!("reg-val-row-{row_ix}"))
            .h(height)
            .min_h(height)
            .relative()
            .child(look::row_mark(row_ix, cx))
            .items_center()
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return menu;
        };
        let table = cx.weak_entity();
        cx.defer(move |cx| {
            table.update(cx, |table, cx| table.set_selected_row(row_ix, cx)).ok();
        });
        match &self.menu {
            Some(fill) => fill(&row, menu, cx),
            None => menu,
        }
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let theme = cx.theme();
        if let Some(error) = &self.error {
            let text: SharedString = error.clone().into();
            return h_flex()
                .size_full()
                .justify_center()
                .items_center()
                .gap_2()
                .px_4()
                .text_sm()
                .text_color(theme.danger)
                .child(Icon::new(IconName::TriangleAlert).small())
                .child(
                    div()
                        .debug_selector(|| "reg-values-error".into())
                        .child(Label::new(text).id("reg-values-error").text_color(theme.danger)),
                )
                .into_any_element();
        }
        let reading = self.reading.then(|| {
            Label::new(words::READING).id("reg-values-reading").text_sm().text_color(theme.muted_foreground)
        });
        h_flex().size_full().justify_center().items_center().children(reading).into_any_element()
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let col = ValueColumn::ALL[col_ix];
        let faint = self.stale || (col == ValueColumn::Data && row.is_unset());
        let text: SharedString = row.cell_text(col_ix).to_owned().into();
        let lift = self.font.table_cell_lift();
        let base = div()
            .debug_selector(move || format!("reg-val-text-{row_ix}-{col_ix}"))
            .line_height(self.font.line_height())
            .truncate()
            .when(lift > px(0.), |cell| cell.mt(-lift))
            .when_some(self.font.family.clone(), |cell, family| cell.font_family(family))
            .when_some(self.font.size, |cell, size| cell.text_size(px(f32::from(size))))
            .when(faint, |cell| cell.text_color(theme.muted_foreground))
            .when(self.stale, |cell| cell.opacity(0.6));
        if col == ValueColumn::Kind {
            let raw: SharedString = row.kind_raw.clone().into();
            return base
                .id(("reg-val-kind", row_ix))
                .tooltip(move |window, cx| Tooltip::new(raw.clone()).build(window, cx))
                .child(text)
                .into_any_element();
        }
        base.child(text).into_any_element()
    }
}
