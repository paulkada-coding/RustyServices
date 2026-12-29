//! The details pane under the values table: complete data of the selected value (formatted, decoded
//! resource tables, or virtualized raw bytes), or metadata of the selected key when no value is selected.

use crate::{
    look,
    registry::{
        bytes::{self, WidthHandler},
        font::FontChoice,
        resources::{self, ResourceModel},
        words,
    },
};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _,
    button::{Button, ButtonGroup},
    h_flex,
    label::Label,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    registry::{
        KeyInfo, MOST_DATA,
        binary::Width,
        path::{KeyPath, Root},
        shown::{is_deceiving, visible},
        value::{Kind, Meaning, ValueSeen, meaning},
    },
    source::SourceError,
};
use std::{rc::Rc, sync::Arc};

/// Maximum characters shown in details for a text value.
pub const MAX_TEXT_CHARS: usize = 10_000;

/// Invoked when the user switches between formatted view and raw bytes view.
pub type ModeHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Interactive state and callbacks passed to [`render`] for the binary viewer.
pub struct BytesView<'a> {
    pub as_bytes: bool,
    pub width: Width,
    pub scroll: &'a UniformListScrollHandle,
    pub font: &'a FontChoice,
    pub on_mode: ModeHandler,
    pub on_width: WidthHandler,
}

/// Prepared fields for the details pane, cached across frames and cheap to clone into GPUI labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailsModel {
    /// Short heading at the top of the pane.
    pub title: SharedString,
    /// Optional warning/info notice shown above the data (e.g. invisible characters or decode error).
    pub notice: Option<(SharedString, bool)>,
    /// Regular selectable label-value pairs. For values with `has_own_form`, the first two are Kind and Size.
    pub fields: Vec<(&'static str, SharedString)>,
    /// Decoded hardware resource tables for kinds 8, 9, and 10.
    pub resources: Option<ResourceModel>,
    /// Raw bytes of the selected value, rendered on demand by the virtualized binary viewer.
    pub raw_bytes: Option<Arc<[u8]>>,
    /// Whether this value has a formatted representation alongside raw bytes (`As text` / `As bytes`).
    pub has_own_form: bool,
    /// Extra note below the data (truncation, loading, or value over the 1 MB limit).
    pub footnote: Option<SharedString>,
    /// Whether `footnote` applies only to the formatted view (e.g. text truncation at 10,000 chars).
    pub text_only_footnote: bool,
}

impl DetailsModel {
    /// Details for an unset `(Default)` row.
    pub fn unset_default() -> Self {
        Self {
            title: words::DEFAULT_NAME.into(),
            notice: None,
            fields: vec![
                (words::FIELD_KIND, words::kind_detail(Kind::SZ).into()),
                (words::FIELD_DATA, words::VALUE_NOT_SET.into()),
            ],
            resources: None,
            raw_bytes: None,
            has_own_form: false,
            footnote: None,
            text_only_footnote: false,
        }
    }

