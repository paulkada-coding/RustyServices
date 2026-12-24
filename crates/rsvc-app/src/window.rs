//! The main window: search, kinds and filters, the list, the details and a status bar.

use crate::{
    details::Details,
    history,
    link::Link,
    look,
    preview::{self, Goal, Preview},
    table::EntryList,
    text,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, TitleBar,
    button::{Button, ButtonGroup, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    table::{DataTable, TableEvent, TableState},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    change::{Change, Offers},
    model::{Changes, Progress, Snapshot},
    outline::View,
    row::{EntryId, EntryKind},
    time::LocalTime,
    view::{Filter, Query},
};
use rsvc_engine::Request;
use rsvc_platform::{clock, console, console::Console};
use std::rc::Rc;

/// Above the dialogs, which have less than this: the window can be moved and closed while one is open.
const TITLE_BAR_PRIORITY: usize = 1_000_000;

const CONTEXT: &str = "MainWindow";
/// The context names are those of the widgets of `gpui-component`.
const IN_LIST: &str = "MainWindow > DataTable";
const IN_SEARCH: &str = "MainWindow > Input";

actions!(
    main_window,
    [
        FocusSearch,
        FocusList,
        Back,
        ShowAll,
        ShowServices,
        ShowTasks,
        ToggleHideWindows,
        ToggleDetails,
        GoIn,
        GoOut,
        RefreshAll,
        UndoLast
    ]
);

/// To be called after `gpui_kit::init`: the last binding wins, and some keys already mean something to the widgets.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-f", FocusSearch, Some(CONTEXT)),
        KeyBinding::new("ctrl-1", ShowAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-2", ShowServices, Some(CONTEXT)),
        KeyBinding::new("ctrl-3", ShowTasks, Some(CONTEXT)),
        KeyBinding::new("ctrl-h", ToggleHideWindows, Some(CONTEXT)),
        KeyBinding::new("ctrl-h", ToggleHideWindows, Some(IN_SEARCH)),
        KeyBinding::new("f5", RefreshAll, Some(CONTEXT)),
        // In the search box these keys undo the typing.
        KeyBinding::new("ctrl-z", UndoLast, Some(CONTEXT)),
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("escape", Back, Some(IN_LIST)),
        KeyBinding::new("escape", Back, Some(IN_SEARCH)),
        KeyBinding::new("enter", ToggleDetails, Some(IN_LIST)),
        KeyBinding::new("right", GoIn, Some(IN_LIST)),
        KeyBinding::new("left", GoOut, Some(IN_LIST)),
        KeyBinding::new("enter", FocusList, Some(IN_SEARCH)),
        KeyBinding::new("down", FocusList, Some(IN_SEARCH)),
    ]);
}

pub struct MainWindow {
    table: Entity<TableState<EntryList>>,
    search: Entity<InputState>,
    snapshot: Snapshot,
    /// When the last read of everything ended.
    read_at: Option<LocalTime>,
    selected: Option<EntryId>,
    /// The user wants the details, whenever there is a selected entry.
    details_open: bool,
    /// Something the user asked for that did not work.
    notice: Option<String>,
    /// Alive while its dialog is open.
    preview: Option<WeakEntity<Preview>>,
    send: Rc<dyn Fn(Request)>,
    /// Otherwise the changes can only be previewed.
    can_change: bool,
    /// The last change whose result the user has closed.
    closed_change: Option<u64>,
    _receiver: Task<()>,
    _subscriptions: [Subscription; 5],
}

impl MainWindow {
    pub fn new(link: Link, window: &mut Window, cx: &mut Context<Self>) -> Self {
        look::apply(window, cx);
        let Link { snapshots, send, can_change } = link;
        let list = EntryList::new(send.clone());
        let table =
            cx.new(|cx| TableState::new(list, window, cx).col_selectable(false).loop_selection(false));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(text::SEARCH));
        // From the start the arrows move in the list, and typing searches.
        table.focus_handle(cx).focus(window, cx);

