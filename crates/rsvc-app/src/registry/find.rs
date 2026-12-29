//! Find bar and virtualized search results state for the Registry tab.

use crate::{look, registry::words};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    label::Label,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::registry::{
    find::{Found, MAX_FOUND, Query, What},
    path::{KeyPath, Name, Root},
};
use rsvc_engine::registry_long::Job;
use std::{collections::VecDeque, rc::Rc};

/// Key context for the Find bar so `Enter`, `Escape`, and `Down` are handled here before `MainWindow`.
pub const FIND_CONTEXT: &str = "RegistryFind";
/// Key context for the Find text input.
pub const IN_FIND_INPUT: &str = "RegistryFind > Input";
/// Key context for the Find results list.
pub const IN_FIND_RESULTS: &str = "RegistryFindResults";

/// Uniform row height for the virtualized results list.
pub const RESULT_ROW_HEIGHT: Pixels = px(24.);

/// User interaction with controls inside the Find bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindBarAction {
    ToggleKeys(bool),
    ToggleValues(bool),
    ToggleData(bool),
    ToggleWhole(bool),
    SetFromStart(bool),
    StartOrStop,
    Prev,
    Next,
    Close,
}

pub type FindBarHandler = Rc<dyn Fn(FindBarAction, &mut Window, &mut App)>;
pub type ResultClickHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// State of the Find bar and its running or completed search.
pub struct FindState {
    pub open: bool,
    pub input: Entity<InputState>,
    pub keys: bool,
    pub values: bool,
    pub data: bool,
    pub whole: bool,
    pub from_start: bool,
    pub running: bool,
    pub ever_ran: bool,
    pub done: bool,
    pub stopped: bool,
    pub reached_limit: bool,
    pub active_job_id: Option<u64>,
    remaining_roots: VecDeque<Root>,
    active_query: Option<Query>,
    pub results: Vec<Found>,
    pub selected: Option<usize>,
    pub scroll: UniformListScrollHandle,
    pub results_focus: FocusHandle,
    base_keys_read: usize,
    cur_keys_read: usize,
    pub closed: usize,
    pub not_searched: usize,
}

