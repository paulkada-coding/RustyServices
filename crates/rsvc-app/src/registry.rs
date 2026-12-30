//! The "Registry" tab (read-only): key tree on the left, values table and details pane on the right,
//! address bar, history, find, export, favorites, and keyboard/clipboard support.

mod bytes;
pub mod cli;
mod details;
mod export;
mod find;
mod font;
mod permissions;
mod print;
mod resources;
mod tree;
mod values;
pub mod window;
pub mod words;

#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod extras_tests;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod permissions_tests;
#[cfg(test)]
mod print_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;

use crate::{
    icons,
    link::RememberedFlush,
    registry::{
        details::{BytesView, DetailsModel},
        export::{ExportOutcome, ExportState},
        find::{FIND_CONTEXT, FindBarAction, FindState, IN_FIND_INPUT, IN_FIND_RESULTS},
        font::{FontChoice, FontDialog, LARGE_TABLE_FROM, SMALL_TABLE_UP_TO},
        permissions::PermissionsDialog,
        print::PrintState,
        tree::{KeyAction, KeyHandler},
        values::{ValueRow, ValueTable},
    },
    sized_panel::{SizedPanel, Usual},
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _,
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
        binary::Width,
        find::Found,
        path::{KeyPath, Name, Root, cmp_names},
        remembered::{self, Remembered},
        target::RegistryTarget,
        tree::{Inside, Tree},
        value::{Meaning, ValueSeen, meaning},
    },
    source::{Problem, SourceError},
};
use rsvc_engine::{
    registry::{Answer, Ask},
    registry_long::{ExportFormat, Job, LongAnswer},
    registry_remembered::{RememberedCommand, RememberedEvent},
};
use std::{
    collections::HashSet,
    ops::Range,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

const CONTEXT: &str = "Registry";
const IN_TREE: &str = "RegistryTree";
const IN_VALUES: &str = "Registry > DataTable";
const ADDRESS_CONTEXT: &str = "RegistryAddress";
const IN_ADDRESS: &str = "RegistryAddress > Input";

const DETAILS_HEIGHT: Usual = Usual { share: 0.35, opens_from: px(240.), least: px(120.), most: 0.7 };
const RESULTS_HEIGHT: Usual = Usual { share: 0.25, opens_from: px(210.), least: px(120.), most: 0.6 };

const MAX_HISTORY: usize = 50;
const STALE_AFTER: Duration = Duration::from_secs(60);
const TYPEAHEAD_WINDOW: Duration = Duration::from_secs(1);
/// Upper bound spent waiting for the final `registry.json` write when the app quits.
const QUIT_FLUSH_LIMIT: Duration = Duration::from_millis(200);

#[derive(Default)]
struct MainRemembered {
    reg: Option<WeakEntity<Registry>>,
    flush: Option<RememberedFlush>,
    pending: Option<std::sync::mpsc::Receiver<()>>,
}

impl Global for MainRemembered {}

/// Flushes the main window's `registry.json` state on app quit, waiting up to 200 ms on a background
/// thread so the UI thread never blocks indefinitely on disk.
pub fn flush_on_quit(cx: &mut App) -> Task<()> {
    let ack = start_quit_flush(cx);
    cx.background_spawn(async move {
        if let Some(ack) = ack {
            let _ = ack.recv_timeout(QUIT_FLUSH_LIMIT);
        }
    })
}

fn start_quit_flush(cx: &mut App) -> Option<std::sync::mpsc::Receiver<()>> {
    let (reg, flush, pending) = cx.try_global::<MainRemembered>().map(|state| {
        (state.reg.as_ref().and_then(WeakEntity::upgrade), state.flush.clone(), state.pending.is_some())
    })?;
    if let Some(reg) = reg {
        let flush = flush?;
        let state = {
            let view = reg.read(cx);
            view.remembered_loaded.then(|| view.current_remembered(cx))
        };
        return state.map(|s| flush(Some(s)));
    }
    if pending {
        return cx.update_global::<MainRemembered, _>(|state, _| state.pending.take());
    }
    flush.map(|flush| flush(None))
}

/// Callback invoked by "Open Registry Editor" in the `⋯` menu.
pub type OpenEditor = Rc<dyn Fn(&mut Window, &mut App)>;
/// Callback invoked by "New window" in the `⋯` menu.
pub type NewWindow = Rc<dyn Fn(KeyPath, FontChoice, &mut Window, &mut App)>;
/// Non-blocking sender for persisting `registry.json` on the background store thread.
pub type RememberedSender = Rc<dyn Fn(RememberedCommand)>;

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
        OpenFind,
        StartFind,
        StopOrCloseFind,
        FindNext,
        FindPrev,
        FindResultsUp,
        FindResultsDown,
        FindResultsOpen,
        PrintSelected,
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
        KeyBinding::new("ctrl-l", FocusAddress, Some(FIND_CONTEXT)),
        KeyBinding::new("ctrl-l", FocusAddress, Some(IN_FIND_INPUT)),
        KeyBinding::new("ctrl-l", FocusAddress, Some(IN_FIND_RESULTS)),
        KeyBinding::new("alt-d", FocusAddress, Some(CONTEXT)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_TREE)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_VALUES)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_ADDRESS)),
        KeyBinding::new("alt-d", FocusAddress, Some(FIND_CONTEXT)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_FIND_INPUT)),
        KeyBinding::new("alt-d", FocusAddress, Some(IN_FIND_RESULTS)),
        KeyBinding::new("ctrl-f", OpenFind, Some(CONTEXT)),
        KeyBinding::new("ctrl-f", OpenFind, Some(IN_TREE)),
        KeyBinding::new("ctrl-f", OpenFind, Some(IN_VALUES)),
        KeyBinding::new("ctrl-f", OpenFind, Some(IN_ADDRESS)),
        KeyBinding::new("ctrl-f", OpenFind, Some(FIND_CONTEXT)),
        KeyBinding::new("ctrl-f", OpenFind, Some(IN_FIND_INPUT)),
        KeyBinding::new("ctrl-f", OpenFind, Some(IN_FIND_RESULTS)),
        KeyBinding::new("ctrl-p", PrintSelected, Some(CONTEXT)),
        KeyBinding::new("ctrl-p", PrintSelected, Some(IN_TREE)),
        KeyBinding::new("ctrl-p", PrintSelected, Some(IN_VALUES)),
        KeyBinding::new("ctrl-p", PrintSelected, Some(IN_ADDRESS)),
        KeyBinding::new("ctrl-p", PrintSelected, Some(FIND_CONTEXT)),
        KeyBinding::new("ctrl-p", PrintSelected, Some(IN_FIND_INPUT)),
        KeyBinding::new("ctrl-p", PrintSelected, Some(IN_FIND_RESULTS)),
        KeyBinding::new("f3", FindNext, Some(CONTEXT)),
        KeyBinding::new("f3", FindNext, Some(IN_TREE)),
        KeyBinding::new("f3", FindNext, Some(IN_VALUES)),
        KeyBinding::new("f3", FindNext, Some(IN_ADDRESS)),
        KeyBinding::new("f3", FindNext, Some(FIND_CONTEXT)),
        KeyBinding::new("f3", FindNext, Some(IN_FIND_INPUT)),
        KeyBinding::new("f3", FindNext, Some(IN_FIND_RESULTS)),
        KeyBinding::new("shift-f3", FindPrev, Some(CONTEXT)),
        KeyBinding::new("shift-f3", FindPrev, Some(IN_TREE)),
        KeyBinding::new("shift-f3", FindPrev, Some(IN_VALUES)),
        KeyBinding::new("shift-f3", FindPrev, Some(IN_ADDRESS)),
        KeyBinding::new("shift-f3", FindPrev, Some(FIND_CONTEXT)),
        KeyBinding::new("shift-f3", FindPrev, Some(IN_FIND_INPUT)),
        KeyBinding::new("shift-f3", FindPrev, Some(IN_FIND_RESULTS)),
        // MainWindow binds `enter` and `down` in `MainWindow > Input` for its search box.
        KeyBinding::new("enter", GoToAddress, Some(IN_ADDRESS)),
        KeyBinding::new("down", MoveDown, Some(IN_ADDRESS)),
        KeyBinding::new("enter", StartFind, Some(IN_FIND_INPUT)),
        KeyBinding::new("down", MoveDown, Some(IN_FIND_INPUT)),
        KeyBinding::new("escape", StopOrCloseFind, Some(CONTEXT)),
        KeyBinding::new("escape", StopOrCloseFind, Some(IN_TREE)),
        KeyBinding::new("escape", StopOrCloseFind, Some(IN_VALUES)),
        KeyBinding::new("escape", StopOrCloseFind, Some(FIND_CONTEXT)),
        KeyBinding::new("escape", StopOrCloseFind, Some(IN_FIND_INPUT)),
        KeyBinding::new("escape", StopOrCloseFind, Some(IN_FIND_RESULTS)),
        KeyBinding::new("escape", CancelAddress, Some(IN_ADDRESS)),
        KeyBinding::new("up", FindResultsUp, Some(IN_FIND_RESULTS)),
        KeyBinding::new("down", FindResultsDown, Some(IN_FIND_RESULTS)),
        KeyBinding::new("enter", FindResultsOpen, Some(IN_FIND_RESULTS)),
        KeyBinding::new("alt-left", GoBack, Some(CONTEXT)),
        KeyBinding::new("alt-right", GoForward, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(IN_TREE)),
        KeyBinding::new("tab", FocusNext, Some(IN_VALUES)),
        KeyBinding::new("tab", FocusNext, Some(IN_ADDRESS)),
        KeyBinding::new("tab", FocusNext, Some(IN_FIND_INPUT)),
        KeyBinding::new("shift-tab", FocusPrev, Some(CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrev, Some(IN_TREE)),
        KeyBinding::new("shift-tab", FocusPrev, Some(IN_VALUES)),
        KeyBinding::new("shift-tab", FocusPrev, Some(IN_ADDRESS)),
        KeyBinding::new("shift-tab", FocusPrev, Some(IN_FIND_INPUT)),
    ]);
    window::bind_keys(cx);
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
    /// True when restoring the last remembered key: missing keys silently fall back to the nearest ancestor.
    from_remembered: bool,
}