        let subscriptions = [
            cx.subscribe(&table, Self::on_table_event),
            cx.subscribe(&search, |this, search, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = search.read(cx).value();
                    this.change_query(cx, |query| query.set_search(&value));
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                look::apply(window, cx);
            }),
            cx.observe_window_visibility(window, |this, visibility, _, _| {
                (this.send)(Request::Visible(visibility.is_visible()));
            }),
            cx.observe_window_activation(window, |this, window, _| {
                (this.send)(Request::Active(window.is_window_active()));
            }),
        ];
        let early = snapshots.try_recv().ok();
        let receiver = cx.spawn(async move |this, cx| {
            while let Ok(mut snapshot) = snapshots.recv().await {
                // Only the last one matters, if several arrived while the window was busy.
                while let Ok(newer) = snapshots.try_recv() {
                    snapshot = newer;
                }
                if this.update(cx, |this, cx| this.show(snapshot, cx)).is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            table,
            search,
            snapshot: Snapshot::default(),
            read_at: None,
            selected: None,
            details_open: true,
            notice: None,
            preview: None,
            send,
            can_change,
            closed_change: None,
            _receiver: receiver,
            _subscriptions: subscriptions,
        };
        // The engine started before the window, so the first frame already has something to show.
        if let Some(snapshot) = early {
            this.show(snapshot, cx);
        }
        this
    }

    #[cfg(any(test, feature = "bench"))]
    pub fn table(&self) -> &Entity<TableState<EntryList>> {
        &self.table
    }

    #[cfg(feature = "bench")]
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    fn show(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let is_complete = |snapshot: &Snapshot| {
            let complete =
                |progress: &Progress| progress.listed && !progress.reading && progress.problem.is_none();
            complete(&snapshot.services_progress) && complete(&snapshot.tasks_progress)
        };
        if is_complete(&snapshot) && !is_complete(&self.snapshot) {
            self.read_at = Some(clock::now());
        }
        self.snapshot = snapshot;
        self.change_list(cx, |list, snapshot| list.update(snapshot));
        if let Some(preview) = self.preview.as_ref().and_then(WeakEntity::upgrade) {
            preview.update(cx, |preview, cx| {
                preview.update(&self.snapshot);
                cx.notify();
            });
        }
    }

    pub fn change_query(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Query)) {
        self.change_list(cx, |list, _| list.change_query(change));
    }

    fn change_list(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut EntryList, &Snapshot)) {
        self.table.update(cx, |table, cx| {
            change(table.delegate_mut(), &self.snapshot);
            table.refresh(cx);
            cx.notify();
        });
        cx.notify();
    }

    fn on_table_event(
        &mut self,
        table: Entity<TableState<EntryList>>,
        event: &TableEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TableEvent::SelectRow(line) => {
                // Headings and folders can be selected, for the keyboard, but there is nothing to say or do about them.
                self.selected = table.read(cx).delegate().row(*line).map(|row| row.id.clone());
            }
            TableEvent::DoubleClickedRow(line) if table.read(cx).delegate().row(*line).is_some() => {
                self.details_open = true;
            }
            TableEvent::ClearSelection => self.selected = None,
            _ => return,
        }
        self.details_changed(cx);
    }

    /// The selected entry is read often only while its details can be seen.
    fn details_changed(&mut self, cx: &mut Context<Self>) {
        (self.send)(Request::Select(self.selected.clone().filter(|_| self.details_open)));
        cx.notify();
    }

    fn details(&self, cx: &App) -> Option<Details> {
        let selected = self.selected.as_ref().filter(|_| self.details_open)?;
        Details::new(&self.snapshot, selected, self.table.read(cx).delegate().find(selected))
    }

    fn set_kind(&mut self, kind: Option<EntryKind>, cx: &mut Context<Self>) {
        self.change_query(cx, |query| query.kind = kind);
    }

    /// Choosing the active filter again removes it.
    fn toggle_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.change_query(cx, |query| query.filter = (query.filter != Some(filter)).then_some(filter));
    }

    fn toggle_hide_windows(&mut self, cx: &mut Context<Self>) {
        self.change_query(cx, |query| query.hide_windows = !query.hide_windows);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        (self.send)(Request::Refresh);
        cx.notify();
    }

    fn focus_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.focus_handle(cx).focus(window, cx);
            if table.selected_row().is_none()
                && let Some(line) = table.delegate().first_entry()
            {
                table.set_selected_row(line, cx);
                table.scroll_to_row(line, cx);
            }
        });
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.change_list(cx, |list, _| list.set_view(view));
        self.table.update(cx, |table, cx| {
            if let Some(line) = table.selected_row() {
                table.scroll_to_row(line, cx);
            }
        });
    }

    /// Opens or closes the selected line, or moves to the one that `go` says.
    fn go(&mut self, cx: &mut Context<Self>, go: impl FnOnce(&mut EntryList, usize) -> Option<usize>) {
        self.table.update(cx, |table, cx| {
            let Some(selected) = table.selected_row() else {
                return;
            };
            if let Some(line) = go(table.delegate_mut(), selected) {
                table.set_selected_row(line, cx);
                table.scroll_to_row(line, cx);
            }
            table.refresh(cx);
            cx.notify();
        });
    }

    /// On a heading or a folder, opens or closes it.
    fn toggle_details(&mut self, cx: &mut Context<Self>) {
        let list = self.table.read(cx);
        let heading = list.selected_row().filter(|line| list.delegate().row(*line).is_none());
        if let Some((branch, _)) = heading.and_then(|line| list.delegate().branch(line)) {
            self.change_list(cx, |list, _| list.toggle(&branch));
            return;
        }
        self.details_open = !self.details_open;
        self.details_changed(cx);
    }

    /// Clears the search; if there is none, closes the details.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).value().is_empty() {
            self.details_open = false;
            self.details_changed(cx);
        } else {
            self.search.update(cx, |search, cx| search.set_value("", window, cx));
            self.change_query(cx, |query| query.set_search(""));
        }
    }

    /// Typing anywhere goes to the search.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        // AltGr, needed for some characters, arrives as Ctrl and Alt together.
        let is_shortcut =
            keystroke.modifiers.platform || keystroke.modifiers.control != keystroke.modifiers.alt;
        let typed = keystroke.key_char.as_deref().filter(|typed| {
            // The space bar presses the buttons.
            !typed.trim().is_empty() && !typed.chars().any(char::is_control)
        });
        let Some(typed) = typed.filter(|_| !is_shortcut) else {
            return;
        };
        if self.search.focus_handle(cx).is_focused(window) {
            return;
        }
        let typed = typed.to_owned();
        self.search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.insert(typed, window, cx);
        });
        cx.stop_propagation();
    }

    /// Shows what the change would do to the selected entry.
    fn open_preview(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.selected.clone() {
            self.open_goal(Goal::Change(entry, change), window, cx);
        }
    }

    /// Shows what undoing a change of the history would do.
    pub fn open_undo(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let record = self.changes().history.records.iter().find(|record| record.id == id);
        if let Some(record) = record.cloned() {
            self.open_goal(Goal::Undo(record), window, cx);
        }
    }

    fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = history::last_undoable(&self.changes().history).map(|record| record.id) {
            self.open_undo(id, window, cx);
        }
    }

    pub fn changes(&self) -> &Changes {
        &self.snapshot.changes
    }

    pub fn close_last(&mut self, id: u64, cx: &mut Context<Self>) {
        self.closed_change = Some(id);
        cx.notify();
    }

    fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        // The dialog reads this window, which is busy until the end of the click.
        window.defer(cx, move |window, cx| history::open(view, window, cx));
    }

    fn open_goal(&mut self, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let send = self.send.clone();
        let confirm: preview::Confirm =
            self.can_change.then(|| Rc::new(move |request| send(Request::Change(request))) as _);
        // The dialog reads this window, which is busy until the end of the click.
        window.defer(cx, move |window, cx| {
            let snapshot = {
                let view = view.clone();
                move |cx: &App| Some(view.upgrade()?.read(cx).snapshot.clone())
            };
            let preview = preview::open(snapshot, goal, confirm, window, cx);
            view.update(cx, |this, _| this.preview = preview.map(|preview| preview.downgrade())).ok();
        });
    }

    /// What can be done with the selected entry, and why the rest cannot.
    fn render_offers(&self, offers: Offers, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if offers == Offers::default() {
            return None;
        }
        let (start_types, others): (Vec<Change>, Vec<Change>) =
            offers.possible.into_iter().partition(|change| matches!(change, Change::SetStartType(_)));
        let buttons = others.into_iter().map(|change| {
            Button::new(change.label())
                .outline()
                .small()
                .label(change.label())
                .on_click(cx.listener(move |this, _, window, cx| this.open_preview(change, window, cx)))
        });
        let buttons: Vec<Button> = buttons.collect();
        let view = cx.weak_entity();
        let menu = (!start_types.is_empty()).then(|| {
            Button::new("start-type")
                .outline()
                .small()
                .label(text::START_TYPE)
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    start_types.iter().copied().fold(menu, |menu, change| {
                        let view = view.clone();
                        menu.item(PopupMenuItem::new(change.label()).on_click(move |_, window, cx| {
                            view.update(cx, |this, cx| this.open_preview(change, window, cx)).ok();
                        }))
                    })
                })
        });
        let reasons = offers.refused.iter().enumerate().map(|(ix, refusal)| {
            Label::new(refusal.to_string())
                .id(("refusal", ix))
                .text_sm()
                .text_color(cx.theme().muted_foreground)
        });
        let has_buttons = !buttons.is_empty() || menu.is_some();
        Some(
            v_flex()
                .px_4()
                .pb_4()
                .gap_2()
                .when(has_buttons, |this| {
                    this.child(h_flex().flex_wrap().gap_2().children(buttons).children(menu))
                })
                .children(reasons),
        )
    }

    fn open_console(&mut self, console: Console, cx: &mut Context<Self>) {
        self.notice = None;
        let (sender, result) = async_channel::bounded(1);
        // It waits for the user to answer the permission prompt, so it gets a thread of its own.
        std::thread::spawn(move || {
            let _ = sender.send_blocking(console::open(console));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(problem)) = result.recv().await {
                this.update(cx, |this, cx| {
                    this.notice = Some(text::cannot_open(&problem));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let hide_windows = self.table.read(cx).delegate().query().hide_windows;
        h_flex()
            .w_full()
            .px_3()
            .pt_1()
            .pb_3()
            .gap_2()
            // One surface with the title bar.
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .child(
                div().flex_1().max_w(px(520.)).child(
                    Input::new(&self.search)
                        .aria_label(text::SEARCH)
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small().text_color(cx.theme().muted_foreground)),
                ),
            )
            .child(self.render_views(cx))
            .child(div().flex_1())
            .child(
                Button::new("hide-windows")
                    // Entries are missing from the list: it has to be evident.
                    .map(|button| if hide_windows { look::evident(button, cx) } else { button.outline() })
                    .label(text::HIDE_WINDOWS)
                    .toggled(hide_windows)
                    .tooltip(text::HIDE_WINDOWS_HINT)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_hide_windows(cx))),
            )
            .child(
                Button::new("refresh")
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip(text::REFRESH)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                Button::new("more")
                    .ghost()
                    .icon(IconName::Ellipsis)
                    .tooltip(text::MORE)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        [(text::OPEN_SERVICES, Console::Services), (text::OPEN_TASKS, Console::TaskScheduler)]
                            .into_iter()
                            .fold(menu, |menu, (label, console)| {
                                let view = view.clone();
                                menu.item(PopupMenuItem::new(label).icon(IconName::ExternalLink).on_click(
                                    move |_, _, cx| {
                                        view.update(cx, |this, cx| this.open_console(console, cx)).ok();
                                    },
                                ))
                            })
                    }),
            )
    }

    /// One choice among three, not three actions.
    fn render_views(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self.table.read(cx).delegate().view();
        let buttons = View::ALL.map(|view| {
            Button::new(text::view(view))
                .debug_selector(move || format!("view-{view:?}"))
                .label(text::view(view))
                .selected(view == chosen)
                .tooltip(text::view_hint(view))
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx)))
        });
        ButtonGroup::new("views").flex_none().outline().children(buttons)
    }

    fn render_side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.table.read(cx).delegate();
        let (counts, query) = (*list.counts(), list.query().clone());
        let kinds = [
            (None, counts.services + counts.tasks),
            (Some(EntryKind::Service), counts.services),
            (Some(EntryKind::Task), counts.tasks),
        ];
        let marked = |button: Button, selected: bool, cx: &App| {
            div().relative().child(button).children(selected.then(|| look::mark(cx)))
        };
        let kinds = kinds.map(|(kind, count)| {
            let selected = query.kind == kind;
            let button = choice(text::kind(kind), count, selected, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.set_kind(kind, cx)));
            marked(button, selected, cx)
        });
        let filters = std::array::from_fn::<_, 4, _>(|ix| {
            let filter = Filter::ALL[ix];
            let selected = query.filter == Some(filter);
            let button = choice(text::filter(filter), counts.filters[ix], selected, cx)
                .tooltip(text::filter_hint(filter))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_filter(filter, cx)));
            marked(button, selected, cx)
        });
        v_flex()
            .w(px(176.))
            .h_full()
            .flex_none()
            .p_2()
            .gap(px(2.))
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(look::caption("KIND", cx).pt_1())
            .children(kinds)
            .child(look::caption("ONLY", cx).pt_4())
            .children(filters)
            .child(div().flex_1())
            .child(
                Button::new("history")
                    .ghost()
                    .small()
                    .w_full()
                    .h(SIDE_LINE)
                    .tooltip(text::HISTORY)
                    .accessibility_label(text::HISTORY)
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(Icon::new(IconName::Undo2).small().text_color(cx.theme().muted_foreground))
                            .child("History"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.open_history(window, cx))),
            )
    }

    fn render_details(&self, details: Details, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let (open_label, console) = match self.selected {
            Some(EntryId::Task(_)) => (text::OPEN_TASKS, Console::TaskScheduler),
            _ => (text::OPEN_SERVICES, Console::Services),
        };
        let fields = details.fields.into_iter().map(|(name, value)| {
            v_flex()
                // Labels made in a loop need an id each, or a screen reader finds only the first one.
                .child(
                    Label::new(name)
                        .id(SharedString::from(format!("{name} (name)")))
                        .text_xs()
                        .text_color(muted),
                )
                .child(Label::new(value).id(name).selectable(true).text_sm())
        });
        v_flex()
            .w(px(300.))
            .h_full()
            .flex_none()
            .bg(cx.theme().background)
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .items_start()
                    .p_4()
                    .pb_3()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(Label::new(details.title).text_base().font_weight(FontWeight::SEMIBOLD))
                            .child(Label::new(details.summary).text_sm().text_color(muted)),
                    )
                    .child(
                        Button::new("close-details")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip(text::CLOSE_DETAILS)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.details_open = false;
                                this.details_changed(cx);
                            })),
                    ),
            )
            .children(self.render_offers(details.offers, cx))
            .child(
                v_flex()
                    .id("fields")
                    .flex_1()
                    .min_h_0()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .overflow_y_scroll()
                    .children(fields),
            )
            .child(
                h_flex().p_2().border_t_1().border_color(cx.theme().border).child(
                    Button::new("open-console")
                        .ghost()
                        .small()
                        .icon(IconName::ExternalLink)
                        .label(open_label)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_console(console, cx))),
                ),
            )
    }

    /// What the status bar says, and whether it is about something that went wrong.
    fn status(&self, cx: &App) -> Vec<(String, bool)> {
        let list = self.table.read(cx).delegate();
        let (counts, lines) = (list.counts(), list.lines());
        let total = match list.query().kind {
            None => counts.services + counts.tasks,
            Some(EntryKind::Service) => counts.services,
            Some(EntryKind::Task) => counts.tasks,
        };
        let progress = [
            (EntryKind::Service, &self.snapshot.services_progress),
            (EntryKind::Task, &self.snapshot.tasks_progress),
        ];
        let reading = progress.iter().any(|(_, progress)| progress.reading || !progress.listed);
        let mut parts = vec![(text::shown(lines.order.len(), total), false)];
        if lines.hidden > 0 {
            parts.push((text::hidden(lines.hidden), false));
        }
        if counts.unreadable > 0 {
            parts.push((text::unreadable(counts.unreadable), false));
        }
        // While reading, entries are missing only for a moment.
        if lines.undecided > 0 && !reading {
            parts.push((text::undecided(lines.undecided), false));
        }
        let folders = self.snapshot.tasks_progress.unreadable_folders.len();
        if folders > 0 {
            parts.push((text::unreadable_folders(folders), false));
        }
        parts.extend(
            progress.iter().filter_map(|(kind, progress)| Some((text::trouble(*kind, progress)?, true))),
        );
        let changes = self.changes();
        parts.extend(changes.not_started.as_ref().map(|problem| (text::not_started(problem), true)));
        parts.extend(changes.problem.as_ref().map(|problem| (text::history_problem(problem), true)));
        parts.extend(self.notice.clone().map(|notice| (notice, true)));
        let origins = &self.snapshot.origins_progress;
        if origins.stalled {
            parts.push((text::CHECKING_SLOW.into(), true));
        }
        if reading {
            parts.push((text::READING.into(), false));
        } else if origins.reading {
            parts.push((text::CHECKING.into(), false));
        } else if let Some(time) = self.read_at {
            parts.push((text::read_at(time), false));
        }
        parts
    }
}

