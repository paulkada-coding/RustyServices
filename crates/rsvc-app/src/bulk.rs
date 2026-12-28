//! The same change for several tasks at once.
//!
//! Every layer below, down to the program with administrator rights and the history, deals with one entry at a time. So
//! this is a queue of ordinary changes, made one after the other: each has its own line in the history, and its own undo.

use super::MainWindow;
use crate::{icons, look, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    label::Label,
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    change::{self, Change},
    history::Outcome,
    model::Snapshot,
    row::{EntryId, EntryKind},
};
use rsvc_engine::{ChangeRequest, Request};
use std::collections::VecDeque;

const CHANGES: [Change; 5] =
    [Change::RunTask, Change::StopTask, Change::EnableTask, Change::DisableTask, Change::DeleteTask];

/// The changes still to make.
#[derive(Default)]
pub struct Queue {
    left: VecDeque<(EntryId, Change)>,
    total: usize,
    done: usize,
    /// The number that the change just asked for will have in the history.
    waiting: Option<u64>,
}

impl Queue {
    fn is_busy(&self) -> bool {
        self.waiting.is_some() || !self.left.is_empty()
    }

    /// What the status bar says while it goes on.
    pub fn status(&self) -> Option<String> {
        self.is_busy().then(|| text::bulk_progress(self.done + 1, self.total))
    }
}

/// Those for which the change is possible now.
fn eligible(snapshot: &Snapshot, entries: &[EntryId], change: &Change) -> Vec<EntryId> {
    let is_possible = |entry: &&EntryId| change::offers(snapshot, entry).possible.contains(change);
    entries.iter().filter(is_possible).cloned().collect()
}

fn name(entry: &EntryId) -> String {
    match entry {
        EntryId::Task(path) => path.name().into(),
        _ => String::new(),
    }
}

impl MainWindow {
    /// The selected tasks, if they are more than one.
    pub(super) fn selected_tasks(&self, cx: &App) -> Vec<EntryId> {
        if self.kind(cx) != EntryKind::Task {
            return Vec::new();
        }
        let table = self.table.read(cx);
        let rows = table.selected_rows(cx).into_iter();
        let entries: Vec<_> = rows.filter_map(|line| Some(table.delegate().row(line)?.id.clone())).collect();
        if entries.len() > 1 { entries } else { Vec::new() }
    }

    /// Asks for the next change, once the one before has ended. It stops at the first that does not go through: whoever
    /// said no to Windows must not be asked again for each of the others.
    pub(super) fn continue_bulk(&mut self, cx: &mut Context<Self>) {
        let changes = &self.snapshot.changes;
        if let Some(waiting) = self.bulk.waiting {
            let record = changes.history.records.iter().find(|record| record.id >= waiting);
            let ended =
                record.filter(|record| record.outcome != Outcome::Pending && changes.running.is_none());
            match ended {
                Some(record) if record.outcome == Outcome::Done => {
                    self.bulk.done += 1;
                    self.bulk.waiting = None;
                }
                None if changes.not_started.is_none() => return,
                _ => return self.stop_bulk(cx),
            }
        }
        if changes.running.is_some() {
            return;
        }
        let Some((entry, change)) = self.bulk.left.pop_front() else { return };
        // As the PC is now: a task can be gone in the meantime.
        let Ok(plan) = change::plan(&self.snapshot, &entry, &[change]) else { return self.stop_bulk(cx) };
        self.bulk.waiting = Some(self.snapshot.changes.history.next_id());
        (self.send)(Request::Change(ChangeRequest {
            name: plan.name,
            commands: plan.commands,
            undoes: None,
        }));
        cx.notify();
    }

    fn stop_bulk(&mut self, cx: &mut Context<Self>) {
        self.notice = Some(text::bulk_stopped(self.bulk.done, self.bulk.total));
        self.bulk = Queue::default();
        cx.notify();
    }

    fn start_bulk(&mut self, entries: &[EntryId], change: &Change, cx: &mut Context<Self>) {
        if !self.can_change || self.bulk.is_busy() || self.snapshot.changes.running.is_some() {
            return;
        }
        let left: VecDeque<_> = eligible(&self.snapshot, entries, change)
            .into_iter()
            .map(|entry| (entry, change.clone()))
            .collect();
        self.bulk = Queue { total: left.len(), left, done: 0, waiting: None };
        self.notice = None;
        self.continue_bulk(cx);
        cx.notify();
    }

