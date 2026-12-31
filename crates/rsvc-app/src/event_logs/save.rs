//! "Save events": the window to choose format and content, and the progress of the saving.

#[cfg(test)]
mod tests;
mod words;

use crate::look;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    label::Label,
    radio::{Radio, RadioGroup},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    event_filter::Query,
    event_save::{SaveFormat, SaveRequest, Saved},
    event_view::EventColumn,
    logs::{LogKind, LogName, Place},
    source::Problem,
};
use rsvc_engine::{LogAnswer, LogJob};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// Characters of the suggested name, without the extension.
const MAX_STEM: usize = 100;

/// What is in the tab when the user asks to save.
#[derive(Clone, Debug)]
pub struct ToSave {
    pub log: LogName,
    /// As it is called in the tree: the file gets its name.
    pub name: String,
    pub kind: LogKind,
    pub query: Option<Arc<Query>>,
    /// By number. Empty: "Chosen events" is not offered.
    pub chosen: Vec<u64>,
    /// Those shown, in their order.
    pub columns: Vec<EventColumn>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    All,
    Filtered,
    Chosen,
}

/// The choices of the open window.
struct Form {
    what: ToSave,
    scope: Scope,
    format: SaveFormat,
    with_sentences: bool,
}

impl Form {
    fn new(what: ToSave) -> Self {
        let mut form = Self { what, scope: Scope::All, format: SaveFormat::Evtx, with_sentences: false };
        if form.scopes().contains(&Scope::Filtered) {
            form.scope = Scope::Filtered;
        }
        form
    }

    fn scopes(&self) -> Vec<Scope> {
        let mut scopes = vec![Scope::All];
        // What a view asks is not a filter: without it there is no view.
        if self.what.query.is_some() && !matches!(self.what.log.place(), Place::View(_)) {
            scopes.push(Scope::Filtered);
        }
        if !self.what.chosen.is_empty() {
            scopes.push(Scope::Chosen);
        }
        scopes
    }

    fn request(&self, target: PathBuf) -> SaveRequest {
        let what = &self.what;
        let query = match self.scope {
            Scope::All if !matches!(what.log.place(), Place::View(_)) => None,
            // The numbers of the chosen events are those of the query they were read with.
            _ => what.query.clone(),
        };
        let has_columns = matches!(self.format, SaveFormat::Text | SaveFormat::Csv);
        SaveRequest {
            log: what.log.clone(),
            kind: what.kind,
            query,
            numbers: (self.scope == Scope::Chosen).then(|| what.chosen.clone()),
            format: self.format,
            columns: if has_columns { what.columns.clone() } else { Vec::new() },
            with_sentences: self.format == SaveFormat::Evtx && self.with_sentences,
            target,
        }
    }
}

struct Running {
    save: u64,
    target: PathBuf,
    events: u64,
    is_stopping: bool,
}

/// How the last saving ended. `Ok(None)`: stopped.
type Ended = Result<Option<Saved>, Problem>;

pub struct Saver {
    ask: Rc<dyn Fn(LogJob)>,
    /// `Some` while the window asks what to save.
    form: Option<Form>,
    running: Option<Running>,
    ended: Option<(PathBuf, Ended)>,
    /// The number of the last saving, to throw away late answers.
    last: u64,
}

impl Saver {
    #[cfg(test)]
    pub fn what(&self) -> Option<&ToSave> {
        self.form.as_ref().map(|form| &form.what)
    }

    pub fn new(ask: Rc<dyn Fn(LogJob)>, _cx: &mut Context<Self>) -> Self {
        Self { ask, form: None, running: None, ended: None, last: 0 }
    }

    /// Opens the window.
    pub fn open(&mut self, what: ToSave, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_none() {
            self.ended = None;
        }
        self.form = Some(Form::new(what));
        self.show(window, cx);
        cx.notify();
    }

