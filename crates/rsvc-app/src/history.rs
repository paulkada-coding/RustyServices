//! What was changed from this app: the list of all the changes, and the result of the last one.

use crate::{look, text, window::MainWindow};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonGroup},
    h_flex,
    label::Label,
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    change::{Command, is_undoable},
    history::{History, Outcome, Record},
    model::Changes,
    row::EntryKind,
    time::LocalTime,
};
use std::sync::Arc;

/// Older changes stay in the file.
const SHOWN: usize = 100;

pub fn can_undo(history: &History, record: &Record) -> bool {
    record.executed().iter().any(is_undoable) && !history.is_undone(record.id)
}

/// What Ctrl+Z undoes: the last change of the user that is still in place. An undo is not undone in turn, or the same
/// keys would go back and forth.
pub fn last_undoable(history: &History) -> Option<&Record> {
    history.records.iter().rev().find(|record| record.undoes.is_none() && can_undo(history, record))
}

/// "Stopped, with another service · Start type from Automatic to Manual"
fn what(record: &Record) -> String {
    let what: Vec<String> = record.commands.iter().map(Command::describe).collect();
    match record.undoes {
        Some(_) => format!("{} ({})", what.join(" · "), text::IS_UNDO),
        None => what.join(" · "),
    }
}

/// How it went, and whether it is something that went wrong.
fn how(history: &History, record: &Record) -> (String, bool) {
    let is_trouble = matches!(
        record.outcome,
        Outcome::Failed { .. } | Outcome::Refused(_) | Outcome::Unfinished | Outcome::Interrupted
    );
    let is_undone = history.is_undone(record.id);
    (if is_undone { text::UNDONE.into() } else { text::outcome(&record.outcome) }, is_trouble && !is_undone)
}

fn undo_button(id: impl Into<ElementId>, record: &Record, view: &WeakEntity<MainWindow>) -> Button {
    let (id_of_record, view) = (record.id, view.clone());
    Button::new(id)
        .outline()
        .small()
        .label(text::UNDO)
        .accessibility_label(text::undo(&record.name))
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| this.open_undo(id_of_record, window, cx)).ok();
        })
}

/// For a log that was cleared: what was in it.
fn open_copy_button(id: u64, name: &str, file: Arc<str>, view: &WeakEntity<MainWindow>) -> Button {
    let view = view.clone();
    Button::new(SharedString::from(format!("open copy {id}")))
        .debug_selector(move || format!("open-copy-{id}"))
        .outline()
        .small()
        .label(text::OPEN_COPY)
        .accessibility_label(format!("{}: {name}", text::OPEN_COPY))
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            view.update(cx, |this, cx| this.open_copy(&file, window, cx)).ok();
        })
}

/// Under the list: the change being made, or how the last one ended until the user closes this line.
pub fn render_last(changes: &Changes, closed: Option<u64>, cx: &mut Context<MainWindow>) -> Option<Div> {
    let history = &changes.history;
    let find = |id: Option<u64>| history.records.iter().rev().find(|record| Some(record.id) == id);
    let theme = cx.theme();
    let line = h_flex()
        .w_full()
        .flex_none()
        .px_4()
        .py_2()
        .gap_2()
        .bg(theme.background)
        .border_t_1()
        .border_color(theme.border)
        .text_sm();
    if let Some(record) = find(changes.running) {
        return Some(line.child(Label::new(text::changing(&record.name)).id("last change")));
    }
    let record = find(changes.last).filter(|record| closed != Some(record.id))?;
    let (outcome, is_trouble) = how(history, record);
    let id = record.id;
    let color = if is_trouble { cx.theme().danger } else { cx.theme().foreground };
    let undo = can_undo(history, record).then(|| undo_button("undo-last", record, &cx.weak_entity()));
    Some(
        line.children(is_trouble.then(|| Icon::new(IconName::TriangleAlert).small().text_color(color)))
            .child(
                // The path of a program can be very long: the list keeps its place.
                div().id("last-change").flex_1().min_w_0().max_h(px(64.)).overflow_y_scroll().child(
                    Label::new(format!("“{}”: {}. {outcome}", record.name, what(record)))
                        .id("last change")
                        .text_color(color),
                ),
            )
            .children(undo)
            .child(
                look::close_button("close-last", cx)
                    .tooltip(text::CLOSE)
                    .on_click(cx.listener(move |this, _, _, cx| this.close_last(id, cx))),
            ),
    )
}

