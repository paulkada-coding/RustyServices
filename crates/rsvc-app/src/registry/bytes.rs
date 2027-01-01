//! Virtualized monospace byte viewer for registry value details, with selectable 1/2/4/8-byte grouping.

use crate::{
    look,
    registry::{font::FontChoice, words},
};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _,
    button::{Button, ButtonGroup},
    h_flex,
    label::Label,
    scroll::{ScrollableElement as _, ScrollbarAxis},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::registry::binary::{self, Width};
use std::{ops::Range, rc::Rc, sync::Arc};

/// All grouping widths offered to the user.
pub const WIDTHS: [Width; 4] = [Width::One, Width::Two, Width::Four, Width::Eight];

/// Invoked when the user chooses a different grouping width.
pub type WidthHandler = Rc<dyn Fn(Width, &mut Window, &mut App)>;

fn width_label(width: Width) -> &'static str {
    match width {
        Width::One => "1",
        Width::Two => "2",
        Width::Four => "4",
        Width::Eight => "8",
    }
}

fn width_a11y(width: Width) -> &'static str {
    match width {
        Width::One => "1 byte",
        Width::Two => "2 bytes",
        Width::Four => "4 bytes",
        Width::Eight => "8 bytes",
    }
}

/// Formats one virtualized row as a single monospace line (`offset  hex  ascii`).
pub fn format_row(data: &[u8], width: Width, index: usize) -> String {
    let row = binary::row(data, width, index);
    format!("{}  {}  {}", row.offset_text, row.hex, row.chars)
}

/// Renders the width selector bar (1, 2, 4, 8 bytes) without the rows, for reuse next to the text/bytes toggle.
pub fn render_width_selector(width: Width, on_width: WidthHandler, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let buttons = WIDTHS.into_iter().map(|choice| {
        let on_width = on_width.clone();
        let active = choice == width;
        let btn = Button::new(SharedString::from(format!("reg-bytes-w-{}", choice.bytes())))
            .debug_selector(move || format!("reg-bytes-w-{}", choice.bytes()))
            .label(width_label(choice))
            .accessibility_label(width_a11y(choice))
            .selected(active)
            .toggled(active)
            .on_click(move |_, window, cx| on_width(choice, window, cx));
        if active { look::evident(btn, cx) } else { btn }
    });
    h_flex()
        .gap_1p5()
        .items_center()
        .child(Label::new(words::BYTES_WIDTH).id("reg-bytes-width-label").text_xs().text_color(muted))
        .child(ButtonGroup::new("reg-bytes-width").xsmall().outline().children(buttons))
        .into_any_element()
}

/// Renders the virtualized byte viewer for `data` with the chosen `width`. Only the visible rows are
/// built, so values up to 1 MB scroll smoothly.
pub fn render_rows(
    data: Arc<[u8]>,
    width: Width,
    scroll: &UniformListScrollHandle,
    font: &FontChoice,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let count = binary::rows(data.len());
    let family = font.family.clone().unwrap_or_else(|| theme.mono_font_family.clone());
    let font_size = font.size.map(|s| px(f32::from(s)));
    let row_height = font.bytes_row_height();
    let line_height = font.bytes_line_height();
    let list_key = font.effective_bytes_size() as usize;

    if count == 0 {
        return div().into_any_element();
    }

    let list = uniform_list(("reg-bytes-list", list_key), count, move |range: Range<usize>, _, _| {
        range
            .filter_map(|ix| {
                if ix >= count {
                    return None;
                }
                let line = format_row(&data, width, ix);
                let mut label = Label::new(line)
                    .id(("reg-bytes-row", ix))
                    .selectable(true)
                    .flex_none()
                    .font_family(family.clone())
                    .line_height(line_height);
                label = match font_size {
                    Some(size) => label.text_size(size),
                    None => label.text_xs(),
                };
                Some(
                    h_flex()
                        .id(("reg-bytes-row-box", ix))
                        .w_full()
                        .h(row_height)
                        .px_2()
                        .items_center()
                        .whitespace_nowrap()
                        .child(label),
                )
            })
            .collect()
    })
    .track_scroll(scroll)
    // A large font, or a narrow window, makes a row wider than the view: it scrolls sideways too.
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .size_full();

    v_flex()
        .id("reg-bytes-view")
        .role(Role::Region)
        .aria_label(words::BYTES_DUMP)
        .flex_1()
        .min_h(px(120.))
        .w_full()
        .overflow_hidden()
        .rounded(theme.radius)
        .bg(theme.muted)
        .py_1()
        .child(div().relative().size_full().child(list).scrollbar(scroll, ScrollbarAxis::Both))
        .into_any_element()
}
