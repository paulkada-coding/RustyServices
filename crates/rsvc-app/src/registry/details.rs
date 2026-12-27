//! The details pane under the values table: complete data of the selected value, or metadata of the
//! selected key when no value is selected.

use crate::{look, registry::words};
use gpui_kit::component::{ActiveTheme as _, label::Label, v_flex};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    registry::{
        KeyInfo, MOST_DATA,
        path::{KeyPath, Root},
        shown::{is_deceiving, visible},
        value::{Kind, Meaning, ValueSeen, meaning},
    },
    source::SourceError,
};

/// Maximum characters shown in details for a text value.
pub const MAX_TEXT_CHARS: usize = 10_000;
/// Maximum bytes shown in a hexadecimal dump in details.
pub const MAX_DUMP_BYTES: usize = 4_096;

/// Prepared fields for the details pane, cached across frames and cheap to clone into GPUI labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailsModel {
    /// Short heading at the top of the pane.
    pub title: SharedString,
    /// Optional warning/info notice shown above the data (e.g. invisible characters or error).
    pub notice: Option<(SharedString, bool)>,
    /// Regular selectable label-value pairs.
    pub fields: Vec<(&'static str, SharedString)>,
    /// Optional monospace block (hexadecimal byte dump).
    pub dump: Option<SharedString>,
    /// Extra note below the data (truncation, loading, or value over the 1 MB limit).
    pub footnote: Option<SharedString>,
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
            dump: None,
            footnote: None,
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
        let mut dump = None;
        let mut footnote = None;

        if let Some(err) = error {
            return Self {
                title: name_text,
                notice: Some((words::source_error(err).into(), true)),
                fields,
                dump: None,
                footnote: None,
            };
        }

        if value.size > MOST_DATA && value.data.is_empty() {
            footnote = Some(words::VALUE_OVER_LIMIT.into());
        } else {
            match meaning(value.kind, &value.data, value.size) {
                Meaning::Text(units) => {
                    deceiving |= has_deceiving_multiline(&units);
                    let (shown, cut) = multiline_visible_limited(&units, MAX_TEXT_CHARS);
                    fields.push((words::FIELD_DATA, shown.into()));
                    if cut {
                        footnote = Some(words::TEXT_TRUNCATED.into());
                    } else if loading && !value.is_whole() {
                        footnote = Some(words::READING.into());
                    }
                }
                Meaning::Texts(items) => {
                    deceiving |= items.iter().any(|item| has_deceiving_multiline(item));
                    let (shown, cut) = multi_item_visible_limited(&items, MAX_TEXT_CHARS);
                    fields.push((words::FIELD_DATA, shown.into()));
                    if cut {
                        footnote = Some(words::TEXT_TRUNCATED.into());
                    } else if loading && !value.is_whole() {
                        footnote = Some(words::READING.into());
                    }
                }
                Meaning::Number32(number) => {
                    fields.push((words::FIELD_DECIMAL, number.to_string().into()));
                    fields.push((words::FIELD_HEX, format!("0x{number:08x}").into()));
                }
                Meaning::Number64(number) => {
                    fields.push((words::FIELD_DECIMAL, number.to_string().into()));
                    fields.push((words::FIELD_HEX, format!("0x{number:016x}").into()));
                }
                Meaning::Bytes => {
                    let shown = value.data.len().min(MAX_DUMP_BYTES);
                    if shown > 0 {
                        dump = Some(hex_dump(&value.data[..shown]).into());
                    }
                    if loading && !value.is_whole() && shown < MAX_DUMP_BYTES {
                        footnote = Some(words::READING.into());
                    } else if value.size > shown {
                        footnote = Some(words::bytes_not_shown(shown, value.size).into());
                    }
                }
                Meaning::Invalid(reason) => {
                    fields.push((words::FIELD_DATA, reason.into()));
                    let shown = value.data.len().min(MAX_DUMP_BYTES);
                    if shown > 0 {
                        dump = Some(hex_dump(&value.data[..shown]).into());
                    }
                    if loading && !value.is_whole() && shown < MAX_DUMP_BYTES {
                        footnote = Some(words::READING.into());
                    } else if value.size > shown {
                        footnote = Some(words::bytes_not_shown(shown, value.size).into());
                    }
                }
            }
        }

        let notice = deceiving.then(|| (words::DECEIVING_NOTICE.into(), true));
        Self { title: name_text, notice, fields, dump, footnote }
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

        Self { title: words::line_name(path).into(), notice, fields, dump: None, footnote }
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

/// Formats bytes as 16-byte rows with hexadecimal offset, hex bytes, and printable ASCII characters.
pub fn hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (rows, tail) = bytes.as_chunks::<16>();
    for (row_ix, row) in rows.iter().enumerate() {
        if row_ix > 0 {
            out.push('\n');
        }
        write_dump_row(&mut out, row_ix * 16, row);
    }
    if !tail.is_empty() {
        if !rows.is_empty() {
            out.push('\n');
        }
        write_dump_row(&mut out, rows.len() * 16, tail);
    }
    out
}

fn write_dump_row(out: &mut String, offset: usize, bytes: &[u8]) {
    use std::fmt::Write as _;

    let _ = write!(out, "{offset:04x}  ");
    for ix in 0..16 {
        if ix == 8 {
            out.push(' ');
        }
        if let Some(&byte) = bytes.get(ix) {
            let _ = write!(out, "{byte:02x} ");
        } else {
            out.push_str("   ");
        }
    }
    out.push(' ');
    for &byte in bytes {
        let ch = if (0x20..=0x7E).contains(&byte) { char::from(byte) } else { '.' };
        out.push(ch);
    }
}

/// Draws the details pane. When `reading_key` is `Some`, a new key is loading and the previous content is
/// shown faint below its own heading, never under the new key's name.
pub fn render(
    model: Option<&DetailsModel>,
    reading_key: Option<String>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mono = theme.mono_font_family.clone();
    let stale = reading_key.is_some();

    let body = model.map(|model| {
        let fields = model.fields.iter().enumerate().map(|(ix, (name, value))| {
            v_flex()
                .gap_0p5()
                .child(
                    Label::new(*name)
                        .id(SharedString::from(format!("reg-det-name-{ix}")))
                        .text_xs()
                        .text_color(muted),
                )
                .child(
                    Label::new(value.clone())
                        .id(SharedString::from(format!("reg-det-val-{ix}")))
                        .selectable(true)
                        .text_sm(),
                )
        });
        let dump = model.dump.as_ref().map(|text| {
            div().p_2().rounded(theme.radius).bg(theme.muted).child(
                Label::new(text.clone())
                    .id("reg-det-dump")
                    .selectable(true)
                    .font_family(mono.clone())
                    .text_xs(),
            )
        });
        let notice =
            model.notice.as_ref().map(|(msg, warns)| look::notice("reg-det-notice", msg.clone(), *warns, cx));
        let footnote = model.footnote.as_ref().map(|note| {
            Label::new(note.clone()).id("reg-det-footnote").selectable(true).text_xs().text_color(muted)
        });
        v_flex()
            .gap_2()
            .when(stale, |this| this.opacity(0.6))
            .child(
                Label::new(model.title.clone())
                    .id("reg-det-title")
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .children(notice)
            .children(fields)
            .children(dump)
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
        .overflow_y_scroll()
        .children(reading_banner)
        .children(body)
}
