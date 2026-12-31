//! Complete event view: shown in the resizable pane under the events table and in the enlarged dialog.

use crate::{
    event_logs::{EventLogs, NextEvent, PreviousEvent, copy::CopyFormat, table, words},
    icons, look,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::Scrollbar,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    log_event::{
        EventRead, FIELD_COMPUTER, FIELD_ID, FIELD_KERNEL_TIME, FIELD_LEVEL, FIELD_LOG, FIELD_PROCESS_ID,
        FIELD_PROCESSOR_ID, FIELD_PROCESSOR_TIME, FIELD_QUALIFIERS, FIELD_RECORD_NUMBER, FIELD_SESSION_ID,
        FIELD_THREAD_ID, FIELD_TIME, FIELD_USER_TIME, FIELD_VERSION, FullEvent,
    },
    logs::{EventLine, LogName, Sentence},
};
use rsvc_platform::browser::Page;
use std::{ops::Range, rc::Rc};

pub const DIALOG_CONTEXT: &str = "EventDialog";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventTab {
    #[default]
    General,
    Values,
    Xml,
}

impl EventTab {
    pub const ALL: [Self; 3] = [Self::General, Self::Values, Self::Xml];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => words::TAB_GENERAL,
            Self::Values => words::TAB_VALUES,
            Self::Xml => words::TAB_XML,
        }
    }
}

/// Longer lines are drawn on more than one: a single one of hundreds of thousands of letters would slow the window.
const LONGEST_LINE: usize = 200;
/// Of 16 bytes each. All the others are in the XML.
const MAX_HEX_LINES: usize = 256;

/// The lines to draw, and which of them is the longest.
#[derive(Default)]
pub struct XmlLines {
    lines: Vec<SharedString>,
    longest: usize,
}

impl XmlLines {
    pub fn new(xml: &str) -> Self {
        let mut lines = Vec::new();
        for line in xml.lines() {
            let mut rest = line;
            while let Some((end, _)) = rest.char_indices().nth(LONGEST_LINE) {
                lines.push(SharedString::from(rest[..end].to_owned()));
                rest = &rest[end..];
            }
            lines.push(rest.to_owned().into());
        }
        let longest = (0..lines.len()).max_by_key(|ix| lines[*ix].len()).unwrap_or(0);
        Self { lines, longest }
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.lines.len()
    }
}

struct ViewData<'a> {
    prefix: &'static str,
    log: Option<&'a LogName>,
    line: &'a EventLine,
    read: Option<&'a EventRead>,
    xml_lines: Rc<XmlLines>,
    xml_scroll: UniformListScrollHandle,
    tab: EventTab,
    selected_count: usize,
    has_prev: bool,
    has_next: bool,
    in_dialog: bool,
    /// Why no task can start with an event like this. `None`: one can.
    no_task: Option<&'static str>,
}

/// Draws the event pane below the list.
pub fn render_pane(logs: &EventLogs, line: &EventLine, cx: &Context<EventLogs>) -> Stateful<Div> {
    let view = cx.weak_entity();
    let (has_prev, has_next, selected_count) = logs.navigation_state(cx);
    let data = ViewData {
        prefix: "pane",
        // A view and a file are not a log: the event says its own.
        log: logs.current_log().filter(|log| log.is_log()),
        line,
        read: logs.current_read(),
        xml_lines: logs.xml_lines(),
        xml_scroll: logs.xml_scroll(),
        tab: logs.event_tab(),
        selected_count,
        has_prev,
        has_next,
        in_dialog: false,
        no_task: logs.to_wait_for().err(),
    };
    let theme = cx.theme();
    v_flex()
        .id("event-detail-pane")
        .debug_selector(|| "event-detail-pane".into())
        .size_full()
        .bg(theme.background)
        .border_t_1()
        .border_color(theme.border)
        .child(render_header(&data, view.clone(), cx))
        .child(render_tabs(&data, view, cx))
        .child(render_body(&data, cx))
}