    /// In place of the details.
    pub(super) fn render_bulk(
        &self,
        entries: Vec<EntryId>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_busy = self.bulk.is_busy() || self.snapshot.changes.running.is_some();
        let buttons = CHANGES.map(|change| {
            let count = eligible(&self.snapshot, &entries, &change).len();
            let label = text::bulk_button(&change, count);
            let id = text::bulk_verb(&change);
            let entries = entries.clone();
            Button::new(id)
                .debug_selector(move || format!("bulk-{id}"))
                .outline()
                .small()
                .icon(Icon::new(icons::change(&change)))
                .label(label)
                .disabled(count == 0 || is_busy)
                .on_click(cx.listener(move |_, _, window, cx| {
                    let view = cx.weak_entity();
                    let (entries, change) = (entries.clone(), change.clone());
                    // The dialog reads this window, which is busy until the end of the click.
                    window.defer(cx, move |window, cx| confirm(view, entries, change, window, cx));
                }))
        });
        let names = entries.iter().enumerate().map(|(ix, entry)| {
            // Labels made in a loop need an id each, or a screen reader finds only the first one.
            Label::new(name(entry)).id(("selected", ix)).text_sm()
        });
        let close = Button::new("close-bulk")
            .ghost()
            .small()
            .icon(IconName::Close)
            .tooltip(text::CLEAR_SELECTION)
            .on_click(cx.listener(|this, _, _, cx| {
                this.table.update(cx, |table, cx| table.clear_selection(cx));
                this.selected = None;
                this.details_changed(cx);
            }));
        let title = Label::new(text::bulk_selected(entries.len())).id("bulk-title");
        v_flex()
            .w(px(300.))
            .h_full()
            .flex_none()
            .bg(cx.theme().background)
            .border_l_1()
            .border_color(cx.theme().border)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .child(title.text_base().font_weight(FontWeight::SEMIBOLD))
                    .child(close),
            )
            .child(h_flex().flex_wrap().gap_2().children(buttons))
            .child(
                v_flex().id("selected-names").flex_1().min_h_0().overflow_y_scroll().gap_1().children(names),
            )
    }
}

/// Lists all that would happen. Only the button makes it: not `Enter`.
fn confirm(
    view: WeakEntity<MainWindow>,
    entries: Vec<EntryId>,
    change: Change,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let Some(main) = view.upgrade() else { return dialog };
        let main = main.read(cx);
        let chosen = eligible(&main.snapshot, &entries, &change);
        let muted = cx.theme().muted_foreground;
        let lines = chosen.iter().enumerate().map(|(ix, entry)| {
            let plan = change::plan(&main.snapshot, entry, std::slice::from_ref(&change));
            let warnings = plan.map(|plan| plan.warnings).unwrap_or_default();
            let warnings = warnings.into_iter().enumerate().map(|(line, warning)| {
                Label::new(warning)
                    .id(SharedString::from(format!("bulk-warning {ix} {line}")))
                    .text_xs()
                    .text_color(cx.theme().warning)
            });
            v_flex().child(Label::new(name(entry)).id(("bulk-line", ix))).children(warnings)
        });
        let skipped = entries.len() - chosen.len();
        let skipped = (skipped > 0)
            .then(|| Label::new(text::bulk_skipped(skipped)).id("bulk-skipped").text_color(muted));
        let note = if main.can_change { text::BULK_ONE_BY_ONE } else { text::ONLY_PREVIEW };
        let content = v_flex()
            .gap_3()
            .text_sm()
            .child(v_flex().id("bulk-lines").max_h(px(300.)).overflow_y_scroll().gap_2().children(lines))
            .children(skipped)
            .child(look::notice("bulk-note", note, false, cx));
        let label = text::bulk_confirm(&change, chosen.len());
        let is_possible = main.can_change && !chosen.is_empty() && main.snapshot.changes.running.is_none();
        let on_confirm = {
            let (view, entries, change) = (view.clone(), entries.clone(), change.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| this.start_bulk(&entries, &change, cx)).ok();
                window.close_dialog(cx);
            }
        };
        let footer = DialogFooter::new()
            .child(
                Button::new("cancel")
                    .outline()
                    .label(text::CLOSE)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                div().debug_selector(|| "bulk-confirm".into()).child(
                    look::evident(Button::new("confirm"), cx)
                        .label(label.clone())
                        .disabled(!is_possible)
                        .on_click(on_confirm),
                ),
            );
        dialog
            .title(format!("{label}?"))
            .w(px(500.))
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            .on_ok(|_, _, _| false)
            .child(look::dialog_body(content, window))
            .footer(footer)
    });
}