/// Which changes the dialog shows. Kept while the app is open.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Filter {
    kind: Option<Kind>,
    /// How many days back, today included.
    days: Option<i64>,
}

/// What a change is about. A log is in no list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Entry(EntryKind),
    Log,
}

const KINDS: [(&str, Option<Kind>); 5] = [
    ("All", None),
    ("Services", Some(Kind::Entry(EntryKind::Service))),
    ("Tasks", Some(Kind::Entry(EntryKind::Task))),
    ("Startup apps", Some(Kind::Entry(EntryKind::Startup))),
    ("Event logs", Some(Kind::Log)),
];
const DAYS: [(&str, Option<i64>); 4] =
    [("Any time", None), ("Today", Some(1)), ("7 days", Some(7)), ("30 days", Some(30))];

fn kind_of(command: &Command) -> Kind {
    command.entry().kind().map_or(Kind::Log, Kind::Entry)
}

/// A number that grows by one each day.
fn day_number(time: LocalTime) -> i64 {
    let month = i64::from(time.month);
    let year = i64::from(time.year) - i64::from(month <= 2);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(time.day) - 1;
    year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + of_year
}

impl Filter {
    fn keeps(self, record: &Record, today: LocalTime) -> bool {
        self.kind.is_none_or(|kind| record.commands.iter().any(|command| kind_of(command) == kind))
            && self.days.is_none_or(|days| day_number(today) - day_number(record.time) < days)
    }
}

fn choices<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    all: [(&'static str, T); N],
    chosen: T,
    view: &WeakEntity<MainWindow>,
    set: fn(&mut Filter, T),
) -> ButtonGroup {
    let buttons = all.into_iter().enumerate().map(|(ix, (label, value))| {
        let view = view.clone();
        Button::new((id, ix))
            .debug_selector(move || format!("{id}-{ix}"))
            .label(label)
            .selected(value == chosen)
            .toggled(value == chosen)
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| {
                    set(&mut this.history_filter, value);
                    cx.notify();
                })
                .ok();
                window.refresh();
            })
    });
    ButtonGroup::new(id).outline().small().children(buttons.collect::<Vec<_>>())
}

pub fn open(view: WeakEntity<MainWindow>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let changes = view.upgrade().map(|view| view.read(cx).changes().clone()).unwrap_or_default();
        let filter = view.upgrade().map(|view| view.read(cx).history_filter).unwrap_or_default();
        let shown = look::dialog_body(content(&changes, filter, &view, cx), window, cx);
        dialog
            .title(look::dialog_title(text::HISTORY, cx))
            .close_button(false)
            .w(px(640.))
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            .child(shown)
    });
}

fn content(changes: &Changes, filter: Filter, view: &WeakEntity<MainWindow>, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let history = &changes.history;
    let problem = changes.problem.as_ref().map(text::history_problem);
    let mut notes: Vec<String> = Vec::new();
    // Without having read it, it is not possible to say that it is empty.
    if history.records.is_empty() && problem.is_none() {
        notes.push(text::NO_CHANGES.into());
    }
    let today = rsvc_platform::clock::now();
    let kept: Vec<&Record> =
        history.records.iter().rev().filter(|record| filter.keeps(record, today)).collect();
    if kept.is_empty() && !history.records.is_empty() {
        notes.push("No change matches these filters.".into());
    }
    if kept.len() > SHOWN {
        notes.push(text::older_changes(kept.len() - SHOWN));
    }
    if history.unreadable > 0 {
        notes.push(text::unreadable_changes(history.unreadable));
    }
    // The newest first, under the day of each.
    let mut day = None;
    let mut records = Vec::new();
    for record in kept.into_iter().take(SHOWN) {
        let time = record.time;
        let date = (time.year, time.month, time.day);
        if day.replace(date) != Some(date) {
            let (year, month, number) = date;
            let text = format!("{year:04}-{month:02}-{number:02}");
            records.push(div().pt_1().text_xs().text_color(muted).child(text).into_any_element());
        }
        records.push(entry(history, record, view, cx).into_any_element());
    }
    let notes =
        notes.into_iter().enumerate().map(|(ix, note)| Label::new(note).id(("note", ix)).text_color(muted));
    v_flex()
        .gap_2()
        .text_sm()
        .children(problem.map(|problem| look::notice("problem", problem, true, cx)))
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .justify_between()
                .child(choices("history-kind", KINDS, filter.kind, view, |filter, kind| filter.kind = kind))
                .child(choices("history-days", DAYS, filter.days, view, |filter, days| filter.days = days)),
        )
        .child(v_flex().id("changes").gap_2().max_h(px(460.)).overflow_y_scroll().children(records))
        .children(notes)
}

