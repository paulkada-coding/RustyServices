//! The window of the views, of the saved logs and of their folders: name, description, folder, events or file, and
//! the confirmation before removing. What is written stays until Windows has saved it.

use crate::{
    event_logs::{
        EventLogs,
        filter::{self, FilterMode},
        library::{After, Follow, draft_of},
        library_words as words,
    },
    look,
    properties::{Choice, choice_menu},
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::Button,
    dialog::DialogFooter,
    h_flex,
    input::{IndentInline, Input, InputState, OutdentInline, Textarea, TextareaState},
    label::Label,
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    event_filter::Filter,
    event_library::{Folder, ItemId, LibraryChange, SavedLogDraft, Shelf, ViewDraft},
    logs::LogName,
};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug)]
pub(super) enum Form {
    View { id: Option<ItemId> },
    Log { id: Option<ItemId>, file: PathBuf },
    NewFolder { shelf: Shelf, parent: Folder },
    RenameFolder { shelf: Shelf, folder: Folder },
    Remove { what: LibraryChange, title: &'static str, button: &'static str, message: String },
}

/// What the window starts with.
#[derive(Default)]
pub(super) struct Prefill {
    pub name: String,
    pub description: String,
    pub folder: Vec<Arc<str>>,
    /// The XML of a view, and its fields if they can say it.
    pub question: Option<(String, Option<Filter>)>,
    pub title: Option<&'static str>,
}

pub struct Editor {
    pub(super) form: Form,
    title: &'static str,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    /// Those of the user, the outermost first.
    folders: Vec<Folder>,
    folder: usize,
    pub(super) question: Option<(String, Option<Filter>)>,
    /// The change that is being saved.
    pub(super) waiting: Option<u64>,
    error: Option<String>,
}

impl Editor {
    pub(super) fn failed(&mut self, why: String, cx: &mut Context<Self>) {
        self.waiting = None;
        self.error = Some(why);
        cx.notify();
    }

