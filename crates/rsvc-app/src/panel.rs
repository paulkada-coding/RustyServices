//! What the side panel says about an entry, in boxes: a title for each subject, the name of a thing on the left and its
//! value on the right.

use crate::{look, text};
use gpui_kit::component::{ActiveTheme as _, h_flex, label::Label, v_flex};
use gpui_kit::*;
use rsvc_core::row::EntryKind;

/// Name and value of a field.
pub type Field = (&'static str, String);

/// A longer value goes under its name, where it has the whole width.
const SHORT: usize = 24;

/// The fields of each box, in the order of the boxes. The first one of a kind says how it is now.
fn subjects(kind: EntryKind) -> &'static [(&'static str, &'static [&'static str])] {
    match kind {
        EntryKind::Service => &[
            (
                text::BOX_STATUS,
                &[
                    text::FIELD_FAILURE,
                    text::FIELD_STARTS,
                    text::FIELD_PID,
                    text::FIELD_MEMORY,
                    text::FIELD_CPU,
                    text::FIELD_SHARED,
                    text::FIELD_TRIGGERS,
                    text::FIELD_RECOVERY,
                ],
            ),
            (text::BOX_DEPENDENCIES, &[text::FIELD_NEEDS, text::FIELD_USED_BY]),
            (
                text::BOX_PROGRAM,
                &[
                    text::FIELD_MADE_BY,
                    text::FIELD_ACCOUNT,
                    text::FIELD_COMMAND,
                    text::FIELD_FILE,
                    text::FIELD_SERVICE_NAME,
                ],
            ),
        ],
        EntryKind::Task => &[
            (
                text::BOX_SCHEDULE,
                &[text::FIELD_STARTS, text::FIELD_NEXT_RUN, text::FIELD_LAST_RUN, text::FIELD_LAST_RESULT],
            ),
            (text::BOX_ACTION, &[text::FIELD_DOES, text::FIELD_ACCOUNT]),
            (
                text::BOX_ABOUT,
                &[
                    text::FIELD_PATH,
                    text::FIELD_MADE_BY,
                    text::FIELD_FILE,
                    text::FIELD_AUTHOR,
                    text::FIELD_HIDDEN,
                ],
            ),
        ],
        EntryKind::Startup => &[
            (text::BOX_STARTUP, &[text::FIELD_STARTS, text::FIELD_OFF_SINCE, text::FIELD_STATE]),
            (
                text::BOX_PROGRAM,
                &[
                    text::FIELD_COMMAND,
                    text::FIELD_MADE_BY,
                    text::FIELD_FILE,
                    text::FIELD_WRITTEN_IN,
                    text::FIELD_NAME_IN_WINDOWS,
                ],
            ),
        ],
    }
}

/// The boxes, each with its title. What has no box of its own is in a last one: nothing is left out.
pub fn boxes(kind: EntryKind, mut fields: Vec<Field>) -> Vec<(&'static str, Vec<Field>)> {
    let mut boxes: Vec<(&'static str, Vec<Field>)> = subjects(kind)
        .iter()
        .map(|(title, names)| {
            let found = names.iter().filter_map(|name| {
                let at = fields.iter().position(|(field, _)| field == name)?;
                Some(fields.remove(at))
            });
            (*title, found.collect())
        })
        .collect();
    boxes.push((text::BOX_OTHER, fields));
    boxes.retain(|(_, fields)| !fields.is_empty());
    boxes
}

fn frame(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex().border_1().border_color(theme.border).rounded(theme.radius)
}

fn line((name, value): Field, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    // Labels made in a loop need an id each, or a screen reader finds only the first one.
    let caption =
        Label::new(name).id(SharedString::from(format!("{name} (name)"))).text_xs().text_color(muted);
    let is_long = value.contains('\n') || name.len() + value.len() > SHORT + 10 || value.len() > SHORT;
    let value = Label::new(value).id(name).selectable(true).text_sm();
    let line = div().w_full().px_2().py_1p5();
    if is_long {
        line.child(v_flex().child(caption).child(value))
    } else {
        line.child(h_flex().w_full().justify_between().gap_2().child(caption).child(value))
    }
}

/// A title and its lines in a box.
pub fn titled(title: &'static str, fields: Vec<Field>, cx: &App) -> Div {
    let border = cx.theme().border;
    let lines = fields.into_iter().enumerate().map(|(ix, field)| {
        let line = line(field, cx);
        if ix == 0 { line } else { line.border_t_1().border_color(border) }
    });
    v_flex().w_full().child(look::caption(title, cx).px_0().pt_0()).child(frame(cx).children(lines))
}

/// A box around what draws its own title.
pub fn framed(content: AnyElement, cx: &App) -> Div {
    frame(cx).w_full().p_2().child(content)
}

/// The kind of an entry and, evident, its state: a symbol and a word, never a colour alone. `summary` is
/// "Service, running".
pub fn badge(summary: String, cx: &App) -> Div {
    let theme = cx.theme();
    let (kind, state) = summary.split_once(", ").unwrap_or((&summary, ""));
    let (symbol, color) = match state {
        "running" | "on" => ("●", theme.success),
        "failed" => ("✕", theme.danger),
        _ => ("○", theme.foreground),
    };
    let mut letters = state.chars();
    let word = letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>());
    let badge = word.map(|word| {
        let chip = div().px_2().rounded(theme.radius).bg(theme.sidebar_accent).text_color(color);
        chip.child(Label::new(format!("{symbol} {word}")).id("state").text_xs().text_color(color))
    });
    let kind = Label::new(kind.to_string()).id("kind").text_sm().text_color(theme.muted_foreground);
    h_flex().gap_2().children(badge).child(kind)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{EntryKind, boxes, text};

    #[test]
    fn every_field_has_a_place() {
        let fields = |names: &[&'static str]| names.iter().map(|name| (*name, "x".to_string())).collect();
        let shown = boxes(EntryKind::Task, fields(&[text::FIELD_PATH, text::FIELD_STARTS, "New field"]));
        let titles: Vec<_> = shown.iter().map(|(title, _)| *title).collect();
        assert_eq!(titles, [text::BOX_SCHEDULE, text::BOX_ABOUT, text::BOX_OTHER]);
        assert_eq!(shown.iter().map(|(_, fields)| fields.len()).sum::<usize>(), 3);
    }
}
