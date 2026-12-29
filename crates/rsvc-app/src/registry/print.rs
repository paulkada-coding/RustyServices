//! Print preview dialog, progress state, and unread-items report dialog for the Registry tab.

use crate::{
    look,
    registry::{find::alloc_id, words},
};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _, button::Button, dialog::DialogFooter, label::Label, v_flex,
};
use gpui_kit::*;
use rsvc_core::registry::{path::KeyPath, print::Printed};
use rsvc_engine::registry_long::Job;
use std::rc::Rc;

/// Invoked when the user confirms the print preview dialog.
pub type ConfirmPrint = Rc<dyn Fn(Vec<KeyPath>, &mut Window, &mut App)>;

/// A print job currently running (or waiting on the Windows printer dialog).
#[derive(Clone, Debug)]
pub struct RunningPrint {
    pub id: u64,
    /// `false` while the Windows printer dialog is open.
    pub started: bool,
    pub keys: usize,
    pub pages: usize,
}

/// Final outcome of the most recent print job.
#[derive(Clone, Debug)]
pub enum PrintOutcome {
    Done(Printed),
    Stopped,
    Failed(String),
}

/// Tracks the running print job (if any) and the most recent completed/stopped/failed print.
#[derive(Default)]
pub struct PrintState {
    pub running: Option<RunningPrint>,
    pub outcome: Option<PrintOutcome>,
}

impl PrintState {
    /// Starts tracking a new print job and builds the corresponding `Job::Print`.
    pub fn start(&mut self, from: Vec<KeyPath>, owner: Option<isize>, next_id: &mut u64) -> Job {
        let id = alloc_id(next_id);
        self.running = Some(RunningPrint { id, started: false, keys: 0, pages: 0 });
        self.outcome = None;
        Job::Print { id, from, owner }
    }

    /// Stops the running print job, if any, and returns `Job::Stop(id)`.
    pub fn stop(&mut self) -> Option<Job> {
        let run = self.running.take()?;
        self.outcome = Some(PrintOutcome::Stopped);
        Some(Job::Stop(run.id))
    }

    /// Records that the printer was chosen and printing started; ignores answers for old job IDs.
    pub fn on_started(&mut self, id: u64) -> bool {
        if let Some(run) = &mut self.running
            && run.id == id
        {
            run.started = true;
            return true;
        }
        false
    }

    /// Updates progress for the active print job; ignores answers for old job IDs.
    pub fn on_progress(&mut self, id: u64, keys: usize, pages: usize) -> bool {
        if let Some(run) = &mut self.running
            && run.id == id
        {
            run.started = true;
            run.keys = keys;
            run.pages = pages;
            return true;
        }
        false
    }

    /// Records completion of the active print job; ignores answers for old job IDs.
    pub fn on_done(&mut self, id: u64, result: Result<Option<Printed>, String>) -> bool {
        if self.running.as_ref().is_none_or(|run| run.id != id) {
            return false;
        }
        self.running = None;
        self.outcome = match result {
            Ok(Some(printed)) => Some(PrintOutcome::Done(printed)),
            // User cancelled the Windows printer dialog: clear status quietly.
            Ok(None) => None,
            Err(msg) if msg == words::PRINT_STOPPED => Some(PrintOutcome::Stopped),
            Err(msg) => Some(PrintOutcome::Failed(msg)),
        };
        true
    }

    /// Status bar text and trouble flag for the current or last print job.
    pub fn status(&self) -> Option<(String, bool)> {
        if let Some(run) = &self.running {
            let text = if run.started {
                words::print_running(run.keys, run.pages)
            } else {
                words::PRINT_CHOOSING.to_owned()
            };
            return Some((text, false));
        }
        match self.outcome.as_ref()? {
            PrintOutcome::Done(printed) => Some((words::print_done(printed), false)),
            PrintOutcome::Stopped => Some((words::PRINT_STOPPED.to_owned(), false)),
            PrintOutcome::Failed(msg) => Some((words::print_failed(msg), true)),
        }
    }

    /// Returns the last completed print report if it had unread keys, oversized values, or skipped links.
    pub fn report(&self) -> Option<&Printed> {
        match &self.outcome {
            Some(PrintOutcome::Done(printed))
                if printed.closed_count > 0 || printed.too_big > 0 || printed.links_count > 0 =>
            {
                Some(printed)
            }
            _ => None,
        }
    }
}