    fn name_text(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn can_submit(&self, cx: &App) -> bool {
        if self.waiting.is_some() {
            return false;
        }
        match &self.form {
            Form::Remove { .. } => true,
            Form::View { .. } => !self.name_text(cx).is_empty() && self.question.is_some(),
            Form::Log { .. } | Form::NewFolder { .. } | Form::RenameFolder { .. } => {
                !self.name_text(cx).is_empty()
            }
        }
    }

    #[cfg(test)]
    pub(super) fn set_name(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn name(&self, cx: &App) -> String {
        self.name_text(cx)
    }

    #[cfg(test)]
    pub(super) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

fn folder_label(shelf: Shelf, folder: &Folder) -> String {
    if folder.path.is_empty() {
        match shelf {
            Shelf::Views => words::VIEWS.into(),
            Shelf::SavedLogs => words::SAVED_LOGS.into(),
        }
    } else {
        folder.path.join(" / ")
    }
}

fn shelf_of(form: &Form) -> Shelf {
    match form {
        Form::Log { .. } => Shelf::SavedLogs,
        Form::NewFolder { shelf, .. } | Form::RenameFolder { shelf, .. } => *shelf,
        Form::View { .. } | Form::Remove { .. } => Shelf::Views,
    }
}

impl EventLogs {
    #[cfg(test)]
    pub(super) fn editor(&self) -> Option<Entity<Editor>> {
        self.editor.clone()
    }

    pub(super) fn show_editor(
        &mut self,
        form: Form,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = prefill.title.unwrap_or(match &form {
            Form::View { id: None } => words::TITLE_NEW_VIEW,
            Form::View { .. } => words::TITLE_EDIT_VIEW,
            Form::Log { id: None, .. } => words::TITLE_ADD_LOG,
            Form::Log { .. } => words::TITLE_EDIT_LOG,
            Form::NewFolder { .. } => words::TITLE_NEW_FOLDER,
            Form::RenameFolder { .. } => words::TITLE_RENAME_FOLDER,
            Form::Remove { title, .. } => *title,
        });
        let shelf = shelf_of(&form);
        let mut folders = vec![Folder::default()];
        if let Some(library) = self.library.ready() {
            let all = match shelf {
                Shelf::Views => &library.view_folders,
                Shelf::SavedLogs => &library.saved_folders,
            };
            folders.extend(all.iter().filter(|folder| !folder.is_shared && !folder.path.is_empty()).cloned());
        }
        let chosen = Folder { is_shared: false, path: prefill.folder };
        if !folders.contains(&chosen) {
            folders.push(chosen.clone());
        }
        folders.sort();
        let folder = folders.iter().position(|folder| *folder == chosen).unwrap_or(0);

        let editor = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(prefill.name));
            let description = cx.new(|cx| TextareaState::new(window, cx).default_value(prefill.description));
            Editor {
                form,
                title,
                name,
                description,
                folders,
                folder,
                question: prefill.question,
                waiting: None,
                error: None,
            }
        });
        self.editor = Some(editor.clone());

        let view = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let shown = editor.clone();
            window.open_dialog(cx, move |dialog, window, cx| {
                let state = shown.read(cx);
                let can_submit = state.can_submit(cx);
                let button = match &state.form {
                    _ if state.waiting.is_some() => words::WAITING,
                    Form::Remove { button, .. } => *button,
                    Form::NewFolder { .. } => words::CREATE,
                    Form::RenameFolder { .. } => words::RENAME,
                    Form::View { .. } | Form::Log { .. } => words::SAVE,
                };
                let footer = {
                    let cancel = view.clone();
                    let confirm = view.clone();
                    DialogFooter::new()
                        .w_full()
                        .child(div().flex_1())
                        .child(
                            Button::new("library-cancel")
                                .debug_selector(|| "library-cancel".into())
                                .outline()
                                .label(crate::event_logs::words::CANCEL)
                                .accessibility_label(crate::event_logs::words::CANCEL)
                                .on_click(move |_, window, cx| {
                                    cancel.update(cx, |this, _| this.editor = None).ok();
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            div().debug_selector(|| "library-confirm".into()).child(
                                look::evident(Button::new("library-confirm"), cx)
                                    .label(button)
                                    .accessibility_label(button)
                                    .disabled(!can_submit)
                                    .on_click(move |_, _, cx| {
                                        confirm.update(cx, |this, cx| this.submit_editor(cx)).ok();
                                    }),
                            ),
                        )
                };
                let is_removal = matches!(state.form, Form::Remove { .. });
                let body = render_body(state, &view, cx);
                let title = look::dialog_title(state.title, cx);
                let width = px(520.).min(window.viewport_size().width - px(48.));
                let ok = view.clone();
                let closed = view.clone();
                let this_editor = shown.clone();
                dialog
                    .title(title)
                    .close_button(false)
                    .w(width)
                    .margin_top(look::DIALOG_TOP)
                    .bg(cx.theme().popover)
                    .overlay_closable(false)
                    .on_ok(move |_, _, cx| {
                        // Enter does not remove anything; the window stays until the answer arrives.
                        if !is_removal {
                            ok.update(cx, |this, cx| this.submit_editor(cx)).ok();
                        }
                        false
                    })
                    .on_close(move |_, window, cx| {
                        closed
                            .update(cx, |this, cx| {
                                if this.editor.as_ref() == Some(&this_editor) {
                                    this.editor = None;
                                }
                                this.focus(window, cx);
                            })
                            .ok();
                    })
                    .child(look::dialog_body(body, window, cx))
                    .footer(footer)
            });
            let (name, has_name) = {
                let state = editor.read(cx);
                (state.name.clone(), !matches!(state.form, Form::Remove { .. }))
            };
            if has_name {
                window.defer(cx, move |window, cx| {
                    name.update(cx, |state, cx| state.focus(window, cx));
                });
            }
        });
        cx.notify();
    }

