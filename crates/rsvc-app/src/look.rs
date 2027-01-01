//! The colours of the app, in the light and in the dark theme of Windows, and the few pieces that several parts share.
//!
//! The look follows HyperTask (<https://github.com/gelenmedya/hypertask>): neutral surfaces, translucent lines, a quiet
//! selection with a small accent bar. Several values come from its `src/look/palette.rs` and `src/look/kit.rs`,
//! Copyright (c) 2026 denfry, MIT: see `docs/third-party.md`. Here every surface is opaque.

use crate::{icons, text};
#[cfg(test)]
use gpui_kit::VisualTestContext;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, Theme, ThemeMode,
    alert::Alert,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    h_flex,
    label::Label,
    scroll::{Scrollbar, ScrollbarMode},
    skeleton::Skeleton,
    table::{TableDelegate, TableState},
    theme::ThemeColor,
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{event_filter::FilterLevel, logs::Level};
use std::sync::{Arc, LazyLock};

/// The width of the small bar that marks what is selected.
const MARK: Pixels = px(3.);

#[derive(Clone, Copy)]
pub struct Palette {
    /// Title bar, toolbar, side column and status bar.
    pub frame: Hsla,
    /// The list and the details.
    pub content: Hsla,
    /// What floats above: dialogs, menus, hints.
    pub raised: Hsla,
    pub line: Hsla,
    /// The border of buttons and boxes.
    pub edge: Hsla,
    pub text: Hsla,
    pub secondary_text: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_pressed: Hsla,
    /// Over the accent.
    pub accent_text: Hsla,
    pub violet: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    /// Over danger, success and warning.
    pub strong_text: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub selection: Hsla,
    /// Every other row.
    pub stripe: Hsla,
    /// What a dialog covers.
    pub veil: Hsla,
}

fn hex(color: u32) -> Hsla {
    rgb(color).into()
}

impl Palette {
    pub fn light() -> Self {
        let black = |alpha| hex(0x000000).opacity(alpha);
        Self {
            frame: hex(0xF3F3F3),
            content: hex(0xFCFCFC),
            raised: hex(0xFFFFFF),
            line: black(0.08),
            edge: black(0.16),
            text: black(0.9),
            secondary_text: black(0.62),
            accent: hex(0x2F6FE8),
            accent_hover: hex(0x2A65D6),
            accent_pressed: hex(0x2459BF),
            accent_text: hex(0xFFFFFF),
            violet: hex(0x7B4FE0),
            success: hex(0x0E700E),
            warning: hex(0x8F5200),
            danger: hex(0xB3261A),
            strong_text: hex(0xFFFFFF),
            hover: black(0.04),
            pressed: black(0.07),
            selection: black(0.065),
            stripe: black(0.02),
            veil: black(0.25),
        }
    }

    pub fn dark() -> Self {
        let white = |alpha| hex(0xFFFFFF).opacity(alpha);
        Self {
            frame: hex(0x202020),
            content: hex(0x191919),
            raised: hex(0x2A2A2A),
            line: white(0.08),
            edge: white(0.14),
            text: white(0.94),
            secondary_text: white(0.7),
            accent: hex(0x4F8CFF),
            accent_hover: hex(0x6A9DFF),
            accent_pressed: hex(0x4580EE),
            accent_text: hex(0x101010),
            violet: hex(0xA46BFF),
            success: hex(0x6CCB5F),
            warning: hex(0xFFB454),
            danger: hex(0xFF99A4),
            strong_text: hex(0x101010),
            hover: white(0.06),
            pressed: white(0.1),
            selection: white(0.09),
            stripe: white(0.025),
            veil: hex(0x000000).opacity(0.45),
        }
    }