/// Draws the same view inside the enlarged dialog, with `Alt+Up` and `Alt+Down` working there too.
pub fn render_dialog(
    logs: &Entity<EventLogs>,
    focus: FocusHandle,
    height: Pixels,
    cx: &App,
) -> Stateful<Div> {
    let view = logs.downgrade();
    let state = logs.read(cx);
    let Some(line) = state.current_lead() else {
        return div().id("event-dialog-empty").h(height);
    };
    let (has_prev, has_next, selected_count) = state.navigation_state(cx);
    let data = ViewData {
        prefix: "dialog",
        log: state.current_log().filter(|log| log.is_log()),
        line,
        read: state.current_read(),
        xml_lines: state.xml_lines(),
        xml_scroll: state.dialog_xml_scroll(),
        tab: state.event_tab(),
        selected_count,
        has_prev,
        has_next,
        in_dialog: true,
        no_task: state.to_wait_for().err(),
    };
    let prev_view = view.clone();
    let next_view = view.clone();
    v_flex()
        .id("event-dialog-body")
        .debug_selector(|| "event-dialog-body".into())
        .w_full()
        .h(height)
        .track_focus(&focus)
        .key_context(DIALOG_CONTEXT)
        .on_action(move |_: &PreviousEvent, _, cx| {
            prev_view.update(cx, |this, cx| this.select_prev(cx)).ok();
        })
        .on_action(move |_: &NextEvent, _, cx| {
            next_view.update(cx, |this, cx| this.select_next(cx)).ok();
        })
        .child(render_header(&data, view.clone(), cx))
        .child(render_tabs(&data, view, cx))
        .child(render_body(&data, cx))
}

