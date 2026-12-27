//! The "Registry" tab (read-only): key tree on the left, values table and details pane on the right,
//! address bar, history, and keyboard/clipboard support.

mod details;
mod tree;
mod values;
pub mod words;

#[cfg(test)]
mod tests;

use crate::{
    icons,
    registry::{
        details::DetailsModel,
        tree::{KeyAction, KeyHandler},
        values::{ValueRow, ValueTable},
    },
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, MoveDown},
    label::Label,
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    resizable::{h_resizable, resizable_panel, v_resizable},
    scroll::ScrollableElement as _,
    table::{DataTable, TableEvent, TableState},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    registry::{
        KeyInfo, MOST_DATA,
        path::{KeyPath, Name, Root},
        tree::{Inside, Tree},
        value::ValueSeen,
    },
    source::{Problem, SourceError},
};
use rsvc_engine::registry::{Answer, Ask};
use std::{
    collections::HashSet,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

const CONTEXT: &str = "Registry";
const IN_TREE: &str = "RegistryTree";
const IN_VALUES: &str = "Registry > DataTable";
const IN_ADDRESS: &str = "Registry > Input";

const MAX_HISTORY: usize = 50;
const STALE_AFTER: Duration = Duration::from_secs(60);
const TYPEAHEAD_WINDOW: Duration = Duration::from_secs(1);

/// Callback invoked by "Open Registry Editor" in the `⋯` menu.
pub type OpenEditor = Rc<dyn Fn(&mut Window, &mut App)>;

actions!(
    registry,
    [
        TreeUp,
        TreeDown,
        TreeLeft,
        TreeRight,
        TreeHome,
        TreeEnd,
        TreePageUp,
        TreePageDown,
        TreeToggle,
        FocusAddress,
        GoToAddress,
        CancelAddress,
        GoBack,
        GoForward,
        FocusNext,
        FocusPrev,
        CopySelected,
    ]
);

/// To be called after `gpui_kit::init` and `MainWindow`'s own bindings so Registry shortcuts win inside
/// the tab.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", TreeUp, Some(IN_TREE)),
        KeyBinding::new("down", TreeDown, Some(IN_TREE)),
        KeyBinding::new("left", TreeLeft, Some(IN_TREE)),
        KeyBinding::new("right", TreeRight, Some(IN_TREE)),
        KeyBinding::new("home", TreeHome, Some(IN_TREE)),
        KeyBinding::new("end", TreeEnd, Some(IN_TREE)),
        KeyBinding::new("pageup", TreePageUp, Some(IN_TREE)),
        KeyBinding::new("pagedown", TreePageDown, Some(IN_TREE)),
        KeyBinding::new("enter", TreeToggle, Some(IN_TREE)),
        KeyBinding::new("ctrl-c", CopySelected, Some(IN_TREE)),
        KeyBinding::new("ctrl-c", CopySelected, Some(IN_VALUES)),
        KeyBinding::new("ctrl-l", FocusAddress, Some(CONTEXT)),
        KeyBinding::new("ctrl-l", FocusAddress, Some(IN_TREE)),
        KeyBinding::new("ctrl-l", FocusAddress, Some(IN_VALUES)),
        KeyBinding::new("ctrl-l", FocusAddress, Some(IN_ADDRESS)),
        KeyBinding::new("alt-d", FocusAddress, Some(CONTEXT)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_TREE)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_VALUES)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_ADDRESS)),
        KeyBinding::new("ctrl-f", FocusAddress, Some(CONTEXT)),
        KeyBinding::new("ctrl-f", FocusAddress, Some(IN_TREE)),
        KeyBinding::new("ctrl-f", FocusAddress, Some(IN_VALUES)),
        KeyBinding::new("ctrl-f", FocusAddress, Some(IN_ADDRESS)),
        // MainWindow binds `enter` and `down` in `MainWindow > Input` for its search box.
        KeyBinding::new("enter", GoToAddress, Some(IN_ADDRESS)),
        KeyBinding::new("down", MoveDown, Some(IN_ADDRESS)),
        KeyBinding::new("escape", CancelAddress, Some(IN_ADDRESS)),
        KeyBinding::new("alt-left", GoBack, Some(CONTEXT)),
        KeyBinding::new("alt-right", GoForward, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(IN_TREE)),
        KeyBinding::new("tab", FocusNext, Some(IN_VALUES)),
        KeyBinding::new("tab", FocusNext, Some(IN_ADDRESS)),
        KeyBinding::new("shift-tab", FocusPrev, Some(CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrev, Some(IN_TREE)),
        KeyBinding::new("shift-tab", FocusPrev, Some(IN_VALUES)),
        KeyBinding::new("shift-tab", FocusPrev, Some(IN_ADDRESS)),
    ]);
}

/// Multi-step navigation driven by the address bar, "Go to …", or Back/Forward into collapsed branches.
#[derive(Clone, Debug)]
struct Jump {
    target: KeyPath,
    /// Canonical path resolved so far in the tree.
    current: KeyPath,
    /// Index of the next segment in `target.names` to resolve under `current`.
    next_index: usize,
    record_history: bool,
    /// Waiting on a direct `Ask::Content` for a key not yet in the tree (denied parent or newly created).
    trying_direct: bool,
}

impl Jump {
    fn new(target: KeyPath, record_history: bool) -> Self {
        let current = KeyPath::root(target.root);
        Self { target, current, next_index: 0, record_history, trying_direct: false }
    }

