//! Export preview dialog, safe filename generation, progress state, and unread-items report dialog.

use crate::{
    look,
    registry::{find::alloc_id, words},
};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _, button::Button, dialog::DialogFooter, label::Label, v_flex,
};
use gpui_kit::*;
use rsvc_core::registry::{
    export::Exported,
    path::{KeyPath, Root},
};
use rsvc_engine::registry_long::{ExportFormat, Job};
use std::{path::PathBuf, rc::Rc};

/// All formats offered in the Export submenu.
pub const FORMATS: [ExportFormat; 3] = [ExportFormat::Reg5, ExportFormat::Reg4, ExportFormat::Text];

/// Starting roots exported by "Export everything…", matching Windows Registry Editor (`HKLM` + `HKU`).
pub fn everything_roots() -> Vec<KeyPath> {
    vec![KeyPath::root(Root::LocalMachine), KeyPath::root(Root::Users)]
}

/// Maximum stem length (in characters) for a proposed export file name.
const MAX_STEM_CHARS: usize = 120;

const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Invoked when the user confirms the export preview dialog and is ready to pick a file path.
pub type ConfirmExport = Rc<dyn Fn(Vec<KeyPath>, ExportFormat, &mut Window, &mut App)>;

/// An export job currently running on the long worker.
#[derive(Clone, Debug)]
pub struct RunningExport {
    pub id: u64,
    pub keys: usize,
}

/// Final outcome of the most recent export.
#[derive(Clone, Debug)]
pub enum ExportOutcome {
    Done(Exported),
    Stopped,
    Failed(String),
}

/// Tracks the running export (if any) and the most recent completed/stopped/failed export for the status bar.
#[derive(Default)]
pub struct ExportState {
    pub running: Option<RunningExport>,
    pub outcome: Option<ExportOutcome>,
}

impl ExportState {
    /// Starts tracking a new export and builds the corresponding `Job::Export`.
    pub fn start(
        &mut self,
        from: Vec<KeyPath>,
        format: ExportFormat,
        file: PathBuf,
        next_id: &mut u64,
    ) -> Job {
        let id = alloc_id(next_id);
        self.running = Some(RunningExport { id, keys: 0 });
        self.outcome = None;
        Job::Export { id, from, format, file }
    }

    /// Stops the running export, if any, and returns `Job::Stop(id)`.
    pub fn stop(&mut self) -> Option<Job> {
        let run = self.running.take()?;
        self.outcome = Some(ExportOutcome::Stopped);
        Some(Job::Stop(run.id))
    }

    /// Updates progress for the active export; ignores answers for old job IDs.
    pub fn on_progress(&mut self, id: u64, keys: usize) -> bool {
        if let Some(run) = &mut self.running
            && run.id == id
        {
            run.keys = keys;
            return true;
        }
        false
    }

    /// Records completion of the active export; ignores answers for old job IDs.
    pub fn on_done(&mut self, id: u64, result: Result<Exported, String>) -> bool {
        if self.running.as_ref().is_none_or(|run| run.id != id) {
            return false;
        }
        self.running = None;
        self.outcome = Some(match result {
            Ok(exported) => ExportOutcome::Done(exported),
            Err(msg) if msg == words::EXPORT_STOPPED => ExportOutcome::Stopped,
            Err(msg) => ExportOutcome::Failed(msg),
        });
        true
    }

    /// Status bar text and trouble flag for the current or last export.
    pub fn status(&self) -> Option<(String, bool)> {
        if let Some(run) = &self.running {
            return Some((words::export_running(run.keys), false));
        }
        match self.outcome.as_ref()? {
            ExportOutcome::Done(exported) => Some((words::export_done(exported), false)),
            ExportOutcome::Stopped => Some((words::EXPORT_STOPPED.to_owned(), false)),
            ExportOutcome::Failed(msg) => Some((words::export_failed(msg), true)),
        }
    }

    /// Returns the last completed export if it had unread keys, oversized values, or skipped links.
    pub fn report(&self) -> Option<&Exported> {
        match &self.outcome {
            Some(ExportOutcome::Done(exported))
                if exported.closed_count > 0 || exported.too_big > 0 || exported.links_count > 0 =>
            {
                Some(exported)
            }
            _ => None,
        }
    }
}

/// File extension for `format`.
pub fn extension(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Reg5 | ExportFormat::Reg4 => "reg",
        ExportFormat::Text => "txt",
    }
}

/// Builds a proposed Windows-safe file name from the starting key(s) and `format`.
pub fn safe_filename_for(keys: &[KeyPath], format: ExportFormat) -> String {
    match keys {
        [single] => safe_filename(single, format),
        _ => format!("registry.{}", extension(format)),
    }
}

/// Builds a proposed Windows-safe file name from the last segment of `key` and `format`.
pub fn safe_filename(key: &KeyPath, format: ExportFormat) -> String {
    let raw = match key.name() {
        Some(name) => String::from_utf16_lossy(name.units()),
        None => key.root.name().to_owned(),
    };
    let mut stem: String =
        raw.chars().filter(|&ch| !is_forbidden_windows_char(ch)).take(MAX_STEM_CHARS).collect();
    let trimmed = stem.trim_start().trim_end_matches([' ', '.']).to_owned();
    stem = if trimmed.is_empty() { "registry".to_owned() } else { trimmed };
    let base_upper = stem.split('.').next().unwrap_or(&stem).to_ascii_uppercase();
    if RESERVED_NAMES.contains(&base_upper.as_str()) {
        stem = format!("key_{stem}");
    }
    format!("{stem}.{}", extension(format))
}