fn render_header(data: &ViewData<'_>, view: WeakEntity<EventLogs>, cx: &App) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let prefix = data.prefix;
    let line = data.line;
    let source = line.source.to_string();
    let event_id = line.id;

    let level_badge = h_flex()
        .flex_none()
        .gap_1()
        .items_center()
        .child(div().text_color(table::level_color(line.level, cx)).child(look::level_mark(line.level)))
        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(line.level.label().into_owned()));

    let chosen_badge = (data.selected_count > 1).then(|| {
        div()
            .flex_none()
            .debug_selector(move || format!("{prefix}-selected-count"))
            .px_1p5()
            .py_0p5()
            .rounded(theme.radius)
            .bg(theme.muted)
            .text_xs()
            .text_color(muted)
            .child(words::selected_count(data.selected_count))
    });

    let prev = {
        let view = view.clone();
        Button::new(SharedString::from(format!("{prefix}-prev-event")))
            .debug_selector(move || format!("{prefix}-prev-event"))
            .ghost()
            .icon(IconName::ChevronUp)
            .accessibility_label(words::PREVIOUS)
            .tooltip(words::PREVIOUS_HINT)
            .disabled(!data.has_prev)
            .on_click(move |_, _, cx| {
                view.update(cx, |this, cx| this.select_prev(cx)).ok();
            })
    };

    let next = {
        let view = view.clone();
        Button::new(SharedString::from(format!("{prefix}-next-event")))
            .debug_selector(move || format!("{prefix}-next-event"))
            .ghost()
            .icon(IconName::ChevronDown)
            .accessibility_label(words::NEXT)
            .tooltip(words::NEXT_HINT)
            .disabled(!data.has_next)
            .on_click(move |_, _, cx| {
                view.update(cx, |this, cx| this.select_next(cx)).ok();
            })
    };

    let copy = {
        let view = view.clone();
        Button::new(SharedString::from(format!("{prefix}-copy-event")))
            .debug_selector(move || format!("{prefix}-copy-event"))
            .ghost()
            .icon(Icon::new(icons::COPY))
            .accessibility_label(words::COPY)
            .tooltip(words::COPY)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |label: &'static str, format: CopyFormat| {
                    let view = view.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.start_copy(format, cx)).ok();
                    })
                };
                menu.item(item(words::COPY_TEXT, CopyFormat::Text))
                    .item(item(words::COPY_TABLE, CopyFormat::Table))
                    .item(item(words::COPY_XML, CopyFormat::Xml))
            })
    };

    let help = {
        let view = view.clone();
        Button::new(SharedString::from(format!("{prefix}-online-help")))
            .debug_selector(move || format!("{prefix}-online-help"))
            .ghost()
            .icon(Icon::new(IconName::ExternalLink))
            .accessibility_label(words::ONLINE_HELP)
            .tooltip(words::ONLINE_HELP)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let win_page = Page::EventHelp { source: source.clone(), id: event_id };
                let learn_page = Page::LearnSearch { source: source.clone(), id: event_id };
                let help_item =
                    |kind: &'static str, title: &'static str, detail: &'static str, page: Page| {
                        let view = view.clone();
                        PopupMenuItem::element(move |_, cx| {
                            v_flex()
                                .debug_selector(move || format!("{prefix}-help-{kind}"))
                                .gap_0p5()
                                .py_1()
                                .max_w(px(320.))
                                .child(div().text_sm().child(title))
                                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(detail))
                        })
                        .accessibility_label(format!("{title}. {detail}"))
                        .icon(Icon::new(IconName::ExternalLink))
                        .on_click(move |_, _, cx| {
                            let page = page.clone();
                            view.update(cx, |this, cx| this.open_help(page, cx)).ok();
                        })
                    };
                menu.item(help_item("windows", words::HELP_WINDOWS, words::HELP_WINDOWS_DETAIL, win_page))
                    .item(help_item("learn", words::HELP_LEARN, words::HELP_LEARN_DETAIL, learn_page))
            })
    };

    let new_task = {
        let view = view.clone();
        Button::new(SharedString::from(format!("{prefix}-task-on-event")))
            .debug_selector(move || format!("{prefix}-task-on-event"))
            .ghost()
            .icon(Icon::new(icons::NEW_TASK_ON_EVENT))
            .accessibility_label(words::TASK_ON_EVENT)
            .tooltip(data.no_task.unwrap_or(words::TASK_ON_EVENT_HINT))
            .disabled(data.no_task.is_some())
            .on_click(move |_, _, cx| {
                view.update(cx, |this, cx| this.ask_task(cx)).ok();
            })
    };

    let enlarge = (!data.in_dialog).then(|| {
        let view = view.clone();
        Button::new("enlarge-event")
            .debug_selector(|| "enlarge-event".into())
            .ghost()
            .icon(Icon::new(icons::ENLARGE))
            .accessibility_label(words::ENLARGE)
            .tooltip(words::ENLARGE)
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| this.enlarge(window, cx)).ok();
            })
    });

    let close = (!data.in_dialog).then(|| {
        look::close_button("pane-close-event", cx)
            .debug_selector(|| "pane-close-event".into())
            .accessibility_label(words::CLOSE)
            .tooltip(words::CLOSE_HINT)
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| this.close_pane(window, cx)).ok();
            })
    });

    // The buttons come first: they do not move when the next event has a longer name.
    let actions = h_flex()
        .flex_none()
        .gap_0p5()
        .items_center()
        .child(div().ml(px(-8.)).child(prev))
        .child(next)
        .child(copy)
        .child(help)
        .child(new_task)
        .children(enlarge);
    let name = h_flex().min_w_0().gap_2().items_center().child(level_badge).child(
        div()
            .min_w_0()
            .truncate()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(SharedString::from(line.source.clone())),
    );
    let when = h_flex()
        .flex_none()
        .gap_2()
        .items_center()
        .text_xs()
        .text_color(muted)
        .child(words::event_id_badge(line.id))
        .child(words::event_time(line))
        .children(chosen_badge);

    let header = div().w_full().flex_none().px_3().py_2().border_b_1().border_color(theme.border);
    if data.in_dialog {
        return header.child(v_flex().w_full().gap_2().child(actions).child(name).child(when));
    }
    // One line in the pane, to leave the height to the event. The name and the number wrap under it if narrow.
    let about = h_flex().flex_1().min_w_0().flex_wrap().gap_x_4().gap_y_1().child(name).child(when);
    header.child(h_flex().w_full().gap_3().items_center().child(actions).child(about).children(close))
}

