//! Font selection for the Registry tab: virtualized system font family list with search, sizes 8 to 24,
//! live preview, and "Default" reset.

use crate::{look, registry::words};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, WindowExt as _,
    button::Button,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::registry::remembered::{MAX_FONT_SIZE, MIN_FONT_SIZE, Remembered};
use std::{ops::Range, rc::Rc};

const FONT_LIST_ROW_HEIGHT: Pixels = px(26.);
const DEFAULT_TEXT_SIZE: u8 = 14;
const DEFAULT_BYTES_SIZE: u8 = 12;

/// Largest chosen size drawn with the values table's small preset.
pub const SMALL_TABLE_UP_TO: u8 = 10;
/// Smallest chosen size drawn with the values table's large preset.
pub const LARGE_TABLE_FROM: u8 = 17;
/// Top and bottom padding of a values cell with the medium preset (the small one has 3 px).
const CELL_PADDING: f32 = 4.0;
/// Top and bottom padding of a values cell with the large preset.
const LARGE_CELL_PADDING: f32 = 8.0;
/// Line under each values row.
const ROW_BORDER: f32 = 1.0;
/// Line height that `gpui-kit`'s `Label` sets whatever the text size is.
const LABEL_LINE_HEIGHT: f32 = 20.0;

/// Active font override for the Registry tab's tree, values table, and value data in details.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontChoice {
    pub family: Option<SharedString>,
    pub size: Option<u8>,
}

impl FontChoice {
    /// Restores a [`FontChoice`] from a sanitized [`Remembered`] state.
    pub fn from_remembered(remembered: &Remembered) -> Self {
        Self {
            family: remembered.font_family.as_ref().map(|name| SharedString::from(name.clone())),
            size: remembered.font_size.filter(|s| (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(s)),
        }
    }

    /// Writes this font choice into `remembered`.
    pub fn write_to(&self, remembered: &mut Remembered) {
        remembered.font_family = self.family.as_ref().map(|name| name.to_string());
        remembered.font_size = self.size;
    }

    /// Effective text size in pixels for the tree, values table, and formatted details data.
    pub fn effective_size(&self) -> u8 {
        self.size.unwrap_or(DEFAULT_TEXT_SIZE)
    }

    /// Effective text size in pixels for the virtualized binary viewer.
    pub fn effective_bytes_size(&self) -> u8 {
        self.size.unwrap_or(DEFAULT_BYTES_SIZE)
    }

    /// Line height of the tree and values text: GPUI's default for the size, set explicitly so that rows
    /// can be sized from it.
    pub fn line_height(&self) -> Pixels {
        px((f32::from(self.effective_size()) * std::f32::consts::GOLDEN_RATIO).round())
    }

    /// Row height for the virtualized tree: never lower than the line.
    pub fn tree_row_height(&self) -> Pixels {
        // At the usual size, as high as those of the tree of the logs.
        px((f32::from(self.effective_size()) + 18.0).max(28.0)).max(self.line_height())
    }

    /// Row height for the values table: the line must fit between the cell's top padding and the row border,
    /// or the cell, which hides what overflows, cuts the bottom of the letters.
    pub fn table_row_height(&self) -> Pixels {
        let size = self.effective_size();
        let line = f32::from(self.line_height());
        if size >= LARGE_TABLE_FROM {
            px(line + 2.0 * CELL_PADDING + ROW_BORDER)
        } else {
            px((f32::from(size) + 14.0).max(24.0).max(CELL_PADDING + line + ROW_BORDER))
        }
    }

    /// How far the text of a values cell moves up, to take back the extra padding of the large preset.
    pub fn table_cell_lift(&self) -> Pixels {
        if self.effective_size() >= LARGE_TABLE_FROM { px(LARGE_CELL_PADDING - CELL_PADDING) } else { px(0.) }
    }

    /// Line height of the `Label`s that use the chosen size in the details, which otherwise stays at 20 px.
    pub fn label_line_height(&self) -> Pixels {
        px((f32::from(self.effective_size()) * 1.5).round().max(LABEL_LINE_HEIGHT))
    }

    /// Line height of a row of the binary viewer.
    pub fn bytes_line_height(&self) -> Pixels {
        px((f32::from(self.effective_bytes_size()) * 1.5).round())
    }

    /// Row height for the virtualized binary viewer: never lower than the line.
    pub fn bytes_row_height(&self) -> Pixels {
        px((f32::from(self.effective_bytes_size()) + 8.0).max(18.0)).max(self.bytes_line_height())
    }
}

/// Callback invoked when the user confirms a font choice or resets to Default.
pub type ApplyFont = Rc<dyn Fn(FontChoice, &mut Window, &mut App)>;

/// Reads and sorts unique system font family names from GPUI's text system.
pub fn system_fonts(cx: &App) -> Vec<SharedString> {
    let mut names = cx.text_system().all_font_names();
    names.retain(|name| !name.trim().is_empty());
    names.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()).then_with(|| a.cmp(b)));
    names.dedup();
    names.into_iter().map(SharedString::from).collect()
}