    /// Full path built from the canonical prefix resolved so far plus the remaining typed segments.
    fn direct_path(&self) -> KeyPath {
        let mut names = Vec::with_capacity(self.current.names.len() + self.target.names.len());
        names.extend(self.current.names.iter().cloned());
        names.extend(self.target.names[self.next_index..].iter().cloned());
        KeyPath { root: self.current.root, names: names.into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyFormat {
    Data,
    NameAndData,
    NameKindData,
}

/// A deferred value copy waiting for `Answer::Value` with the complete bytes.
#[derive(Clone, Debug)]
struct PendingCopy {
    key: KeyPath,
    name: Name,
    exact_name: String,
    format: CopyFormat,
}

/// Records the true visible range of the tree once per frame during prepaint, ignoring `measure_item`.
struct VisibleTracker(WeakEntity<Registry>);

impl UniformListDecoration for VisibleTracker {
    fn compute(
        &self,
        visible_range: Range<usize>,
        _: Bounds<Pixels>,
        _: Point<Pixels>,
        _: Pixels,
        _: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if let Some(view) = self.0.upgrade() {
            view.update(cx, |this, _| this.on_visible_tree(visible_range));
        }
        Empty.into_any_element()
    }
}

pub struct Registry {
    ask: Rc<dyn Fn(Ask)>,
    open_editor: Option<OpenEditor>,
    tree: Tree,
    tree_scroll: UniformListScrollHandle,
    tree_focus: FocusHandle,
    visible_tree: Range<usize>,
    /// Paths included in the most recent `Ask::Arrows`, to avoid asking again on every frame.
    asked_arrows: HashSet<KeyPath>,
    address: Entity<InputState>,
    address_focused: bool,
    address_editing: bool,
    values: Entity<TableState<ValueTable>>,
    /// Currently selected key (may not be in `tree` if opened directly inside an unlistable parent).
    selected: KeyPath,
    selected_unlisted: bool,
    /// Last received key info for the key shown in the right pane.
    content: Option<(KeyPath, Result<KeyInfo, SourceError>)>,
    /// Cached details model for the current selection, recomputed only when underlying state changes.
    details: Option<Rc<DetailsModel>>,
    /// Snapshot of details kept faint while a newly selected key is still loading.
    last_details: Option<Rc<DetailsModel>>,
    loading_content: bool,
    selected_value: Option<Name>,
    full_value: Option<ValueSeen>,
    loading_value: Option<Name>,
    value_error: Option<SourceError>,
    pending_copy: Option<PendingCopy>,
    jump: Option<Jump>,
    history: Vec<KeyPath>,
    history_pos: usize,
    typeahead: String,
    typeahead_at: Option<Instant>,
    shown: bool,
    ever_shown: bool,
    left_at: Option<Instant>,
    forbidden: bool,
    read_at: Option<(u32, u32, u32)>,
    /// One-off status bar message and whether it indicates trouble.
    notice: Option<(String, bool)>,
    _subscriptions: [Subscription; 2],
}

impl Registry {
    pub fn new(ask: Rc<dyn Fn(Ask)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = KeyPath::root(Root::ALL[0]);
        let address = cx.new(|cx| {
            InputState::new(window, cx).placeholder(words::ADDRESS_PLACEHOLDER).default_value(initial.text())
        });

        let view = cx.weak_entity();
        let mut table_delegate = ValueTable::new();
        table_delegate.menu = Some(Rc::new(move |row, menu, _| build_value_menu(view.clone(), row, menu)));
        let values = cx.new(|cx| {
            TableState::new(table_delegate, window, cx).col_selectable(false).loop_selection(false)
        });

        let subscriptions = [
            cx.subscribe_in(&address, window, Self::on_address_event),
            cx.subscribe(&values, Self::on_values_event),
        ];

        Self {
            ask,
            open_editor: None,
            tree: Tree::new(),
            tree_scroll: UniformListScrollHandle::new(),
            tree_focus: cx.focus_handle(),
            visible_tree: 0..0,
            asked_arrows: HashSet::new(),
            address,
            address_focused: false,
            address_editing: false,
            values,
            selected: initial,
            selected_unlisted: false,
            content: None,
            details: None,
            last_details: None,
            loading_content: false,
            selected_value: None,
            full_value: None,
            loading_value: None,
            value_error: None,
            pending_copy: None,
            jump: None,
            history: Vec::new(),
            history_pos: 0,
            typeahead: String::new(),
            typeahead_at: None,
            shown: false,
            ever_shown: false,
            left_at: None,
            forbidden: false,
            read_at: None,
            notice: None,
            _subscriptions: subscriptions,
        }
    }

    /// Sets the callback invoked by "Open Registry Editor" in the `⋯` menu.
    pub fn on_open_editor(mut self, open: OpenEditor) -> Self {
        self.open_editor = Some(open);
        self
    }

    /// Called when the user switches to the Registry tab.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown {
            self.focus(window, cx);
            return;
        }
        self.shown = true;
        self.forbidden = false;
        self.focus(window, cx);

        if !self.ever_shown {
            self.ever_shown = true;
            let first = KeyPath::root(Root::ALL[0]);
            self.selected = first.clone();
            self.selected_unlisted = false;
            self.history = vec![first.clone()];
            self.history_pos = 0;
            self.sync_address(window, cx);
            self.request_content(first, cx);
            return;
        }

        // If a late tree update while away removed the selected key, move to its nearest surviving ancestor.
        let mut moved_from_gone = false;
        if !self.selected_unlisted && self.tree.line_of(&self.selected).is_none() {
            let nearest = self.nearest_existing(&self.selected);
            self.selected = nearest;
            self.sync_address(window, cx);
            if let Some(ix) = self.tree.line_of(&self.selected) {
                self.tree_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            }
            moved_from_gone = true;
        }

        let stale = self.left_at.take().is_some_and(|at| at.elapsed() > STALE_AFTER);
        if stale {
            self.refresh(cx);
        } else {
            self.asked_arrows.clear();
            // `leave` sent `Ask::Forget`, which discarded any in-flight `Ask::Keys` in the worker.
            let pending_keys: Vec<KeyPath> = self
                .tree
                .lines()
                .iter()
                .filter(|line| line.state.open && self.tree.is_reading(&line.path))
                .map(|line| line.path.clone())
                .collect();
            for key in pending_keys {
                (self.ask)(Ask::Keys(key));
            }
            self.request_content(self.selected.clone(), cx);
        }
        if moved_from_gone {
            self.notice = Some((words::KEY_GONE.to_owned(), true));
            cx.notify();
        }
    }

    /// Called when the user leaves the Registry tab. Drops values and data while keeping which keys are open.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        self.shown = false;
        self.left_at = Some(Instant::now());
        (self.ask)(Ask::Forget);
        self.content = None;
        self.details = None;
        self.last_details = None;
        self.loading_content = false;
        self.selected_value = None;
        self.full_value = None;
        self.loading_value = None;
        self.value_error = None;
        self.pending_copy = None;
        self.jump = None;
        self.asked_arrows.clear();
        self.values.update(cx, |table, cx| {
            table.delegate_mut().clear();
            table.clear_selection(cx);
            values::refresh(table, cx);
        });
        cx.notify();
    }