fn render_tabs(data: &ViewData<'_>, view: WeakEntity<EventLogs>, cx: &App) -> Div {
    let prefix = data.prefix;
    let tabs = EventTab::ALL.into_iter().enumerate().map(|(ix, tab)| {
        let name = tab.label();
        Tab::new().label(name).aria_label(name).debug_selector(move || format!("{prefix}-event-tab-{ix}"))
    });
    div().w_full().flex_none().border_b_1().border_color(cx.theme().border).child(
        TabBar::new(SharedString::from(format!("{prefix}-event-tabs")))
            .underline()
            .small()
            .px_3()
            .selected_index(data.tab as usize)
            .children(tabs)
            .on_click(move |ix: &usize, _, cx| {
                view.update(cx, |this, cx| this.set_event_tab(EventTab::ALL[*ix], cx)).ok();
            }),
    )
}

fn render_body(data: &ViewData<'_>, cx: &App) -> AnyElement {
    match data.tab {
        EventTab::General => render_general(data, cx).into_any_element(),
        EventTab::Values => render_values(data, cx).into_any_element(),
        EventTab::Xml => render_xml(data, cx).into_any_element(),
    }
}

/// What every event has, in this order: short, and always of the same kind. The other fields are written by who wrote the event.
const STANDARD: [&str; 15] = [
    FIELD_TIME,
    FIELD_LEVEL,
    FIELD_ID,
    FIELD_LOG,
    FIELD_COMPUTER,
    FIELD_RECORD_NUMBER,
    FIELD_VERSION,
    FIELD_QUALIFIERS,
    FIELD_PROCESS_ID,
    FIELD_THREAD_ID,
    FIELD_SESSION_ID,
    FIELD_PROCESSOR_ID,
    FIELD_KERNEL_TIME,
    FIELD_USER_TIME,
    FIELD_PROCESSOR_TIME,
];