/// Interactive Font dialog body hosted inside a modal dialog.
pub struct FontDialog {
    all_fonts: Vec<SharedString>,
    filtered: Vec<SharedString>,
    search: Entity<InputState>,
    focused_once: bool,
    scroll: UniformListScrollHandle,
    selected_family: Option<SharedString>,
    selected_size: Option<u8>,
    _subscription: Subscription,
}

impl FontDialog {
    /// Opens the Font dialog populated with the system's installed fonts.
    pub fn open(current: FontChoice, on_apply: ApplyFont, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let fonts = system_fonts(cx);
        Self::open_with_fonts(current, fonts, on_apply, window, cx)
    }

    /// Opens the Font dialog with an explicit font list (used by tests to avoid depending on system fonts).
    pub fn open_with_fonts(
        current: FontChoice,
        all_fonts: Vec<SharedString>,
        on_apply: ApplyFont,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let entity = cx.new(|cx| {
            let search = cx.new(|cx| InputState::new(window, cx).placeholder(words::FONT_SEARCH_PLACEHOLDER));
            let subscription = cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refilter(cx);
                }
            });
            let scroll = UniformListScrollHandle::new();
            if let Some(family) = &current.family
                && let Some(ix) = all_fonts.iter().position(|name| name == family)
            {
                scroll.scroll_to_item(ix, ScrollStrategy::Center);
            }
            let filtered = all_fonts.clone();
            Self {
                all_fonts,
                filtered,
                search,
                focused_once: false,
                scroll,
                selected_family: current.family,
                selected_size: current.size,
                _subscription: subscription,
            }
        });

        let body = entity.clone();
        let default_apply = on_apply.clone();
        let ok_entity = entity.clone();
        let ok_apply = on_apply;
        window.open_dialog(cx, move |dialog, _, cx| {
            let default_apply = default_apply.clone();
            let ok_entity = ok_entity.clone();
            let ok_apply = ok_apply.clone();
            let footer = DialogFooter::new()
                .child(div().debug_selector(|| "reg-font-default".into()).child(
                    Button::new("reg-font-default").outline().label(words::FONT_DEFAULT).on_click(
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            default_apply(FontChoice::default(), window, cx);
                        },
                    ),
                ))
                .child(div().flex_1())
                .child(
                    Button::new("reg-font-cancel")
                        .outline()
                        .label(words::FONT_CANCEL)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(div().debug_selector(|| "reg-font-apply".into()).child(
                    look::evident(Button::new("reg-font-apply"), cx).label(words::FONT_APPLY).on_click(
                        move |_, window, cx| {
                            let choice = ok_entity.read(cx).choice();
                            window.close_dialog(cx);
                            ok_apply(choice, window, cx);
                        },
                    ),
                ));

            dialog
                .title(words::FONT_TITLE)
                .w(px(520.))
                .bg(cx.theme().popover)
                .on_ok(|_, _, _| false)
                .child(body.clone())
                .footer(footer)
        });

        entity
    }

    pub fn choice(&self) -> FontChoice {
        FontChoice { family: self.selected_family.clone(), size: self.selected_size }
    }

    #[cfg(test)]
    pub fn search_input(&self) -> &Entity<InputState> {
        &self.search
    }

    #[cfg(test)]
    pub fn filtered_len(&self) -> usize {
        self.filtered.len()
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let needle = self.search.read(cx).value().trim().to_ascii_lowercase();
        if needle.is_empty() {
            self.filtered = self.all_fonts.clone();
        } else {
            self.filtered = self
                .all_fonts
                .iter()
                .filter(|name| name.to_ascii_lowercase().contains(&needle))
                .cloned()
                .collect();
        }
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn select_family(&mut self, family: SharedString, cx: &mut Context<Self>) {
        self.selected_family = Some(family);
        cx.notify();
    }

    fn select_size(&mut self, size: u8, cx: &mut Context<Self>) {
        if (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&size) {
            self.selected_size = Some(size);
            cx.notify();
        }
    }
}