    /// Details for a value that exists in the key. `value` may still be a prefix until `Answer::Value`
    /// arrives; `error` is set if reading the whole value failed.
    pub fn for_value(value: &ValueSeen, loading: bool, error: Option<&SourceError>) -> Self {
        let name_text: SharedString = words::value_name(&value.name).into();
        let mut deceiving = is_deceiving(value.name.units());
        let mut fields = vec![
            (words::FIELD_KIND, words::kind_detail(value.kind).into()),
            (words::FIELD_SIZE, words::bytes(value.size).into()),
        ];

        if let Some(err) = error {
            return Self {
                title: name_text,
                notice: Some((words::source_error(err).into(), true)),
                fields,
                resources: None,
                raw_bytes: None,
                has_own_form: false,
                footnote: None,
                text_only_footnote: false,
            };
        }

        if value.size > MOST_DATA && value.data.is_empty() {
            let notice = deceiving.then(|| (words::DECEIVING_NOTICE.into(), true));
            return Self {
                title: name_text,
                notice,
                fields,
                resources: None,
                raw_bytes: None,
                has_own_form: false,
                footnote: Some(words::VALUE_OVER_LIMIT.into()),
                text_only_footnote: false,
            };
        }

        let raw_bytes = Some(value.data.clone());
        let mut decoded_resources = None;
        let has_own_form;
        let mut decode_notice: Option<SharedString> = None;
        let mut footnote = None;
        let mut text_only_footnote = false;

        if resources::is_resource_kind(value.kind) {
            if loading && !value.is_whole() {
                has_own_form = true;
                footnote = Some(words::READING.into());
            } else {
                match resources::decode(value.kind, &value.data) {
                    Ok(model) => {
                        decoded_resources = Some(model);
                        has_own_form = true;
                    }
                    Err(err) => {
                        decode_notice = Some(err.to_string().into());
                        has_own_form = false;
                    }
                }
            }
        } else {
            match meaning(value.kind, &value.data, value.size) {
                Meaning::Text(units) => {
                    has_own_form = true;
                    deceiving |= has_deceiving_multiline(&units);
                    let (shown, cut) = multiline_visible_limited(&units, MAX_TEXT_CHARS);
                    fields.push((words::FIELD_DATA, shown.into()));
                    if cut {
                        footnote = Some(words::TEXT_TRUNCATED.into());
                        text_only_footnote = true;
                    } else if loading && !value.is_whole() {
                        footnote = Some(words::READING.into());
                    }
                }
                Meaning::Texts(items) => {
                    has_own_form = true;
                    deceiving |= items.iter().any(|item| has_deceiving_multiline(item));
                    let (shown, cut) = multi_item_visible_limited(&items, MAX_TEXT_CHARS);
                    fields.push((words::FIELD_DATA, shown.into()));
                    if cut {
                        footnote = Some(words::TEXT_TRUNCATED.into());
                        text_only_footnote = true;
                    } else if loading && !value.is_whole() {
                        footnote = Some(words::READING.into());
                    }
                }
                Meaning::Number32(number) => {
                    has_own_form = true;
                    fields.push((words::FIELD_DECIMAL, number.to_string().into()));
                    fields.push((words::FIELD_HEX, format!("0x{number:08x}").into()));
                }
                Meaning::Number64(number) => {
                    has_own_form = true;
                    fields.push((words::FIELD_DECIMAL, number.to_string().into()));
                    fields.push((words::FIELD_HEX, format!("0x{number:016x}").into()));
                }
                Meaning::Bytes => {
                    has_own_form = false;
                    if loading && !value.is_whole() {
                        footnote = Some(words::READING.into());
                    }
                }
                Meaning::Invalid(reason) => {
                    has_own_form = false;
                    fields.push((words::FIELD_DATA, reason.into()));
                    if loading && !value.is_whole() {
                        footnote = Some(words::READING.into());
                    }
                }
            }
        }

        let notice = decode_notice
            .map(|msg| (msg, true))
            .or_else(|| deceiving.then(|| (words::DECEIVING_NOTICE.into(), true)));

        Self {
            title: name_text,
            notice,
            fields,
            resources: decoded_resources,
            raw_bytes,
            has_own_form,
            footnote,
            text_only_footnote,
        }
    }

    /// Details for the selected key when no value is selected.
    pub fn for_key(path: &KeyPath, info: Option<&Result<KeyInfo, SourceError>>) -> Self {
        let full_path: SharedString = words::visible_path(path).into();
        let mut deceiving = path.names.iter().any(|part| is_deceiving(part.units()));
        let mut fields = vec![(words::FIELD_KEY, full_path)];
        let mut notice = None;
        let mut footnote = None;

        match info {
            None => footnote = Some(words::READING.into()),
            Some(Err(err)) => notice = Some((words::source_error(err).into(), true)),
            Some(Ok(info)) => {
                fields.push((words::FIELD_CONTAINS, words::counts(info.values, info.keys).into()));
                if let Some(local) = words::local_file_time(info.written) {
                    fields.push((words::FIELD_WRITTEN, local.to_string().into()));
                }
                if !info.class.is_empty() {
                    deceiving |= is_deceiving(info.class.units());
                    fields.push((words::FIELD_CLASS, visible(info.class.units()).into()));
                }
                if let Some(link) = &info.link {
                    deceiving |= is_deceiving(link.units());
                    fields.push((words::FIELD_LINK, visible(link.units()).into()));
                }
                if path.root == Root::ClassesRoot && !info.places.is_empty() {
                    let places = info.places.iter().map(words::visible_path).collect::<Vec<_>>().join("\n");
                    fields.push((words::FIELD_WRITTEN_IN, places.into()));
                }
            }
        }

        if notice.is_none() && deceiving {
            notice = Some((words::DECEIVING_NOTICE.into(), true));
        }

        Self {
            title: words::line_name(path).into(),
            notice,
            fields,
            resources: None,
            raw_bytes: None,
            has_own_form: false,
            footnote,
            text_only_footnote: false,
        }
    }

