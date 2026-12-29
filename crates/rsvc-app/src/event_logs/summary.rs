//! The page "Summary": what happened on this PC, and the size of the logs. One list, that draws only what is on screen.

#[cfg(test)]
mod tests;
mod words;

use crate::look;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, button::Button, h_flex, label::Label, scroll::Scrollbar,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    event_filter::{EventIds, Filter, FilterLevel, IdRange},
    event_library::{self, Seen},
    event_summary::{Summary, SummaryKind},
    log_properties::LogProperties,
    logs::{AUDIT_FAILURE, AUDIT_SUCCESS, Level, Log, LogName},
    source::{Problem, SourceError},
};
use rsvc_engine::{LogAnswer, LogJob};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

const ROW: Pixels = px(28.);
const COUNT_WIDTH: Pixels = px(90.);
/// State, size, largest size, last write, what happens when full.
const LOG_WIDTHS: [Pixels; 5] = [px(64.), px(80.), px(80.), px(140.), px(130.)];
const PAGE_STEP: isize = 10;
const SECURITY: &str = "Security";

/// What the page asks to the tab.
#[derive(Clone, Debug, PartialEq)]
pub enum SummaryEvent {
    /// Opens a log, a view or a file.
    Open(rsvc_core::logs::LogName),
    /// Opens the events of one line of the summary: only this level, source and number, in this log.
    OpenKind { log: rsvc_core::logs::LogName, filter: Box<rsvc_core::event_filter::Filter> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Levels,
    NotCounted,
    Logs,
    Seen,
}

/// A line of the list. The numbers point into what the page knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Title(Section),
    Columns(Section),
    Level(usize),
    Kind(usize, usize),
    /// Refused to the count.
    Refused(usize),
    /// Left out of the count, because nothing is known of it.
    LeftOut(usize),
    Log(usize),
    Seen(usize),
    /// Why a section is empty.
    Note(Section),
}

impl Row {
    fn can_be_chosen(self) -> bool {
        matches!(self, Self::Level(_) | Self::Kind(..) | Self::Log(_) | Self::Seen(_))
    }
}

/// The last count that ended, with what it was asked about.
struct Counted {
    result: Result<Summary, Problem>,
    asked: Vec<LogName>,
    left_out: Vec<LogName>,
}

impl Counted {
    /// The audits are only in `Security`: without it their zeros say nothing.
    fn has_security(&self) -> bool {
        let is_security = |name: &LogName| name.0.eq_ignore_ascii_case(SECURITY);
        self.asked.iter().any(is_security)
            && !self
                .result
                .as_ref()
                .is_ok_and(|summary| summary.refused.iter().any(|(name, _)| is_security(name)))
    }
}

pub struct SummaryPage {
    ask: Rc<dyn Fn(LogJob)>,
    logs: Vec<Log>,
    seen: Vec<Seen>,
    is_shown: bool,
    /// A count is wanted, and starts when the logs are known.
    is_waiting: bool,
    /// The number of the last count asked, to throw away late answers.
    summary: u64,
    sizes: u64,
    /// The events counted so far. `None`: no count is running.
    counting: Option<u64>,
    is_stopped: bool,
    asked: Vec<LogName>,
    left_out: Vec<LogName>,
    counted: Option<Counted>,
    sized: HashMap<LogName, Result<LogProperties, SourceError>>,
    is_sizing: bool,
    open_levels: HashSet<Level>,
    rows: Vec<Row>,
    chosen: Option<Row>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<SummaryEvent> for SummaryPage {}

impl SummaryPage {
    pub fn new(ask: Rc<dyn Fn(LogJob)>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            ask,
            logs: Vec::new(),
            seen: Vec::new(),
            is_shown: false,
            is_waiting: false,
            summary: 0,
            sizes: 0,
            counting: None,
            is_stopped: false,
            asked: Vec::new(),
            left_out: Vec::new(),
            counted: None,
            sized: HashMap::new(),
            is_sizing: false,
            open_levels: HashSet::new(),
            rows: Vec::new(),
            chosen: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        };
        page.rebuild();
        page
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    /// The page comes into view. The first time it reads everything.
    pub fn on_show(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.is_shown, true) {
            self.refresh(cx);
        }
    }

