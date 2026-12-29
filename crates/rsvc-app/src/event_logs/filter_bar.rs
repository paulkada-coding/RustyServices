//! The filter strip shown above the events list when a filter is active or refused by Windows.

use crate::{
    event_logs::{EventLogs, words},
    icons,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, button::Button, h_flex, label::Label,
};
use gpui_kit::*;
use rsvc_core::event_filter::{Query, SourceDetails};

/// Renders the filter strip above the events list: either the active filter summary or the reason
/// Windows refused the filter, always with "Edit" and "Clear filter" buttons. `message` takes the place of what
/// the strip would say, and `extra` are the buttons of a view.
pub fn render_strip(
    query: &Query,
    refused: Option<&str>,
    details: Option<&SourceDetails>,
    message: Option<String>,
    extra: Vec<Button>,
    view: WeakEntity<EventLogs>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let is_refused = refused.is_some();
    let message = message.unwrap_or_else(|| match refused {
        Some(reason) => words::filter_refused(reason),
        None => words::filter_strip_summary(query, details),
    });
    let (icon, bg, border, fg) = if is_refused {
        let color = theme.warning;
        (
            Icon::new(IconName::TriangleAlert).small().flex_none().text_color(color),
            color.opacity(0.14),
            color.opacity(0.55),
            theme.foreground,
        )
    } else {
        (
            Icon::new(icons::FILTER).small().flex_none().text_color(theme.primary),
            theme.muted,
            theme.border,
            theme.foreground,
        )
    };

    let edit_view = view.clone();
    let edit = Button::new("filter-strip-edit")
        .debug_selector(|| "filter-strip-edit".into())
        .outline()
        .xsmall()
        .label(words::EDIT)
        .accessibility_label(words::EDIT)
        .on_click(move |_, window, cx| {
            edit_view.update(cx, |this, cx| this.open_filter_dialog(window, cx)).ok();
        });

    let clear = Button::new("filter-strip-clear")
        .debug_selector(|| "filter-strip-clear".into())
        .outline()
        .xsmall()
        .label(words::CLEAR_FILTER)
        .accessibility_label(words::CLEAR_FILTER)
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| this.clear_filter(window, cx)).ok();
        });

    let selector = if is_refused { "filter-strip-refused" } else { "filter-strip" };
    h_flex()
        .debug_selector(move || selector.into())
        .w_full()
        .flex_none()
        .px_3()
        .py_1p5()
        .gap_2()
        .items_center()
        .bg(bg)
        .border_b_1()
        .border_color(border)
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(Label::new(message).id("filter-strip-text").truncate().text_sm().text_color(fg)),
        )
        .child(edit)
        .children(extra)
        .child(clear)
}