    /// Whether the virtualized binary viewer is active given the user's `as_bytes` preference.
    pub fn shows_bytes(&self, as_bytes: bool) -> bool {
        self.raw_bytes.is_some() && (!self.has_own_form || as_bytes)
    }
}

/// Checks the whole UTF-16 text once for control, invisible, direction, or invalid code units, ignoring
/// normal line breaks (`\r\n` and `\n`).
fn has_deceiving_multiline(units: &[u16]) -> bool {
    let mut start = 0;
    let mut ix = 0;
    while ix < units.len() {
        if units[ix] == u16::from(b'\n') {
            let line_end = if ix > start && units[ix - 1] == u16::from(b'\r') { ix - 1 } else { ix };
            if is_deceiving(&units[start..line_end]) {
                return true;
            }
            start = ix + 1;
        }
        ix += 1;
    }
    is_deceiving(&units[start..])
}

/// Cuts UTF-16 text to at most `max_chars` characters before turning it into visible signs, preserving real
/// line breaks (`\r\n` and `\n`).
fn multiline_visible_limited(units: &[u16], max_chars: usize) -> (String, bool) {
    let mut out = String::with_capacity(units.len().min(max_chars));
    let mut remaining = max_chars;
    let truncated = append_multiline_limited(units, &mut out, &mut remaining);
    (out, truncated)
}

fn multi_item_visible_limited(items: &[Vec<u16>], max_chars: usize) -> (String, bool) {
    let mut out = String::new();
    let mut remaining = max_chars;
    for (ix, item) in items.iter().enumerate() {
        if ix > 0 {
            if remaining == 0 {
                return (out, true);
            }
            out.push('\n');
            remaining -= 1;
        }
        if append_multiline_limited(item, &mut out, &mut remaining) {
            return (out, true);
        }
    }
    (out, false)
}

fn append_multiline_limited(units: &[u16], out: &mut String, remaining: &mut usize) -> bool {
    let mut start = 0;
    let mut ix = 0;
    while ix < units.len() {
        if units[ix] == u16::from(b'\n') {
            let line_end = if ix > start && units[ix - 1] == u16::from(b'\r') { ix - 1 } else { ix };
            if append_visible_limited(&units[start..line_end], out, remaining) {
                return true;
            }
            if *remaining == 0 {
                return true;
            }
            out.push('\n');
            *remaining -= 1;
            start = ix + 1;
        }
        ix += 1;
    }
    append_visible_limited(&units[start..], out, remaining)
}

/// Appends at most `*remaining` decoded UTF-16 characters (or unpaired surrogates) of one line via `visible`.
/// Returns `true` if any unit remained after the limit was reached.
fn append_visible_limited(slice: &[u16], out: &mut String, remaining: &mut usize) -> bool {
    let mut taken_units = 0;
    let mut taken_chars = 0;
    let mut truncated = false;
    while taken_units < slice.len() {
        if taken_chars == *remaining {
            truncated = true;
            break;
        }
        let unit = slice[taken_units];
        let step = if (0xD800..=0xDBFF).contains(&unit)
            && slice.get(taken_units + 1).is_some_and(|&low| (0xDC00..=0xDFFF).contains(&low))
        {
            2
        } else {
            1
        };
        taken_units += step;
        taken_chars += 1;
    }
    if taken_units > 0 {
        out.push_str(&visible(&slice[..taken_units]));
        *remaining -= taken_chars;
    }
    truncated
}

fn render_mode_toggle(as_bytes: bool, is_table: bool, on_mode: ModeHandler, cx: &App) -> AnyElement {
    let to_text = on_mode.clone();
    let to_bytes = on_mode;
    let formatted_label = if is_table { words::VIEW_AS_TABLE } else { words::VIEW_AS_TEXT };
    let text_btn = Button::new("reg-det-as-text")
        .debug_selector(|| "reg-det-as-text".into())
        .label(formatted_label)
        .selected(!as_bytes)
        .toggled(!as_bytes)
        .on_click(move |_, window, cx| to_text(false, window, cx));
    let bytes_btn = Button::new("reg-det-as-bytes")
        .debug_selector(|| "reg-det-as-bytes".into())
        .label(words::VIEW_AS_BYTES)
        .selected(as_bytes)
        .toggled(as_bytes)
        .on_click(move |_, window, cx| to_bytes(true, window, cx));
    ButtonGroup::new("reg-det-mode")
        .xsmall()
        .outline()
        .child(if !as_bytes { look::evident(text_btn, cx) } else { text_btn })
        .child(if as_bytes { look::evident(bytes_btn, cx) } else { bytes_btn })
        .into_any_element()
}