    /// `F5`.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.are_logs_known() {
            self.start();
        } else {
            self.is_waiting = true;
        }
        self.rebuild();
        cx.notify();
    }

    /// Every time that something new is known of the logs, also of only some.
    pub fn set_logs(&mut self, logs: &[Log], cx: &mut Context<Self>) {
        if self.logs == logs {
            return;
        }
        self.logs = logs.to_vec();
        if self.is_waiting && self.are_logs_known() {
            self.start();
        }
        self.rebuild();
        cx.notify();
    }

    pub fn set_seen(&mut self, seen: &[Seen], cx: &mut Context<Self>) {
        self.seen = seen.to_vec();
        self.rebuild();
        cx.notify();
    }

    /// Only the answers about the summary and the sizes.
    pub fn apply(&mut self, answer: LogAnswer, cx: &mut Context<Self>) {
        match answer {
            LogAnswer::Summing { summary, events } if summary == self.summary && self.counting.is_some() => {
                self.counting = Some(events);
            }
            LogAnswer::SummaryDone { summary, result }
                if summary == self.summary && self.counting.is_some() =>
            {
                self.counting = None;
                self.counted = Some(Counted {
                    result: result.map_err(Problem::from),
                    asked: self.asked.clone(),
                    left_out: self.left_out.clone(),
                });
            }
            LogAnswer::Sizes { sizes, sizes_of, is_end } if sizes == self.sizes && self.is_sizing => {
                self.sized.extend(sizes_of);
                self.is_sizing = !is_end;
            }
            _ => return,
        }
        self.rebuild();
        cx.notify();
    }

    /// Left side of the status bar while the page is shown; `true` for a problem.
    pub fn status(&self) -> Vec<(String, bool)> {
        let is_failed = self.counting.is_none()
            && !self.is_waiting
            && self.counted.as_ref().is_some_and(|counted| counted.result.is_err());
        let mut parts = vec![(self.headline(), is_failed)];
        if let Some(Counted { result: Ok(summary), left_out, .. }) = &self.counted {
            let not_counted = summary.refused.len() + left_out.len();
            if not_counted > 0 {
                parts.push((words::not_counted(not_counted), true));
            }
            if summary.unreadable > 0 {
                parts.push((words::unreadable(summary.unreadable), true));
            }
        }
        parts
    }

    fn are_logs_known(&self) -> bool {
        !self.logs.is_empty() && self.logs.iter().all(|log| !log.info.is_pending())
    }

    fn start(&mut self) {
        self.is_waiting = false;
        self.is_stopped = false;
        self.asked = event_library::administrative(&self.logs);
        let is_unreadable = |log: &&Log| log.info.is_unreadable();
        self.left_out = self.logs.iter().filter(is_unreadable).map(|log| log.name.clone()).collect();
        self.summary += 1;
        if self.asked.is_empty() {
            self.counting = None;
            self.counted = None;
        } else {
            self.counting = Some(0);
            (self.ask)(LogJob::Summary { summary: self.summary, logs: self.asked.clone() });
        }
        self.sizes += 1;
        self.sized.clear();
        let logs: Vec<LogName> = self.listed().map(|(_, log)| log.name.clone()).collect();
        self.is_sizing = !logs.is_empty();
        if self.is_sizing {
            (self.ask)(LogJob::Sizes { sizes: self.sizes, logs });
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.counting.take().is_some() {
            self.is_stopped = true;
            (self.ask)(LogJob::CancelSummary);
            self.rebuild();
            cx.notify();
        }
    }

    /// The logs of the table: all but the analytic and debug ones, which are hidden until asked.
    fn listed(&self) -> impl Iterator<Item = (usize, &Log)> {
        self.logs
            .iter()
            .enumerate()
            .filter(|(_, log)| !log.info.ready().is_some_and(|info| info.kind.is_direct()))
    }

    fn rebuild(&mut self) {
        let mut rows = vec![Row::Title(Section::Levels), Row::Columns(Section::Levels)];
        match &self.counted {
            Some(Counted { result: Ok(summary), .. }) => {
                for (l, level) in summary.levels.iter().enumerate() {
                    rows.push(Row::Level(l));
                    if self.open_levels.contains(&level.level) {
                        rows.extend((0..level.kinds.len()).map(|k| Row::Kind(l, k)));
                    }
                }
            }
            _ => rows.push(Row::Note(Section::Levels)),
        }
        if let Some(Counted { result: Ok(summary), left_out, .. }) = &self.counted
            && (!summary.refused.is_empty() || !left_out.is_empty())
        {
            rows.push(Row::Title(Section::NotCounted));
            rows.extend((0..summary.refused.len()).map(Row::Refused));
            rows.extend((0..left_out.len()).map(Row::LeftOut));
        }
        rows.extend([Row::Title(Section::Logs), Row::Columns(Section::Logs)]);
        let before = rows.len();
        rows.extend(self.listed().map(|(ix, _)| Row::Log(ix)));
        if rows.len() == before {
            rows.push(Row::Note(Section::Logs));
        }
        rows.push(Row::Title(Section::Seen));
        if self.seen.is_empty() {
            rows.push(Row::Note(Section::Seen));
        } else {
            rows.extend((0..self.seen.len()).map(Row::Seen));
        }
        self.chosen = self.chosen.filter(|chosen| rows.contains(chosen));
        self.rows = rows;
    }

    /// What the count is doing, or did.
    fn headline(&self) -> String {
        if self.is_waiting {
            return words::WAITING.into();
        }
        if let Some(events) = self.counting {
            return words::counting(events);
        }
        if self.is_stopped {
            return words::STOPPED.into();
        }
        match &self.counted {
            Some(Counted { result: Ok(summary), asked, .. }) => {
                let counted = asked.len().saturating_sub(summary.refused.len());
                words::counted_at(&summary.when.format(), counted)
            }
            Some(Counted { result: Err(problem), .. }) => words::failed(problem),
            None => words::NOTHING_TO_COUNT.into(),
        }
    }

    fn note(&self, section: Section) -> String {
        match section {
            Section::Levels => self.headline(),
            Section::Logs if self.is_waiting => words::WAITING.into(),
            Section::Logs | Section::NotCounted => words::NO_LOGS.into(),
            Section::Seen => words::NOTHING_SEEN.into(),
        }
    }

    fn set_open(&mut self, level: usize, open: Option<bool>) {
        let Some(Counted { result: Ok(summary), .. }) = &self.counted else { return };
        let Some(line) = summary.levels.get(level) else { return };
        if open.unwrap_or_else(|| !self.open_levels.contains(&line.level)) && !line.kinds.is_empty() {
            self.open_levels.insert(line.level);
        } else {
            self.open_levels.remove(&line.level);
        }
        self.rebuild();
    }

    fn activate(&mut self, row: Row, cx: &mut Context<Self>) {
        match row {
            Row::Level(level) => self.set_open(level, None),
            Row::Kind(level, kind) => {
                if let Some(Counted { result: Ok(summary), .. }) = &self.counted
                    && let Some(line) = summary.levels.get(level)
                    && let Some(kind) = line.kinds.get(kind)
                {
                    cx.emit(open_kind(line.level, kind));
                }
            }
            Row::Log(ix) => {
                if let Some(log) = self.logs.get(ix) {
                    cx.emit(SummaryEvent::Open(log.name.clone()));
                }
            }
            Row::Seen(ix) => {
                if let Some(seen) = self.seen.get(ix) {
                    cx.emit(SummaryEvent::Open(seen.log.clone()));
                }
            }
            Row::Title(_) | Row::Columns(_) | Row::Refused(_) | Row::LeftOut(_) | Row::Note(_) => {}
        }
        cx.notify();
    }

    /// Moves the choice by so many lines that can be chosen.
    fn move_by(&mut self, step: isize) {
        let lines: Vec<usize> = (0..self.rows.len()).filter(|&ix| self.rows[ix].can_be_chosen()).collect();
        let Some(last) = lines.len().checked_sub(1) else { return };
        let now = self.chosen.and_then(|chosen| lines.iter().position(|&ix| self.rows[ix] == chosen));
        let next = match now {
            Some(now) => now.saturating_add_signed(step).min(last),
            None if step > 0 => 0,
            None => last,
        };
        self.chosen = Some(self.rows[lines[next]]);
        // At the first one, also the titles above it come into sight.
        let ix = if next == 0 { 0 } else { lines[next] };
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let all = self.rows.len() as isize;
        match event.keystroke.key.as_str() {
            "up" => self.move_by(-1),
            "down" => self.move_by(1),
            "pageup" => self.move_by(-PAGE_STEP),
            "pagedown" => self.move_by(PAGE_STEP),
            "home" => self.move_by(-all),
            "end" => self.move_by(all),
            "enter" | "space" => {
                if let Some(row) = self.chosen {
                    self.activate(row, cx);
                }
            }
            "right" => {
                if let Some(Row::Level(level)) = self.chosen {
                    self.set_open(level, Some(true));
                }
            }
            "left" => {
                // From a kind it goes back to its level, and closes it.
                if let Some(Row::Level(level) | Row::Kind(level, _)) = self.chosen {
                    self.chosen = Some(Row::Level(level));
                    self.set_open(level, Some(false));
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(&row) = self.rows.get(ix) else { return div().into_any_element() };
        let theme = cx.theme();
        let (muted, hover, active, line) =
            (theme.muted_foreground, theme.list_hover, theme.list_active, theme.border);
        let base = h_flex()
            .id(("event-summary-row", ix))
            .relative()
            .h(ROW)
            .w_full()
            .px_3()
            .gap_3()
            .items_center()
            .text_sm();
        let name = |text: String| div().flex_1().min_w_0().truncate().child(text);
        let numbers = |cells: [String; 4]| {
            cells.into_iter().map(|cell| div().w(COUNT_WIDTH).flex_none().text_right().child(cell))
        };
        let columns = |cells: [String; 5]| {
            cells
                .into_iter()
                .zip(LOG_WIDTHS)
                .map(|(cell, width)| div().w(width).flex_none().truncate().child(cell))
        };
        let summary = match &self.counted {
            Some(counted @ Counted { result: Ok(summary), .. }) => Some((counted, summary)),
            _ => None,
        };
        let has_security = self.counted.as_ref().is_some_and(Counted::has_security);

        let (element, spoken, selector) = match row {
            Row::Title(section) => {
                let title = match section {
                    Section::Levels => words::TITLE_LEVELS,
                    Section::NotCounted => words::TITLE_NOT_COUNTED,
                    Section::Logs => words::TITLE_LOGS,
                    Section::Seen => words::TITLE_SEEN,
                };
                let element = base.font_weight(FontWeight::SEMIBOLD).child(name(title.into()));
                (element, title.to_owned(), None)
            }
            Row::Columns(section) => {
                let element = base.text_xs().text_color(muted).border_b_1().border_color(line);
                let element = if section == Section::Logs {
                    let [first, rest @ ..] = words::LOG_COLUMNS;
                    element.child(name(first.into())).children(columns(rest.map(String::from)))
                } else {
                    let [first, rest @ ..] = words::LEVEL_COLUMNS;
                    element.child(name(first.into())).children(numbers(rest.map(String::from)))
                };
                let spoken = if section == Section::Logs {
                    words::LOG_COLUMNS.join(", ")
                } else {
                    words::LEVEL_COLUMNS.join(", ")
                };
                (element, spoken, None)
            }
            Row::Level(l) => {
                let Some((_, summary)) = summary else { return base.into_any_element() };
                let Some(level) = summary.levels.get(l) else { return base.into_any_element() };
                let is_audit = matches!(level.level, Level::AuditSuccess | Level::AuditFailure);
                let cells = words::counts(level.counts, has_security || !is_audit);
                let label = words::level(level.level);
                let spoken = words::counts_spoken(&level.level.label(), &cells);
                let chevron = if self.open_levels.contains(&level.level) {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                };
                let mark = div()
                    .w_4()
                    .flex_none()
                    .children((!level.kinds.is_empty()).then(|| Icon::new(chevron).xsmall()));
                let element = base.child(mark).child(name(label)).children(numbers(cells));
                (element, spoken, Some(format!("summary-level-{l}")))
            }
            Row::Kind(l, k) => {
                let Some((_, summary)) = summary else { return base.into_any_element() };
                let Some(kind) = summary.levels.get(l).and_then(|level| level.kinds.get(k)) else {
                    return base.into_any_element();
                };
                let cells = words::counts(kind.counts, true);
                let label = words::kind(kind);
                let spoken = words::counts_spoken(&label, &cells);
                let element = base.pl_10().child(name(label)).children(numbers(cells));
                (element, spoken, Some(format!("summary-kind-{l}-{k}")))
            }
            Row::Refused(i) => {
                let Some((log, problem)) = summary.and_then(|(_, summary)| summary.refused.get(i)) else {
                    return base.into_any_element();
                };
                let text = format!("{log}: {problem}");
                (base.child(name(text.clone())), text, Some(format!("summary-refused-{i}")))
            }
            Row::LeftOut(i) => {
                let Some(log) = summary.and_then(|(counted, _)| counted.left_out.get(i)) else {
                    return base.into_any_element();
                };
                let text = format!("{log}: {}", words::NOT_DESCRIBED);
                (base.child(name(text.clone())), text, Some(format!("summary-left-out-{i}")))
            }
            Row::Log(i) => {
                let Some(log) = self.logs.get(i) else { return base.into_any_element() };
                let cells = words::log_cells(log, self.sized.get(&log.name), self.is_sizing);
                let spoken = words::log_spoken(&log.name.0, &cells);
                let element = base.child(name(log.name.0.to_string())).children(columns(cells));
                (element, spoken, Some(format!("summary-log-{i}")))
            }
            Row::Seen(i) => {
                let Some(seen) = self.seen.get(i) else { return base.into_any_element() };
                let text = words::seen(seen);
                (base.child(name(text.clone())), text, Some(format!("summary-seen-{i}")))
            }
            Row::Note(section) => {
                let text = self.note(section);
                (base.text_color(muted).child(name(text.clone())), text, None)
            }
        };

        let is_chosen = self.chosen == Some(row);
        element
            .role(Role::ListItem)
            .aria_label(spoken)
            .when_some(selector, |element, selector| element.debug_selector(move || selector))
            .when(row.can_be_chosen(), |element| {
                element
                    .aria_selected(is_chosen)
                    .hover(move |style| style.bg(hover))
                    .when(is_chosen, |element| element.bg(active).child(look::mark(cx)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.chosen = Some(row);
                        this.focus.focus(window, cx);
                        this.activate(row, cx);
                    }))
            })
            .into_any_element()
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> Div {
        let stop = self.counting.is_some().then(|| {
            Button::new("event-summary-stop")
                .debug_selector(|| "event-summary-stop".into())
                .outline()
                .small()
                .label(words::STOP)
                .accessibility_label(words::STOP)
                .tooltip(words::STOP_HINT)
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        });
        let refresh = Button::new("event-summary-refresh")
            .debug_selector(|| "event-summary-refresh".into())
            .outline()
            .small()
            .label(words::REFRESH)
            .accessibility_label(words::REFRESH)
            .tooltip(words::REFRESH_HINT)
            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)));
        h_flex()
            .w_full()
            .flex_none()
            .px_3()
            .py_2()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(self.headline()).id("event-summary-headline").text_sm()),
            )
            .children(stop)
            .child(refresh)
    }

    fn render_notices(&self, cx: &App) -> Vec<Div> {
        let Some(Counted { result: Ok(summary), left_out, .. }) = &self.counted else { return Vec::new() };
        let mut notices = Vec::new();
        let not_counted = summary.refused.len() + left_out.len();
        if not_counted > 0 {
            let mut text = words::not_counted(not_counted);
            if summary.refused.iter().any(|(log, _)| log.0.eq_ignore_ascii_case(SECURITY)) {
                text.push(' ');
                text.push_str(words::SECURITY_NEEDS_RIGHTS);
            }
            notices.push(("event-summary-not-counted", text));
        }
        if summary.unreadable > 0 {
            notices.push(("event-summary-unreadable", words::unreadable(summary.unreadable)));
        }
        notices
            .into_iter()
            .map(|(id, text)| {
                div()
                    .flex_none()
                    .px_3()
                    .pt_2()
                    .debug_selector(move || id.into())
                    .child(look::notice(id, text, true, cx))
            })
            .collect()
    }
}