    /// Only the answers about saving.
    pub fn apply(&mut self, answer: LogAnswer, cx: &mut Context<Self>) {
        match answer {
            LogAnswer::Saving { save, events } => {
                if let Some(running) = self.running.as_mut().filter(|running| running.save == save) {
                    running.events = events;
                }
            }
            LogAnswer::SaveDone { save, result } => {
                if let Some(running) = self.running.take_if(|running| running.save == save) {
                    self.ended = Some((running.target, result.map_err(Problem::from)));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Added to the status bar; `true` for a problem.
    pub fn status(&self) -> Option<(String, bool)> {
        if let Some(running) = &self.running {
            let text =
                if running.is_stopping { words::STOPPING.into() } else { words::saving(running.events) };
            return Some((text, false));
        }
        let (_, ended) = self.ended.as_ref()?;
        Some(match ended {
            Ok(None) => (words::STOPPED.into(), false),
            Ok(Some(saved)) => {
                let mut text = words::saved(saved);
                if let Some(problem) = &saved.without_sentences {
                    text = format!("{text} {}", words::without_sentences(problem));
                }
                let is_partial = saved.unreadable > 0 || !saved.refused.is_empty();
                (text, is_partial || saved.without_sentences.is_some())
            }
            Err(problem) => (words::failed(problem), true),
        })
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.form {
            form.scope = scope;
            cx.notify();
        }
    }

    fn set_format(&mut self, format: SaveFormat, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.form {
            form.format = format;
            cx.notify();
        }
    }

    fn set_with_sentences(&mut self, with_sentences: bool, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.form {
            form.with_sentences = with_sentences;
            cx.notify();
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = self.running.as_mut().filter(|running| !running.is_stopping) {
            running.is_stopping = true;
            (self.ask)(LogJob::CancelSave { save: running.save });
            cx.notify();
        }
    }

    /// Asks Windows for the file, then saves in it.
    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        let Some(form) = self.form.take() else { return };
        // The target is known only at the end.
        let request = form.request(PathBuf::new());
        let suggested = file_name(&form.what, form.format);
        window.close_dialog(cx);
        let receiver = cx.prompt_for_new_path(&documents(), Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let problem =
                        Problem { code: 0, message: words::chooser_failed(&error.to_string()).into() };
                    this.update_in(cx, |this, window, cx| {
                        this.ended = Some((PathBuf::new(), Err(problem)));
                        this.show(window, cx);
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            let (target, is_added) = with_extension(path, request.format);
            let request = SaveRequest { target: target.clone(), ..request };
            // Windows asks before replacing the name that the user chose, not the one with the extension added here.
            let is_there = is_added
                && cx.background_spawn(async move { !matches!(target.try_exists(), Ok(false)) }).await;
            this.update_in(cx, |this, window, cx| {
                if is_there {
                    ask_to_replace(request, window, cx);
                } else {
                    this.start(request, window, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn start(&mut self, request: SaveRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        self.last += 1;
        self.ended = None;
        self.form = None;
        self.running =
            Some(Running { save: self.last, target: request.target.clone(), events: 0, is_stopping: false });
        (self.ask)(LogJob::Save { save: self.last, request });
        self.show(window, cx);
        cx.notify();
    }

    fn show(&self, window: &mut Window, cx: &mut Context<Self>) {
        let saver = cx.entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let state = saver.read(cx);
            let body = v_flex()
                .debug_selector(|| "events-save-dialog".into())
                .w_full()
                .gap_3()
                .pr_2()
                .text_sm()
                .map(|body| match &state.form {
                    Some(form) => body.child(state.render_form(form, &saver, cx)),
                    None => body.child(state.render_progress(&saver, cx)),
                });
            let footer = state.render_footer(&saver, cx);
            dialog
                .title(look::dialog_title(words::TITLE, cx))
                .close_button(false)
                .w(px(560.))
                .margin_top(look::DIALOG_TOP)
                .bg(cx.theme().popover)
                // Enter by mistake does not start a saving.
                .on_ok(|_, _, _| false)
                .child(look::dialog_body(body, window, cx))
                .footer(footer)
        });
    }

    fn render_form(&self, form: &Form, saver: &Entity<Self>, cx: &App) -> Div {
        let muted = cx.theme().muted_foreground;
        let line = |id: &'static str, text: String| Label::new(text).id(id).text_xs().text_color(muted);
        let title = |id: &'static str, text: &'static str| {
            Label::new(text).id(id).text_sm().font_weight(FontWeight::SEMIBOLD)
        };
        let running = self.running.as_ref().map(|_| {
            v_flex().gap_2().child(self.render_progress(saver, cx)).child(look::notice(
                "save-one-at-a-time",
                words::ONE_AT_A_TIME,
                false,
                cx,
            ))
        });

        let scopes = form.scopes();
        let scope_choices = scopes.iter().map(|&scope| {
            let (id, label): (&'static str, String) = match scope {
                Scope::All => ("save-scope-all", words::all(form.what.log.place()).into()),
                Scope::Filtered => ("save-scope-filtered", words::FILTERED.into()),
                Scope::Chosen => ("save-scope-chosen", words::chosen(form.what.chosen.len())),
            };
            Radio::new(id).label(SharedString::from(label)).debug_selector(move || id.into())
        });
        let set_scope = saver.clone();
        let chosen_scope = scopes.iter().position(|&scope| scope == form.scope);
        let scope_group = RadioGroup::vertical("save-scope")
            .selected_index(chosen_scope)
            .children(scope_choices)
            .on_change(move |&ix: &usize, _, cx| {
                if let Some(&scope) = scopes.get(ix) {
                    set_scope.update(cx, |this, cx| this.set_scope(scope, cx));
                }
            });

        let format_choices = SaveFormat::ALL.map(|format| {
            let id: &'static str = match format {
                SaveFormat::Evtx => "save-format-evtx",
                SaveFormat::Xml => "save-format-xml",
                SaveFormat::Text => "save-format-text",
                SaveFormat::Csv => "save-format-csv",
            };
            Radio::new(id)
                .label(words::format_name(format))
                .accessibility_label(format!("{}. {}", words::format_name(format), words::format_use(format)))
                .debug_selector(move || id.into())
                .child(div().text_xs().text_color(muted).child(words::format_use(format)))
        });
        let set_format = saver.clone();
        let chosen_format = SaveFormat::ALL.iter().position(|&format| format == form.format);
        let format_group = RadioGroup::vertical("save-format")
            .selected_index(chosen_format)
            .children(format_choices)
            .on_change(move |&ix: &usize, _, cx| {
                if let Some(&format) = SaveFormat::ALL.get(ix) {
                    set_format.update(cx, |this, cx| this.set_format(format, cx));
                }
            });

        let sentences = (form.format == SaveFormat::Evtx).then(|| {
            let set = saver.clone();
            let check = Checkbox::new("save-sentences")
                .label(words::SENTENCES)
                .checked(form.with_sentences)
                .on_change(move |&checked: &bool, _, cx| {
                    set.update(cx, |this, cx| this.set_with_sentences(checked, cx));
                });
            v_flex()
                .gap_1()
                // As wide as the box and its words, not as the window.
                .child(h_flex().child(div().debug_selector(|| "save-sentences".into()).child(check)))
                .child(line("save-sentences-hint", words::SENTENCES_HINT.into()))
        });
        let columns = matches!(form.format, SaveFormat::Text | SaveFormat::Csv)
            .then(|| line("save-columns", words::columns(&form.what.columns)));
        let access = if reads_security(&form.what) {
            look::notice("save-security", words::SECURITY, true, cx)
        } else {
            look::notice("save-readable", words::READABLE, false, cx)
        };

        v_flex()
            .w_full()
            .gap_3()
            .children(running)
            .child(line("save-from", words::from(&form.what.name)))
            .child(title("save-which-title", words::WHICH))
            .child(div().child(scope_group))
            .child(title("save-format-title", words::FORMAT))
            .child(div().child(format_group))
            .children(sentences)
            .children(columns)
            .child(access)
    }

    /// Over the tab while a file is written, so that it can be stopped from everywhere.
    pub fn render_strip(&self, saver: &Entity<Self>, cx: &App) -> Option<Div> {
        let running = self.running.as_ref()?;
        let state = if running.is_stopping { words::STOPPING.into() } else { words::saving(running.events) };
        let saver = saver.clone();
        let stop = Button::new("strip-save-stop")
            .debug_selector(|| "strip-save-stop".into())
            .outline()
            .small()
            .label(words::STOP)
            .accessibility_label(words::STOP)
            .tooltip(words::STOP_HINT)
            .disabled(running.is_stopping)
            .on_click(move |_, _, cx| saver.update(cx, |this, cx| this.stop(cx)));
        Some(
            h_flex()
                .debug_selector(|| "save-strip".into())
                .w_full()
                .flex_none()
                .gap_2()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(Label::new(state).id("save-strip-state").text_sm().flex_1().min_w_0().truncate())
                .child(stop),
        )
    }

    /// Of the saving that is running, or of the one that ended.
    fn render_progress(&self, saver: &Entity<Self>, cx: &App) -> Div {
        let muted = cx.theme().muted_foreground;
        let file = |target: &Path| {
            (!target.as_os_str().is_empty()).then(|| {
                Label::new(target.display().to_string()).id("save-target").text_xs().text_color(muted)
            })
        };
        let text = |text: String| {
            div().debug_selector(|| "save-state".into()).child(Label::new(text).id("save-state").text_sm())
        };
        let column = v_flex().w_full().gap_2();
        if let Some(running) = &self.running {
            let saver = saver.clone();
            let state =
                if running.is_stopping { words::STOPPING.into() } else { words::saving(running.events) };
            let stop = Button::new("save-stop")
                .debug_selector(|| "save-stop".into())
                .outline()
                .label(words::STOP)
                .accessibility_label(words::STOP)
                .tooltip(words::STOP_HINT)
                .disabled(running.is_stopping)
                .on_click(move |_, _, cx| saver.update(cx, |this, cx| this.stop(cx)));
            return column.children(file(&running.target)).child(text(state)).child(div().child(stop));
        }
        let Some((target, ended)) = &self.ended else { return column };
        let column = column.children(file(target));
        match ended {
            Ok(None) => column.child(text(words::STOPPED.into())),
            Ok(Some(saved)) => {
                let warning = saved.without_sentences.as_ref().map(|problem| {
                    div().debug_selector(|| "save-sentences-warning".into()).child(look::notice(
                        "save-sentences-warning",
                        words::without_sentences(problem),
                        true,
                        cx,
                    ))
                });
                column.child(text(words::saved(saved))).children(warning)
            }
            Err(problem) => column.child(look::notice("save-failed", words::failed(problem), true, cx)),
        }
    }

    fn render_footer(&self, saver: &Entity<Self>, cx: &App) -> DialogFooter {
        let is_form = self.form.is_some();
        let close = if is_form { words::CANCEL } else { words::CLOSE };
        let close = Button::new("save-close")
            .debug_selector(|| "save-close".into())
            .outline()
            .label(close)
            .accessibility_label(close)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let note = (!is_form && self.running.is_some()).then(|| {
            Label::new(words::GOES_ON).id("save-goes-on").text_xs().text_color(cx.theme().muted_foreground)
        });
        let choose = is_form.then(|| {
            let saver = saver.clone();
            div().debug_selector(|| "save-choose".into()).child(
                look::evident(Button::new("save-choose"), cx)
                    .label(words::CHOOSE)
                    .accessibility_label(words::CHOOSE)
                    .when(self.running.is_some(), |button| button.tooltip(words::ONE_AT_A_TIME))
                    .disabled(self.running.is_some())
                    .on_click(move |_, window, cx| {
                        saver.update(cx, |this, cx| this.choose_file(window, cx));
                    }),
            )
        });
        DialogFooter::new().w_full().children(note).child(div().flex_1()).child(close).children(choose)
    }
}

/// The name added an extension that the chooser did not see: it is asked here before replacing a file.
fn ask_to_replace(request: SaveRequest, window: &mut Window, cx: &mut Context<Saver>) {
    let saver = cx.entity();
    let text = words::replace(&request.target.display().to_string());
    window.open_dialog(cx, move |dialog, _, cx| {
        let saver = saver.clone();
        let request = request.clone();
        let footer = DialogFooter::new()
            .child(
                Button::new("save-replace-cancel")
                    .debug_selector(|| "save-replace-cancel".into())
                    .outline()
                    .label(words::CANCEL)
                    .accessibility_label(words::CANCEL)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                div().debug_selector(|| "save-replace".into()).child(
                    look::evident(Button::new("save-replace"), cx)
                        .label(words::REPLACE)
                        .accessibility_label(words::REPLACE)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let request = request.clone();
                            saver.update(cx, |this, cx| this.start(request, window, cx));
                        }),
                ),
            );
        dialog
            .title(look::dialog_title(words::REPLACE_TITLE, cx))
            .close_button(false)
            .w(px(480.))
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            .on_ok(|_, _, _| false)
            .child(Label::new(text.clone()).id("save-replace-text").text_sm())
            .footer(footer)
    });
}

/// Whether some of the events can be of `Security`. A saved file does not say where its events come from.
fn reads_security(what: &ToSave) -> bool {
    let is_security = |name: &str| name.eq_ignore_ascii_case("Security");
    // The copy that administrators made is called as its log.
    is_security(&what.name)
        || matches!(what.log.place(), Place::Log(name) if is_security(name))
        || match what.query.as_deref() {
            Some(Query::Fields(filter)) => filter.logs.iter().any(|log| is_security(&log.0)),
            Some(Query::Xml(xml)) => xml.contains("\"Security\"") || xml.contains("'Security'"),
            None => false,
        }
}

/// The name suggested for the file: that of the tree, without what a name of a file cannot have.
fn file_name(what: &ToSave, format: SaveFormat) -> String {
    let name = match what.log.place() {
        // Of a file not yet named, the name of the file.
        Place::File(path) if what.name == what.log.0.as_ref() => {
            let last = path.rsplit(['\\', '/']).next().unwrap_or(path);
            last.rsplit_once('.').map_or(last, |(stem, _)| stem)
        }
        Place::View(_) if what.name == what.log.0.as_ref() => "View",
        _ => &what.name,
    };
    let stem: String = name
        .chars()
        .map(|ch| {
            let is_forbidden =
                ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
            if is_forbidden { '-' } else { ch }
        })
        .take(MAX_STEM)
        .collect();
    // Windows drops the dots and spaces at the end of a name.
    let stem = stem.trim().trim_end_matches(['.', ' ']);
    let stem = if stem.is_empty() { "Events" } else { stem };
    // A device of Windows cannot be the name of a file, with any extension.
    let first = stem.split('.').next().unwrap_or(stem).to_ascii_uppercase();
    let is_device = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (first.len() == 4
            && (first.starts_with("COM") || first.starts_with("LPT"))
            && first.ends_with(|ch: char| ch.is_ascii_digit()));
    let prefix = if is_device { "_" } else { "" };
    format!("{prefix}{stem}.{}", format.extension())
}

/// The path with the extension of the format, and whether it was added.
fn with_extension(path: PathBuf, format: SaveFormat) -> (PathBuf, bool) {
    let extension = format.extension();
    if path.extension().is_some_and(|found| found.eq_ignore_ascii_case(extension)) {
        return (path, false);
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(extension);
    (name.into(), true)
}

/// Where the chooser starts. Windows ignores a folder that is not there.
fn documents() -> PathBuf {
    match std::env::var_os("USERPROFILE") {
        Some(home) => Path::new(&home).join("Documents"),
        None => PathBuf::from("."),
    }
}