impl FindState {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(words::FIND_PLACEHOLDER));
        Self {
            open: false,
            input,
            keys: true,
            values: true,
            data: true,
            whole: false,
            from_start: false,
            running: false,
            ever_ran: false,
            done: false,
            stopped: false,
            reached_limit: false,
            active_job_id: None,
            remaining_roots: VecDeque::new(),
            active_query: None,
            results: Vec::new(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            results_focus: cx.focus_handle(),
            base_keys_read: 0,
            cur_keys_read: 0,
            closed: 0,
            not_searched: 0,
        }
    }

    /// Opens the Find bar and focuses its text box with the current query selected.
    pub fn open_and_focus(&mut self, window: &mut Window, cx: &mut App) {
        self.open = true;
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// Whether the results panel below the values/details panes should be shown.
    pub fn has_results_panel(&self) -> bool {
        self.open && (self.running || self.ever_ran)
    }

    /// Total keys read across all roots of the current search.
    pub fn keys_read(&self) -> usize {
        self.base_keys_read.saturating_add(self.cur_keys_read)
    }

    /// Whether the current Find inputs form a runnable query.
    pub fn can_start(&self, cx: &App) -> bool {
        !self.input.read(cx).value().is_empty() && (self.keys || self.values || self.data)
    }

    /// Starts a new search from `selected_key` (or across all five roots when `from_start` is true).
    /// Returns the first `Job::Find` to send to the long worker, or `None` if the query is invalid.
    pub fn start(&mut self, selected_key: &KeyPath, next_id: &mut u64, cx: &App) -> Option<Job> {
        let text = self.input.read(cx).value().to_string();
        let query = Query { text, keys: self.keys, values: self.values, data: self.data, whole: self.whole };
        if query.text.is_empty() || (!query.keys && !query.values && !query.data) {
            return None;
        }
        self.results.clear();
        self.selected = None;
        self.ever_ran = true;
        self.done = false;
        self.stopped = false;
        self.reached_limit = false;
        self.base_keys_read = 0;
        self.cur_keys_read = 0;
        self.closed = 0;
        self.not_searched = 0;
        self.remaining_roots.clear();
        self.active_query = Some(query.clone());

        let first = if self.from_start {
            self.remaining_roots.extend(Root::ALL[1..].iter().copied());
            KeyPath::root(Root::ALL[0])
        } else {
            selected_key.clone()
        };
        let id = alloc_id(next_id);
        self.active_job_id = Some(id);
        self.running = true;
        Some(Job::Find { id, from: first, query })
    }

    /// Stops an active search, keeping any results found so far.
    pub fn stop(&mut self) -> Option<Job> {
        if !self.running {
            return None;
        }
        let id = self.active_job_id.take();
        self.base_keys_read = self.base_keys_read.saturating_add(self.cur_keys_read);
        self.cur_keys_read = 0;
        self.running = false;
        self.done = true;
        self.stopped = true;
        self.remaining_roots.clear();
        id.map(Job::Stop)
    }

    /// Closes the Find bar, stopping any active search and dropping all results.
    pub fn close(&mut self) -> Option<Job> {
        let job = self.stop();
        self.open = false;
        self.ever_ran = false;
        self.done = false;
        self.stopped = false;
        self.reached_limit = false;
        self.active_job_id = None;
        self.active_query = None;
        self.results.clear();
        self.selected = None;
        self.base_keys_read = 0;
        self.cur_keys_read = 0;
        self.closed = 0;
        self.not_searched = 0;
        job
    }

    /// Handles a batch of matches from the long worker. Ignores answers for old job IDs and never
    /// moves the current selection. Returns `Some(Job::Stop(id))` if the 10,000-match cap is reached.
    pub fn on_found(&mut self, id: u64, found: Vec<Found>, keys_read: usize) -> Option<Job> {
        if self.active_job_id != Some(id) {
            return None;
        }
        self.cur_keys_read = keys_read;
        let room = MAX_FOUND.saturating_sub(self.results.len());
        if found.len() <= room {
            self.results.extend(found);
            return None;
        }
        self.results.extend(found.into_iter().take(room));
        self.base_keys_read = self.base_keys_read.saturating_add(self.cur_keys_read);
        self.cur_keys_read = 0;
        self.reached_limit = true;
        self.running = false;
        self.done = true;
        self.active_job_id = None;
        self.remaining_roots.clear();
        Some(Job::Stop(id))
    }

    /// Handles completion of one root's search. For "From the start", returns the next root's `Job::Find`
    /// with a fresh job ID while accumulating totals across all roots.
    #[allow(clippy::too_many_arguments)]
    pub fn on_done(
        &mut self,
        id: u64,
        keys_read: usize,
        closed: usize,
        not_searched: usize,
        reached_limit: bool,
        stopped: bool,
        next_id: &mut u64,
    ) -> Option<Job> {
        if self.active_job_id != Some(id) {
            return None;
        }
        self.base_keys_read = self.base_keys_read.saturating_add(keys_read);
        self.cur_keys_read = 0;
        self.closed = self.closed.saturating_add(closed);
        self.not_searched = self.not_searched.saturating_add(not_searched);
        self.active_job_id = None;

        if stopped {
            self.running = false;
            self.done = true;
            self.stopped = true;
            self.remaining_roots.clear();
            return None;
        }
        if reached_limit || self.results.len() >= MAX_FOUND {
            self.running = false;
            self.done = true;
            self.reached_limit = true;
            self.remaining_roots.clear();
            return None;
        }
        if let Some(next_root) = self.remaining_roots.pop_front()
            && let Some(query) = self.active_query.clone()
        {
            let new_id = alloc_id(next_id);
            self.active_job_id = Some(new_id);
            return Some(Job::Find { id: new_id, from: KeyPath::root(next_root), query });
        }
        self.running = false;
        self.done = true;
        None
    }

    /// Moves to the next (`forward = true`, F3) or previous (`forward = false`, Shift+F3) result.
    pub fn step(&mut self, forward: bool) -> Option<Found> {
        let len = self.results.len();
        if len == 0 {
            return None;
        }
        let next = match (self.selected, forward) {
            (None, true) => 0,
            (None, false) => len - 1,
            (Some(ix), true) => (ix + 1) % len,
            (Some(ix), false) => {
                if ix == 0 {
                    len - 1
                } else {
                    ix - 1
                }
            }
        };
        self.select(next)
    }

    /// Selects result `ix`, scrolls it into view, and returns a clone of the match.
    pub fn select(&mut self, ix: usize) -> Option<Found> {
        let found = self.results.get(ix)?.clone();
        self.selected = Some(ix);
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        Some(found)
    }

    /// Moves the highlight inside the results list without triggering a jump.
    pub fn move_selection(&mut self, delta: isize) {
        let len = self.results.len();
        if len == 0 {
            return;
        }
        let next = match self.selected {
            None if delta >= 0 => 0,
            None => len - 1,
            Some(ix) => ix.saturating_add_signed(delta).min(len - 1),
        };
        self.selected = Some(next);
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
    }

    /// Summary text shown beneath the results list.
    pub fn summary(&self) -> String {
        if self.running {
            words::find_searching(self.keys_read(), self.results.len())
        } else {
            words::find_summary(
                self.keys_read(),
                self.results.len(),
                self.closed,
                self.not_searched,
                self.reached_limit,
                self.stopped,
            )
        }
    }

    /// Renders the Find controls row placed directly beneath the address bar.
    pub fn render_bar(&self, on_action: FindBarHandler, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let can_start = self.can_start(cx);
        let has_results = !self.results.is_empty();

        // What to look at, as the filters of the other pages: buttons that stay down.
        let mk_toggle =
            |id: &'static str, label: &'static str, checked: bool, make: fn(bool) -> FindBarAction| {
                let on_action = on_action.clone();
                let button = Button::new(id)
                    .debug_selector(move || id.into())
                    .label(label)
                    .accessibility_label(label)
                    .selected(checked)
                    .toggled(checked)
                    .on_click(move |_, window, cx| on_action(make(!checked), window, cx));
                if checked { look::evident(button, cx) } else { button }
            };
        let looked_at = ButtonGroup::new("reg-find-look")
            .outline()
            .child(mk_toggle("reg-find-keys", words::FIND_KEYS, self.keys, FindBarAction::ToggleKeys))
            .child(mk_toggle("reg-find-values", words::FIND_VALUES, self.values, FindBarAction::ToggleValues))
            .child(mk_toggle("reg-find-data", words::FIND_DATA, self.data, FindBarAction::ToggleData));
        let whole = ButtonGroup::new("reg-find-match").outline().child(mk_toggle(
            "reg-find-whole",
            words::FIND_WHOLE,
            self.whole,
            FindBarAction::ToggleWhole,
        ));

        let scope = {
            let to_key = on_action.clone();
            let to_start = on_action.clone();
            let from_key_btn = Button::new("reg-find-from-key")
                .debug_selector(|| "reg-find-from-key".into())
                .label(words::FIND_FROM_KEY)
                .selected(!self.from_start)
                .toggled(!self.from_start)
                .on_click(move |_, window, cx| {
                    to_key(FindBarAction::SetFromStart(false), window, cx);
                });
            let from_start_btn = Button::new("reg-find-from-start")
                .debug_selector(|| "reg-find-from-start".into())
                .label(words::FIND_FROM_START)
                .selected(self.from_start)
                .toggled(self.from_start)
                .on_click(move |_, window, cx| {
                    to_start(FindBarAction::SetFromStart(true), window, cx);
                });
            ButtonGroup::new("reg-find-scope")
                .outline()
                .child(if !self.from_start { look::evident(from_key_btn, cx) } else { from_key_btn })
                .child(if self.from_start { look::evident(from_start_btn, cx) } else { from_start_btn })
        };

        let action_btn = {
            let on_action = on_action.clone();
            let btn = Button::new("reg-find-go").debug_selector(|| "reg-find-go".into());
            let btn = if self.running {
                btn.danger().icon(IconName::Square).label(words::FIND_STOP)
            } else {
                look::evident(btn, cx).icon(IconName::Search).label(words::FIND).disabled(!can_start)
            };
            btn.on_click(move |_, window, cx| on_action(FindBarAction::StartOrStop, window, cx))
        };

        let prev_btn = {
            let on_action = on_action.clone();
            Button::new("reg-find-prev")
                .debug_selector(|| "reg-find-prev".into())
                .outline()
                .icon(IconName::ChevronUp)
                .tooltip(words::FIND_PREV_HINT)
                .accessibility_label(words::FIND_PREV_HINT)
                .disabled(!has_results)
                .on_click(move |_, window, cx| on_action(FindBarAction::Prev, window, cx))
        };

        let next_btn = {
            let on_action = on_action.clone();
            Button::new("reg-find-next")
                .debug_selector(|| "reg-find-next".into())
                .outline()
                .icon(IconName::ChevronDown)
                .tooltip(words::FIND_NEXT_HINT)
                .accessibility_label(words::FIND_NEXT_HINT)
                .disabled(!has_results)
                .on_click(move |_, window, cx| on_action(FindBarAction::Next, window, cx))
        };

        let close_btn = {
            let on_action = on_action.clone();
            Button::new("reg-find-close")
                .debug_selector(|| "reg-find-close".into())
                .ghost()
                .icon(IconName::Close)
                .tooltip(words::FIND_CLOSE_HINT)
                .accessibility_label(words::FIND_CLOSE_HINT)
                .on_click(move |_, window, cx| on_action(FindBarAction::Close, window, cx))
        };

        h_flex()
            .id("reg-find-bar")
            .key_context(FIND_CONTEXT)
            .w_full()
            .px_3()
            .py_1p5()
            .gap_2()
            .items_center()
            .flex_wrap()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border)
            .child(
                div().w(look::SEARCH_WIDTH).min_w(px(120.)).child(
                    Input::new(&self.input)
                        .aria_label(words::FIND)
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground)),
                ),
            )
            .child(looked_at)
            .child(whole)
            .child(scope)
            .child(action_btn)
            .child(prev_btn)
            .child(next_btn)
            .child(div().flex_1())
            .child(close_btn)
            .into_any_element()
    }
}