/// Draws the details pane. When `reading_key` is `Some`, a new key is loading and the previous content is
/// shown faint below its own heading, never under the new key's name.
pub fn render(
    model: Option<&DetailsModel>,
    reading_key: Option<String>,
    view: BytesView<'_>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let stale = reading_key.is_some();
    let showing_bytes = model.is_some_and(|m| m.shows_bytes(view.as_bytes));

    let body = model.map(|model| {
        let mode_toggle = (model.has_own_form && model.raw_bytes.is_some())
            .then(|| render_mode_toggle(view.as_bytes, model.resources.is_some(), view.on_mode.clone(), cx));
        let width_bar =
            showing_bytes.then(|| bytes::render_width_selector(view.width, view.on_width.clone(), cx));
        let header_controls = (mode_toggle.is_some() || width_bar.is_some())
            .then(|| h_flex().gap_3().items_center().flex_wrap().children(mode_toggle).children(width_bar));

        // In bytes view for a kind that has its own form, show only Kind and Size above the byte rows.
        let shown_fields = if showing_bytes && model.has_own_form {
            &model.fields[..model.fields.len().min(2)]
        } else {
            &model.fields[..]
        };

        let font = view.font;
        let fields = shown_fields.iter().enumerate().map(|(ix, (name, value))| {
            let is_data_field = matches!(*name, words::FIELD_DATA | words::FIELD_DECIMAL | words::FIELD_HEX);
            let mut value_label = Label::new(value.clone())
                .id(SharedString::from(format!("reg-det-val-{ix}")))
                .selectable(true);
            if is_data_field {
                if let Some(family) = &font.family {
                    value_label = value_label.font_family(family.clone());
                }
                value_label = match font.size {
                    Some(size) => {
                        value_label.text_size(px(f32::from(size))).line_height(font.label_line_height())
                    }
                    None => value_label.text_sm(),
                };
            } else {
                value_label = value_label.text_sm();
            }
            v_flex()
                .gap_0p5()
                .child(
                    Label::new(*name)
                        .id(SharedString::from(format!("reg-det-name-{ix}")))
                        .text_xs()
                        .text_color(muted),
                )
                .child(value_label)
        });

        let notice =
            model.notice.as_ref().map(|(msg, warns)| look::notice("reg-det-notice", msg.clone(), *warns, cx));

        let resources_view = (!showing_bytes)
            .then(|| model.resources.as_ref().map(|res| resources::render(res, font, cx)))
            .flatten();

        let bytes_rows = showing_bytes
            .then(|| {
                model
                    .raw_bytes
                    .clone()
                    .map(|data| bytes::render_rows(data, view.width, view.scroll, font, cx))
            })
            .flatten();

        let show_footnote = !(showing_bytes && model.text_only_footnote);
        let footnote = show_footnote.then(|| {
            model.footnote.as_ref().map(|note| {
                Label::new(note.clone()).id("reg-det-footnote").selectable(true).text_xs().text_color(muted)
            })
        });
        let footnote = footnote.flatten();

        let header = h_flex()
            .w_full()
            .gap_3()
            .items_center()
            .justify_between()
            .flex_wrap()
            .child(
                Label::new(model.title.clone())
                    .id("reg-det-title")
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .children(header_controls);

        v_flex()
            .w_full()
            .gap_2()
            .when(showing_bytes, |this| this.flex_1().min_h_0())
            .when(stale, |this| this.opacity(0.6))
            .child(header)
            .children(notice)
            .children(fields)
            .children(resources_view)
            .children(bytes_rows)
            .children(footnote)
    });

    let reading_banner = reading_key
        .map(|heading| Label::new(heading).id("reg-det-reading").text_xs().text_color(muted).pb_1());

    v_flex()
        .id("reg-details")
        .role(Role::Region)
        .aria_label(words::DETAILS)
        .size_full()
        .px_4()
        .py_3()
        .gap_2()
        .bg(theme.background)
        .when(!showing_bytes, |this| this.overflow_y_scroll())
        .when(showing_bytes, |this| this.overflow_hidden())
        .children(reading_banner)
        .children(body)
}
