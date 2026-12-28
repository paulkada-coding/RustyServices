//! The search of a text among the events: its bar, and going to the event found. The lines are looked at here, on
//! a background thread; the sentences by the reader of the logs.

use crate::event_logs::{EventLogs, table, words};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    live_region::LiveRegion,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    event_find::{self, Search, Wanted, Way},
    source::Problem,
};
use rsvc_engine::{Finding, LogRequest, Reading};

/// What the bar says about the search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum FindState {
    #[default]
    Idle,
    /// Until the lines are all read and in their order.
    Waiting(Wanted, Way),
    /// Looking at the lines.
    Starting,
    /// Looking at the sentences.
    Asking {
        looked: usize,
        total: usize,
    },
    Found {
        after_turn: Option<Way>,
    },
    Nowhere {
        unreadable: usize,
        read: Option<usize>,
    },
    Stopped,
    Failed(Problem),
}

impl FindState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Waiting(..) | Self::Starting | Self::Asking { .. })
    }

    /// What to say, and whether it is a problem.
    pub fn message(&self) -> Option<(String, bool)> {
        let text = match self {
            Self::Idle | Self::Found { after_turn: None } => return None,
            Self::Waiting(..) => words::FIND_WAITS.into(),
            Self::Starting => words::FINDING.into(),
            Self::Asking { looked, total } => words::finding(*looked, *total),
            Self::Found { after_turn: Some(Way::Next) } => words::FROM_THE_TOP.into(),
            Self::Found { after_turn: Some(Way::Previous) } => words::FROM_THE_BOTTOM.into(),
            Self::Nowhere { unreadable, read } => words::found_nowhere(*unreadable, *read),
            Self::Stopped => words::FIND_STOPPED.into(),
            Self::Failed(problem) => return Some((words::find_failed(problem), true)),
        };
        Some((text, false))
    }
}

pub(super) struct FindBar {
    input: Entity<InputState>,
    is_open: bool,
    /// Which search it is: the answers to the ones before are dropped.
    run: u64,
    state: FindState,
    way: Way,
    /// Without its numbers, which are with the reader.
    search: Search,
    _starting: Task<()>,
    _typing: Subscription,
}