/// The height of a line of the left column.
const SIDE_LINE: Pixels = px(28.);

/// One line of the left column: a name and how many entries it has.
fn choice(name: &'static str, count: usize, selected: bool, cx: &App) -> Button {
    let theme = cx.theme();
    let color = if selected { theme.foreground } else { theme.muted_foreground };
    Button::new(name)
        .ghost()
        .small()
        .w_full()
        .h(SIDE_LINE)
        .selected(selected)
        .toggled(selected)
        .accessibility_label(format!("{name}, {count}"))
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .child(name)
                .child(div().text_xs().text_color(color).child(count.to_string())),
        )
}

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list =
            DataTable::new(&self.table).bordered(false).stripe(true).accessibility_label(text::LIST_LABEL);
        let details = self.details(cx).map(|details| self.render_details(details, cx).into_any_element());
        let last_change = history::render_last(&self.snapshot.changes, self.closed_change, cx);
        let theme = cx.theme();
        let status = self.status(cx).into_iter().enumerate().map(|(ix, (part, is_trouble))| {
            let color = if is_trouble { theme.danger } else { theme.muted_foreground };
            h_flex()
                .flex_none()
                .gap_1()
                .text_color(color)
                .children(is_trouble.then(|| Icon::new(IconName::TriangleAlert).xsmall()))
                .child(Label::new(part).id(("status", ix)).text_color(color))
        });
        let status = h_flex()
            .w_full()
            .px_3()
            .h(px(26.))
            .flex_none()
            .gap_4()
            .overflow_hidden()
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .text_xs()
            .children(status);
        let title_bar = TitleBar::new().bg(theme.title_bar).border_b_0().child(
            h_flex()
                .gap_2()
                .child(look::logo())
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(text::APP_NAME)),
        );
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.search.update(cx, |search, cx| search.focus(window, cx));
            }))
            .on_action(cx.listener(|this, _: &FocusList, window, cx| this.focus_list(window, cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.go_back(window, cx)))
            .on_action(cx.listener(|this, _: &ShowAll, _, cx| this.set_kind(None, cx)))
            .on_action(
                cx.listener(|this, _: &ShowServices, _, cx| this.set_kind(Some(EntryKind::Service), cx)),
            )
            .on_action(cx.listener(|this, _: &ShowTasks, _, cx| this.set_kind(Some(EntryKind::Task), cx)))
            .on_action(cx.listener(|this, _: &ToggleHideWindows, _, cx| this.toggle_hide_windows(cx)))
            .on_action(cx.listener(|this, _: &UndoLast, window, cx| this.undo_last(window, cx)))
            .on_action(cx.listener(|this, _: &RefreshAll, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &ToggleDetails, _, cx| this.toggle_details(cx)))
            .on_action(cx.listener(|this, _: &GoIn, _, cx| this.go(cx, EntryList::go_in)))
            .on_action(cx.listener(|this, _: &GoOut, _, cx| this.go(cx, EntryList::go_out)))
            .on_key_down(cx.listener(Self::on_key_down))
            // Without `occlude` Windows would find the dialog under the buttons.
            .child(deferred(div().occlude().child(title_bar)).with_priority(TITLE_BAR_PRIORITY))
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(self.render_side(cx))
                    .child(
                        div()
                            .id("list")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .on_hover(cx.listener(|this, hovered, _, cx| {
                                this.change_list(cx, |list, _| list.set_pointed(*hovered));
                            }))
                            .child(list),
                    )
                    .children(details),
            )
            .children(last_change)
            .child(status)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{EntryId, EntryKind, EntryList, Filter, Link, MainWindow, Request, bind_keys};
    use gpui_kit::component::{
        WindowExt as _,
        table::{ColumnSort, TableDelegate as _, TableState},
    };
    use gpui_kit::{App, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, base::Root};
    use rsvc_core::{
        change::{Change, Command, Refusal},
        demo::Demo,
        history::{Outcome, Record},
        model::{Dependency, Loadable, Service, ServiceState, Snapshot, StartType},
        outline::View,
        time::LocalTime,
    };
    use rsvc_engine::ChangeRequest;
    use std::{cell::RefCell, rc::Rc};

    const STATE_COLUMN: usize = 2;
    const SERVICES: usize = 60;
    const TASKS: usize = 40;

    struct Test {
        view: Entity<MainWindow>,
        table: Entity<TableState<EntryList>>,
        snapshots: async_channel::Sender<Snapshot>,
        requests: Rc<RefCell<Vec<Request>>>,
        demo: Demo,
    }

    fn open(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
        open_with(true, cx)
    }

    fn open_with(can_change: bool, cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let demo = Demo::new(SERVICES, TASKS, 2026);
        let (snapshots, receiver) = async_channel::unbounded();
        snapshots.try_send(demo.snapshot()).unwrap();
        let requests = Rc::new(RefCell::new(Vec::new()));
        let send = {
            let requests = requests.clone();
            Rc::new(move |request| requests.borrow_mut().push(request))
        };
        let link = Link { snapshots: receiver, send, can_change };
        // As in the real app: the dialogs live in the root of the window.
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let main = cx.new(|cx| MainWindow::new(link, window, cx));
            view = Some(main.clone());
            Root::new(main, window, cx)
        });
        let view = view.unwrap();
        let table = view.read_with(cx, |view, _| view.table().clone());
        draw(cx);
        (Test { view, table, snapshots, requests, demo }, cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    impl Test {
        /// Without headings and folders.
        fn ids(&self, cx: &mut VisualTestContext) -> Vec<EntryId> {
            self.lines(cx).into_iter().flatten().collect()
        }

        /// `None` for a heading or a folder.
        fn lines(&self, cx: &mut VisualTestContext) -> Vec<Option<EntryId>> {
            self.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                (0..list.rows_count(cx)).map(|line| list.row(line).map(|row| row.id.clone())).collect()
            })
        }

        fn select(&self, id: &EntryId, cx: &mut VisualTestContext) {
            let line = self.lines(cx).iter().position(|other| other.as_ref() == Some(id)).unwrap();
            self.table.update(cx, |table, cx| table.set_selected_row(line, cx));
            draw(cx);
        }

        /// What a screen reader says for the selected line.
        fn selected(&self, cx: &mut VisualTestContext) -> Option<String> {
            self.table.read_with(cx, |table, cx| {
                Some(table.delegate().cell_label(table.selected_row()?, 0, cx).unwrap().to_string())
            })
        }

        fn set_view(&self, view: View, cx: &mut VisualTestContext) {
            self.view.update(cx, |this, cx| this.set_view(view, cx));
            draw(cx);
        }

        /// The names of the lines that are not entries.
        fn headings(&self, cx: &mut VisualTestContext) -> Vec<String> {
            let labels = self.labels(cx);
            let lines = self.lines(cx);
            labels.into_iter().zip(lines).filter(|(_, id)| id.is_none()).map(|(label, _)| label).collect()
        }

        fn status(&self, cx: &mut VisualTestContext) -> String {
            self.view.read_with(cx, |view, cx| view.status(cx)[0].0.clone())
        }

        fn labels(&self, cx: &mut VisualTestContext) -> Vec<String> {
            self.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                (0..list.rows_count(cx)).map(|line| list.row_label(line, cx).unwrap().to_string()).collect()
            })
        }

        fn sort_by_state(&self, cx: &mut VisualTestContext) {
            cx.update(|window, cx| {
                self.table.update(cx, |table, cx| {
                    table.delegate_mut().perform_sort(STATE_COLUMN, ColumnSort::Ascending, window, cx);
                });
            });
            draw(cx);
        }

        fn tick(&mut self, cx: &mut VisualTestContext) {
            self.demo.tick();
            self.snapshots.try_send(self.demo.snapshot()).unwrap();
            draw(cx);
        }

        fn point(&self, pointed: bool, cx: &mut VisualTestContext) {
            self.view.update(cx, |view, cx| view.change_list(cx, |list, _| list.set_pointed(pointed)));
            draw(cx);
        }

        fn search(&self, cx: &mut VisualTestContext) -> String {
            self.view.read_with(cx, |view, cx| view.search.read(cx).value().to_string())
        }

        fn has_details(&self, cx: &mut VisualTestContext) -> bool {
            self.view.read_with(cx, |view, cx| view.details(cx).is_some())
        }
    }

    #[gpui_kit::test]
    fn the_first_frame_already_shows_the_list(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        assert_eq!(test.ids(cx).len(), SERVICES + TASKS);
        assert!(
            test.requests
                .borrow()
                .iter()
                .any(|request| matches!(request, Request::Show(ids) if !ids.is_empty()))
        );
    }

    #[gpui_kit::test]
    fn a_refresh_moves_no_row_under_the_pointer(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        test.sort_by_state(cx);
        test.point(true, cx);
        let (order, labels) = (test.ids(cx), test.labels(cx));
        test.tick(cx);
        assert_eq!(test.ids(cx), order);
        assert_ne!(test.labels(cx), labels);
        test.point(false, cx);
        assert_ne!(test.ids(cx), order, "once the pointer leaves, the list is in order again");
    }

    #[gpui_kit::test]
    fn the_selection_follows_the_entry_when_sorting(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let selected = test.ids(cx)[3].clone();
        test.select(&selected, cx);
        let before = test.table.read_with(cx, |table, _| table.selected_row()).unwrap();
        assert!(test.requests.borrow().contains(&Request::Select(Some(selected.clone()))));
        test.sort_by_state(cx);
        let line = test.table.read_with(cx, |table, _| table.selected_row()).expect("still selected");
        assert_ne!(line, before, "the sort was expected to move the entry");
        assert_eq!(test.lines(cx)[line], Some(selected));
    }

    #[gpui_kit::test]
    fn the_same_column_again_reverses_the_order(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        test.set_view(View::List, cx);
        let by_name = test.ids(cx);
        test.sort_by_state(cx);
        let icons = |test: &Test, cx: &mut VisualTestContext| {
            test.table.read_with(cx, |table, cx| {
                [0, STATE_COLUMN].map(|column| table.delegate().column(column, cx).sort)
            })
        };
        assert_eq!(icons(&test, cx), [Some(ColumnSort::Default), Some(ColumnSort::Ascending)]);
        // New data must not make the list forget its order.
        test.tick(cx);
        test.sort_by_state(cx);
        assert_eq!(icons(&test, cx), [Some(ColumnSort::Default), Some(ColumnSort::Descending)]);
        for descending in [false, true] {
            cx.update(|window, cx| {
                test.table.update(cx, |table, cx| {
                    table.delegate_mut().perform_sort(0, ColumnSort::Default, window, cx);
                });
            });
            draw(cx);
            let mut expected = by_name.clone();
            if descending {
                expected.reverse();
            }
            assert_eq!(test.ids(cx), expected);
        }
    }

    #[gpui_kit::test]
    fn typing_in_the_list_searches_and_escape_goes_back(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        // The first line is a heading.
        cx.simulate_keystrokes("down down");
        draw(cx);
        assert!(test.has_details(cx));
        cx.simulate_input("contoso up");
        draw(cx);
        assert_eq!(test.search(cx), "contoso up");
        let found = test.labels(cx);
        assert!(!found.is_empty() && found.len() < SERVICES + TASKS);

        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(test.search(cx), "");
        assert_eq!(test.ids(cx).len(), SERVICES + TASKS);
        assert!(test.has_details(cx), "the first Esc only clears the search");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!test.has_details(cx));
        assert_eq!(test.requests.borrow().last(), Some(&Request::Select(None)));
    }

    #[gpui_kit::test]
    fn from_the_search_to_the_list_with_the_keyboard(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("report");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(test.table.read_with(cx, |table, _| table.selected_row()), Some(1));
        assert!(test.has_details(cx));
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(!test.has_details(cx), "in the list, Enter closes the details");
        cx.simulate_keystrokes("enter escape");
        draw(cx);
        assert!(test.has_details(cx) && test.search(cx).is_empty());
    }

    #[gpui_kit::test]
    fn kinds_and_filters(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-2");
        draw(cx);
        let ids = test.ids(cx);
        assert_eq!(ids.len(), SERVICES);
        assert!(ids.iter().all(|id| id.kind() == EntryKind::Service));
        cx.simulate_keystrokes("ctrl-3");
        test.view.update(cx, |view, cx| view.toggle_filter(Filter::Failed, cx));
        draw(cx);
        let failed = test.ids(cx).len();
        assert!(failed > 0 && failed < TASKS);
        let status = test.view.read_with(cx, |view, cx| view.status(cx));
        assert_eq!(status[0].0, format!("{failed} of {TASKS} entries"));
        test.view.update(cx, |view, cx| view.toggle_filter(Filter::Failed, cx));
        cx.simulate_keystrokes("ctrl-1");
        draw(cx);
        assert_eq!(test.ids(cx).len(), SERVICES + TASKS);
    }

    #[gpui_kit::test]
    fn windows_can_be_hidden(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let windows = |cx: &mut VisualTestContext| {
            test.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                (0..list.rows_count(cx))
                    .filter(|&line| list.row(line).is_some_and(|row| row.is_windows))
                    .count()
            })
        };
        let count = windows(cx);
        assert!(count > 0);
        // From the search box too, where the key could mean "delete a letter".
        cx.simulate_keystrokes("ctrl-f ctrl-h");
        draw(cx);
        assert_eq!((windows(cx), test.ids(cx).len()), (0, SERVICES + TASKS - count));
        let status = test.view.read_with(cx, |view, cx| view.status(cx));
        assert_eq!(status[0].0, format!("{} entries", SERVICES + TASKS - count));
        assert_eq!(status[1].0, format!("{count} of Windows hidden"));
        cx.simulate_keystrokes("ctrl-h");
        draw(cx);
        assert_eq!(windows(cx), count);
    }

    #[gpui_kit::test]
    fn a_preview_follows_the_state_of_the_pc(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let mut snapshot = test.demo.snapshot();
        let running = |service: &&std::sync::Arc<Service>| {
            let start_type = service.config.ready().unwrap().start_type;
            service.status.state == ServiceState::Running && start_type == StartType::Automatic
        };
        let name = snapshot.services.iter().find(running).unwrap().status.name.clone();
        let id = EntryId::Service(name.clone());
        test.select(&id, cx);
        let offers = test.view.read_with(cx, |view, cx| view.details(cx).unwrap().offers);
        assert_eq!(offers.possible[..2], [Change::Stop, Change::Restart]);

        let requests = test.requests.borrow().len();
        test.view.update_in(cx, |view, window, cx| view.open_preview(Change::Stop, window, cx));
        draw(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        let preview = test.view.read_with(cx, |view, _| view.preview.clone().unwrap().upgrade().unwrap());
        let changes = |cx: &mut VisualTestContext| {
            preview.read_with(cx, |it, _| it.plan().clone().map(|it| it.changes))
        };
        assert_eq!(changes(cx), Ok(vec![Change::Stop]));
        preview.update(cx, |preview, _| preview.set_also(true, &snapshot));
        assert_eq!(changes(cx), Ok(vec![Change::Stop, Change::SetStartType(StartType::Manual)]));

        // Somebody else stops it while the preview is open.
        let service = snapshot.services.iter_mut().find(|service| service.status.name == name).unwrap();
        std::sync::Arc::make_mut(service).status.state = ServiceState::Stopped;
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        assert_eq!(changes(cx), Err(Refusal::NothingToDo));

        cx.simulate_keystrokes("enter");
        let asked = test.requests.borrow()[requests..].to_vec();
        // The list says which rows can be seen, as always.
        let only_reads = asked.iter().all(|request| matches!(request, Request::Show(_)));
        assert!(only_reads, "a preview asks for nothing: {asked:?}");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(test.has_details(cx), "Esc closes only the preview");
    }

    /// A service that is running and starts with Windows.
    fn select_running(test: &Test, cx: &mut VisualTestContext) -> std::sync::Arc<Service> {
        let snapshot = test.demo.snapshot();
        let service = snapshot.services.iter().find(|service| {
            let start_type = service.config.ready().unwrap().start_type;
            service.status.state == ServiceState::Running && start_type == StartType::Automatic
        });
        let service = service.unwrap().clone();
        let id = EntryId::Service(service.status.name.clone());
        test.select(&id, cx);
        service
    }

    fn asked(test: &Test) -> Vec<ChangeRequest> {
        let requests = test.requests.borrow();
        let changes = requests.iter().filter_map(|request| match request {
            Request::Change(request) => Some(request.clone()),
            _ => None,
        });
        changes.collect()
    }

    fn press_confirm(cx: &mut VisualTestContext) {
        // The dialog slides in: the button is where it was drawn last.
        draw(cx);
        let button = cx.debug_bounds("confirm").expect("the preview is open").center();
        cx.simulate_click(button, Modifiers::default());
        draw(cx);
    }

    #[gpui_kit::test]
    fn a_version_that_only_shows_previews_never_asks_for_a_change(cx: &mut TestAppContext) {
        let (test, cx) = open_with(false, cx);
        select_running(&test, cx);
        test.view.update_in(cx, |view, window, cx| view.open_preview(Change::Stop, window, cx));
        draw(cx);
        press_confirm(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(asked(&test), []);
    }

    #[gpui_kit::test]
    fn a_change_from_the_preview_to_its_undo(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let service = select_running(&test, cx);
        test.view.update_in(cx, |view, window, cx| view.open_preview(Change::Stop, window, cx));
        draw(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(asked(&test), [], "only the button confirms");
        press_confirm(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        let [request] = &asked(&test)[..] else { panic!("exactly one") };
        assert!(matches!(&request.commands[..],
            [Command::StopService { name, .. }] if *name == service.status.name));
        assert_eq!(request.undoes, None);

        // It is being made: nothing else can be confirmed.
        let mut snapshot = test.demo.snapshot();
        let mut record = Record {
            id: 7,
            time: LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 },
            name: request.name.clone(),
            commands: request.commands.clone(),
            outcome: Outcome::Pending,
            undoes: None,
        };
        std::sync::Arc::make_mut(&mut snapshot.changes.history).put(record.clone());
        snapshot.changes.running = Some(7);
        test.snapshots.try_send(snapshot.clone()).unwrap();
        test.view.update_in(cx, |view, window, cx| view.open_preview(Change::Restart, window, cx));
        draw(cx);
        press_confirm(cx);
        assert_eq!(asked(&test).len(), 1);
        cx.simulate_keystrokes("escape");

        // Done: the undo is a change like the others, with its preview.
        record.outcome = Outcome::Done;
        let changes = &mut snapshot.changes;
        std::sync::Arc::make_mut(&mut changes.history).put(record);
        (changes.running, changes.last) = (None, Some(7));
        let stopped: Vec<_> =
            request.commands[0].dependents().unwrap().iter().chain([&service.status.name]).collect();
        for service in &mut snapshot.services {
            if stopped.contains(&&service.status.name) {
                std::sync::Arc::make_mut(service).status.state = ServiceState::Stopped;
            }
        }
        test.snapshots.try_send(snapshot).unwrap();
        draw(cx);
        cx.simulate_keystrokes("ctrl-z");
        draw(cx);
        assert_eq!(asked(&test).len(), 1, "Ctrl+Z only opens the preview");
        press_confirm(cx);
        let undo = asked(&test).pop().unwrap();
        assert_eq!(undo.undoes, Some(7));
        assert!(matches!(&undo.commands[..],
            [Command::StartService { name, .. }] if *name == service.status.name));

        test.view.update_in(cx, |view, window, cx| view.open_history(window, cx));
        draw(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    }

    #[gpui_kit::test]
    fn f5_reads_everything_again(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("f5");
        assert_eq!(test.requests.borrow().last(), Some(&Request::Refresh));
    }

    #[gpui_kit::test]
    fn every_cell_can_be_read_by_a_screen_reader(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        for view in View::ALL {
            test.set_view(view, cx);
            test.table.read_with(cx, |table, cx| {
                let list = table.delegate();
                for line in 0..list.rows_count(cx) {
                    // A heading has only its name.
                    let columns = if list.row(line).is_some() { list.columns_count(cx) } else { 1 };
                    for column in 0..columns {
                        assert!(list.cell_label(line, column, cx).is_some_and(|text| !text.is_empty()));
                    }
                }
            });
        }
    }

    /// The second and the third service need the first, whose name is returned by [`parent`].
    fn open_tree(cx: &mut TestAppContext) -> (Test, &mut VisualTestContext) {
        let (test, cx) = open(cx);
        let mut snapshot = test.demo.snapshot();
        let name = snapshot.services[0].status.name.clone();
        for service in &mut snapshot.services[1..3] {
            let service = std::sync::Arc::make_mut(service);
            let Loadable::Ready(config) = &mut service.config else { panic!() };
            config.depends_on = vec![Dependency::Service(name.clone())];
        }
        test.snapshots.try_send(snapshot).unwrap();
        test.set_view(View::Tree, cx);
        (test, cx)
    }

    fn parent(test: &Test) -> (EntryId, String) {
        let status = test.demo.snapshot().services[0].status.clone();
        (EntryId::Service(status.name), status.display_name.to_string())
    }

    fn click(selector: String, cx: &mut VisualTestContext) {
        let selector: &'static str = selector.leak();
        let at = cx.debug_bounds(selector).expect("it is on the screen").center();
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    }

    #[gpui_kit::test]
    fn sections_close_with_a_click_and_stay_closed(cx: &mut TestAppContext) {
        let (mut test, cx) = open(cx);
        let headings = test.headings(cx);
        let names = ["Services, ", "Scheduled tasks, ", "Windows services, ", "Windows tasks, "];
        assert_eq!(headings.len(), 4);
        assert!(headings.iter().zip(names).all(|(it, name)| it.starts_with(name) && it.ends_with("open")));
        let all = test.ids(cx).len();
        assert_eq!(all, SERVICES + TASKS);

        click("line-0".into(), cx);
        let left = test.ids(cx).len();
        assert!(left < all);
        assert!(test.headings(cx)[0].ends_with("closed"));
        assert_eq!(test.status(cx), format!("{all} entries"), "what is closed is still in the list");
        assert!(!test.has_details(cx));
        test.tick(cx);
        test.set_view(View::List, cx);
        assert_eq!((test.ids(cx).len(), test.headings(cx).len()), (all, 0));
        test.set_view(View::ByType, cx);
        assert_eq!(test.ids(cx).len(), left);
        click("line-0".into(), cx);
        assert_eq!(test.ids(cx).len(), all);
    }

    #[gpui_kit::test]
    fn the_sections_are_right_even_if_the_window_opens_under_the_pointer(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let known = test.demo.snapshot();
        let mut unknown = known.clone();
        unknown.origins_progress.reading = true;
        for service in &mut unknown.services {
            std::sync::Arc::make_mut(service).provenance = Loadable::Pending;
        }
        for task in &mut unknown.tasks {
            std::sync::Arc::make_mut(task).provenance = Loadable::Pending;
        }
        // As if the app had just started.
        let mut list = EntryList::new(std::rc::Rc::new(|_| {}));
        let headings = |list: &EntryList, cx: &App| {
            (0..list.rows_count(cx)).filter(|&line| list.row(line).is_none()).count()
        };
        list.update(&unknown);
        list.set_pointed(true);
        list.update(&unknown);
        cx.update(|_, cx| assert_eq!(headings(&list, cx), 2));
        list.update(&known);
        cx.update(|_, cx| assert_eq!(headings(&list, cx), 4));
        // From now on nothing moves under the pointer.
        list.update(&unknown);
        list.update(&known);
        list.update(&unknown);
        cx.update(|_, cx| assert_eq!(headings(&list, cx), 4));
    }

    #[gpui_kit::test]
    fn a_search_finds_what_is_closed(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_input("contoso");
        draw(cx);
        let found = test.ids(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        for _ in 0..4 {
            let line = test.headings(cx).iter().position(|heading| heading.ends_with("open")).unwrap();
            // Those before it are closed: each one takes one line.
            click(format!("line-{line}"), cx);
        }
        assert_eq!((test.ids(cx).len(), test.headings(cx).len()), (0, 4));
        cx.simulate_input("contoso");
        draw(cx);
        assert_eq!(test.ids(cx), found);
        click("line-0".into(), cx);
        assert_eq!(test.ids(cx), found, "during a search nothing closes");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(test.ids(cx), []);
    }

    #[gpui_kit::test]
    fn the_keyboard_opens_closes_and_goes_past_headings(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        cx.simulate_keystrokes("down");
        draw(cx);
        assert!(test.selected(cx).unwrap().starts_with("Services, "));
        assert!(!test.has_details(cx), "a heading has no details");
        assert_eq!(test.requests.borrow().last(), Some(&Request::Select(None)));
        cx.simulate_keystrokes("left");
        draw(cx);
        assert!(test.selected(cx).unwrap().ends_with("closed"));
        cx.simulate_keystrokes("enter enter left down");
        draw(cx);
        assert!(test.selected(cx).unwrap().starts_with("Scheduled tasks, "));
        cx.simulate_keystrokes("right");
        draw(cx);
        assert!(!test.selected(cx).unwrap().starts_with("Scheduled tasks, "), "already open: it goes in");
        assert!(test.has_details(cx));
    }

    #[gpui_kit::test]
    fn arrows_reach_every_line(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        let count = test.lines(cx).len();
        let line = |cx: &mut VisualTestContext| test.table.read_with(cx, |table, _| table.selected_row());
        for expected in 0..count {
            cx.simulate_keystrokes("down");
            assert_eq!(line(cx), Some(expected));
        }
        for expected in (0..count - 1).rev() {
            cx.simulate_keystrokes("up");
            assert_eq!(line(cx), Some(expected));
        }
    }

    #[gpui_kit::test]
    fn services_in_the_tree_open_and_close(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        let all = test.ids(cx).len();
        assert_eq!(all, SERVICES + TASKS);
        assert!(test.headings(cx).iter().any(|heading| heading.starts_with("Contoso, folder, ")));
        let (id, name) = parent(&test);
        test.select(&id, cx);
        assert_eq!(test.selected(cx), Some(format!("{name}, open")));
        assert!(test.has_details(cx), "a parent is an entry like the others");

        cx.simulate_keystrokes("right");
        draw(cx);
        let child = test.view.read_with(cx, |view, _| view.selected.clone()).unwrap();
        assert_ne!(child, id);
        cx.simulate_keystrokes("left");
        draw(cx);
        assert_eq!(test.selected(cx), Some(format!("{name}, open")), "from a child to its parent");
        cx.simulate_keystrokes("left");
        draw(cx);
        assert_eq!(test.selected(cx), Some(format!("{name}, closed")));
        assert_eq!(test.ids(cx).len(), all - 2);
        cx.simulate_keystrokes("left");
        draw(cx);
        assert!(test.selected(cx).unwrap().starts_with("Services, "));

        // The arrow does not touch the selection.
        let line = test.lines(cx).iter().position(|other| other.as_ref() == Some(&id)).unwrap();
        test.table.update(cx, |table, cx| table.scroll_to_row(line, cx));
        draw(cx);
        click(format!("arrow-{line}"), cx);
        assert_eq!(test.ids(cx).len(), all);
        assert!(test.selected(cx).unwrap().starts_with("Services, "));
        assert!(!test.has_details(cx));
    }

    #[gpui_kit::test]
    fn the_selection_follows_the_entry_from_view_to_view(cx: &mut TestAppContext) {
        let (test, cx) = open_tree(cx);
        let (id, _) = parent(&test);
        test.select(&id, cx);
        for view in View::ALL {
            test.set_view(view, cx);
            let line = test.table.read_with(cx, |table, _| table.selected_row()).unwrap();
            assert_eq!(test.lines(cx)[line], Some(id.clone()));
            assert!(test.has_details(cx));
        }
    }

    #[gpui_kit::test]
    fn no_row_moves_under_the_pointer_in_any_view(cx: &mut TestAppContext) {
        let (mut test, cx) = open_tree(cx);
        test.sort_by_state(cx);
        for view in View::ALL {
            test.set_view(view, cx);
            test.point(true, cx);
            let lines = test.lines(cx);
            // `demo` does not have the dependencies: the parents change too.
            test.tick(cx);
            assert_eq!(test.lines(cx), lines, "{view:?}");
            test.point(false, cx);
            assert_ne!(test.lines(cx), lines, "{view:?}");
        }
    }

    #[gpui_kit::test]
    fn only_entries_are_asked_to_the_engine(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        let shown = |test: &Test| {
            let requests = test.requests.borrow();
            let last = requests.iter().rev().find_map(|request| match request {
                Request::Show(ids) => Some(ids.clone()),
                _ => None,
            });
            last.unwrap()
        };
        let first = shown(&test);
        assert_eq!(first[..], test.ids(cx)[..first.len()]);
        click("line-0".into(), cx);
        assert_eq!(shown(&test)[0], test.ids(cx)[0], "what is closed is not read first");
    }

    #[gpui_kit::test]
    fn the_buttons_choose_the_view(cx: &mut TestAppContext) {
        let (test, cx) = open(cx);
        for view in [View::Tree, View::List, View::ByType] {
            click(format!("view-{view:?}"), cx);
            assert_eq!(test.table.read_with(cx, |table, _| table.delegate().view()), view);
        }
    }
}