    /// F5: reads again the selected key's content and every open key's children, visible ones first.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.ever_shown {
            return;
        }
        self.forbidden = false;
        self.notice = None;
        self.jump = None;
        self.asked_arrows.clear();
        let open_keys = self.tree.refresh();

        if self.details.is_some() {
            self.last_details = self.details.clone();
        }
        self.loading_content = true;
        self.values.update(cx, |table, cx| {
            table.delegate_mut().mark_stale();
            cx.notify();
        });
        (self.ask)(Ask::Content(self.selected.clone()));

        let mut visible = Vec::new();
        let mut hidden = Vec::new();
        for key in open_keys {
            if self.tree.line_of(&key).is_some_and(|ix| self.visible_tree.contains(&ix)) {
                visible.push(key);
            } else {
                hidden.push(key);
            }
        }
        for key in visible.into_iter().chain(hidden) {
            (self.ask)(Ask::Keys(key));
        }
        cx.notify();
    }

    /// Focuses the tree so keyboard shortcuts work immediately.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.address_focused = false;
        self.address_editing = false;
        self.tree_focus.focus(window, cx);
    }

    /// Moves keyboard focus to the address bar and selects its text.
    pub fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.address_focused = true;
        self.address.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// Handles an answer from the registry worker.
    pub fn receive(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shown {
            // While away, drop data that would refill freed memory, but still apply tree updates quietly.
            match answer {
                Answer::Keys(path, result) => {
                    let result = result.map_err(|err| root_safe_error(&path, err));
                    self.tree.children(&path, result);
                    if self.selected_unlisted
                        && let Some(ix) = self.tree.line_of(&self.selected)
                    {
                        self.selected = self.tree.lines()[ix].path.clone();
                        self.selected_unlisted = false;
                    }
                }
                Answer::Inside(path, info) => {
                    let info = info.map_err(|err| root_safe_error(&path, err));
                    self.tree.inside(&path, info);
                }
                Answer::Forbidden | Answer::Content(..) | Answer::Value(..) => {}
            }
            return;
        }

        match answer {
            Answer::Forbidden => {
                self.forbidden = true;
                self.loading_content = false;
                self.loading_value = None;
                self.pending_copy = None;
                self.jump = None;
                self.notice = None;
                cx.notify();
            }
            Answer::Keys(path, result) => {
                let is_root = path.names.is_empty();
                let not_found = !is_root && matches!(result, Err(SourceError::NotFound));
                let was_selected_under = self.selected.starts_with(&path);
                let safe_result = result.map_err(|err| root_safe_error(&path, err));
                self.tree.children(&path, safe_result);

                if self.selected_unlisted
                    && let Some(ix) = self.tree.line_of(&self.selected)
                {
                    let canonical = self.tree.lines()[ix].path.clone();
                    if let Some((content_path, _)) = &mut self.content
                        && *content_path == self.selected
                    {
                        *content_path = canonical.clone();
                    }
                    self.selected = canonical;
                    self.selected_unlisted = false;
                    self.sync_address(window, cx);
                    self.rebuild_details(cx);
                }

                let in_jump = self.jump.is_some();
                if !in_jump
                    && !self.selected_unlisted
                    && (not_found && was_selected_under
                        || (self.selected.starts_with(&path) && self.tree.line_of(&self.selected).is_none()))
                {
                    let gone_path = if not_found { path.clone() } else { self.selected.clone() };
                    self.select_nearest_after_gone(&gone_path, window, cx);
                }
                if self.jump.as_ref().is_some_and(|jump| !jump.trying_direct) {
                    self.advance_jump(window, cx);
                }
                cx.notify();
            }
            Answer::Content(path, info, values_result) => {
                if let Some(jump) = &self.jump
                    && jump.trying_direct
                    && jump.direct_path() == path
                {
                    let Some(jump) = self.jump.take() else { return };
                    if info.is_ok() || values_result.is_ok() {
                        if jump.record_history {
                            self.push_history(path.clone());
                        }
                        self.selected = path.clone();
                        self.selected_unlisted = self.tree.line_of(&path).is_none();
                        self.sync_address(window, cx);
                        self.apply_content(path, info, values_result, window, cx);
                        self.refresh_nearest_open_parent(&jump.current);
                    } else {
                        let msg = match info.as_ref().err().or_else(|| values_result.as_ref().err()) {
                            Some(SourceError::Denied) => words::denied_key(&jump.target),
                            Some(SourceError::NotFound) => words::no_such_key(&jump.target),
                            Some(err) => words::source_error(err),
                            None => words::no_such_key(&jump.target),
                        };
                        self.stop_jump_at(jump.current, msg, jump.record_history, window, cx);
                    }
                    return;
                }

                if path != self.selected {
                    return;
                }
                self.apply_content(path, info, values_result, window, cx);
            }
            Answer::Value(path, name, result) => {
                if let Some(pending) = &self.pending_copy
                    && pending.key == path
                    && pending.name == name
                    && let Some(pending) = self.pending_copy.take()
                {
                    match &result {
                        Ok(seen) => self.finish_copy_value(&pending, seen, cx),
                        Err(err) => self.notice = Some((words::source_error(err), true)),
                    }
                }
                if path != self.selected || self.selected_value.as_ref() != Some(&name) {
                    cx.notify();
                    return;
                }
                self.loading_value = None;
                match result {
                    Ok(seen) => {
                        self.value_error = None;
                        self.values.update(cx, |table, cx| {
                            table.delegate_mut().update_value(&seen);
                            cx.notify();
                        });
                        self.full_value = Some(seen);
                    }
                    Err(err) => self.value_error = Some(err),
                }
                self.rebuild_details(cx);
                cx.notify();
            }
            Answer::Inside(path, info) => {
                let is_root = path.names.is_empty();
                let not_found = !is_root && matches!(info, Err(SourceError::NotFound));
                let safe_info = info.map_err(|err| root_safe_error(&path, err));
                self.tree.inside(&path, safe_info);
                if not_found
                    && !self.selected_unlisted
                    && self.jump.is_none()
                    && self.tree.line_of(&self.selected).is_none()
                {
                    self.select_nearest_after_gone(&path, window, cx);
                }
                cx.notify();
            }
        }
    }

    /// Left side of the window status bar while this tab is shown.
    pub fn status(&self, cx: &App) -> Vec<(String, bool)> {
        if self.forbidden {
            return vec![(words::FORBIDDEN.to_owned(), true)];
        }
        let mut parts = Vec::new();
        if let Some((path, info)) = &self.content
            && *path == self.selected
        {
            match info {
                Ok(info) => parts.push((words::counts(info.values, info.keys), false)),
                Err(_) => {
                    let delegate = self.values.read(cx).delegate();
                    if !delegate.is_stale() && delegate.error().is_none() {
                        let count = delegate.rows().iter().filter(|row| !row.is_unset()).count();
                        parts.push((words::values_only(count), false));
                    }
                }
            }
        }
        if self.pending_copy.is_some() {
            parts.push((words::READING_TO_COPY.to_owned(), false));
        }
        if let Some((message, is_trouble)) = &self.notice {
            parts.push((message.clone(), *is_trouble));
        }
        let reading = self.loading_content
            || self.loading_value.is_some()
            || self.jump.is_some()
            || self.tree.is_reading(&self.selected);
        if reading {
            parts.push((words::READING.to_owned(), false));
        } else if let Some((h, m, s)) = self.read_at {
            parts.push((words::read_at(h, m, s), false));
        }
        parts
    }

    fn apply_content(
        &mut self,
        path: KeyPath,
        info: Result<KeyInfo, SourceError>,
        values_result: Result<Vec<ValueSeen>, SourceError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading_content = false;
        self.read_at = Some(words::local_hms());

        if matches!(&info, Err(SourceError::NotFound)) {
            if !path.names.is_empty() {
                self.select_nearest_after_gone(&path, window, cx);
                return;
            }
            // A root is never removed from the tree; show why it could not be read and stop asking.
            let safe = root_safe_error(&path, SourceError::NotFound);
            self.tree.inside(&path, Err(safe));
            self.notice = Some((words::KEY_GONE.to_owned(), true));
        } else if let Ok(ref key_info) = info {
            self.tree.inside(&path, Ok(key_info.clone()));
        } else if matches!(&info, Err(SourceError::Denied)) && !self.tree.is_reading(&path) {
            self.tree.inside(&path, Err(SourceError::Denied));
        }

        let same_key = self.content.as_ref().is_some_and(|(prev, _)| *prev == path);
        let kept_value = same_key.then(|| self.selected_value.clone()).flatten();

        self.content = Some((path.clone(), info));
        self.last_details = None;

        self.values.update(cx, |table, cx| {
            match values_result {
                Ok(list) => table.delegate_mut().set_values(list),
                Err(err) => table.delegate_mut().set_error(words::source_error(&err)),
            }
            table.clear_selection(cx);
            if let Some(ref name) = kept_value
                && let Some(row_ix) = table.delegate().row_of(name)
            {
                table.set_selected_row(row_ix, cx);
            }
            values::refresh(table, cx);
            cx.notify();
        });

        let restored = kept_value.and_then(|name| {
            let row = self.values.read(cx).delegate().row_of(&name)?;
            self.values.read(cx).delegate().row(row).cloned()
        });
        match restored {
            Some(row) => self.select_value_row(row, cx),
            None => {
                self.selected_value = None;
                self.full_value = None;
                self.loading_value = None;
                self.value_error = None;
                self.rebuild_details(cx);
            }
        }
        cx.notify();
    }

    fn request_content(&mut self, path: KeyPath, cx: &mut Context<Self>) {
        if self.details.is_some() {
            self.last_details = self.details.clone();
        }
        self.loading_content = true;
        self.pending_copy = None;
        self.selected_value = None;
        self.full_value = None;
        self.loading_value = None;
        self.value_error = None;
        self.values.update(cx, |table, cx| {
            table.delegate_mut().mark_stale();
            table.clear_selection(cx);
            cx.notify();
        });
        (self.ask)(Ask::Content(path));
        cx.notify();
    }

    fn select_key(
        &mut self,
        path: KeyPath,
        record_history: bool,
        scroll_tree: bool,
        keep_notice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump = None;
        let (canonical, ix) = match self.tree.line_of(&path) {
            Some(ix) => (self.tree.lines()[ix].path.clone(), Some(ix)),
            None => (path, None),
        };
        if !keep_notice {
            self.notice = None;
        }
        if scroll_tree && let Some(ix) = ix {
            self.tree_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        if canonical == self.selected && !self.loading_content && self.content.is_some() {
            self.last_details = None;
            self.values.update(cx, |table, cx| {
                table.delegate_mut().clear_stale();
                cx.notify();
            });
            self.sync_address(window, cx);
            cx.notify();
            return;
        }
        if record_history {
            self.push_history(canonical.clone());
        }
        self.selected = canonical.clone();
        self.selected_unlisted = ix.is_none();
        self.sync_address(window, cx);
        self.request_content(canonical, cx);
    }

    fn nearest_existing(&self, path: &KeyPath) -> KeyPath {
        let mut candidate = path.parent();
        loop {
            match candidate {
                Some(parent) if self.tree.line_of(&parent).is_some() => return parent,
                Some(parent) => candidate = parent.parent(),
                None => return KeyPath::root(path.root),
            }
        }
    }

    fn select_nearest_after_gone(&mut self, gone: &KeyPath, window: &mut Window, cx: &mut Context<Self>) {
        if gone.names.is_empty() {
            self.notice = Some((words::KEY_GONE.to_owned(), true));
            cx.notify();
            return;
        }
        self.tree.gone(gone);
        let target = self.nearest_existing(gone);
        self.notice = Some((words::KEY_GONE.to_owned(), true));
        self.select_key(target, false, true, true, window, cx);
    }

    fn on_visible_tree(&mut self, range: Range<usize>) {
        self.visible_tree = range.clone();
        if !self.ever_shown || self.forbidden {
            return;
        }
        let to_ask = self.tree.to_ask(range);
        if to_ask.is_empty() || to_ask.iter().all(|path| self.asked_arrows.contains(path)) {
            return;
        }
        self.asked_arrows = to_ask.iter().cloned().collect();
        (self.ask)(Ask::Arrows(to_ask));
    }

    fn open_key(&mut self, path: &KeyPath, cx: &mut Context<Self>) {
        if self.tree.open(path) {
            let canonical =
                self.tree.line_of(path).map_or_else(|| path.clone(), |ix| self.tree.lines()[ix].path.clone());
            (self.ask)(Ask::Keys(canonical));
            cx.notify();
        }
    }

    fn close_key(&mut self, path: &KeyPath, window: &mut Window, cx: &mut Context<Self>) {
        let canonical =
            self.tree.line_of(path).map_or_else(|| path.clone(), |ix| self.tree.lines()[ix].path.clone());
        self.tree.close(&canonical);
        if !self.selected_unlisted && self.selected != canonical && self.selected.starts_with(&canonical) {
            self.select_key(canonical, true, true, false, window, cx);
        } else {
            cx.notify();
        }
    }

    fn toggle_key(&mut self, path: &KeyPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tree.line_of(path) else { return };
        if self.tree.lines()[ix].state.open {
            self.close_key(path, window, cx);
        } else {
            self.open_key(path, cx);
        }
    }

    fn toggle_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected.clone();
        self.toggle_key(&selected, window, cx);
    }

    fn handle_key_action(&mut self, action: KeyAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            KeyAction::Select(path) => {
                self.focus(window, cx);
                self.select_key(path, true, false, false, window, cx);
            }
            KeyAction::Toggle(path) => {
                self.toggle_key(&path, window, cx);
            }
            KeyAction::CopyPath(path) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.text()));
            }
            KeyAction::GoTo(target) => {
                self.start_jump(target, true, window, cx);
            }
            KeyAction::Refresh => self.refresh(cx),
        }
    }

    fn start_jump(
        &mut self,
        target: KeyPath,
        record_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.jump = Some(Jump::new(target, record_history));
        self.advance_jump(window, cx);
    }

    fn advance_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut jump) = self.jump.take() else { return };

        while jump.next_index < jump.target.names.len() {
            let Some(parent_ix) = self.tree.line_of(&jump.current) else {
                self.try_jump_direct(jump, cx);
                return;
            };
            jump.current = self.tree.lines()[parent_ix].path.clone();

            let wanted = jump.current.child(&jump.target.names[jump.next_index]);
            if let Some(child_ix) = self.tree.line_of(&wanted) {
                jump.current = self.tree.lines()[child_ix].path.clone();
                jump.next_index += 1;
                continue;
            }

            let line = &self.tree.lines()[parent_ix];
            if line.state.open {
                if self.tree.is_reading(&jump.current) {
                    self.jump = Some(jump);
                    return;
                }
                // The key could have been created since the parent was listed: try opening it directly.
                self.try_jump_direct(jump, cx);
                return;
            }

            match &line.state.inside {
                Inside::Nothing | Inside::Denied | Inside::Failed(_) => {
                    self.try_jump_direct(jump, cx);
                    return;
                }
                Inside::Some | Inside::NotKnown => {
                    let to_open = jump.current.clone();
                    self.jump = Some(jump);
                    self.open_key(&to_open, cx);
                    return;
                }
            }
        }

        let canonical =
            self.tree.line_of(&jump.current).map_or(jump.current, |ix| self.tree.lines()[ix].path.clone());
        self.select_key(canonical, jump.record_history, true, false, window, cx);
    }

    fn try_jump_direct(&mut self, mut jump: Jump, cx: &mut Context<Self>) {
        let direct = jump.direct_path();
        jump.trying_direct = true;
        self.jump = Some(jump);
        if self.details.is_some() {
            self.last_details = self.details.clone();
        }
        self.loading_content = true;
        self.values.update(cx, |table, cx| {
            table.delegate_mut().mark_stale();
            cx.notify();
        });
        (self.ask)(Ask::Content(direct));
        cx.notify();
    }

    fn refresh_nearest_open_parent(&self, start: &KeyPath) {
        let mut candidate = Some(start.clone());
        while let Some(path) = candidate {
            if let Some(ix) = self.tree.line_of(&path)
                && self.tree.lines()[ix].state.open
            {
                (self.ask)(Ask::Keys(self.tree.lines()[ix].path.clone()));
                return;
            }
            candidate = path.parent();
        }
    }

    fn stop_jump_at(
        &mut self,
        nearest: KeyPath,
        message: String,
        record_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading_content = false;
        self.notice = Some((message, true));
        self.select_key(nearest, record_history, true, true, window, cx);
    }

    fn push_history(&mut self, path: KeyPath) {
        if self.history.get(self.history_pos) == Some(&path) {
            return;
        }
        if !self.history.is_empty() {
            self.history.truncate(self.history_pos + 1);
        }
        self.history.push(path);
        if self.history.len() > MAX_HISTORY {
            let excess = self.history.len() - MAX_HISTORY;
            self.history.drain(..excess);
        }
        self.history_pos = self.history.len().saturating_sub(1);
    }

    fn can_go_back(&self) -> bool {
        self.history_pos > 0
    }

    fn can_go_forward(&self) -> bool {
        self.history_pos + 1 < self.history.len()
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_go_back() {
            return;
        }
        self.history_pos -= 1;
        let target = self.history[self.history_pos].clone();
        self.navigate_history(target, window, cx);
    }

    fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_go_forward() {
            return;
        }
        self.history_pos += 1;
        let target = self.history[self.history_pos].clone();
        self.navigate_history(target, window, cx);
    }

    fn navigate_history(&mut self, target: KeyPath, window: &mut Window, cx: &mut Context<Self>) {
        if self.tree.line_of(&target).is_some() {
            self.select_key(target, false, true, false, window, cx);
        } else {
            self.start_jump(target, false, window, cx);
        }
    }

    fn sync_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.address_editing || self.address_focused {
            return;
        }
        let text = self.selected.text();
        self.address.update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn cancel_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus(window, cx);
        self.sync_address(window, cx);
        cx.notify();
    }

    fn submit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.address.read(cx).value().to_string();
        match KeyPath::parse(&text) {
            Some(target) => {
                self.focus(window, cx);
                self.start_jump(target, true, window, cx);
            }
            None => {
                self.jump = None;
                self.notice = Some((words::NOT_A_KEY.to_owned(), true));
                cx.notify();
            }
        }
    }

    fn on_address_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Focus => self.address_focused = true,
            InputEvent::Blur => {
                self.address_focused = false;
                self.address_editing = false;
                self.sync_address(window, cx);
            }
            InputEvent::Change => {
                if self.address_focused {
                    self.address_editing = true;
                }
            }
            InputEvent::PressEnter { .. } => self.submit_address(window, cx),
        }
    }

    fn on_values_event(
        &mut self,
        table: Entity<TableState<ValueTable>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::SelectRow(row_ix) => {
                if !self.shown {
                    return;
                }
                let delegate = table.read(cx).delegate();
                if delegate.is_stale() {
                    return;
                }
                if let Some(row) = delegate.row(*row_ix).cloned() {
                    self.select_value_row(row, cx);
                }
            }
            TableEvent::ClearSelection => {
                if !self.shown {
                    return;
                }
                self.selected_value = None;
                self.full_value = None;
                self.loading_value = None;
                self.value_error = None;
                self.rebuild_details(cx);
                cx.notify();
            }
            TableEvent::ColumnWidthsChanged(widths) => {
                let widths = widths.clone();
                let need_refresh =
                    table.update(cx, |table, _| table.delegate_mut().on_column_widths_changed(&widths));
                if need_refresh {
                    let table = table.downgrade();
                    cx.defer(move |cx| {
                        table.update(cx, values::refresh).ok();
                    });
                }
            }
            _ => {}
        }
    }

    fn select_value_row(&mut self, row: ValueRow, cx: &mut Context<Self>) {
        if self.pending_copy.as_ref().is_some_and(|pending| pending.name != row.name) {
            self.pending_copy = None;
            self.notice = Some((words::COPY_INTERRUPTED.to_owned(), true));
        }
        self.selected_value = Some(row.name.clone());
        self.value_error = None;
        match row.value {
            None => {
                self.full_value = None;
                self.loading_value = None;
            }
            Some(seen) if seen.is_whole() || seen.size > MOST_DATA => {
                self.full_value = Some(seen);
                self.loading_value = None;
            }
            Some(_) => {
                self.full_value = None;
                self.loading_value = Some(row.name.clone());
                (self.ask)(Ask::Value(self.selected.clone(), row.name));
            }
        }
        self.rebuild_details(cx);
        cx.notify();
    }

    fn copy_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.values.focus_handle(cx).is_focused(window) {
            let row = {
                let table = self.values.read(cx);
                table.selected_row().and_then(|row_ix| table.delegate().row(row_ix).cloned())
            };
            if let Some(row) = row {
                if row.is_unset() {
                    cx.write_to_clipboard(ClipboardItem::new_string(row.copy_line()));
                } else {
                    self.copy_value_data(&row, CopyFormat::NameKindData, cx);
                }
            }
            return;
        }
        if self.tree_focus.is_focused(window) {
            cx.write_to_clipboard(ClipboardItem::new_string(self.selected.text()));
        }
    }

    fn copy_value_name(&mut self, row: &ValueRow, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(row.exact_name()));
    }

    fn copy_value_data(&mut self, row: &ValueRow, format: CopyFormat, cx: &mut Context<Self>) {
        let Some(seen) = row.value.as_ref() else {
            return;
        };
        let exact = self
            .full_value
            .as_ref()
            .filter(|full| full.name == row.name && (full.is_whole() || full.size > MOST_DATA))
            .unwrap_or(seen)
            .clone();
        let pending = PendingCopy {
            key: self.selected.clone(),
            name: row.name.clone(),
            exact_name: row.exact_name(),
            format,
        };
        if exact.is_whole() || exact.size > MOST_DATA {
            self.finish_copy_value(&pending, &exact, cx);
        } else {
            self.pending_copy = Some(pending);
            (self.ask)(Ask::Value(self.selected.clone(), row.name.clone()));
            cx.notify();
        }
    }

    fn finish_copy_value(&mut self, pending: &PendingCopy, seen: &ValueSeen, cx: &mut Context<Self>) {
        if seen.size > MOST_DATA && seen.data.is_empty() {
            self.notice = Some((words::VALUE_OVER_LIMIT.to_owned(), true));
            cx.notify();
            return;
        }
        let data = values::exact_data(seen);
        let text = match pending.format {
            CopyFormat::Data => data,
            CopyFormat::NameAndData => format!("{}, {data}", pending.exact_name),
            CopyFormat::NameKindData => format!("{}, {}, {data}", pending.exact_name, seen.kind.words()),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn move_tree(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.tree.lines().len();
        if len == 0 {
            return;
        }
        let current = self.tree.line_of(&self.selected).unwrap_or(0);
        let next = current.saturating_add_signed(delta).min(len - 1);
        self.select_tree_index(next, window, cx);
    }

    fn page_tree(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let step = self.visible_tree.len().saturating_sub(1).max(1) as isize;
        self.move_tree(if down { step } else { -step }, window, cx);
    }

    fn select_tree_index(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.tree.lines().get(ix).map(|line| line.path.clone()) else {
            return;
        };
        self.select_key(path, true, true, false, window, cx);
    }

    fn tree_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tree.line_of(&self.selected) else { return };
        let line = &self.tree.lines()[ix];
        if !line.state.open {
            if matches!(line.state.inside, Inside::Some | Inside::NotKnown) {
                let path = line.path.clone();
                self.open_key(&path, cx);
            }
            return;
        }
        if let Some(next) = self.tree.lines().get(ix + 1)
            && next.depth > line.depth
        {
            self.select_tree_index(ix + 1, window, cx);
        }
    }

    fn tree_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tree.line_of(&self.selected) else { return };
        if self.tree.lines()[ix].state.open {
            let path = self.tree.lines()[ix].path.clone();
            self.close_key(&path, window, cx);
            return;
        }
        if let Some(parent) = self.tree.parent_line(ix) {
            self.select_tree_index(parent, window, cx);
        }
    }

    fn on_tree_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let is_shortcut =
            keystroke.modifiers.platform || keystroke.modifiers.control != keystroke.modifiers.alt;
        if is_shortcut {
            return;
        }
        let Some(typed) = keystroke
            .key_char
            .as_deref()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        else {
            return;
        };
        let now = Instant::now();
        let continuing = self.typeahead_at.is_some_and(|at| now.duration_since(at) <= TYPEAHEAD_WINDOW);
        if !continuing && typed.trim().is_empty() {
            return;
        }
        let typed_lower = typed.to_lowercase();
        if continuing {
            self.typeahead.push_str(&typed_lower);
        } else {
            self.typeahead = typed_lower.clone();
        }
        self.typeahead_at = Some(now);

        let lines = self.tree.lines();
        if lines.is_empty() {
            return;
        }
        let current = self.tree.line_of(&self.selected).unwrap_or(0);
        let single_char = self.typeahead.chars().count() == 1;
        let start = if single_char { (current + 1) % lines.len() } else { current };

        let find_match = |prefix: &str, from: usize| {
            (0..lines.len()).find_map(|offset| {
                let ix = (from + offset) % lines.len();
                words::line_name(&lines[ix].path).to_lowercase().starts_with(prefix).then_some(ix)
            })
        };

        let found = find_match(&self.typeahead, start).or_else(|| {
            // Pressing the same letter repeatedly within 1 s cycles through keys starting with it.
            let same_letter = self.typeahead.len() > typed_lower.len()
                && typed_lower.chars().count() == 1
                && self.typeahead.chars().all(|c| typed_lower.starts_with(c));
            same_letter.then(|| find_match(&typed_lower, (current + 1) % lines.len())).flatten()
        });
        if let Some(ix) = found {
            self.select_tree_index(ix, window, cx);
            cx.stop_propagation();
        }
    }

    fn cycle_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let on_tree = self.tree_focus.is_focused(window);
        let on_values = self.values.focus_handle(cx).is_focused(window);
        let on_address = self.address.focus_handle(cx).is_focused(window);

        let target = match (on_tree, on_values, on_address, forward) {
            (true, _, _, true) | (_, _, true, false) => 1,
            (_, true, _, true) | (true, _, _, false) => 2,
            _ => 0,
        };
        match target {
            0 => self.focus(window, cx),
            1 => self.values.update(cx, |table, cx| table.focus_handle(cx).focus(window, cx)),
            _ => self.focus_address(window, cx),
        }
    }

    fn rebuild_details(&mut self, cx: &App) {
        self.details = self.build_details(cx).map(Rc::new);
    }

    fn build_details(&self, cx: &App) -> Option<DetailsModel> {
        if let Some(val_name) = &self.selected_value {
            let delegate = self.values.read(cx).delegate();
            let row = delegate.row_of(val_name).and_then(|ix| delegate.row(ix))?;
            if row.is_unset() {
                return Some(DetailsModel::unset_default());
            }
            let seen =
                self.full_value.as_ref().filter(|full| full.name == *val_name).or(row.value.as_ref())?;
            let loading = self.loading_value.as_ref() == Some(val_name);
            return Some(DetailsModel::for_value(seen, loading, self.value_error.as_ref()));
        }
        let (path, info) = match &self.content {
            Some((path, info)) => (path, Some(info)),
            None => (&self.selected, None),
        };
        Some(DetailsModel::for_key(path, info))
    }

    fn loading_target(&self) -> KeyPath {
        if let Some(jump) = &self.jump
            && jump.trying_direct
        {
            return jump.direct_path();
        }
        self.selected.clone()
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let view = cx.weak_entity();
        let selected = self.selected.clone();

        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .items_center()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border)
            .child(
                Button::new("reg-back")
                    .debug_selector(|| "reg-back".into())
                    .ghost()
                    .icon(Icon::new(icons::BACK))
                    .tooltip(words::BACK_HINT)
                    .accessibility_label(words::BACK)
                    .disabled(!self.can_go_back())
                    .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx))),
            )
            .child(
                Button::new("reg-forward")
                    .debug_selector(|| "reg-forward".into())
                    .ghost()
                    .icon(Icon::new(icons::FORWARD))
                    .tooltip(words::FORWARD_HINT)
                    .accessibility_label(words::FORWARD)
                    .disabled(!self.can_go_forward())
                    .on_click(cx.listener(|this, _, window, cx| this.go_forward(window, cx))),
            )
            .child(div().flex_1().min_w_0().child(Input::new(&self.address).aria_label(words::ADDRESS)))
            .child(
                Button::new("reg-copy-key")
                    .debug_selector(|| "reg-copy-key".into())
                    .ghost()
                    .icon(Icon::new(icons::COPY))
                    .tooltip(words::COPY_KEY_NAME)
                    .accessibility_label(words::COPY_KEY_NAME)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(this.selected.text()));
                    })),
            )
            .child(
                Button::new("reg-refresh")
                    .debug_selector(|| "reg-refresh".into())
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip(words::REFRESH)
                    .accessibility_label(words::REFRESH)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                Button::new("reg-more")
                    .debug_selector(|| "reg-more".into())
                    .ghost()
                    .icon(IconName::Ellipsis)
                    .tooltip(words::MORE)
                    .accessibility_label(words::MORE)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                        let counterpart = words::go_to_counterpart(&selected);
                        let other_view = words::go_to_other_view(&selected);
                        let menu = match counterpart {
                            Some((label, target)) => {
                                let view = view.clone();
                                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                    view.update(cx, |this, cx| {
                                        this.start_jump(target.clone(), true, window, cx);
                                    })
                                    .ok();
                                }))
                            }
                            None => menu.item(PopupMenuItem::new(words::GO_TO_HKLM).disabled(true)),
                        };
                        let menu = match other_view {
                            Some((label, target)) => {
                                let view = view.clone();
                                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                    view.update(cx, |this, cx| {
                                        this.start_jump(target.clone(), true, window, cx);
                                    })
                                    .ok();
                                }))
                            }
                            None => menu.item(PopupMenuItem::new(words::GO_TO_32).disabled(true)),
                        };
                        let open = view.upgrade().and_then(|this| this.read(cx).open_editor.clone());
                        menu.separator().item(
                            PopupMenuItem::new(words::OPEN_REGEDIT)
                                .icon(Icon::new(icons::OPEN_OUTSIDE))
                                .on_click(move |_, window, cx| {
                                    if let Some(open) = &open {
                                        open(window, cx);
                                    }
                                }),
                        )
                    }),
            )
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.tree.lines().len();
        let view = cx.weak_entity();
        let handle: KeyHandler = {
            let view = view.clone();
            Rc::new(move |action, window, cx| {
                view.update(cx, |this, cx| this.handle_key_action(action, window, cx)).ok();
            })
        };

        let list = uniform_list(
            "reg-tree-list",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let lines = this.tree.lines();
                range
                    .filter_map(|ix| {
                        let line = lines.get(ix)?;
                        let selected = !this.selected_unlisted && line.path == this.selected;
                        let reading = this.tree.is_reading(&line.path);
                        Some(tree::render_line(ix, line, selected, reading, handle.clone(), cx))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.tree_scroll)
        .with_decoration(VisibleTracker(view))
        .size_full();

        div()
            .id("reg-tree")
            .test_support()
            .role(Role::Tree)
            .aria_label(words::TREE)
            .size_full()
            .bg(cx.theme().sidebar)
            .key_context(IN_TREE)
            .track_focus(&self.tree_focus)
            .on_action(cx.listener(|this, _: &TreeUp, window, cx| this.move_tree(-1, window, cx)))
            .on_action(cx.listener(|this, _: &TreeDown, window, cx| this.move_tree(1, window, cx)))
            .on_action(cx.listener(|this, _: &TreeHome, window, cx| this.select_tree_index(0, window, cx)))
            .on_action(cx.listener(|this, _: &TreeEnd, window, cx| {
                let last = this.tree.lines().len().saturating_sub(1);
                this.select_tree_index(last, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TreePageUp, window, cx| this.page_tree(false, window, cx)))
            .on_action(cx.listener(|this, _: &TreePageDown, window, cx| this.page_tree(true, window, cx)))
            .on_action(cx.listener(|this, _: &TreeLeft, window, cx| this.tree_left(window, cx)))
            .on_action(cx.listener(|this, _: &TreeRight, window, cx| this.tree_right(window, cx)))
            .on_action(cx.listener(|this, _: &TreeToggle, window, cx| this.toggle_selected(window, cx)))
            .on_key_down(cx.listener(Self::on_tree_key_down))
            .child(list)
            .vertical_scrollbar(&self.tree_scroll)
    }

    fn render_right(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (title, model, reading_banner) = if self.loading_content {
            let heading = words::reading_key(&self.loading_target());
            (heading.clone(), self.last_details.as_deref(), Some(heading))
        } else {
            (words::visible_path(&self.selected), self.details.as_deref(), None)
        };
        let title_color = if self.loading_content { theme.muted_foreground } else { theme.foreground };

        let table = DataTable::new(&self.values)
            .bordered(false)
            .stripe(true)
            .accessibility_label(words::VALUES_TABLE);

        let values_entity = self.values.downgrade();
        let table_box = div().size_full().child(table).on_prepaint(move |bounds, window, cx| {
            let Some(table) = values_entity.upgrade() else { return };
            let changed =
                table.update(cx, |table, _| table.delegate_mut().set_table_width(bounds.size.width));
            if changed {
                let table = values_entity.clone();
                window.defer(cx, move |_, cx| {
                    table.update(cx, values::refresh).ok();
                });
            }
        });

        v_flex()
            .size_full()
            .bg(theme.background)
            .child(
                h_flex().w_full().px_3().py_1p5().border_b_1().border_color(theme.border).child(
                    Label::new(title)
                        .id("reg-key-title")
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(title_color),
                ),
            )
            .child(div().flex_1().min_h_0().w_full().child(
                v_resizable("registry-v-split").child(resizable_panel().child(table_box)).child(
                    resizable_panel().size(px(240.)).size_range(px(120.)..px(520.)).child(details::render(
                        model,
                        reading_banner,
                        cx,
                    )),
                ),
            ))
    }
}

/// Keeps a root from being removed from the tree when a source reports `NotFound` for it.
fn root_safe_error(path: &KeyPath, error: SourceError) -> SourceError {
    if path.names.is_empty() && matches!(error, SourceError::NotFound) {
        SourceError::Failed(Problem { code: 0, message: words::KEY_GONE.into() })
    } else {
        error
    }
}

fn build_value_menu(view: WeakEntity<Registry>, row: &ValueRow, menu: PopupMenu) -> PopupMenu {
    let name_row = row.clone();
    let data_row = row.clone();
    let both_row = row.clone();
    let unset = row.is_unset();

    let v_name = view.clone();
    let v_data = view.clone();
    let v_both = view;

    menu.item(PopupMenuItem::new(words::COPY_NAME).icon(Icon::new(icons::COPY)).on_click(move |_, _, cx| {
        v_name.update(cx, |this, cx| this.copy_value_name(&name_row, cx)).ok();
    }))
    .item(PopupMenuItem::new(words::COPY_DATA).disabled(unset).on_click(move |_, _, cx| {
        v_data.update(cx, |this, cx| this.copy_value_data(&data_row, CopyFormat::Data, cx)).ok();
    }))
    .item(PopupMenuItem::new(words::COPY_BOTH).disabled(unset).on_click(move |_, _, cx| {
        v_both.update(cx, |this, cx| this.copy_value_data(&both_row, CopyFormat::NameAndData, cx)).ok();
    }))
}

impl Render for Registry {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        if self.forbidden {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p_6()
                .bg(theme.background)
                .key_context(CONTEXT)
                .track_focus(&self.tree_focus)
                .child(
                    Label::new(words::FORBIDDEN)
                        .id("reg-forbidden")
                        .text_sm()
                        .text_color(theme.muted_foreground),
                )
                .into_any_element();
        }

        v_flex()
            .size_full()
            .bg(theme.background)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &FocusAddress, window, cx| this.focus_address(window, cx)))
            .on_action(cx.listener(|this, _: &GoToAddress, window, cx| this.submit_address(window, cx)))
            .on_action(cx.listener(|this, _: &CancelAddress, window, cx| this.cancel_address(window, cx)))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_back(window, cx)))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| this.go_forward(window, cx)))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle_focus(true, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPrev, window, cx| this.cycle_focus(false, window, cx)))
            .on_action(cx.listener(|this, _: &CopySelected, window, cx| this.copy_selected(window, cx)))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.go_back(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.go_forward(window, cx)),
            )
            .child(self.render_toolbar(cx))
            .child(
                div().w_full().flex_1().min_h_0().child(
                    h_resizable("registry-h-split")
                        .child(
                            resizable_panel()
                                .size(px(280.))
                                .size_range(px(160.)..px(600.))
                                .child(self.render_tree(cx)),
                        )
                        .child(resizable_panel().child(self.render_right(cx))),
                ),
            )
            .into_any_element()
    }
}