type Fields = Vec<(&'static str, String)>;

/// The standard fields, and those of this event. A field that is not known here is among the second ones: none is lost.
fn split(fields: Fields) -> (Fields, Fields) {
    let place = |name: &str| STANDARD.iter().position(|standard| *standard == name);
    let (mut standard, own): (Fields, Fields) =
        fields.into_iter().partition(|(name, _)| place(name).is_some());
    standard.sort_by_key(|(name, _)| place(name));
    (standard, own)
}

/// A name and its value, which has all the rest of the line.
fn line(id: String, name: impl Into<SharedString>, value: String, name_width: Pixels, cx: &App) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .child(
            Label::new(name)
                .id(SharedString::from(format!("{id}-name")))
                .w(name_width)
                .flex_none()
                .pt(px(2.))
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(div().flex_1().min_w_0().child(
            Label::new(value).id(SharedString::from(format!("{id}-value"))).selectable(true).text_sm(),
        ))
}

/// Names and values in a box with its title, as in the details of a service or of a task.
fn boxed(title: &'static str, rows: impl Iterator<Item = Div>, cx: &App) -> Div {
    let border = cx.theme().border;
    let rows = rows.enumerate().map(|(ix, row)| {
        let row = row.px_2().py_1p5();
        if ix == 0 { row } else { row.border_t_1().border_color(border) }
    });
    v_flex()
        .w_full()
        .flex_none()
        .child(look::caption(title, cx).px_0().pt_0())
        .child(v_flex().w_full().border_1().border_color(border).rounded(cx.theme().radius).children(rows))
}

fn render_general(data: &ViewData<'_>, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let prefix = data.prefix;
    let sentence_max_h = if data.in_dialog { px(260.) } else { px(320.) };

    let top = match data.read {
        None => div()
            .debug_selector(move || format!("{prefix}-reading"))
            .w_full()
            .p_2()
            .rounded(theme.radius)
            .bg(theme.table_even)
            .border_1()
            .border_color(theme.border)
            .child(
                Label::new(words::READING)
                    .id(SharedString::from(format!("{prefix}-reading")))
                    .text_sm()
                    .text_color(muted),
            )
            .into_any_element(),
        Some(EventRead::Gone) => div()
            .debug_selector(move || format!("{prefix}-event-gone"))
            .child(look::notice(
                SharedString::from(format!("{prefix}-event-gone")),
                words::EVENT_GONE,
                false,
                cx,
            ))
            .into_any_element(),
        Some(EventRead::Failed(problem)) => div()
            .debug_selector(move || format!("{prefix}-event-failed"))
            .child(look::notice(
                SharedString::from(format!("{prefix}-event-failed")),
                words::event_failed(problem),
                true,
                cx,
            ))
            .into_any_element(),
        Some(EventRead::Ready(full)) => {
            let is_muted = !matches!(full.sentence, Sentence::Text(_));
            let text = words::sentence(Some(&full.sentence)).to_owned();
            div()
                .id(SharedString::from(format!("{prefix}-sentence-scroll")))
                .debug_selector(move || format!("{prefix}-sentence"))
                .w_full()
                // The pane scrolls: without this, a low one would squeeze the sentence.
                .flex_none()
                .max_h(sentence_max_h)
                .p_2()
                .rounded(theme.radius)
                .bg(theme.table_even)
                .border_1()
                .border_color(theme.border)
                .overflow_y_scroll()
                .child(
                    Label::new(text)
                        .id(SharedString::from(format!("{prefix}-sentence-text")))
                        .selectable(true)
                        .text_sm()
                        .when(is_muted, |label| label.text_color(muted)),
                )
                .into_any_element()
        }
    };

    let fields = match data.read {
        Some(EventRead::Ready(full)) => full.fields(),
        _ => words::line_fields(data.line, data.log),
    };
    let (standard, own) = split(fields);
    let lines = |fields: Fields, kind: &'static str, name_width| {
        fields.into_iter().enumerate().map(move |(ix, (name, value))| {
            line(format!("{prefix}-{kind}-{ix}"), name, value, name_width, cx)
        })
    };
    let message =
        v_flex().w_full().flex_none().child(look::caption(words::BOX_MESSAGE, cx).px_0().pt_0()).child(top);
    let own = (!own.is_empty()).then(|| boxed(words::BOX_ABOUT, lines(own, "own", px(150.)), cx));
    let standard = boxed(words::BOX_STANDARD, lines(standard, "standard", px(110.)), cx);
    // Side by side while there is room, otherwise one under the other.
    let columns = h_flex()
        .w_full()
        .flex_none()
        .flex_wrap()
        .items_start()
        .gap_4()
        .child(
            v_flex()
                .flex_grow(3.)
                .flex_shrink_1()
                .flex_basis(px(460.))
                .min_w_0()
                .gap_3()
                .child(message)
                .children(own),
        )
        .child(div().flex_grow(1.).flex_shrink_1().flex_basis(px(340.)).min_w_0().child(standard));

    v_flex()
        .id(SharedString::from(format!("{prefix}-general-scroll")))
        .flex_1()
        .min_h_0()
        .w_full()
        .px_3()
        .py_2()
        .overflow_y_scroll()
        .child(columns)
}

fn render_values(data: &ViewData<'_>, cx: &App) -> Stateful<Div> {
    let prefix = data.prefix;
    let body = v_flex()
        .id(SharedString::from(format!("{prefix}-values-scroll")))
        .flex_1()
        .min_h_0()
        .w_full()
        .px_3()
        .py_2()
        .gap_2()
        .overflow_y_scroll();

    let Some(full) = ready_or_status(data) else {
        return body.child(render_non_ready(data, cx));
    };
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let values = full.named_values();
    let mut hex = full.hex_lines();
    if hex.len() > MAX_HEX_LINES {
        hex.truncate(MAX_HEX_LINES);
        hex.push(words::REST_OF_BINARY.into());
    }
    if values.is_empty() && hex.is_empty() {
        return body.child(
            div().debug_selector(move || format!("{prefix}-no-values")).child(
                Label::new(words::NO_VALUES)
                    .id(SharedString::from(format!("{prefix}-no-values")))
                    .text_sm()
                    .text_color(muted),
            ),
        );
    }

    // One to a line: a value can be of any length.
    let rows = values
        .into_iter()
        .enumerate()
        .map(|(ix, (name, value))| line(format!("{prefix}-val-{ix}"), name, value.to_owned(), px(200.), cx));

    let binary = (!hex.is_empty()).then(|| {
        v_flex()
            .debug_selector(move || format!("{prefix}-binary"))
            .w_full()
            .flex_none()
            .gap_1()
            .pt_2()
            .child(
                Label::new(words::BINARY_DATA)
                    .id(SharedString::from(format!("{prefix}-binary-title")))
                    .text_xs()
                    .text_color(muted),
            )
            .child(
                div()
                    .w_full()
                    .p_2()
                    .rounded(theme.radius)
                    .bg(theme.table_even)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        Label::new(hex.join("\n"))
                            .id(SharedString::from(format!("{prefix}-binary-hex")))
                            .selectable(true)
                            .text_xs()
                            .font_family("Consolas"),
                    ),
            )
    });

    let values = boxed(words::BOX_VALUES, rows, cx);
    body.child(div().debug_selector(move || format!("{prefix}-values")).w_full().flex_none().child(values))
        .children(binary)
}