/// Opens the print preview dialog before opening Windows' printer picker on the long worker thread.
pub fn open_preview(keys: Vec<KeyPath>, on_confirm: ConfirmPrint, window: &mut Window, cx: &mut App) {
    let is_everything = keys.len() > 1;
    let title = if is_everything { words::PRINT_EVERYTHING_TITLE } else { words::PRINT_PREVIEW_TITLE };
    let key_label = if is_everything { words::EXPORT_FIELD_KEYS } else { words::EXPORT_FIELD_KEY };
    let key_text: SharedString = keys.iter().map(words::visible_path).collect::<Vec<_>>().join("\n").into();

    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let confirm_keys = keys.clone();
        let on_confirm = on_confirm.clone();
        let footer = DialogFooter::new()
            .child(
                Button::new("print-cancel")
                    .outline()
                    .label(words::EXPORT_CANCEL)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(div().debug_selector(|| "print-confirm".into()).child(
                look::evident(Button::new("print-confirm"), cx).label(words::PRINT_CHOOSE_PRINTER).on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        on_confirm(confirm_keys.clone(), window, cx);
                    },
                ),
            ));

        let everything_notice = is_everything.then(|| {
            div().debug_selector(|| "reg-print-everything-notice".into()).child(look::notice(
                "reg-print-everything-warning",
                words::PRINT_EVERYTHING_WARNING,
                true,
                cx,
            ))
        });

        let body = v_flex()
            .gap_3()
            .text_sm()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(Label::new(key_label).id("reg-print-key-label").text_xs().text_color(muted))
                    .child(Label::new(key_text.clone()).id("reg-print-key-val").selectable(true)),
            )
            .children(everything_notice)
            .child(look::notice("reg-print-closed-notice", words::PRINT_CLOSED_NOTICE, false, cx));

        dialog
            .title(title)
            .w(px(500.))
            .bg(cx.theme().popover)
            // Pressing Enter by mistake does not start printing: only clicking the button does.
            .on_ok(|_, _, _| false)
            .child(body)
            .footer(footer)
    });
}

/// Opens a dialog listing the keys that could not be read, oversized values, and skipped symbolic links
/// during a print job (up to 100 items each, then "and N more").
pub fn open_report(printed: Printed, window: &mut Window, cx: &mut App) {
    let closed_items: Vec<SharedString> =
        printed.closed.iter().map(|path| SharedString::from(words::visible_path(path))).collect();
    let too_big_items: Vec<SharedString> = printed
        .too_big_values
        .iter()
        .map(|(key, name)| {
            SharedString::from(format!("{}\\{}", words::visible_path(key), words::value_name(name)))
        })
        .collect();
    let link_items: Vec<SharedString> =
        printed.links.iter().map(|path| SharedString::from(words::visible_path(path))).collect();
    let closed_total = printed.closed_count;
    let too_big_total = printed.too_big;
    let links_total = printed.links_count;

    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let section = |sec_id: usize, heading: &'static str, items: &[SharedString], total: usize| {
            let more = (total > items.len()).then(|| words::export_more(items.len(), total));
            let rows = items.iter().enumerate().map(|(ix, item)| {
                Label::new(item.clone())
                    .id(("reg-print-rep-item", sec_id * 1_000 + ix))
                    .selectable(true)
                    .text_xs()
            });
            v_flex()
                .gap_1()
                .child(
                    Label::new(heading)
                        .id(("reg-print-rep-head", sec_id))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted),
                )
                .children(rows)
                .children(more.map(|text| {
                    Label::new(text).id(("reg-print-rep-more", sec_id)).text_xs().text_color(muted)
                }))
        };

        let mut body = v_flex().id("reg-print-report").max_h(px(360.)).overflow_y_scroll().gap_3();
        if closed_total > 0 {
            body = body.child(section(0, words::EXPORT_CLOSED_HEADING, &closed_items, closed_total));
        }
        if too_big_total > 0 {
            body = body.child(section(1, words::EXPORT_TOO_BIG_HEADING, &too_big_items, too_big_total));
        }
        if links_total > 0 {
            body = body.child(section(2, words::EXPORT_LINKS_HEADING, &link_items, links_total));
        }

        let footer = DialogFooter::new().child(
            Button::new("print-report-close")
                .outline()
                .label(words::EXPORT_REPORT_CLOSE)
                .on_click(|_, window, cx| window.close_dialog(cx)),
        );

        dialog.title(words::PRINT_REPORT_TITLE).w(px(560.)).bg(cx.theme().popover).child(body).footer(footer)
    });
}