fn is_forbidden_windows_char(ch: char) -> bool {
    ch < '\u{20}' || ch == '\u{7f}' || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

/// Initial folder suggested to the Windows Save dialog (`%USERPROFILE%\Documents`, falling back to
/// `%USERPROFILE%` or the current folder).
pub fn default_directory() -> PathBuf {
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(home);
        let docs = home.join("Documents");
        if docs.is_dir() {
            return docs;
        }
        if home.is_dir() {
            return home;
        }
    }
    PathBuf::from(".")
}

/// Opens the export preview dialog before asking Windows for a destination file.
pub fn open_preview(
    keys: Vec<KeyPath>,
    format: ExportFormat,
    on_confirm: ConfirmExport,
    window: &mut Window,
    cx: &mut App,
) {
    let is_everything = keys.len() > 1;
    let title = if is_everything { words::EXPORT_EVERYTHING_TITLE } else { words::EXPORT_PREVIEW_TITLE };
    let key_label = if is_everything { words::EXPORT_FIELD_KEYS } else { words::EXPORT_FIELD_KEY };
    let key_text: SharedString = keys.iter().map(words::visible_path).collect::<Vec<_>>().join("\n").into();
    let format_text: SharedString = words::export_format(format).into();
    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let confirm_keys = keys.clone();
        let on_confirm = on_confirm.clone();
        let footer = DialogFooter::new()
            .child(
                Button::new("export-cancel")
                    .outline()
                    .label(words::EXPORT_CANCEL)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(div().debug_selector(|| "export-confirm".into()).child(
                look::evident(Button::new("export-confirm"), cx).label(words::EXPORT_CHOOSE_FILE).on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        on_confirm(confirm_keys.clone(), format, window, cx);
                    },
                ),
            ));

        let everything_notice = is_everything.then(|| {
            div().debug_selector(|| "reg-export-everything-notice".into()).child(look::notice(
                "reg-export-everything-warning",
                words::EXPORT_EVERYTHING_WARNING,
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
                    .child(Label::new(key_label).id("reg-export-key-label").text_xs().text_color(muted))
                    .child(Label::new(key_text.clone()).id("reg-export-key-val").selectable(true)),
            )
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        Label::new(words::EXPORT_FIELD_FORMAT)
                            .id("reg-export-fmt-label")
                            .text_xs()
                            .text_color(muted),
                    )
                    .child(Label::new(format_text.clone()).id("reg-export-fmt-val").selectable(true)),
            )
            .children(everything_notice)
            .child(look::notice("reg-export-warning", words::EXPORT_WARNING, true, cx));

        dialog
            .title(title)
            .w(px(500.))
            .bg(cx.theme().popover)
            // Pressing Enter by mistake does not start the export: only clicking the button does.
            .on_ok(|_, _, _| false)
            .child(body)
            .footer(footer)
    });
}

/// Opens a dialog listing the keys that could not be read, oversized values, and skipped symbolic links
/// (up to 100 items each, then "and N more").
pub fn open_report(exported: Exported, window: &mut Window, cx: &mut App) {
    let closed_items: Vec<SharedString> =
        exported.closed.iter().map(|path| SharedString::from(words::visible_path(path))).collect();
    let too_big_items: Vec<SharedString> = exported
        .too_big_values
        .iter()
        .map(|(key, name)| {
            SharedString::from(format!("{}\\{}", words::visible_path(key), words::value_name(name)))
        })
        .collect();
    let link_items: Vec<SharedString> =
        exported.links.iter().map(|path| SharedString::from(words::visible_path(path))).collect();
    let closed_total = exported.closed_count;
    let too_big_total = exported.too_big;
    let links_total = exported.links_count;

    window.open_dialog(cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let section = |sec_id: usize, heading: &'static str, items: &[SharedString], total: usize| {
            let more = (total > items.len()).then(|| words::export_more(items.len(), total));
            let rows = items.iter().enumerate().map(|(ix, item)| {
                Label::new(item.clone())
                    .id(("reg-export-rep-item", sec_id * 1_000 + ix))
                    .selectable(true)
                    .text_xs()
            });
            v_flex()
                .gap_1()
                .child(
                    Label::new(heading)
                        .id(("reg-export-rep-head", sec_id))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted),
                )
                .children(rows)
                .children(more.map(|text| {
                    Label::new(text).id(("reg-export-rep-more", sec_id)).text_xs().text_color(muted)
                }))
        };

        let mut body = v_flex().id("reg-export-report").max_h(px(360.)).overflow_y_scroll().gap_3();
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
            Button::new("export-report-close")
                .outline()
                .label(words::EXPORT_REPORT_CLOSE)
                .on_click(|_, window, cx| window.close_dialog(cx)),
        );

        dialog.title(words::EXPORT_REPORT_TITLE).w(px(560.)).bg(cx.theme().popover).child(body).footer(footer)
    });
}