    /// Sends what the window holds. It stays open until the answer.
    pub(super) fn submit_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else { return };
        let Some((what, after)) = self.change_of(editor.read(cx), cx) else { return };
        let change = self.submit(what, after);
        editor.update(cx, |editor, cx| {
            editor.waiting = Some(change);
            editor.error = None;
            cx.notify();
        });
        cx.notify();
    }

    fn change_of(&self, editor: &Editor, cx: &App) -> Option<(LibraryChange, After)> {
        if !editor.can_submit(cx) {
            return None;
        }
        let name = editor.name_text(cx);
        let description = editor.description.read(cx).value().to_string();
        let folder = editor.folders.get(editor.folder).cloned().unwrap_or_default();
        Some(match &editor.form {
            Form::View { id } => {
                let (xml, fields) = editor.question.clone()?;
                // A new view, or the one being read, is shown once saved.
                let is_open =
                    id.as_ref().is_some_and(|id| self.open_log.as_ref() == Some(&LogName::view(&id.0)));
                let after = if id.is_none() || is_open {
                    After::Open(Follow::View { folder: folder.clone(), name: name.clone() })
                } else {
                    After::Nothing
                };
                let view = Box::new(ViewDraft { name, description, xml, fields });
                (LibraryChange::SaveView { id: id.clone(), folder, view }, after)
            }
            Form::Log { id, file } => {
                let after =
                    if id.is_none() { After::Open(Follow::File(file.clone())) } else { After::Nothing };
                let log = SavedLogDraft { name, description, file: file.clone() };
                (LibraryChange::SaveLog { id: id.clone(), folder, log }, after)
            }
            Form::NewFolder { shelf, parent } => {
                let mut new = parent.clone();
                new.path.push(name.into());
                (LibraryChange::NewFolder(*shelf, new), After::Nothing)
            }
            Form::RenameFolder { shelf, folder } => {
                (LibraryChange::RenameFolder(*shelf, folder.clone(), name.into()), After::Nothing)
            }
            Form::Remove { what, .. } => (what.clone(), After::Nothing),
        })
    }

    /// The Filter window, to choose the events of the view being written.
    fn choose_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else { return };
        let initial = match &editor.read(cx).question {
            Some((xml, fields)) => draft_of(fields.as_ref(), xml),
            None => Default::default(),
        };
        let name = editor.read(cx).name_text(cx);
        let title =
            if name.is_empty() { words::TITLE_NEW_VIEW.into() } else { words::view_filter_title(&name) };
        let log = LogName::view("new");
        let setup = filter::Setup {
            log: log.clone(),
            title,
            mode: FilterMode::ViewQuestion,
            base: initial.clone(),
            draft: initial.clone(),
        };
        self.show_filter(
            setup,
            move |this, draft, _, _, cx| {
                // Applied as it was: what the view asks is not written again.
                if draft == initial {
                    return;
                }
                let Ok(question) = draft.view_question(&log) else { return };
                this.set_question(question, cx);
            },
            |_, _, _| {},
            window,
            cx,
        );
    }

    pub(super) fn set_question(&mut self, question: (String, Option<Filter>), cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| {
                editor.question = Some(question);
                cx.notify();
            });
        }
    }

    fn set_editor_folder(&mut self, folder: usize, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| {
                editor.folder = folder;
                cx.notify();
            });
        }
    }

    /// Another file for a saved log.
    fn change_file(&mut self, cx: &mut Context<Self>) {
        self.choose_file(
            |this, chosen, cx| {
                if let Some(editor) = &this.editor {
                    editor.update(cx, |editor, cx| {
                        if let Form::Log { file, .. } = &mut editor.form {
                            *file = chosen;
                        }
                        cx.notify();
                    });
                }
            },
            cx,
        );
    }
}

fn labelled(label: &'static str, content: impl IntoElement, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    v_flex().w_full().gap_1().child(div().text_xs().text_color(muted).child(label)).child(content)
}