/// The events of one line: its source and number, and its level as a filter can say it.
fn open_kind(level: Level, kind: &SummaryKind) -> SummaryEvent {
    let (levels, keywords) = match level {
        Level::Critical => (vec![FilterLevel::Critical], 0),
        Level::Error => (vec![FilterLevel::Error], 0),
        Level::Warning => (vec![FilterLevel::Warning], 0),
        Level::Information => (vec![FilterLevel::Information], 0),
        Level::Verbose => (vec![FilterLevel::Verbose], 0),
        // The audits are told by their keywords, not by their level.
        Level::AuditSuccess => (Vec::new(), AUDIT_SUCCESS),
        Level::AuditFailure => (Vec::new(), AUDIT_FAILURE),
        Level::Other(_) => (Vec::new(), 0),
    };
    // Windows numbers events with 16 bits.
    let include = u16::try_from(kind.id).ok().map(IdRange::single).into_iter().collect();
    SummaryEvent::OpenKind {
        log: LogName(kind.log.clone()),
        filter: Box::new(Filter {
            levels,
            keywords,
            sources: vec![kind.source.to_string()],
            event_ids: EventIds { include, exclude: Vec::new() },
            ..Default::default()
        }),
    }
}

impl Render for SummaryPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = uniform_list(
            "event-summary-list",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.scroll);

        let rows = div()
            .id("event-summary-rows")
            .role(Role::List)
            .aria_label(words::PAGE)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(list)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(Scrollbar::width())
                    .child(Scrollbar::vertical(&self.scroll).viewport_from_layout()),
            );

        v_flex()
            .size_full()
            .min_w_0()
            .debug_selector(|| "event-summary".into())
            .child(self.render_bar(cx))
            .children(self.render_notices(cx))
            .child(rows)
    }
}