impl Jump {
    fn new(target: KeyPath, record_history: bool) -> Self {
        let current = KeyPath::root(target.root);
        Self { target, current, next_index: 0, record_history, trying_direct: false, from_remembered: false }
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

/// Cached state of `regedit`'s read-only Favorites key, loaded lazily on first menu open after each tab
/// open or F5.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum FavoritesState {
    #[default]
    NotAsked,
    /// Deferred until the active selected-key `Ask::Content` completes so `Waiting.content` is not overwritten.
    Queued,
    Reading,
    Ready(Vec<(String, String)>),
    Missing,
    Denied,
    Failed(String),
}

pub(crate) fn favorites_path() -> KeyPath {
    const SEGMENTS: [&str; 7] =
        ["Software", "Microsoft", "Windows", "CurrentVersion", "Applets", "Regedit", "Favorites"];
    KeyPath {
        root: Root::CurrentUser,
        names: SEGMENTS.into_iter().map(Name::from).collect::<Vec<_>>().into(),
    }
}

pub struct Registry {
    ask: Rc<dyn Fn(Ask)>,
    ask_long: Rc<dyn Fn(Job)>,
    next_job_id: u64,
    open_editor: Option<OpenEditor>,
    open_new_window: Option<NewWindow>,
    remembered_send: Option<RememberedSender>,
    remembered_loaded: bool,
    user_navigated: bool,
    remembered_write_error_shown: bool,
    font: FontChoice,
    tree_width: f32,
    details_height: SizedPanel,
    results_height: SizedPanel,
    layout_generation: usize,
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
    /// Value name to select once a jump from a Find result finishes loading its key's content.
    pending_select_value: Option<(KeyPath, Name)>,
    full_value: Option<ValueSeen>,
    loading_value: Option<Name>,
    value_error: Option<SourceError>,
    pending_copy: Option<PendingCopy>,
    binary_width: Width,
    binary_scroll: UniformListScrollHandle,
    show_as_bytes: bool,
    find: FindState,
    export: ExportState,
    print: PrintState,
    favorites: FavoritesState,
    favorites_menu: Option<WeakEntity<PopupMenu>>,
    permissions: Option<WeakEntity<PermissionsDialog>>,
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
    _subscriptions: [Subscription; 3],
}

impl Registry {
    pub fn new(
        ask: Rc<dyn Fn(Ask)>,
        ask_long: Rc<dyn Fn(Job)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = KeyPath::root(Root::ALL[0]);
        let address = cx.new(|cx| {
            InputState::new(window, cx).placeholder(words::ADDRESS_PLACEHOLDER).default_value(initial.text())
        });
        let find = FindState::new(window, cx);

        let view = cx.weak_entity();
        let mut table_delegate = ValueTable::new();
        table_delegate.menu = Some(Rc::new(move |row, menu, _| build_value_menu(view.clone(), row, menu)));
        let values = cx.new(|cx| {
            TableState::new(table_delegate, window, cx).col_selectable(false).loop_selection(false)
        });

        let subscriptions = [
            cx.subscribe_in(&address, window, Self::on_address_event),
            cx.subscribe(&values, Self::on_values_event),
            cx.subscribe(&find.input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.on_find_typed(cx);
                }
            }),
        ];

