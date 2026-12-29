//! The search of a text among the events: as it is typed, only those that have it stay in the list. The lines are
//! looked at here, on a background thread; the sentences by the reader of the logs.

use crate::{
    event_logs::{EventLogs, table, words},
    look,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    live_region::LiveRegion,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{event_find::Wanted, source::Problem};
use rsvc_engine::{Finding, LogRequest, Reading};
use std::{collections::HashSet, time::Duration};

/// Wait after typing stops before looking.
const TYPING_DELAY: Duration = Duration::from_millis(250);

/// Which of the events left in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Next,
    Previous,
}

/// What the bar says about the search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum FindState {
    #[default]
    Idle,
    /// Until typing stops and the lines are all read.
    Waiting,
    /// Looking at the lines.
    Starting,
    /// Looking at the sentences.
    Asking {
        looked: usize,
        total: usize,
    },
    Done {
        shown: usize,
        unreadable: usize,
        read: Option<usize>,
    },
    Stopped,
    Failed(Problem),
}

impl FindState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Waiting | Self::Starting | Self::Asking { .. })
    }

    /// What to say, and whether it is a problem.
    pub fn message(&self) -> Option<(String, bool)> {
        let text = match self {
            Self::Idle => return None,
            Self::Waiting => words::FIND_WAITS.into(),
            Self::Starting => words::FINDING.into(),
            Self::Asking { looked, total } => words::finding(*looked, *total),
            Self::Done { shown, unreadable, read } => words::found_events(*shown, *unreadable, *read),
            Self::Stopped => words::FIND_STOPPED.into(),
            Self::Failed(problem) => return Some((words::find_failed(problem), true)),
        };
        Some((text, false))
    }
}

pub(super) struct FindBar {
    input: Entity<InputState>,
    /// Which search it is: the answers to the ones before are dropped.
    run: u64,
    state: FindState,
    /// The events that have the text, so far.
    matched: HashSet<u64>,
    delay: Duration,
    _starting: Task<()>,
    _typing: Subscription,
}

impl FindBar {
    pub fn new(window: &mut Window, cx: &mut Context<EventLogs>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(words::FIND_TEXT));
        let typing = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.on_typed(cx);
            }
        });
        Self {
            input,
            run: 0,
            state: FindState::Idle,
            matched: HashSet::new(),
            delay: TYPING_DELAY,
            _starting: Task::ready(()),
            _typing: typing,
        }
    }
}

impl EventLogs {
    #[cfg(test)]
    pub(crate) fn find_state(&self) -> &FindState {
        &self.find.state
    }

    #[cfg(test)]
    pub(crate) fn set_find_delay(&mut self, delay: Duration) {
        self.find.delay = delay;
    }

    fn wanted(&self, cx: &App) -> Option<Wanted> {
        Wanted::new(&self.find.input.read(cx).value())
    }

    fn on_typed(&mut self, cx: &mut Context<Self>) {
        self.stop_find(FindState::Idle);
        if self.wanted(cx).is_none() {
            self.show_found(None, cx);
        } else {
            // What was found stays in the list until the new text has been looked for.
            self.find.state = FindState::Waiting;
            let delay = self.find.delay;
            self.find._starting = cx.spawn(async move |this, cx| {
                if !delay.is_zero() {
                    cx.background_executor().timer(delay).await;
                }
                this.update(cx, |this, cx| this.start_find(cx)).ok();
            });
        }
        cx.notify();
    }

    /// The keyboard to the box, with what is written in it chosen, or to that of the logs if none is open.
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_log.is_none() {
            self.filter.update(cx, |filter, cx| filter.focus(window, cx));
            return;
        }
        self.find.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    /// F3 and Shift+F3 also when the keyboard is elsewhere.
    pub(crate) fn find_or_open(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        if self.wanted(cx).is_some() {
            self.go_to_match(way, cx);
        } else {
            self.open_find(window, cx);
        }
    }