/// One change in its box: what it was on and when, what was asked, and how it went.
fn entry(history: &History, record: &Record, view: &WeakEntity<MainWindow>, cx: &App) -> Div {
    let theme = cx.theme();
    let id = record.id;
    let (outcome, is_trouble) = how(history, record);
    let (symbol, color) = if is_trouble {
        (IconName::TriangleAlert, theme.danger)
    } else if history.is_undone(id) || matches!(record.outcome, Outcome::NotDone) {
        (IconName::Minus, theme.muted_foreground)
    } else {
        (IconName::Check, theme.success)
    };
    // Labels made in a loop need an id each, or a screen reader finds only the first one.
    let label = |text: String, part: &str| Label::new(text).id(SharedString::from(format!("{part} {id}")));
    let time = format!("{:02}:{:02}", record.time.hour, record.time.minute);
    let undo = can_undo(history, record)
        .then(|| undo_button(SharedString::from(format!("undo {id}")), record, view));
    let copy = match &record.outcome {
        Outcome::Copied(copy) => Some(open_copy_button(id, &record.name, copy.file.clone(), view)),
        _ => None,
    };
    h_flex()
        .w_full()
        .flex_none()
        .p_3()
        .gap_3()
        .items_start()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .child(div().pt_0p5().flex_none().child(Icon::new(symbol).small().text_color(color)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().child(
                                label(record.name.to_string(), "name").font_weight(FontWeight::SEMIBOLD),
                            ),
                        )
                        .child(label(time, "time").text_xs().text_color(theme.muted_foreground)),
                )
                .child(label(what(record), "what").text_color(theme.muted_foreground))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(label(outcome, "outcome").text_xs().text_color(color)),
                        )
                        .children(copy)
                        .children(undo),
                ),
        )
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{Command, History, LocalTime, Outcome, Record, last_undoable};
    use rsvc_core::model::{ServiceName, StartType, TaskPath};

    #[test]
    fn what_ctrl_z_undoes() {
        let set = Command::SetStartType {
            name: ServiceName("A".into()),
            from: StartType::Automatic,
            to: StartType::Manual,
        };
        let run = Command::RunTask { path: TaskPath(r"\T".into()) };
        let time = LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 };
        let mut history = History::default();
        let mut add = |id, command: &Command, outcome, undoes| {
            let commands = vec![command.clone()];
            history.put(Record { id, time, name: "A".into(), commands, outcome, undoes });
            last_undoable(&history).map(|record| record.id)
        };
        assert_eq!(add(1, &set, Outcome::Done, None), Some(1));
        assert_eq!(add(2, &set, Outcome::NotDone, None), Some(1));
        assert_eq!(add(3, &run, Outcome::Done, None), Some(1), "a run cannot be undone");
        assert_eq!(add(4, &set, Outcome::Interrupted, None), Some(4), "it may have happened");
        assert_eq!(add(5, &set, Outcome::NotDone, Some(4)), Some(4), "the undo was not made");
        assert_eq!(add(6, &set, Outcome::Done, Some(4)), Some(1));
        assert_eq!(add(7, &set, Outcome::Done, Some(1)), None);
    }
}

#[cfg(test)]
mod filter_tests {
    use super::{Command, EntryKind, Filter, Kind, LocalTime, Outcome, Record, day_number};
    use rsvc_core::model::TaskPath;

    #[::core::prelude::v1::test]
    fn by_kind_and_by_day() {
        let at = |year, month, day| LocalTime { year, month, day, hour: 9, minute: 0 };
        assert_eq!(day_number(at(2027, 1, 1)) - day_number(at(2026, 12, 31)), 1);
        assert_eq!(day_number(at(2028, 3, 1)) - day_number(at(2028, 2, 28)), 2);
        let commands = vec![Command::RunTask { path: TaskPath(r"\T".into()) }];
        let record = Record {
            id: 1,
            time: at(2026, 12, 22),
            name: "T".into(),
            commands,
            outcome: Outcome::Done,
            undoes: None,
        };
        let today = at(2026, 12, 28);
        let keeps = |kind: Option<EntryKind>, days| {
            Filter { kind: kind.map(Kind::Entry), days }.keeps(&record, today)
        };
        assert!(keeps(None, None) && keeps(Some(EntryKind::Task), Some(7)));
        assert!(!keeps(Some(EntryKind::Service), None) && !keeps(None, Some(6)));
    }
}