    /// For the widgets of `gpui-component`: every colour that this app can show.
    fn paint(&self, colors: &mut ThemeColor) {
        let clear = transparent_black();
        colors.background = self.content;
        colors.foreground = self.text;
        colors.muted = self.hover;
        colors.muted_foreground = self.secondary_text;
        // The lines that pulse while something is read.
        colors.skeleton = self.pressed;
        colors.border = self.line;
        colors.input = self.edge;
        colors.ring = self.accent;
        colors.caret = self.text;
        // Selected text.
        colors.selection = self.accent.opacity(0.35);
        colors.overlay = self.veil;
        colors.window_border = self.line;
        colors.drag_border = self.accent;
        (colors.popover, colors.popover_foreground) = (self.raised, self.text);

        // "Accent" is here what lies under the pointer.
        (colors.accent, colors.accent_foreground) = (self.hover, self.text);
        (colors.link, colors.link_hover, colors.link_active) = (self.accent, self.accent, self.accent);

        let accent = [self.accent, self.accent_hover, self.accent_pressed, self.accent_text];
        [colors.primary, colors.primary_hover, colors.primary_active, colors.primary_foreground] = accent;
        [
            colors.button_primary,
            colors.button_primary_hover,
            colors.button_primary_active,
            colors.button_primary_foreground,
        ] = accent;
        let quiet = [self.hover, self.pressed, self.selection, self.text];
        [colors.secondary, colors.secondary_hover, colors.secondary_active, colors.secondary_foreground] =
            quiet;
        [
            colors.button_secondary,
            colors.button_secondary_hover,
            colors.button_secondary_active,
            colors.button_secondary_foreground,
        ] = quiet;
        [colors.button, colors.button_hover, colors.button_active, colors.button_foreground] =
            [clear, self.hover, self.pressed, self.text];

        let strong = |color: Hsla| [color, color.opacity(0.9), color.opacity(0.8), self.strong_text];
        [colors.danger, colors.danger_hover, colors.danger_active, colors.danger_foreground] =
            strong(self.danger);
        [colors.warning, colors.warning_hover, colors.warning_active, colors.warning_foreground] =
            strong(self.warning);
        [colors.success, colors.success_hover, colors.success_active, colors.success_foreground] =
            strong(self.success);
        [colors.info, colors.info_hover, colors.info_active, colors.info_foreground] = accent;
        colors.magenta = self.violet;

        (colors.table, colors.table_head, colors.table_foot) = (clear, self.content, self.content);
        (colors.table_head_foreground, colors.table_foot_foreground) = (self.secondary_text, self.text);
        (colors.table_hover, colors.table_even) = (self.hover, self.stripe);
        (colors.table_active, colors.table_active_border) = (self.selection, self.accent);
        // The shaded rows are enough to follow a line.
        colors.table_row_border = clear;
        (colors.list, colors.list_head, colors.list_even) = (clear, self.content, self.stripe);
        (colors.list_hover, colors.list_active, colors.list_active_border) =
            (self.hover, self.selection, self.accent);

        (colors.tab, colors.tab_bar, colors.tab_bar_segmented) = (clear, self.frame, self.hover);
        (colors.tab_active, colors.tab_foreground, colors.tab_active_foreground) =
            (self.pressed, self.secondary_text, self.text);
        (colors.title_bar, colors.title_bar_border) = (self.frame, self.line);
        (colors.status_bar, colors.status_bar_border) = (self.frame, self.line);
        (colors.sidebar, colors.sidebar_foreground, colors.sidebar_border) =
            (self.frame, self.text, self.line);
        (colors.sidebar_accent, colors.sidebar_accent_foreground) = (self.selection, self.text);
        (colors.scrollbar, colors.scrollbar_thumb, colors.scrollbar_thumb_hover) =
            (clear, self.text.opacity(0.3), self.text.opacity(0.5));
    }
}

/// Takes the light or dark theme of Windows. To be called at the start and whenever it changes.
pub fn apply(window: &Window, cx: &mut App) {
    load(window.appearance().into(), cx);
}

fn load(mode: ThemeMode, cx: &mut App) {
    // It loads the colours of the library, so ours go on afterwards.
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        let palette = if mode.is_dark() { Palette::dark() } else { Palette::light() };
        palette.paint(&mut theme.colors);
        (theme.radius, theme.radius_lg) = (px(6.), px(8.));
        theme.shadow = false;
    });
}

/// The top of a dialog: below the title bar, which stays above it.
pub const DIALOG_TOP: Pixels = px(46.);

/// The height left to what a dialog holds, between the title bar and the bottom of the window, without its title and buttons.
pub fn dialog_room(window: &Window) -> Pixels {
    (window.viewport_size().height - DIALOG_TOP - px(166.)).max(px(120.))
}