impl Render for FontDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused_once {
            self.focused_once = true;
            self.search.update(cx, |input, cx| input.focus(window, cx));
        }
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let active_bg = theme.list_active;
        let hover_bg = theme.list_hover;
        let fg = theme.foreground;
        let radius = theme.radius;
        let surface = theme.muted;

        let count = self.filtered.len();
        let list = if count == 0 {
            h_flex()
                .size_full()
                .items_center()
                .justify_center()
                .child(Label::new(words::FONT_NO_MATCH).id("reg-font-empty").text_sm().text_color(muted))
                .into_any_element()
        } else {
            uniform_list(
                "reg-font-list",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    range
                        .filter_map(|ix| {
                            let name = this.filtered.get(ix)?.clone();
                            let selected = this.selected_family.as_ref() == Some(&name);
                            let click_name = name.clone();
                            Some(
                                h_flex()
                                    .id(("reg-font-row", ix))
                                    .debug_selector(move || format!("reg-font-row-{ix}"))
                                    .relative()
                                    .w_full()
                                    .h(FONT_LIST_ROW_HEIGHT)
                                    .px_2p5()
                                    .items_center()
                                    .text_sm()
                                    .text_color(fg)
                                    .when(selected, |row| row.bg(active_bg).child(look::mark(cx)))
                                    .hover(move |row| if selected { row } else { row.bg(hover_bg) })
                                    .child(div().truncate().child(name))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_family(click_name.clone(), cx);
                                    })),
                            )
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };

        let active_size = self.selected_size.unwrap_or(DEFAULT_TEXT_SIZE);
        let size_buttons = (MIN_FONT_SIZE..=MAX_FONT_SIZE).map(|size| {
            let is_active = active_size == size;
            let btn = Button::new(SharedString::from(format!("reg-font-size-{size}")))
                .debug_selector(move || format!("reg-font-size-{size}"))
                .xsmall()
                .outline()
                .selected(is_active)
                .toggled(is_active)
                .label(size.to_string())
                .on_click(cx.listener(move |this, _, _, cx| this.select_size(size, cx)));
            if is_active { look::evident(btn, cx) } else { btn }
        });

        let summary_label: SharedString = format!(
            "{} · {} px",
            self.selected_family.as_deref().unwrap_or(words::FONT_SYSTEM_DEFAULT),
            active_size
        )
        .into();

        let preview = div()
            .id("reg-font-preview")
            .debug_selector(|| "reg-font-preview".into())
            .w_full()
            .px_3()
            .py_2p5()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(surface)
            .overflow_hidden()
            .child(
                div()
                    .truncate()
                    .text_size(px(f32::from(active_size)))
                    .when_some(self.selected_family.clone(), |el, family| el.font_family(family))
                    .child(words::FONT_PREVIEW_SAMPLE),
            );

        v_flex()
            .w_full()
            .gap_3()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                Label::new(words::FONT_FAMILY)
                                    .id("reg-font-family-label")
                                    .text_xs()
                                    .text_color(muted),
                            )
                            .child(
                                Label::new(summary_label).id("reg-font-summary").text_xs().text_color(muted),
                            ),
                    )
                    .child(Input::new(&self.search).small())
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(190.))
                            .rounded(radius)
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(list)
                            .vertical_scrollbar(&self.scroll),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(Label::new(words::FONT_SIZE).id("reg-font-size-label").text_xs().text_color(muted))
                    .child(h_flex().gap_1().flex_wrap().children(size_buttons)),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        Label::new(words::FONT_PREVIEW)
                            .id("reg-font-preview-label")
                            .text_xs()
                            .text_color(muted),
                    )
                    .child(preview),
            )
    }
}