/// Allocates the next non-zero job ID.
pub fn alloc_id(next_id: &mut u64) -> u64 {
    *next_id = next_id.saturating_add(1);
    *next_id
}

/// Column text for a match's `What` field: `(found_in_label, value_name)`.
pub fn format_what(what: &What) -> (&'static str, String) {
    match what {
        What::Key => (words::FIND_WHAT_KEY, String::new()),
        What::Value(name) => (words::FIND_WHAT_VALUE, words::value_name(name)),
        What::Data(name) => (words::FIND_WHAT_DATA, words::value_name(name)),
    }
}

/// Returns the value name to select after jumping to a search result, if the match was on a value.
pub fn value_of(what: &What) -> Option<Name> {
    match what {
        What::Key => None,
        What::Value(name) | What::Data(name) => Some(name.clone()),
    }
}

/// Renders the column header row above the virtualized search results list.
pub fn render_results_header(cx: &App) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .w_full()
        .px_3()
        .py_1()
        .gap_2()
        .bg(theme.table_head)
        .border_b_1()
        .border_color(theme.border)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.table_head_foreground)
        .child(div().flex_1().min_w_0().child(words::FIND_COL_KEY))
        .child(div().w(px(104.)).flex_none().child(words::FIND_COL_IN))
        .child(div().w(px(180.)).flex_none().child(words::FIND_COL_NAME))
        .into_any_element()
}