/// What a dialog holds: it scrolls instead of making the dialog leave the window.
pub fn dialog_body(content: impl IntoElement, window: &mut Window, cx: &mut App) -> Div {
    let room = dialog_room(window);
    let scroll =
        window.use_keyed_state("dialog-body-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
    let area = div().id("dialog-body").w_full().max_h(room).child(content);
    with_scrollbar(area, &scroll)
}

/// Makes `area` scroll, with a bar that stays in sight as long as there is more than what is seen.
pub fn with_scrollbar(area: Stateful<Div>, scroll: &ScrollHandle) -> Div {
    let bar = Scrollbar::vertical(scroll).mode(ScrollbarMode::Always).viewport_from_layout();
    div()
        .relative()
        .w_full()
        .child(area.overflow_y_scroll().track_scroll(scroll).pr_4())
        .child(div().absolute().top_0().right_0().bottom_0().w(Scrollbar::width()).child(bar))
}

/// Lines that pulse where the content will be. A screen reader says that it is being read.
pub fn skeleton(lines: usize) -> Stateful<Div> {
    // Not all of the same length, as texts are.
    const WIDTHS: [f32; 5] = [220., 160., 260., 190., 140.];
    let bar = |width: f32| Skeleton::new().w(px(width)).h(px(12.)).flex_none();
    let lines = (0..lines).map(|line| {
        h_flex()
            .w_full()
            .h(px(32.))
            .flex_none()
            .px_3()
            .gap_6()
            .child(bar(WIDTHS[line % WIDTHS.len()]))
            .child(bar(70.))
            .child(bar(WIDTHS[(line + 2) % WIDTHS.len()] / 2.))
    });
    v_flex()
        .id("loading")
        .debug_selector(|| "loading".into())
        .role(Role::Label)
        .aria_value(text::READING)
        .size_full()
        .overflow_hidden()
        .children(lines)
}

/// As above, for a text: one line, or as many paragraphs as it takes.
pub fn text_skeleton(paragraphs: Option<usize>) -> Stateful<Div> {
    let bar = |share: f32| Skeleton::new().w(relative(share)).h(px(12.)).flex_none();
    let paragraph = |_| v_flex().w_full().flex_none().gap_2().children([0.45, 0.9, 0.6].map(bar));
    v_flex()
        .id("text-loading")
        .debug_selector(|| "text-loading".into())
        .role(Role::Label)
        .aria_value(text::READING)
        .w_full()
        .overflow_hidden()
        .child(h_flex().w_full().h_6().flex_none().child(bar(0.55)))
        .children(
            paragraphs.map(|count| v_flex().w_full().pt_2().gap_4().children((0..count).map(paragraph))),
        )
}

/// The sign of the level of an event: the same icon as the button that filters by it.
pub fn level_mark(level: Level) -> Icon {
    let icon = match level {
        Level::Critical => icons::level(FilterLevel::Critical),
        Level::Error => icons::level(FilterLevel::Error),
        Level::Warning => icons::level(FilterLevel::Warning),
        Level::Information | Level::Other(_) => icons::level(FilterLevel::Information),
        Level::Verbose => icons::level(FilterLevel::Verbose),
        Level::AuditSuccess => icons::AUDIT_SUCCESS,
        Level::AuditFailure => icons::AUDIT_FAILURE,
    };
    Icon::new(icon).xsmall()
}

/// The logo, as small as a line of text.
pub fn logo() -> Img {
    static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
        let drawing = include_bytes!("../../../assets/rustywinadmin-small.svg");
        Arc::new(Image::from_bytes(ImageFormat::Svg, drawing.to_vec()))
    });
    img(LOGO.clone()).size_4().flex_none()
}

/// The bar on the left of the selected line of the side column, of a tree or of a list.
pub fn mark(cx: &App) -> Div {
    div().absolute().left_0().top(px(7.)).bottom(px(7.)).w(MARK).rounded_full().bg(cx.theme().primary)
}

