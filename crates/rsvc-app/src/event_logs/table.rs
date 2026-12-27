//! The table of events of the chosen log: reads sentences only for the visible rows after scrolling stops,
//! caches at most 2,000 sentences, and keeps the selection on the event by its record number.

use crate::event_logs::words::{self, EmptyState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, SelectionKey, h_flex,
    table::{Column, TableDelegate, TableState},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::logs::{EventLine, Level, Sentence};
use std::{collections::HashMap, ops::Range, rc::Rc, time::Duration};

const COLUMNS: usize = 5;
/// Maximum number of formatted sentences kept in memory at once.
const MAX_SENTENCES: usize = 2_000;
/// Wait after scrolling stops before asking for sentences of visible rows.
const SENTENCE_DELAY: Duration = Duration::from_millis(80);

const HEADERS: [(&str, f32); COLUMNS] = [
    (words::COLUMN_LEVEL, 120.),
    (words::COLUMN_TIME, 155.),
    (words::COLUMN_SOURCE, 200.),
    (words::COLUMN_ID, 85.),
    (words::COLUMN_SENTENCE, 460.),
];

/// Preserves user-resized column widths across refreshes.
pub fn refresh(table: &mut TableState<EventTable>, cx: &mut Context<TableState<EventTable>>) {
    for column in 0..COLUMNS {
        if let Some(width) = table.col_width(column) {
            table.delegate_mut().widths[column] = width;
        }
    }
    table.refresh(cx);
}

pub struct EventTable {
    lines: Vec<EventLine>,
    /// Event record number -> (row index in `lines`, formatted sentence).
    sentences: HashMap<u64, (usize, Sentence)>,
    visible: Range<usize>,
    widths: [Pixels; COLUMNS],
    empty: EmptyState,
    ask: Rc<dyn Fn(Vec<u64>)>,
    last_asked: Vec<u64>,
    sentence_delay: Duration,
    pending_ask: Task<()>,
}

impl EventTable {
    pub fn new(ask: Rc<dyn Fn(Vec<u64>)>) -> Self {
        Self {
            lines: Vec::new(),
            sentences: HashMap::new(),
            visible: 0..0,
            widths: HEADERS.map(|(_, width)| px(width)),
            empty: EmptyState::NoLog,
            ask,
            last_asked: Vec::new(),
            sentence_delay: SENTENCE_DELAY,
            pending_ask: Task::ready(()),
        }
    }

    pub fn lines(&self) -> &[EventLine] {
        &self.lines
    }

    pub fn line(&self, row_ix: usize) -> Option<&EventLine> {
        self.lines.get(row_ix)
    }

    pub fn set_empty(&mut self, empty: EmptyState) {
        self.empty = empty;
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
        self.lines.clear();
        self.sentences.clear();
        self.last_asked.clear();
        self.pending_ask = Task::ready(());
        self.empty = empty;
    }

    pub fn append(&mut self, mut lines: Vec<EventLine>) {
        self.lines.append(&mut lines);
    }

    pub fn add_sentences(&mut self, sentences: Vec<(u64, Sentence)>) {
        let end = self.visible.end.min(self.lines.len());
        let start = self.visible.start.min(end);
        for (number, sentence) in sentences {
            let row_ix = self.lines[start..end]
                .iter()
                .position(|line| line.number == number)
                .map(|offset| start + offset)
                .or_else(|| self.lines.iter().position(|line| line.number == number));
            if let Some(row_ix) = row_ix {
                self.sentences.insert(number, (row_ix, sentence));
            }
        }
        evict_far(&mut self.sentences, self.visible.clone(), MAX_SENTENCES);
    }

    pub fn visible_end(&self) -> usize {
        self.visible.end
    }

    /// Numbers of the currently visible rows that do not yet have a sentence in memory.
    fn missing_visible(&self) -> Vec<u64> {
        let end = self.visible.end.min(self.lines.len());
        let start = self.visible.start.min(end);
        self.lines[start..end]
            .iter()
            .map(|line| line.number)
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
        COLUMNS
    }

    fn rows_count(&self, _: &App) -> usize {
        self.lines.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let (name, _) = HEADERS[ix];
        let column = Column::new(name, name).min_width(px(50.)).width(self.widths[ix]).movable(false);
        match ix {
            3 => column.text_right(),
            4 => column.max_width(px(2400.)),
            _ => column,
        }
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

    /// Selection follows the event by its record number.
    fn row_key(&self, row_ix: usize, _: &App) -> Option<SelectionKey> {
        Some(self.lines.get(row_ix)?.number.into())
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        let line = self.lines.get(row_ix)?;
        Some(match col_ix {
            0 => line.level.label().into_owned().into(),
            1 => words::event_time(line).into(),
            2 => line.source.clone().into(),
            3 => line.id.to_string().into(),
            4 => words::sentence(self.sentence_of(line.number)).to_owned().into(),
            _ => return None,
        })
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let theme = cx.theme();
        let (icon, color) = match &self.empty {
            EmptyState::Denied => (Some(Icon::new(crate::icons::LOCK)), theme.muted_foreground),
            EmptyState::Failed(_) => (Some(Icon::new(IconName::TriangleAlert)), theme.danger),
            _ => (None, theme.muted_foreground),
        };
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
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(line) = self.lines.get(row_ix) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        match col_ix {
            0 => h_flex()
                .gap_2()
                .child(div().w(px(14.)).text_color(level_color(line.level, cx)).child(line.level.symbol()))
                .child(div().truncate().child(SharedString::from(line.level.label().into_owned())))
                .into_any_element(),
            1 => div().truncate().child(words::event_time(line)).into_any_element(),
            2 => div().truncate().child(SharedString::from(line.source.clone())).into_any_element(),
            3 => div().w_full().text_right().truncate().child(line.id.to_string()).into_any_element(),
            4 => {
                let sentence = self.sentence_of(line.number);
                let is_muted = !matches!(sentence, Some(Sentence::Text(_)));
                let text = words::sentence(sentence).to_owned();
                let cell = div().truncate().child(text);
                if is_muted { cell.text_color(theme.muted_foreground) } else { cell }.into_any_element()
            }
            _ => div().into_any_element(),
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