/// Renders one visible row of the virtualized search results list.
pub fn render_result_row(
    ix: usize,
    found: &Found,
    selected: bool,
    on_click: ResultClickHandler,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let key_text = words::visible_path(&found.key);
    let (what_label, name_text) = format_what(&found.what);
    let a11y = if name_text.is_empty() {
        format!("{key_text}, {what_label}")
    } else {
        format!("{key_text}, {what_label}, {name_text}")
    };
    let hover = theme.list_hover;

    h_flex()
        .id(("reg-find-row", ix))
        .test_support()
        .debug_selector(move || format!("reg-find-row-{ix}"))
        .role(Role::ListItem)
        .aria_label(a11y)
        .aria_selected(selected)
        .relative()
        .w_full()
        .h(RESULT_ROW_HEIGHT)
        .px_3()
        .gap_2()
        .items_center()
        .text_xs()
        .text_color(theme.foreground)
        .when(selected, |this| this.bg(theme.list_active).child(look::mark(cx)))
        .when(!selected && !ix.is_multiple_of(2), |this| this.bg(theme.table_even))
        .hover(move |this| if selected { this } else { this.bg(hover) })
        .child(div().flex_1().min_w_0().truncate().child(key_text))
        .child(div().w(px(104.)).flex_none().text_color(theme.muted_foreground).child(what_label))
        .child(div().w(px(180.)).flex_none().truncate().child(name_text))
        .on_click(move |_, window, cx| on_click(ix, window, cx))
        .into_any_element()
}

/// Renders the summary bar beneath the results list.
pub fn render_summary_bar(summary: String, cx: &App) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .w_full()
        .px_3()
        .py_1()
        .bg(theme.status_bar)
        .border_t_1()
        .border_color(theme.border)
        .child(Label::new(summary).id("reg-find-summary").text_xs().text_color(theme.muted_foreground))
        .into_any_element()
}