impl FindBar {
    pub fn new(window: &mut Window, cx: &mut Context<EventLogs>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(words::FIND_TEXT));
        let typing = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.stop_find(FindState::Idle);
                cx.notify();
            }
        });
        Self {
            input,
            is_open: false,
            run: 0,
            state: FindState::Idle,
            way: Way::Next,
            search: Search::default(),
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

    /// The bar, with what is written in it chosen, or the search of a log if none is open.
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_log.is_none() {
            self.filter.update(cx, |filter, cx| filter.focus(window, cx));
            return;
        }
        self.find.is_open = true;
        self.find.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    /// F3 and Shift+F3 also when the keyboard is elsewhere.
    pub(crate) fn find_or_open(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_open && Wanted::new(&self.find.input.read(cx).value()).is_some() {
            self.find(way, cx);
        } else {
            self.open_find(window, cx);
        }
    }

    /// Esc: first it stops, then it closes. False: there was nothing to stop or close.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.find.is_open {
            return false;
        }
        if self.find.state.is_running() {
            self.stop_find(FindState::Stopped);
        } else {
            self.find.is_open = false;
            self.find.state = FindState::Idle;
            self.focus_table(window, cx);
        }
        cx.notify();
        true
    }

    /// Enter and Shift+Enter, in this box and in that of the logs.
    pub(super) fn on_enter(&mut self, way: Way, window: &Window, cx: &mut Context<Self>) {
        if self.is_typing_to_find(window, cx) {
            self.find(way, cx);
        } else {
            cx.propagate();
        }
    }

    pub(super) fn is_typing_to_find(&self, window: &Window, cx: &App) -> bool {
        self.find.is_open && self.find.input.focus_handle(cx).contains_focused(window, cx)
    }

    /// Whatever is being looked for is abandoned.
    pub(super) fn stop_find(&mut self, state: FindState) {
        if matches!(self.find.state, FindState::Asking { .. }) {
            (self.send)(LogRequest::CancelFind);
        }
        self.find.run += 1;
        self.find._starting = Task::ready(());
        self.find.state = state;
    }

    /// The order of the list is about to change, and with it what comes next.
    pub(super) fn stop_find_in_old_order(&mut self) {
        if matches!(self.find.state, FindState::Starting | FindState::Asking { .. }) {
            self.stop_find(FindState::Stopped);
        }
    }

    pub(crate) fn find(&mut self, way: Way, cx: &mut Context<Self>) {
        let Some(wanted) = Wanted::new(&self.find.input.read(cx).value()) else {
            return;
        };
        self.stop_find(FindState::Waiting(wanted, way));
        self.start_find(cx);
        cx.notify();
    }

    /// Starts the search that waits, if the list is ready. Called again when it may have become so.
    pub(super) fn start_find(&mut self, cx: &mut Context<Self>) {
        let FindState::Waiting(wanted, way) = &self.find.state else {
            return;
        };
        let list = self.table.read(cx).delegate();
        let is_ordered = self.sort.is_some() || self.group_by.is_some();
        if self.reading == Reading::Going || (is_ordered && !list.is_arranged()) {
            return;
        }
        let (wanted, way) = (wanted.clone(), *way);
        let (lines, order, columns) = (list.shared_lines(), list.order(), list.columns().to_vec());
        let from = self.lead.as_ref().map(|line| line.number);
        self.find.way = way;
        self.find.state = FindState::Starting;
        let run = self.find.run;
        let looking = {
            let wanted = wanted.clone();
            cx.background_executor().spawn(async move {
                event_find::search(&lines, order.as_deref(), &columns, &wanted, from, way)
            })
        };
        self.find._starting = cx.spawn(async move |this, cx| {
            let search = looking.await;
            this.update(cx, |this, cx| {
                if this.find.run == run {
                    this.ask_sentences(wanted, search, cx);
                }
            })
            .ok();
        });
    }

    fn ask_sentences(&mut self, wanted: Wanted, mut search: Search, cx: &mut Context<Self>) {
        let numbers = std::mem::take(&mut search.ask);
        let total = numbers.len();
        self.find.search = search;
        if total == 0 {
            self.end_find(None, 0, 0, cx);
            return;
        }
        self.find.state = FindState::Asking { looked: 0, total };
        (self.send)(LogRequest::Find { find: self.find.run, wanted, numbers });
        cx.notify();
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
        match state {
            Finding::Going => self.find.state = FindState::Asking { looked, total },
            Finding::Found(number) => self.end_find(Some(number), looked, unreadable, cx),
            Finding::Nowhere => self.end_find(None, looked, unreadable, cx),
            Finding::Failed(problem) => self.find.state = FindState::Failed(problem),
        }
        cx.notify();
    }

    /// `found`: in a sentence. Otherwise it can be in the line where the search stopped.
    fn end_find(&mut self, found: Option<u64>, looked: usize, unreadable: usize, cx: &mut Context<Self>) {
        let search = &self.find.search;
        // The line comes after all the sentences looked at.
        let place = if found.is_some() { looked } else { looked + 1 };
        let Some(number) = found.or(search.otherwise) else {
            let is_partial =
                matches!(self.reading, Reading::Paused | Reading::UserPaused | Reading::Failed(_));
            let read = is_partial.then(|| self.table.read(cx).delegate().lines().len());
            self.find.state = FindState::Nowhere { unreadable, read };
            cx.notify();
            return;
        };
        self.find.state =
            FindState::Found { after_turn: search.is_after_turn(place).then_some(self.find.way) };
        self.table.update(cx, |table, cx| {
            let Some(row) = table.delegate_mut().reveal_event(number) else {
                return;
            };
            table::refresh(table, cx);
            table.set_selected_row(row, cx);
            table.scroll_to_row(row, cx);
        });
        cx.notify();
    }

    pub(super) fn render_find(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.find.is_open || self.open_log.is_none() {
            return None;
        }
        let theme = cx.theme();
        let is_running = self.find.state.is_running();
        let (message, is_problem) = self.find.state.message().unwrap_or_default();
        let step = |id: &'static str, icon: IconName, hint: &'static str, way: Way| {
            Button::new(id)
                .debug_selector(move || id.into())
                .outline()
                .xsmall()
                .icon(icon)
                .accessibility_label(hint)
                .tooltip(hint)
                .on_click(cx.listener(move |this, _, _, cx| this.find(way, cx)))
        };
        let previous = step("find-previous", IconName::ChevronUp, words::FIND_PREVIOUS, Way::Previous);
        let next = step("find-next", IconName::ChevronDown, words::FIND_NEXT, Way::Next);
        let stop = Button::new("find-stop")
            .debug_selector(|| "find-stop".into())
            .outline()
            .xsmall()
            .label(words::STOP)
            .accessibility_label(words::STOP_FINDING)
            .tooltip(words::STOP_FINDING)
            .on_click(cx.listener(|this, _, window, cx| {
                this.stop_find(FindState::Stopped);
                // This button goes away: the keyboard needs another place.
                this.find.input.update(cx, |input, cx| input.focus(window, cx));
                cx.notify();
            }));
        let close = Button::new("find-close")
            .debug_selector(|| "find-close".into())
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .accessibility_label(words::CLOSE_FIND)
            .tooltip(words::CLOSE_FIND)
            .on_click(cx.listener(|this, _, window, cx| {
                this.stop_find(FindState::Idle);
                this.close_find(window, cx);
            }));
        Some(
            h_flex()
                .debug_selector(|| "find-bar".into())
                .w_full()
                .flex_none()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .bg(theme.muted)
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div().w(px(260.)).child(
                        Input::new(&self.find.input)
                            .small()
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
                ))
                .child(close),
        )
    }
}