        Self {
            ask,
            ask_long,
            next_job_id: 0,
            open_editor: None,
            open_new_window: None,
            remembered_send: None,
            remembered_loaded: true,
            user_navigated: false,
            remembered_write_error_shown: false,
            font: FontChoice::default(),
            tree_width: remembered::DEFAULT_TREE_WIDTH,
            layout_generation: 0,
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
            pending_select_value: None,
            full_value: None,
            loading_value: None,
            value_error: None,
            pending_copy: None,
            details_height: SizedPanel::new(DETAILS_HEIGHT, cx),
            results_height: SizedPanel::new(RESULTS_HEIGHT, cx),
            binary_width: Width::One,
            binary_scroll: UniformListScrollHandle::new(),
            show_as_bytes: false,
            find,
            export: ExportState::default(),
            print: PrintState::default(),
            favorites: FavoritesState::NotAsked,
            favorites_menu: None,
            permissions: None,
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

    /// Sets the callback invoked by "New window" in the `⋯` menu.
    pub fn on_new_window(mut self, open: NewWindow) -> Self {
        self.open_new_window = Some(open);
        self
    }

    /// Connects background persistence for `registry.json` (used only by the main window's tab) and
    /// flushes on entity release so closing the main window never drops pending changes.
    pub fn on_remembered(
        mut self,
        send: RememberedSender,
        flush: RememberedFlush,
        cx: &mut Context<Self>,
    ) -> Self {
        self.remembered_send = Some(send);
        self.remembered_loaded = false;
        let weak = cx.weak_entity();
        let release_flush = flush.clone();
        cx.update_default_global::<MainRemembered, _>(|state, _| {
            state.reg = Some(weak);
            state.flush = Some(flush);
            state.pending = None;
        });
        cx.on_release(move |this: &mut Registry, cx: &mut App| {
            if !this.remembered_loaded {
                return;
            }
            let ack = (release_flush)(Some(this.current_remembered(cx)));
            cx.update_default_global::<MainRemembered, _>(|state, _| {
                state.reg = None;
                state.pending = Some(ack);
            });
        })
        .detach();
        self
    }

    /// Applies a font override to the tree, values table, and details data.
    pub fn apply_font(&mut self, font: FontChoice, persist: bool, cx: &mut Context<Self>) {
        if self.font == font {
            return;
        }
        self.font = font.clone();
        let selected_value = self.selected_value.clone();
        self.values.update(cx, |table, cx| {
            table.delegate_mut().set_font(font);
            values::refresh(table, cx);
            // Both lists scroll on the next frame, once the new row heights are measured.
            if let Some(ix) = selected_value.and_then(|name| table.delegate().row_of(&name)) {
                table.vertical_scroll_handle.scroll_to_item(ix, ScrollStrategy::Nearest);
            }
        });
        if !self.selected_unlisted
            && let Some(ix) = self.tree.line_of(&self.selected)
        {
            self.tree_scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
        if persist {
            self.schedule_remembered_save(cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn current_font(&self) -> &FontChoice {
        &self.font
    }

    #[cfg(test)]
    pub(crate) fn current_tree_width(&self) -> f32 {
        self.tree_width
    }

    fn current_remembered(&self, cx: &App) -> Remembered {
        let mut state = Remembered {
            version: remembered::FORMAT_VERSION,
            key: Some(self.selected.text()),
            columns: self.values.read(cx).delegate().remembered_widths(),
            tree_width: self.tree_width,
            font_family: None,
            font_size: None,
        };
        self.font.write_to(&mut state);
        state
    }

    fn schedule_remembered_save(&self, cx: &App) {
        if let Some(send) = &self.remembered_send
            && self.remembered_loaded
        {
            send(RememberedCommand::Save(self.current_remembered(cx)));
        }
    }

    fn flush_remembered(&self, cx: &App) {
        if let Some(send) = &self.remembered_send
            && self.remembered_loaded
        {
            send(RememberedCommand::Flush(Some(self.current_remembered(cx))));
        }
    }

    /// Handles an event from the background `registry.json` persistence worker.
    pub fn receive_remembered(
        &mut self,
        event: RememberedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            RememberedEvent::Loaded(state) => {
                self.remembered_loaded = true;
                self.values.update(cx, |table, cx| {
                    table.delegate_mut().apply_remembered_widths(state.columns);
                    // Call `TableState::refresh` directly so the widget picks up the restored delegate
                    // widths instead of `values::refresh` copying the table's old widths back.
                    table.refresh(cx);
                });
                if (state.tree_width - self.tree_width).abs() > 1.0 {
                    self.tree_width = state.tree_width;
                    self.layout_generation = self.layout_generation.wrapping_add(1);
                }
                if self.font == FontChoice::default() {
                    let loaded_font = FontChoice::from_remembered(&state);
                    if loaded_font != FontChoice::default() {
                        self.apply_font(loaded_font, false, cx);
                    }
                }
                if !self.user_navigated
                    && self.shown
                    && !self.forbidden
                    && let Some(target) = state.key_path()
                    && target != self.selected
                {
                    let mut jump = Jump::new(target, false);
                    jump.from_remembered = true;
                    self.notice = None;
                    self.jump = Some(jump);
                    self.advance_jump(window, cx);
                }
                cx.notify();
            }
            RememberedEvent::WriteFailed(message) => {
                if !self.remembered_write_error_shown {
                    self.remembered_write_error_shown = true;
                    self.notice = Some((words::remembered_write_failed(&message), true));
                    cx.notify();
                }
            }
        }
    }

    /// Opens the tab and jumps directly to `target` (used by "Show in Registry" from Services / Startup).
    /// Wins over any not-yet-loaded remembered key from `registry.json`.
    pub fn show_target(&mut self, target: RegistryTarget, window: &mut Window, cx: &mut Context<Self>) {
        self.user_navigated = true;
        self.show_at(target.key, target.value, window, cx);
    }

    /// Shows the tab and navigates straight to `target` (and optional `value`), used by "Show in Registry"
    /// and by secondary windows ("New window").
    pub fn show_at(
        &mut self,
        target: KeyPath,
        value: Option<Name>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shown = true;
        self.forbidden = false;
        self.focus(window, cx);
        if !self.ever_shown {
            self.ever_shown = true;
            if let Some(send) = &self.remembered_send {
                send(RememberedCommand::Load);
            }
            self.history = vec![target.clone()];
            self.history_pos = 0;
        } else {
            self.left_at = None;
            self.asked_arrows.clear();
        }
        self.pending_select_value = value.map(|name| (target.clone(), name));
        self.start_jump(target, true, window, cx);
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
            if let Some(send) = &self.remembered_send {
                send(RememberedCommand::Load);
            }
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

    /// Called when the user leaves the Registry tab. Drops values and data while keeping which keys are open,
    /// and without stopping or losing Find or Export.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        self.flush_remembered(cx);
        self.shown = false;
        self.left_at = Some(Instant::now());
        (self.ask)(Ask::Forget);
        self.content = None;
        self.details = None;
        self.last_details = None;
        self.loading_content = false;
        self.selected_value = None;
        self.pending_select_value = None;
        self.full_value = None;
        self.loading_value = None;
        self.value_error = None;
        self.pending_copy = None;
        self.jump = None;
        self.asked_arrows.clear();
        self.favorites = FavoritesState::NotAsked;
        self.favorites_menu = None;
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
        self.pending_select_value = None;
        self.asked_arrows.clear();
        self.favorites = FavoritesState::NotAsked;
        self.favorites_menu = None;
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

    /// Opens the Find bar and focuses its text box.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.forbidden {
            return;
        }
        self.address_focused = false;
        self.address_editing = false;
        self.find.focus(window, cx);
        cx.notify();
    }

    /// Handles an answer from the long worker (Find and Export). Kept active even while on another tab.
    pub fn receive_long(&mut self, answer: LongAnswer, _window: &mut Window, cx: &mut Context<Self>) {
        match answer {
            LongAnswer::Forbidden => {
                if let Some(job) = self.find.stop() {
                    (self.ask_long)(job);
                }
                self.export.running = None;
                self.print.running = None;
                if self.shown {
                    self.forbidden = true;
                }
                cx.notify();
            }
            LongAnswer::Found { id, found, keys_read } => {
                if let Some(stop_job) = self.find.on_found(id, found, keys_read) {
                    (self.ask_long)(stop_job);
                }
                cx.notify();
            }
            LongAnswer::FindDone { id, keys_read, closed, not_searched, reached_limit, stopped } => {
                if let Some(next_job) = self.find.on_done(
                    id,
                    keys_read,
                    closed,
                    not_searched,
                    reached_limit,
                    stopped,
                    &mut self.next_job_id,
                ) {
                    (self.ask_long)(next_job);
                }
                cx.notify();
            }
            LongAnswer::Exporting { id, keys } => {
                if self.export.on_progress(id, keys) {
                    cx.notify();
                }
            }
            LongAnswer::ExportDone { id, result } => {
                if self.export.on_done(id, result) {
                    cx.notify();
                }
            }
            LongAnswer::PrintStarted { id } => {
                if self.print.on_started(id) {
                    cx.notify();
                }
            }
            LongAnswer::Printing { id, keys, pages } => {
                if self.print.on_progress(id, keys, pages) {
                    cx.notify();
                }
            }
            LongAnswer::PrintDone { id, result } => {
                if self.print.on_done(id, result) {
                    cx.notify();
                }
            }
        }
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
                Answer::Forbidden
                | Answer::Content(..)
                | Answer::Value(..)
                | Answer::Security(..)
                | Answer::Effective(..) => {}
            }
            return;
        }

        match answer {
            Answer::Forbidden => {
                self.forbidden = true;
                self.loading_content = false;
                self.loading_value = None;
                self.pending_copy = None;
                self.pending_select_value = None;
                self.jump = None;
                self.notice = None;
                self.favorites = FavoritesState::NotAsked;
                self.favorites_menu = None;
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
                if matches!(self.favorites, FavoritesState::Reading) && path == favorites_path() {
                    self.apply_favorites(&values_result, window, cx);
                    if path != self.selected
                        && !self.jump.as_ref().is_some_and(|j| j.trying_direct && j.direct_path() == path)
                    {
                        return;
                    }
                }
                if let Some(jump) = &self.jump
                    && jump.trying_direct
                    && jump.direct_path() == path
                {
                    let Some(jump) = self.jump.take() else { return };
                    if info.is_ok() || values_result.is_ok() {
                        if jump.from_remembered && !self.user_navigated {
                            self.history = vec![path.clone()];
                            self.history_pos = 0;
                        } else if jump.record_history {
                            self.push_history(path.clone());
                        }
                        self.selected = path.clone();
                        self.selected_unlisted = self.tree.line_of(&path).is_none();
                        self.sync_address(window, cx);
                        self.apply_content(path, info, values_result, window, cx);
                        self.refresh_nearest_open_parent(&jump.current);
                        self.schedule_remembered_save(cx);
                    } else if jump.from_remembered {
                        self.loading_content = false;
                        self.pending_select_value = None;
                        let nearest = jump.current;
                        if !self.user_navigated {
                            self.history = vec![nearest.clone()];
                            self.history_pos = 0;
                        }
                        self.select_key(nearest, false, true, false, window, cx);
                        self.flush_queued_favorites();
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
            Answer::Security(path, result) => {
                if let Some(dialog) = self.permissions.as_ref().and_then(WeakEntity::upgrade) {
                    dialog.update(cx, |dialog, cx| dialog.on_security(&path, result, cx));
                }
            }
            Answer::Effective(path, account, result) => {
                if let Some(dialog) = self.permissions.as_ref().and_then(WeakEntity::upgrade) {
                    dialog.update(cx, |dialog, cx| dialog.on_effective(&path, &account, result, cx));
                }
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
        if let Some(export_status) = self.export.status() {
            parts.push(export_status);
        }
        if let Some(print_status) = self.print.status() {
            parts.push(print_status);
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

    /// Optional status-bar button for an active export ("Stop") or completed export with unread items.
    pub fn render_status_action(&self, entity: &Entity<Self>, _cx: &App) -> Option<AnyElement> {
        if self.forbidden {
            return None;
        }
        if self.export.running.is_some() {
            let reg = entity.downgrade();
            return Some(
                Button::new("reg-export-stop")
                    .debug_selector(|| "reg-export-stop".into())
                    .ghost()
                    .xsmall()
                    .icon(IconName::Square)
                    .label(words::EXPORT_STOP)
                    .on_click(move |_, _, cx| {
                        reg.update(cx, |this, cx| this.stop_export(cx)).ok();
                    })
                    .into_any_element(),
            );
        }
        if self.print.running.is_some() {
            let reg = entity.downgrade();
            return Some(
                Button::new("reg-print-stop")
                    .debug_selector(|| "reg-print-stop".into())
                    .ghost()
                    .xsmall()
                    .icon(IconName::Square)
                    .label(words::PRINT_STOP)
                    .on_click(move |_, _, cx| {
                        reg.update(cx, |this, cx| this.stop_print(cx)).ok();
                    })
                    .into_any_element(),
            );
        }
        if self.export.report().is_some() {
            let reg = entity.downgrade();
            return Some(
                Button::new("reg-export-report")
                    .debug_selector(|| "reg-export-report".into())
                    .ghost()
                    .xsmall()
                    .label(words::EXPORT_SHOW_REPORT)
                    .on_click(move |_, window, cx| {
                        reg.update(cx, |this, cx| this.open_export_report(window, cx)).ok();
                    })
                    .into_any_element(),
            );
        }
        if self.print.report().is_some() {
            let reg = entity.downgrade();
            return Some(
                Button::new("reg-print-report")
                    .debug_selector(|| "reg-print-report".into())
                    .ghost()
                    .xsmall()
                    .label(words::EXPORT_SHOW_REPORT)
                    .on_click(move |_, window, cx| {
                        reg.update(cx, |this, cx| this.open_print_report(window, cx)).ok();
                    })
                    .into_any_element(),
            );
        }
        None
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
        let pending_value = if self.pending_select_value.as_ref().is_some_and(|(key, _)| *key == path) {
            self.pending_select_value.take().map(|(_, name)| name)
        } else {
            None
        };
        let kept_value = pending_value.or_else(|| same_key.then(|| self.selected_value.clone()).flatten());

        self.content = Some((path.clone(), info));
        self.last_details = None;

        self.values.update(cx, |table, cx| {
            match values_result {
                Ok(list) => table.delegate_mut().set_values(list),
                Err(err) => table.delegate_mut().set_error(words::source_error(&err)),
            }
            table.clear_selection(cx);
            let target_row = kept_value.as_ref().and_then(|name| table.delegate().row_of(name));
            if let Some(row_ix) = target_row {
                table.set_selected_row(row_ix, cx);
            }
            values::refresh(table, cx);
            if let Some(row_ix) = target_row {
                table.scroll_to_row(row_ix, cx);
            }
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
        self.flush_queued_favorites();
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
        if matches!(self.favorites, FavoritesState::Reading) {
            self.favorites = FavoritesState::Queued;
        }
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
        if self.pending_select_value.as_ref().is_some_and(|(key, _)| *key != canonical) {
            self.pending_select_value = None;
        }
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
            if let Some((_, want_name)) = self.pending_select_value.take() {
                self.select_value_by_name(&want_name, cx);
            }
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
        self.schedule_remembered_save(cx);
    }

    fn select_value_by_name(&mut self, name: &Name, cx: &mut Context<Self>) {
        let row = {
            let delegate = self.values.read(cx).delegate();
            delegate.row_of(name).and_then(|ix| delegate.row(ix).cloned().map(|row| (ix, row)))
        };
        if let Some((ix, row)) = row {
            self.values.update(cx, |table, cx| {
                table.set_selected_row(ix, cx);
                table.scroll_to_row(ix, cx);
                cx.notify();
            });
            self.select_value_row(row, cx);
        }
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
                self.user_navigated = true;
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
                self.user_navigated = true;
                self.start_jump(target, true, window, cx);
            }
            KeyAction::Export(path, format) => {
                self.begin_export(vec![path], format, window, cx);
            }
            KeyAction::Print(path) => {
                self.begin_print(vec![path], window, cx);
            }
            KeyAction::Permissions(path) => {
                self.open_permissions(path, window, cx);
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
        if jump.from_remembered && !self.user_navigated {
            self.history = vec![canonical.clone()];
            self.history_pos = 0;
        }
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
        if matches!(self.favorites, FavoritesState::Reading) {
            self.favorites = FavoritesState::Queued;
        }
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
        self.pending_select_value = None;
        self.notice = Some((message, true));
        self.select_key(nearest, record_history, true, true, window, cx);
        self.flush_queued_favorites();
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
                self.user_navigated = true;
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
                let (user_changed, need_refresh) =
                    table.update(cx, |table, _| table.delegate_mut().on_column_widths_changed(&widths));
                if need_refresh {
                    let table = table.downgrade();
                    cx.defer(move |cx| {
                        table.update(cx, |table, cx| table.refresh(cx)).ok();
                    });
                }
                if user_changed {
                    self.schedule_remembered_save(cx);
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
        self.user_navigated = true;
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
        let on_values = self.values.focus_handle(cx).is_focused(window);
        let on_address = self.address.focus_handle(cx).is_focused(window);
        let on_find = self.find.input.focus_handle(cx).is_focused(window);

        let current = if on_values {
            1
        } else if on_address {
            2
        } else if on_find {
            3
        } else {
            0
        };
        let target = if forward { (current + 1) % 4 } else { (current + 3) % 4 };
        match target {
            0 => self.focus(window, cx),
            1 => self.values.update(cx, |table, cx| table.focus_handle(cx).focus(window, cx)),
            2 => self.focus_address(window, cx),
            _ => self.open_find(window, cx),
        }
    }

    /// Searches what is in the box, a moment after the last letter.
    fn on_find_typed(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.find.close() {
            (self.ask_long)(job);
        }
        if !self.forbidden && !self.find.input.read(cx).value().is_empty() {
            self.find.pending = true;
            self.find.typing = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(find::TYPING_DELAY).await;
                let _ = this.update(cx, |this, cx| this.start_find(cx));
            });
        }
        cx.notify();
    }

    /// `Enter` in the box: searches at once, or goes to the next match of the search already made.
    fn enter_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.pending || !(self.find.running || self.find.ever_ran) {
            self.find.typing = Task::ready(());
            self.start_find(cx);
        } else {
            self.step_find(true, window, cx);
        }
    }

    fn start_find(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.find.start(&self.selected, &mut self.next_job_id, cx) {
            (self.ask_long)(job);
            cx.notify();
        }
    }

    fn stop_or_close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.running {
            if let Some(job) = self.find.stop() {
                (self.ask_long)(job);
            }
            cx.notify();
        } else if self.find.pending || self.find.ever_ran || !self.find.input.read(cx).value().is_empty() {
            self.close_find(window, cx);
        }
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(job) = self.find.close() {
            (self.ask_long)(job);
        }
        self.find.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.focus(window, cx);
        cx.notify();
    }

    fn handle_find_bar(&mut self, action: FindBarAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            FindBarAction::ToggleKeys(on) => self.find.keys = on,
            FindBarAction::ToggleValues(on) => self.find.values = on,
            FindBarAction::ToggleData(on) => self.find.data = on,
            FindBarAction::ToggleWhole(on) => self.find.whole = on,
            FindBarAction::SetFromStart(from_start) => self.find.from_start = from_start,
            FindBarAction::Stop => {
                if let Some(job) = self.find.stop() {
                    (self.ask_long)(job);
                }
            }
            FindBarAction::Prev => self.step_find(false, window, cx),
            FindBarAction::Next => self.step_find(true, window, cx),
        }
        // What to look at has changed: the search in the box is made again.
        let changed = !matches!(action, FindBarAction::Stop | FindBarAction::Prev | FindBarAction::Next);
        if changed && !self.find.input.read(cx).value().is_empty() {
            if let Some(job) = self.find.stop() {
                (self.ask_long)(job);
            }
            self.find.typing = Task::ready(());
            self.start_find(cx);
        }
        cx.notify();
    }

    fn step_find(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.running && !self.find.ever_ran {
            self.open_find(window, cx);
            return;
        }
        if let Some(found) = self.find.step(forward) {
            self.jump_to_found(found, window, cx);
            cx.notify();
        }
    }

    fn select_find_result(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.find.results_focus.focus(window, cx);
        if let Some(found) = self.find.select(ix) {
            self.jump_to_found(found, window, cx);
            cx.notify();
        }
    }

    fn jump_to_found(&mut self, found: Found, window: &mut Window, cx: &mut Context<Self>) {
        let want_value = find::value_of(&found.what);
        self.pending_select_value = want_value.clone().map(|name| (found.key.clone(), name));
        if found.key == self.selected && !self.loading_content && self.content.is_some() {
            if let Some(name) = want_value {
                self.pending_select_value = None;
                self.select_value_by_name(&name, cx);
            }
            return;
        }
        self.start_jump(found.key, true, window, cx);
    }

    /// Opens the read-only Permissions dialog for `key`.
    pub fn open_permissions(&mut self, key: KeyPath, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = PermissionsDialog::open(key, self.ask.clone(), window, cx);
        self.permissions = Some(dialog.downgrade());
        cx.notify();
    }

    /// Opens the export preview dialog for one or more starting keys and `format`.
    pub fn begin_export(
        &mut self,
        keys: Vec<KeyPath>,
        format: ExportFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let on_confirm =
            Rc::new(move |keys: Vec<KeyPath>, format: ExportFormat, window: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| this.choose_export_file(keys, format, window, cx)).ok();
            });
        export::open_preview(keys, format, on_confirm, window, cx);
    }

    /// Opens the export preview dialog for exporting everything (`HKEY_LOCAL_MACHINE` and `HKEY_USERS`).
    pub fn begin_export_everything(
        &mut self,
        format: ExportFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_export(export::everything_roots(), format, window, cx);
    }

    fn choose_export_file(
        &mut self,
        keys: Vec<KeyPath>,
        format: ExportFormat,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = export::default_directory();
        let suggested = export::safe_filename_for(&keys, format);
        let receiver = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| match receiver.await {
            Ok(Ok(Some(path))) => {
                this.update(cx, |this, cx| this.start_export(keys, format, path, cx)).ok();
            }
            Ok(Ok(None)) | Err(_) => {}
            Ok(Err(err)) => {
                this.update(cx, |this, cx| {
                    this.export.outcome = Some(ExportOutcome::Failed(err.to_string()));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn start_export(
        &mut self,
        keys: Vec<KeyPath>,
        format: ExportFormat,
        file: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.export.running.is_some() {
            self.notice = Some((words::EXPORT_ALREADY_RUNNING.to_owned(), true));
            cx.notify();
            return;
        }
        if self.print.running.is_some() {
            self.notice = Some((words::PRINT_ALREADY_RUNNING.to_owned(), true));
            cx.notify();
            return;
        }
        self.print.outcome = None;
        let job = self.export.start(keys, format, file, &mut self.next_job_id);
        (self.ask_long)(job);
        cx.notify();
    }

    fn stop_export(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.export.stop() {
            (self.ask_long)(job);
            cx.notify();
        }
    }

    fn open_export_report(&self, window: &mut Window, cx: &mut App) {
        if let Some(exported) = self.export.report() {
            export::open_report(exported.clone(), window, cx);
        }
    }

    /// Opens the print preview dialog for one or more starting keys.
    pub fn begin_print(&mut self, keys: Vec<KeyPath>, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let on_confirm = Rc::new(move |keys: Vec<KeyPath>, _window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.start_print(keys, cx)).ok();
        });
        print::open_preview(keys, on_confirm, window, cx);
    }

    /// Opens the print preview dialog for printing everything (`HKEY_LOCAL_MACHINE` and `HKEY_USERS`).
    pub fn begin_print_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_print(export::everything_roots(), window, cx);
    }

    fn start_print(&mut self, keys: Vec<KeyPath>, cx: &mut Context<Self>) {
        if self.export.running.is_some() {
            self.notice = Some((words::EXPORT_ALREADY_RUNNING.to_owned(), true));
            cx.notify();
            return;
        }
        if self.print.running.is_some() {
            self.notice = Some((words::PRINT_ALREADY_RUNNING.to_owned(), true));
            cx.notify();
            return;
        }
        self.export.outcome = None;
        let owner = rsvc_platform::print::active_window();
        let job = self.print.start(keys, owner, &mut self.next_job_id);
        (self.ask_long)(job);
        cx.notify();
    }

    fn stop_print(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.print.stop() {
            (self.ask_long)(job);
            cx.notify();
        }
    }

    fn open_print_report(&self, window: &mut Window, cx: &mut App) {
        if let Some(printed) = self.print.report() {
            print::open_report(printed.clone(), window, cx);
        }
    }

    /// Requests the `regedit` Favorites key once per tab opening or F5 when the `⋯` menu is opened.
    pub(crate) fn ensure_favorites_requested(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.favorites, FavoritesState::NotAsked) {
            return;
        }
        if self.loading_content || self.jump.as_ref().is_some_and(|jump| jump.trying_direct) {
            self.favorites = FavoritesState::Queued;
        } else {
            self.favorites = FavoritesState::Reading;
            (self.ask)(Ask::Content(favorites_path()));
        }
        cx.notify();
    }

    fn flush_queued_favorites(&mut self) {
        if matches!(self.favorites, FavoritesState::Queued) {
            self.favorites = FavoritesState::Reading;
            (self.ask)(Ask::Content(favorites_path()));
        }
    }

    fn apply_favorites(
        &mut self,
        values_result: &Result<Vec<ValueSeen>, SourceError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.favorites = match values_result {
            Ok(list) => {
                let mut pairs: Vec<(Name, String)> = list
                    .iter()
                    .filter(|seen| !seen.name.is_empty())
                    .filter_map(|seen| match meaning(seen.kind, &seen.data, seen.size) {
                        Meaning::Text(units) => {
                            let target = String::from_utf16_lossy(&units);
                            (!target.is_empty()).then_some((seen.name.clone(), target))
                        }
                        _ => None,
                    })
                    .collect();
                pairs.sort_by(|(a, _), (b, _)| cmp_names(a, b));
                let items =
                    pairs.into_iter().map(|(name, target)| (words::value_name(&name), target)).collect();
                FavoritesState::Ready(items)
            }
            Err(SourceError::NotFound) => FavoritesState::Missing,
            Err(SourceError::Denied) => FavoritesState::Denied,
            Err(SourceError::Failed(problem)) => FavoritesState::Failed(problem.to_string()),
            Err(SourceError::InvalidQuery(reason)) => FavoritesState::Failed(reason.to_string()),
        };

        if let Some(menu) = self.favorites_menu.as_ref().and_then(WeakEntity::upgrade) {
            let state = self.favorites.clone();
            let view = cx.weak_entity();
            menu.update(cx, |menu, cx| {
                menu.rebuild(window, cx, |menu, _, _| populate_favorites_menu(menu, &state, view));
            });
        }
        cx.notify();
    }

    fn set_binary_mode(&mut self, as_bytes: bool, cx: &mut Context<Self>) {
        if self.show_as_bytes != as_bytes {
            self.show_as_bytes = as_bytes;
            cx.notify();
        }
    }

    fn set_binary_width(&mut self, width: Width, cx: &mut Context<Self>) {
        if self.binary_width != width {
            self.binary_width = width;
            cx.notify();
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
        let find_view = cx.weak_entity();
        let on_find: find::FindBarHandler = Rc::new(move |action, window, cx| {
            find_view.update(cx, |this, cx| this.handle_find_bar(action, window, cx)).ok();
        });

        h_flex()
            .flex_wrap()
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
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .key_context(ADDRESS_CONTEXT)
                    .child(Input::new(&self.address).aria_label(words::ADDRESS)),
            )
            .child(self.find.render_search(on_find, cx))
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
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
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

                        let fav_view = view.clone();
                        let menu =
                            menu.separator().submenu(words::FAVORITES, window, cx, move |sub, _, cx| {
                                let sub_weak = cx.entity().downgrade();
                                let state = fav_view
                                    .update(cx, |this, cx| {
                                        this.favorites_menu = Some(sub_weak);
                                        this.ensure_favorites_requested(cx);
                                        this.favorites.clone()
                                    })
                                    .unwrap_or(FavoritesState::Missing);
                                populate_favorites_menu(sub, &state, fav_view.clone())
                            });

                        let export_key = selected.clone();
                        let export_view = view.clone();
                        let menu = menu.submenu(words::EXPORT, window, cx, move |sub, window, cx| {
                            let sub = export::FORMATS.into_iter().fold(sub, |sub, format| {
                                let key = export_key.clone();
                                let view = export_view.clone();
                                sub.item(PopupMenuItem::new(words::export_format(format)).on_click(
                                    move |_, window, cx| {
                                        view.update(cx, |this, cx| {
                                            this.begin_export(vec![key.clone()], format, window, cx);
                                        })
                                        .ok();
                                    },
                                ))
                            });
                            let all_view = export_view.clone();
                            sub.separator().submenu(words::EXPORT_EVERYTHING, window, cx, move |all, _, _| {
                                export::FORMATS.into_iter().fold(all, |all, format| {
                                    let view = all_view.clone();
                                    all.item(PopupMenuItem::new(words::export_format(format)).on_click(
                                        move |_, window, cx| {
                                            view.update(cx, |this, cx| {
                                                this.begin_export_everything(format, window, cx);
                                            })
                                            .ok();
                                        },
                                    ))
                                })
                            })
                        });

                        let print_key = selected.clone();
                        let print_view = view.clone();
                        let menu = menu.submenu(words::PRINT, window, cx, move |sub, _, _| {
                            let branch_key = print_key.clone();
                            let branch_view = print_view.clone();
                            let all_view = print_view.clone();
                            sub.item(PopupMenuItem::new(words::PRINT_THIS_BRANCH).on_click(
                                move |_, window, cx| {
                                    branch_view
                                        .update(cx, |this, cx| {
                                            this.begin_print(vec![branch_key.clone()], window, cx);
                                        })
                                        .ok();
                                },
                            ))
                            .separator()
                            .item(
                                PopupMenuItem::new(words::PRINT_EVERYTHING).on_click(move |_, window, cx| {
                                    all_view
                                        .update(cx, |this, cx| this.begin_print_everything(window, cx))
                                        .ok();
                                }),
                            )
                        });

                        let perm_key = selected.clone();
                        let perm_view = view.clone();
                        let menu = menu.item(PopupMenuItem::new(words::PERMISSIONS).on_click(
                            move |_, window, cx| {
                                perm_view
                                    .update(cx, |this, cx| {
                                        this.open_permissions(perm_key.clone(), window, cx);
                                    })
                                    .ok();
                            },
                        ));

                        let font_view = view.clone();
                        let menu = menu.separator().item(PopupMenuItem::new(words::FONT).on_click(
                            move |_, window, cx| {
                                font_view.update(cx, |this, cx| this.open_font_dialog(window, cx)).ok();
                            },
                        ));

                        let new_win_key = selected.clone();
                        let new_win_view = view.clone();
                        let has_new_window =
                            view.upgrade().is_some_and(|this| this.read(cx).open_new_window.is_some());
                        let menu = menu.item(
                            PopupMenuItem::new(words::NEW_WINDOW).disabled(!has_new_window).on_click(
                                move |_, window, cx| {
                                    let action = new_win_view.upgrade().and_then(|this| {
                                        let reg = this.read(cx);
                                        Some((reg.open_new_window.clone()?, reg.font.clone()))
                                    });
                                    if let Some((open, font)) = action {
                                        open(new_win_key.clone(), font, window, cx);
                                    }
                                },
                            ),
                        );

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

    fn open_font_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.font.clone();
        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            FontDialog::open(
                current,
                Rc::new(move |choice, _, cx| {
                    view.update(cx, |this, cx| this.apply_font(choice, true, cx)).ok();
                }),
                window,
                cx,
            );
        });
    }

    fn on_tree_width_measured(&mut self, width: Pixels, cx: &App) {
        if !self.shown || !self.remembered_loaded {
            return;
        }
        let raw = f32::from(width);
        if !(remembered::MIN_TREE_WIDTH..=remembered::MAX_TREE_WIDTH).contains(&raw) {
            return;
        }
        if (raw - self.tree_width).abs() > 1.0 {
            self.tree_width = raw.round();
            self.schedule_remembered_save(cx);
        }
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
            ("reg-tree-list", self.font.effective_size() as usize),
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let lines = this.tree.lines();
                let font = &this.font;
                range
                    .filter_map(|ix| {
                        let line = lines.get(ix)?;
                        let selected = !this.selected_unlisted && line.path == this.selected;
                        let reading = this.tree.is_reading(&line.path);
                        Some(tree::render_line(ix, line, selected, reading, font, handle.clone(), cx))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.tree_scroll)
        .with_decoration(VisibleTracker(view))
        .size_full();

        div()
            .id("reg-tree")
            .debug_selector(|| "reg-tree-box".into())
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

    fn render_find_results(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let count = self.find.results.len();
        let view = cx.weak_entity();
        let on_click: find::ResultClickHandler = Rc::new(move |ix, window, cx| {
            view.update(cx, |this, cx| this.select_find_result(ix, window, cx)).ok();
        });

        let list = uniform_list(
            "reg-find-results-list",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|ix| {
                        let found = this.find.results.get(ix)?;
                        let selected = this.find.selected == Some(ix);
                        Some(find::render_result_row(ix, found, selected, on_click.clone(), cx))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.find.scroll)
        .size_full();

        v_flex()
            .id("reg-find-results")
            .test_support()
            .role(Role::List)
            .aria_label(words::FIND_RESULTS)
            .size_full()
            .bg(theme.background)
            .border_t_1()
            .border_color(theme.border)
            .key_context(IN_FIND_RESULTS)
            .track_focus(&self.find.results_focus)
            .on_action(cx.listener(|this, _: &FindResultsUp, _, cx| {
                this.find.move_selection(-1);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FindResultsDown, _, cx| {
                this.find.move_selection(1);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FindResultsOpen, window, cx| {
                if let Some(ix) = this.find.selected {
                    this.select_find_result(ix, window, cx);
                }
            }))
            .child(find::render_results_header(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(list)
                    .vertical_scrollbar(&self.find.scroll),
            )
            .child(find::render_summary_bar(self.find.summary(), cx))
    }

    fn render_right(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, model, reading_banner) = if self.loading_content {
            let heading = words::reading_key(&self.loading_target());
            (heading.clone(), self.last_details.as_deref(), Some(heading))
        } else {
            (words::visible_path(&self.selected), self.details.as_deref(), None)
        };
        let (background, border, title_color) = {
            let theme = cx.theme();
            let title_color = if self.loading_content { theme.muted_foreground } else { theme.foreground };
            (theme.background, theme.border, title_color)
        };

        let table = DataTable::new(&self.values)
            .bordered(false)
            .stripe(true)
            .accessibility_label(words::VALUES_TABLE);
        let table = match self.font.size {
            Some(size) if size <= SMALL_TABLE_UP_TO => table.small(),
            Some(size) if size >= LARGE_TABLE_FROM => table.large(),
            _ => table,
        };

        let values_entity = self.values.downgrade();
        let table_box = div().debug_selector(|| "reg-values-box".into()).size_full().child(table);
        let table_box = table_box.on_prepaint(move |bounds, window, cx| {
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

        let view_mode = cx.weak_entity();
        let view_width = cx.weak_entity();
        let bytes_view = BytesView {
            as_bytes: self.show_as_bytes,
            width: self.binary_width,
            scroll: &self.binary_scroll,
            font: &self.font,
            on_mode: Rc::new(move |as_bytes, _, cx| {
                view_mode.update(cx, |this, cx| this.set_binary_mode(as_bytes, cx)).ok();
            }),
            on_width: Rc::new(move |width, _, cx| {
                view_width.update(cx, |this, cx| this.set_binary_width(width, cx)).ok();
            }),
        };

        let values_and_details = v_resizable("registry-v-split")
            .with_state(self.details_height.state())
            .child(resizable_panel().child(table_box))
            .child(self.details_height.panel().child(details::render(model, reading_banner, bytes_view, cx)));

        let body = if self.find.has_results_panel() {
            v_resizable("registry-find-split")
                .with_state(self.results_height.state())
                .child(resizable_panel().child(values_and_details))
                .child(self.results_height.panel().child(self.render_find_results(cx)))
                .into_any_element()
        } else {
            values_and_details.into_any_element()
        };

        v_flex()
            .size_full()
            .bg(background)
            .child(
                h_flex().w_full().px_3().py_1p5().border_b_1().border_color(border).child(
                    Label::new(title)
                        .id("reg-key-title")
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(title_color),
                ),
            )
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

/// Parses a `regedit` favorite target, stripping any localized "Computer\" prefix before `HKEY_`.
pub(crate) fn parse_favorite_target(target: &str) -> Option<KeyPath> {
    KeyPath::parse(target).or_else(|| {
        let ix = target.to_ascii_uppercase().find("HKEY_")?;
        KeyPath::parse(&target[ix..])
    })
}

fn populate_favorites_menu(menu: PopupMenu, state: &FavoritesState, view: WeakEntity<Registry>) -> PopupMenu {
    match state {
        FavoritesState::NotAsked | FavoritesState::Queued | FavoritesState::Reading => {
            menu.item(PopupMenuItem::new(words::READING).disabled(true))
        }
        FavoritesState::Missing => menu.item(PopupMenuItem::new(words::NO_FAVORITES).disabled(true)),
        FavoritesState::Denied => menu.item(PopupMenuItem::new(words::DENIED).disabled(true)),
        FavoritesState::Failed(msg) => menu.item(PopupMenuItem::new(msg.clone()).disabled(true)),
        FavoritesState::Ready(items) if items.is_empty() => {
            menu.item(PopupMenuItem::new(words::NO_FAVORITES).disabled(true))
        }
        FavoritesState::Ready(items) => items.iter().fold(menu, |menu, (name, target)| {
            let view = view.clone();
            let target = target.clone();
            menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                view.update(cx, |this, cx| match parse_favorite_target(&target) {
                    Some(path) => this.start_jump(path, true, window, cx),
                    None => {
                        this.notice = Some((words::NOT_A_KEY.to_owned(), true));
                        cx.notify();
                    }
                })
                .ok();
            }))
        }),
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = window.viewport_size().height;
        self.details_height.place(true, height, cx);
        self.results_height.place(self.find.has_results_panel(), height, cx);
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
            .on_action(cx.listener(|this, _: &OpenFind, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &StartFind, window, cx| this.enter_find(window, cx)))
            .on_action(cx.listener(|this, _: &StopOrCloseFind, window, cx| {
                this.stop_or_close_find(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| this.step_find(true, window, cx)))
            .on_action(cx.listener(|this, _: &FindPrev, window, cx| this.step_find(false, window, cx)))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_back(window, cx)))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| this.go_forward(window, cx)))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle_focus(true, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPrev, window, cx| this.cycle_focus(false, window, cx)))
            .on_action(cx.listener(|this, _: &CopySelected, window, cx| this.copy_selected(window, cx)))
            .on_action(cx.listener(|this, _: &PrintSelected, window, cx| {
                let key = this.selected.clone();
                this.begin_print(vec![key], window, cx);
            }))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.go_back(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.go_forward(window, cx)),
            )
            .child(self.render_toolbar(cx))
            .child(div().w_full().flex_1().min_h_0().child({
                let tree_view = cx.weak_entity();
                let tree_pane =
                    div().size_full().child(self.render_tree(cx)).on_prepaint(move |bounds, _, cx| {
                        if let Some(view) = tree_view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.on_tree_width_measured(bounds.size.width, cx);
                            });
                        }
                    });
                h_resizable(SharedString::from(format!("registry-h-split-{}", self.layout_generation)))
                    .child(
                        resizable_panel()
                            .size(px(self.tree_width))
                            .size_range(px(remembered::MIN_TREE_WIDTH)..px(remembered::MAX_TREE_WIDTH))
                            .child(tree_pane),
                    )
                    .child(resizable_panel().child(self.render_right(cx)))
            }))
            .into_any_element()
    }
}