    /// Esc: first it stops, then it empties the box, then it leaves it. False: there was nothing to do.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.find.state.is_running() {
            self.stop_find(FindState::Stopped);
        } else if !self.find.input.read(cx).value().is_empty() {
            self.find.input.update(cx, |input, cx| input.set_value("", window, cx));
            self.on_typed(cx);
        } else if self.is_typing_to_find(window, cx) {
            self.focus_table(window, cx);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    /// Enter and Shift+Enter, in this box and in that of the logs.
    pub(super) fn on_enter(&mut self, way: Way, window: &Window, cx: &mut Context<Self>) {
        if self.is_typing_to_find(window, cx) {
            self.go_to_match(way, cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn is_typing_to_find(&self, window: &Window, cx: &App) -> bool {
        self.open_log.is_some() && self.find.input.focus_handle(cx).contains_focused(window, cx)
    }

    /// The next or previous event of those left, starting again from the other end.
    pub(crate) fn go_to_match(&mut self, way: Way, cx: &mut Context<Self>) {
        if self.wanted(cx).is_none() {
            return;
        }
        // Enter does not wait for the typing to be over, and looks again after a stop.
        if matches!(self.find.state, FindState::Waiting | FindState::Stopped) {
            self.restart_find(cx);
            return;
        }
        let target = {
            let table = self.table.read(cx);
            let delegate = table.delegate();
            let from = self.nav_anchor(table, cx);
            match way {
                Way::Next => from
                    .and_then(|row| delegate.next_event_row(row))
                    .or_else(|| (0..delegate.row_count()).find(|row| delegate.event_at(*row).is_some())),
                Way::Previous => from
                    .and_then(|row| delegate.prev_event_row(row))
                    .or_else(|| (0..delegate.row_count()).rfind(|row| delegate.event_at(*row).is_some())),
            }
        };
        if let Some(row) = target {
            self.table.update(cx, |table, cx| {
                table.set_selected_row(row, cx);
                table.scroll_to_row(row, cx);
            });
        }
    }

    /// Whatever is being looked for is abandoned. What was found stays in the list.
    pub(super) fn stop_find(&mut self, state: FindState) {
        if matches!(self.find.state, FindState::Asking { .. }) {
            (self.send)(LogRequest::CancelFind);
        }
        self.find.run += 1;
        self.find._starting = Task::ready(());
        self.find.state = state;
    }

    pub(super) fn find_state_allows_restart(&self) -> bool {
        self.find.state != FindState::Stopped
    }

    /// The list has changed: what is written is looked for again.
    pub(super) fn restart_find(&mut self, cx: &mut Context<Self>) {
        if self.wanted(cx).is_some() {
            self.stop_find(FindState::Waiting);
            self.start_find(cx);
            cx.notify();
        }
    }

    /// Starts the search that waits, if the lines are all there. Called again when they may have become so.
    pub(super) fn start_find(&mut self, cx: &mut Context<Self>) {
        if self.find.state != FindState::Waiting || self.reading == Reading::Going {
            return;
        }
        let Some(wanted) = self.wanted(cx) else {
            return;
        };
        let list = self.table.read(cx).delegate();
        let (lines, order, columns) = (list.shared_lines(), list.order(), list.columns().to_vec());
        self.find.state = FindState::Starting;
        let run = self.find.run;
        let looking = {
            let wanted = wanted.clone();
            cx.background_executor().spawn(async move {
                let (mut matched, mut ask) = (HashSet::new(), Vec::new());
                // In the order of the list, so that the first ones shown are the first looked at.
                let count = order.as_ref().map_or(lines.len(), Vec::len);
                let at = |place: usize| order.as_ref().map_or(place, |order| order[place] as usize);
                for line in (0..count).filter_map(|place| lines.get(at(place))) {
                    if wanted.is_in_line(line, &columns) {
                        matched.insert(line.number);
                    } else {
                        ask.push(line.number);
                    }
                }
                (matched, ask)
            })
        };
        self.find._starting = cx.spawn(async move |this, cx| {
            let (matched, ask) = looking.await;
            this.update(cx, |this, cx| {
                if this.find.run == run {
                    this.ask_sentences(wanted, matched, ask, cx);
                }
            })
            .ok();
        });
    }

    fn ask_sentences(
        &mut self,
        wanted: Wanted,
        matched: HashSet<u64>,
        numbers: Vec<u64>,
        cx: &mut Context<Self>,
    ) {
        self.find.matched = matched;
        let total = numbers.len();
        if total == 0 {
            self.end_find(0, cx);
        } else {
            self.find.state = FindState::Asking { looked: 0, total };
            (self.send)(LogRequest::Find { find: self.find.run, wanted, numbers });
        }
        self.show_found(Some(self.find.matched.clone()), cx);
    }

    pub(super) fn on_find(
        &mut self,
        find: u64,
        looked: usize,
        unreadable: usize,
        state: Finding,
        cx: &mut Context<Self>,
    ) {
        let FindState::Asking { total, .. } = self.find.state else {
            return;
        };
        if find != self.find.run {
            return;
        }
        let (found, done) = match state {
            Finding::Going(found) => (found, false),
            Finding::Done(found) => (found, true),
            Finding::Failed(problem) => {
                self.find.state = FindState::Failed(problem);
                cx.notify();
                return;
            }
        };
        let is_more = !found.is_empty();
        self.find.matched.extend(found);
        if done {
            self.end_find(unreadable, cx);
        } else {
            self.find.state = FindState::Asking { looked, total };
        }
        if is_more {
            self.show_found(Some(self.find.matched.clone()), cx);
        }
        cx.notify();
    }

    fn end_find(&mut self, unreadable: usize, cx: &App) {
        let is_partial = matches!(self.reading, Reading::Paused | Reading::UserPaused | Reading::Failed(_));
        let read = is_partial.then(|| self.table.read(cx).delegate().lines().len());
        self.find.state = FindState::Done { shown: self.find.matched.len(), unreadable, read };
    }

    fn show_found(&mut self, found: Option<HashSet<u64>>, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            if found.is_none() && !table.delegate().is_searched() {
                return;
            }
            table.delegate_mut().set_found(found);
            table::refresh(table, cx);
            if !table.delegate().missing_visible().is_empty() {
                table.delegate_mut().schedule_sentences(cx);
            }
            cx.notify();
        });
        cx.notify();
    }

    pub(super) fn render_find(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.open_log.as_ref()?;
        let theme = cx.theme();
        let is_running = self.find.state.is_running();
        let (message, is_problem) = self.find.state.message().unwrap_or_default();
        let step = |id: &'static str, icon: IconName, hint: &'static str, way: Way| {
            Button::new(id)
                .debug_selector(move || id.into())
                .outline()
                .icon(icon)
                .accessibility_label(hint)
                .tooltip(hint)
                .on_click(cx.listener(move |this, _, _, cx| this.go_to_match(way, cx)))
        };
        let previous = step("find-previous", IconName::ChevronUp, words::FIND_PREVIOUS, Way::Previous);
        let next = step("find-next", IconName::ChevronDown, words::FIND_NEXT, Way::Next);
        let stop = Button::new("find-stop")
            .debug_selector(|| "find-stop".into())
            .outline()
            .label(words::STOP)
            .accessibility_label(words::STOP_FINDING)
            .tooltip(words::STOP_FINDING)
            .on_click(cx.listener(|this, _, window, cx| {
                this.stop_find(FindState::Stopped);
                // This button goes away: the keyboard needs another place.
                this.find.input.update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            }));
        Some(
            h_flex()
                .debug_selector(|| "find-bar".into())
                .flex_1()
                .min_w(px(230.))
                .gap_1()
                .items_center()
                .child(
                    div().w(look::SEARCH_WIDTH).min_w(px(120.)).child(
                        Input::new(&self.find.input)
                            .aria_label(words::FIND_TEXT)
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground)),
                    ),
                )
                .child(previous)
                .child(next)
                .when(is_running, |bar| bar.child(stop))
                .child(div().flex_1().min_w_0().child(
                    // Always there: a screen reader only says what changes in it.
                    LiveRegion::new("find-message", message).truncate().text_sm().text_color(if is_problem {
                        theme.danger
                    } else {
                        theme.muted_foreground
                    }),
                )),
        )
    }
}