/// The same bar for a row of a table, which must be `relative`. The table is busy while its rows are made: whether this one is
/// selected is asked only when it is painted.
pub fn row_mark<D: TableDelegate>(row: usize, cx: &Context<TableState<D>>) -> impl IntoElement + use<D> {
    let table = cx.weak_entity();
    let color = cx.theme().primary;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let is_selected = table.read_with(cx, |table, cx| table.is_row_selected(row, cx));
            if is_selected.unwrap_or(false) {
                window.paint_quad(fill(bounds, color).corner_radii(MARK / 2.));
            }
        },
    )
    .absolute()
    .left_0()
    .top(px(7.))
    .bottom(px(7.))
    .w(MARK)
}

/// A title above a group of lines. A screen reader does not need it: each line says what it is.
pub fn caption(text: &'static str, cx: &App) -> Div {
    div().px_2().pt_2().pb_1().text_xs().text_color(cx.theme().muted_foreground).child(text)
}

/// The width of the search box of a tab, the same in all of them. A narrow window makes it shorter.
pub const SEARCH_WIDTH: Pixels = px(320.);

/// The button that closes a dialog or a side panel: as large as the others, and quiet.
pub fn close_button(id: impl Into<ElementId>, cx: &App) -> Button {
    Button::new(id).ghost().icon(Icon::new(IconName::Close).text_color(cx.theme().muted_foreground))
}

/// The title of a dialog, with the button that closes it at its right. The words are a label, so that a screen reader finds them.
pub fn dialog_title(title: impl Into<SharedString>, cx: &App) -> Div {
    let title = title.into();
    named(title.clone(), dialog_heading(Label::new(title).id("dialog-title-text"), cx))
}

/// The top row of a dialog as a group with a name, for a screen reader to say the name when the dialog opens.
///
/// The library names a dialog only after a title that is just text, and offers no other way to name it: ours has a button
/// next to it. It then moves the keyboard to the first button of the dialog, which is the one that closes it, inside this
/// group. Not said by itself: the name of a dialog that opens on something else, and of one that has no button.
pub fn named(name: impl Into<SharedString>, row: Div) -> Div {
    let group = div().id("dialog-name").w_full().role(Role::Group).aria_label(name.into()).child(row);
    div().w_full().child(group)
}

/// As `dialog_title`, for a title with more than a text. Its texts must be labels.
pub fn dialog_heading(heading: impl IntoElement, cx: &App) -> Div {
    let theme = cx.theme();
    let (hover, radius) = (theme.secondary_hover, theme.radius);
    let icon = Icon::new(IconName::Close).text_color(theme.muted_foreground);
    let close = gpui_kit::base::DialogClose::new().trigger(move |button| {
        button
            .size_8()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(radius)
            .hover(move |style| style.bg(hover))
            .child(icon)
    });
    h_flex()
        .w_full()
        .gap_3()
        .items_start()
        .child(div().flex_1().min_w_0().child(heading))
        .child(close)
        .child(Veil)
}

/// Makes the dialogs below this one darker, as the window is. The library draws its own veil below all the dialogs: the
/// button that confirms the first one would look ready next to that of the second.
#[derive(IntoElement)]
struct Veil;

impl RenderOnce for Veil {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        /// From the library: each dialog has 1000 priorities, the first from 1000, and is drawn at the tenth of its own.
        const FIRST_DIALOG: usize = 1000;
        const JUST_BELOW: usize = 9;
        let is_first = gpui_kit::base::layer_priority(0) <= FIRST_DIALOG;
        let size = window.viewport_size();
        let veil =
            div().debug_selector(|| "dialog-veil".into()).w(size.width).h(size.height).bg(cx.theme().overlay);
        // Without `occlude` and without listeners it takes no click.
        div().absolute().children((!is_first).then(|| {
            deferred(anchored().position(point(px(0.), px(0.))).child(veil))
                .with_priority(gpui_kit::base::layer_priority(JUST_BELOW))
        }))
    }
}

/// Makes a button evident without filling it with colour: what it does is important, not urged.
pub fn evident(button: Button, cx: &App) -> Button {
    let (accent, text) = (cx.theme().primary, cx.theme().foreground);
    let style = ButtonCustomVariant::new(cx).color(accent).foreground(text);
    button.outline().custom(style.hover(accent.opacity(0.3)).active(accent.opacity(0.4)))
}

/// As `evident`, in yellow: there is something new behind it.
pub fn calling(button: Button, cx: &App) -> Button {
    let (color, text) = (cx.theme().warning, cx.theme().foreground);
    let style = ButtonCustomVariant::new(cx).color(color).foreground(text);
    button.outline().custom(style.hover(color.opacity(0.3)).active(color.opacity(0.4)))
}