fn render_xml(data: &ViewData<'_>, cx: &App) -> Div {
    let prefix = data.prefix;
    if ready_or_status(data).is_none() {
        return v_flex().flex_1().min_h_0().w_full().px_3().py_2().child(render_non_ready(data, cx));
    }
    let lines = data.xml_lines.clone();
    let longest = lines.longest;
    let list_id = SharedString::from(format!("{prefix}-xml-list"));
    let scroll = data.xml_scroll.clone();
    let list = uniform_list(list_id, lines.lines.len(), move |range: Range<usize>, _, _| {
        range
            .map(|ix| {
                let text = lines.lines.get(ix).cloned().unwrap_or_default();
                div()
                    .id((prefix, ix))
                    .h(px(18.))
                    .px_3()
                    .text_xs()
                    .font_family("Consolas")
                    .whitespace_nowrap()
                    .child(text)
                    .into_any_element()
            })
            .collect()
    })
    .with_width_from_item(Some(longest))
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .size_full()
    .track_scroll(&scroll);

    div()
        .debug_selector(move || format!("{prefix}-xml"))
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .py_1()
        .child(list)
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .w(Scrollbar::width())
                .child(Scrollbar::vertical(&scroll).viewport_from_layout()),
        )
}

fn ready_or_status<'a>(data: &ViewData<'a>) -> Option<&'a FullEvent> {
    match data.read {
        Some(EventRead::Ready(full)) => Some(full),
        _ => None,
    }
}

fn render_non_ready(data: &ViewData<'_>, cx: &App) -> AnyElement {
    let prefix = data.prefix;
    match data.read {
        None => Label::new(words::READING)
            .id(SharedString::from(format!("{prefix}-tab-reading")))
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
        Some(EventRead::Gone) => {
            look::notice(SharedString::from(format!("{prefix}-tab-gone")), words::EVENT_GONE, false, cx)
                .into_any_element()
        }
        Some(EventRead::Failed(problem)) => look::notice(
            SharedString::from(format!("{prefix}-tab-failed")),
            words::event_failed(problem),
            true,
            cx,
        )
        .into_any_element(),
        Some(EventRead::Ready(_)) => div().into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`.
    use super::{FIELD_ID, FIELD_TIME, LONGEST_LINE, XmlLines, split};

    #[test]
    fn standard_fields_are_apart_and_none_is_lost() {
        let fields = ["Source", FIELD_ID, "New field", FIELD_TIME].map(|name| (name, String::new())).to_vec();
        let names = |fields: Vec<(&'static str, String)>| {
            fields.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        let (standard, own) = split(fields);
        assert_eq!(names(standard), [FIELD_TIME, FIELD_ID]);
        assert_eq!(names(own), ["Source", "New field"]);
    }

    #[test]
    fn a_very_long_line_is_split_and_nothing_is_lost() {
        let xml = format!("<Event>\n  <Data>{}</Data>\n</Event>", "è".repeat(100_000));
        let shown = XmlLines::new(&xml);
        assert!(shown.lines.iter().all(|line| line.chars().count() <= LONGEST_LINE));
        assert_eq!(shown.lines.concat(), xml.replace('\n', ""));
        assert_eq!(shown.lines[0], "<Event>");
        assert!(XmlLines::new("").lines.is_empty());
    }
}