fn render_body(editor: &Editor, view: &WeakEntity<EventLogs>, cx: &App) -> Div {
    let column = v_flex().debug_selector(|| "library-dialog".into()).w_full().gap_3().text_sm();
    let error = editor.error.clone().map(|why| {
        div().debug_selector(|| "library-error".into()).child(look::notice("library-error", why, true, cx))
    });
    if let Form::Remove { message, .. } = &editor.form {
        let message = Label::new(message.clone()).id("library-remove-message");
        return column.child(message).children(error);
    }
    let shelf = shelf_of(&editor.form);
    let has_details = matches!(editor.form, Form::View { .. } | Form::Log { .. });

    let name = labelled(
        words::NAME,
        div()
            .debug_selector(|| "library-name".into())
            .child(Input::new(&editor.name).small().aria_label(words::NAME)),
        cx,
    );
    let description = has_details.then(|| {
        let box_ = div()
            .h(px(72.))
            // Tab leaves the box: the keyboard is never trapped in it.
            .capture_action(|_: &IndentInline, window: &mut Window, cx: &mut App| {
                window.focus_next(cx);
                cx.stop_propagation();
            })
            .capture_action(|_: &OutdentInline, window: &mut Window, cx: &mut App| {
                window.focus_prev(cx);
                cx.stop_propagation();
            })
            .child(Textarea::new(&editor.description).small().h_full().aria_label(words::DESCRIPTION));
        labelled(words::DESCRIPTION, box_, cx)
    });
    let folder = has_details.then(|| {
        let options: Vec<Choice<usize>> = editor
            .folders
            .iter()
            .enumerate()
            .map(|(value, folder)| Choice { value, icon: None, label: folder_label(shelf, folder).into() })
            .collect();
        let view = view.clone();
        let menu = choice_menu(
            words::FOLDER,
            options,
            editor.folder,
            |_| true,
            move |folder, _, cx| {
                view.update(cx, |this, cx| this.set_editor_folder(folder, cx)).ok();
            },
        );
        labelled(words::FOLDER, h_flex().child(menu), cx)
    });
    let waiting = editor.waiting.is_some();
    let events = matches!(editor.form, Form::View { .. }).then(|| {
        let said = match &editor.question {
            None => words::NO_EVENTS_CHOSEN.to_owned(),
            Some((_, None)) => words::BY_HAND.to_owned(),
            Some((_, Some(fields))) => {
                let logs = words::logs_chosen(fields.logs.len());
                let summary = fields.summary();
                if summary.is_empty() { logs } else { format!("{logs} {summary}") }
            }
        };
        let view = view.clone();
        let button = Button::new("library-question")
            .debug_selector(|| "library-question".into())
            .outline()
            .small()
            .label(words::CHOOSE_EVENTS)
            .accessibility_label(words::CHOOSE_EVENTS)
            .disabled(waiting)
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| this.choose_events(window, cx)).ok();
            });
        let said = Label::new(said).id("library-question-summary");
        labelled(words::EVENTS, v_flex().gap_1().child(said).child(h_flex().child(button)), cx)
    });
    let file = match &editor.form {
        Form::Log { file, .. } => {
            let view = view.clone();
            let button = Button::new("library-file")
                .debug_selector(|| "library-file".into())
                .outline()
                .small()
                .label(words::CHOOSE_FILE)
                .accessibility_label(words::CHOOSE_FILE)
                .disabled(waiting)
                .on_click(move |_, _, cx| {
                    view.update(cx, |this, cx| this.change_file(cx)).ok();
                });
            let path = Label::new(file.display().to_string()).id("library-file-path").selectable(true);
            Some(labelled(words::FILE, v_flex().gap_1().child(path).child(h_flex().child(button)), cx))
        }
        _ => None,
    };

    column.child(name).children(description).children(folder).children(events).children(file).children(error)
}