/// Something to know, in a box: calm, or evident if it is a warning.
pub fn notice(id: impl Into<ElementId>, message: impl Into<SharedString>, warns: bool, cx: &App) -> Alert {
    let theme = cx.theme();
    let (icon, color, ground, edge) = if warns {
        let color = theme.warning;
        (IconName::TriangleAlert, color, color.opacity(0.14), color.opacity(0.55))
    } else {
        (IconName::Info, theme.muted_foreground, theme.muted, theme.border)
    };
    Alert::new(id, message.into())
        .icon(Icon::new(icon).text_color(color))
        .small()
        .text_color(if warns { theme.foreground } else { theme.muted_foreground })
        .bg(ground)
        .border_color(edge)
}

/// What is seen of a translucent colour over an opaque one.
#[cfg(test)]
pub fn over(color: Hsla, ground: Hsla) -> Hsla {
    let (top, ground) = (color.to_rgb(), ground.to_rgb());
    let mix = |top_part: f32, ground_part: f32| top_part * top.a + ground_part * (1. - top.a);
    Rgba { r: mix(top.r, ground.r), g: mix(top.g, ground.g), b: mix(top.b, ground.b), a: 1. }.into()
}

/// As defined by WCAG 2: from 1 to 21. Normal text needs at least 4.5.
#[cfg(test)]
pub fn contrast(text: Hsla, ground: Hsla) -> f32 {
    let luminance = |color: Hsla| {
        let color = color.to_rgb();
        let linear =
            |part: f32| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let (text, ground) = (luminance(over(text, ground)), luminance(ground));
    (text.max(ground) + 0.05) / (text.min(ground) + 0.05)
}

/// What a screen reader connected to the window comes through to reach what has the keyboard, from the dialog inwards:
/// the role and the name of each, without those that have no name. Empty if the keyboard is not inside a dialog.
#[cfg(test)]
pub fn heard_in_dialog(cx: &mut VisualTestContext) -> Vec<(String, String)> {
    cx.simulate_accessibility_activation();
    // The first frame after the connection is the one that describes itself.
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let json = cx.update(|window, _| window.debug_a11y_tree_json()).expect("the tree of the last frame");
    let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
    let nodes = tree["nodes"].as_object().unwrap();
    let parent_of = |id: &str| {
        let holds = |node: &serde_json::Value| {
            node["children"].as_array().is_some_and(|children| children.iter().any(|child| child == id))
        };
        nodes.iter().find(|(_, node)| holds(node)).map(|(id, _)| id.as_str())
    };
    let mut heard = Vec::new();
    for id in std::iter::successors(tree["gpui_focus"].as_str(), |id| parent_of(id)) {
        let aria = &nodes[id]["aria"];
        let role = aria["role"].as_str().unwrap_or_default();
        let name = aria["label"].as_str().or(aria["value"].as_str()).unwrap_or_default();
        if role == "Dialog" {
            heard.reverse();
            return heard;
        }
        if !name.is_empty() {
            heard.push((role.to_owned(), name.to_owned()));
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{Hsla, Palette, contrast, dialog_title, heard_in_dialog, hex, over};
    use gpui_kit::component::{Theme, ThemeMode, WindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, IntoElement, Render, TestAppContext, VisualTestContext, Window,
        WindowAppearance, base::Root, div,
    };

    const NORMAL_TEXT: f32 = 4.5;

    #[test]
    fn contrast_is_measured_as_in_the_standard() {
        assert!((contrast(hex(0x000000), hex(0xFFFFFF)) - 21.).abs() < 0.01);
        assert!((contrast(hex(0x777777), hex(0xFFFFFF)) - 4.48).abs() < 0.01);
        assert!((contrast(hex(0x000000).opacity(0.5), hex(0xFFFFFF)) - 3.95).abs() < 0.05);
    }

    #[test]
    fn every_text_can_be_read() {
        for (theme, palette) in [("light", Palette::light()), ("dark", Palette::dark())] {
            let mut grounds: Vec<(String, Hsla)> = Vec::new();
            let surfaces =
                [("frame", palette.frame), ("content", palette.content), ("raised", palette.raised)];
            let layers = [
                ("hover", palette.hover),
                ("pressed", palette.pressed),
                ("selection", palette.selection),
                ("stripe", palette.stripe),
                ("warning", palette.warning.opacity(0.14)),
            ];
            for (name, surface) in surfaces {
                grounds.push((name.into(), surface));
                grounds.extend(
                    layers.map(|(layer, color)| (format!("{layer} on {name}"), over(color, surface))),
                );
            }
            let texts = [
                ("text", palette.text),
                ("secondary", palette.secondary_text),
                ("success", palette.success),
                ("warning", palette.warning),
                ("danger", palette.danger),
            ];
            for (ground_name, ground) in &grounds {
                for (name, text) in texts {
                    let contrast = contrast(text, *ground);
                    assert!(contrast >= NORMAL_TEXT, "{theme}: {name} on {ground_name} is {contrast}");
                }
            }
        }
    }

    #[test]
    fn the_text_over_a_colour_can_be_read() {
        for palette in [Palette::light(), Palette::dark()] {
            for accent in [palette.accent, palette.accent_hover, palette.accent_pressed] {
                assert!(contrast(palette.accent_text, accent) >= NORMAL_TEXT);
            }
            for color in [palette.danger, palette.success, palette.warning] {
                assert!(contrast(palette.strong_text, color) >= NORMAL_TEXT);
            }
            // The evident buttons, at rest, under the pointer and pressed.
            for surface in [palette.frame, palette.raised] {
                for alpha in [0.2, 0.3, 0.4] {
                    for color in [palette.accent, palette.warning] {
                        let ground = over(color.opacity(alpha), surface);
                        assert!(contrast(palette.text, ground) >= NORMAL_TEXT);
                    }
                }
            }
        }
    }

    /// A border or a mark needs less than a text, but has to be seen.
    #[test]
    fn the_accent_stands_out_from_every_surface() {
        for palette in [Palette::light(), Palette::dark()] {
            for surface in [palette.frame, palette.content, palette.raised] {
                assert!(contrast(palette.accent, over(palette.selection, surface)) >= 3.);
            }
        }
    }

    /// What is behind the dialogs, which the library draws by itself.
    struct Nothing;

    impl Render for Nothing {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    /// Opens a dialog as the app does, and waits for the library to move the keyboard into it.
    fn open(title: &'static str, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.open_dialog(cx, move |dialog, _, cx| {
                dialog.title(dialog_title(title, cx)).close_button(false)
            })
        });
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }

    #[gpui_kit::test]
    fn a_screen_reader_says_the_title_of_the_dialog_that_opens(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Nothing);
            Root::new(view, window, cx)
        });
        let heard = |title: &str| {
            vec![("Group".to_owned(), title.to_owned()), ("Button".to_owned(), "Close".to_owned())]
        };

        open("Settings", cx);
        assert_eq!(heard_in_dialog(cx), heard("Settings"));
        assert!(cx.debug_bounds("dialog-veil").is_none());

        // The one on top, which makes the other one darker.
        open("Replace the file?", cx);
        assert_eq!(heard_in_dialog(cx), heard("Replace the file?"));
        let veil = cx.debug_bounds("dialog-veil").unwrap();
        assert_eq!(
            (veil.origin, veil.size),
            (gpui_kit::Point::default(), cx.update(|window, _| window.viewport_size()))
        );
    }

    #[gpui_kit::test]
    fn the_widgets_get_the_colours_of_each_theme(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.add_empty_window();
        for (mode, palette) in [(ThemeMode::Dark, Palette::dark()), (ThemeMode::Light, Palette::light())] {
            window.update(|_, cx| {
                super::load(mode, cx);
                let theme = Theme::global(cx);
                assert_eq!(theme.mode, mode);
                assert_eq!((theme.background, theme.primary), (palette.content, palette.accent));
                // The widgets paint with the tokens, which have to follow.
                assert_eq!(theme.tokens.button_primary.color, palette.accent);
                assert_eq!(theme.tokens.table_even.color, palette.stripe);
                assert_eq!(theme.tokens.table_active.color, palette.selection);
            });
        }
        assert_eq!(ThemeMode::from(WindowAppearance::Dark), ThemeMode::Dark);
    }
}
