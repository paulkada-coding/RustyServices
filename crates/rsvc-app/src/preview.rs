//! What a change would do, shown before making it. Nothing is ever changed without passing from here.

use crate::{look, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, WindowExt as _, button::Button, checkbox::Checkbox,
    dialog::DialogFooter, label::Label, v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    change::{self, Change, Command, Plan, Refusal},
    history::Record,
    model::{Access, Snapshot},
    row::EntryId,
};
use rsvc_engine::ChangeRequest;
use std::rc::Rc;

/// What the user asked for.
#[derive(Clone, Debug)]
pub enum Goal {
    /// They are all for this entry.
    Change(EntryId, Vec<Change>),
    Undo(Record),
}

/// Has the change made. `None` in the versions that can only show it.
pub type Confirm = Option<Rc<dyn Fn(ChangeRequest)>>;

pub struct Preview {
    goal: Goal,
    /// Another change is being made.
    busy: bool,
    /// The user also wants the change that the plan suggests.
    with_also: bool,
    also: Option<Change>,
    plan: Result<Plan, Refusal>,
    /// The app makes it by itself: usually Windows asks nothing.
    is_ordinary: bool,
    /// The program with administrator rights is already there.
    has_permission: bool,
}

/// Whether it is about a task of the user with normal rights, or about one of their startup apps: neither needs the
/// administrator permission.
fn is_ordinary(snapshot: &Snapshot, command: &Command) -> bool {
    match command {
        Command::CreateTask { draft, .. } => !draft.run_as.has_full_rights(),
        // Only for the ordinary ones: the others are created again.
        Command::RestoreTask { .. } => true,
        Command::SetStartup { id, .. } => !id.place.is_for_everyone(),
        Command::EditTask { path, .. } | Command::DeleteTask { path, .. } => {
            let task = snapshot.tasks.iter().find(|task| task.path == *path);
            task.and_then(|task| task.definition.ready()).is_some_and(|definition| definition.is_ordinary)
        }
        _ => false,
    }
}

impl Preview {
    #[cfg(test)]
    pub fn goal(&self) -> &Goal {
        &self.goal
    }

    fn new(snapshot: &Snapshot, goal: Goal) -> Self {
        let plan = Err(Refusal::StillReading);
        let mut preview = Self {
            goal,
            busy: false,
            with_also: false,
            also: None,
            plan,
            is_ordinary: false,
            has_permission: false,
        };
        preview.update(snapshot);
        preview
    }

    /// The services can change while the preview is open: it always shows what would happen now.
    pub fn update(&mut self, snapshot: &Snapshot) {
        self.busy = snapshot.changes.running.is_some();
        self.has_permission = matches!(snapshot.own.access(), Access::Administrator { .. });
        match &self.goal {
            Goal::Change(entry, changes) => {
                self.plan = change::plan(snapshot, entry, changes);
                self.also = self.plan.as_ref().ok().and_then(|plan| plan.also.clone());
                if let Some(also) = self.also.clone().filter(|_| self.with_also) {
                    let changes: Vec<Change> = changes.iter().cloned().chain([also]).collect();
                    self.plan = change::plan(snapshot, entry, &changes);
                }
            }
            Goal::Undo(record) => {
                let plan = change::undo(snapshot, record.executed());
                self.plan = plan.and_then(|plan| plan.ok_or(Refusal::NothingToDo));
            }
        }
        let plan = self.plan.as_ref();
        self.is_ordinary = plan.is_ok_and(|plan| plan.commands.iter().all(|it| is_ordinary(snapshot, it)));
    }

    /// Whether Windows will ask for administrator rights.
    pub fn permission(&self) -> &'static str {
        let is_startup = |plan: &Plan| matches!(plan.commands[..], [Command::SetStartup { .. }]);
        if self.is_ordinary && self.plan.as_ref().is_ok_and(is_startup) {
            text::NO_PERMISSION_STARTUP
        } else if self.is_ordinary {
            text::NO_PERMISSION
        } else if self.has_permission {
            text::PERMISSION_GIVEN
        } else {
            text::NEEDS_PERMISSION
        }
    }

    fn title(&self) -> String {
        self.plan.as_ref().map_or_else(|_| self.label().into(), Plan::title)
    }

    fn label(&self) -> &'static str {
        match &self.goal {
            Goal::Change(_, changes) => changes.first().map_or(text::CONTINUE, Change::label),
            Goal::Undo(_) => text::UNDO,
        }
    }

    /// What to ask, if it is possible now.
    fn request(&self) -> Option<ChangeRequest> {
        let plan = self.plan.as_ref().ok().filter(|_| !self.busy)?;
        let undoes = match &self.goal {
            Goal::Change(..) => None,
            Goal::Undo(record) => Some(record.id),
        };
        Some(ChangeRequest { name: plan.name.clone(), commands: plan.commands.clone(), undoes })
    }

    #[cfg(test)]
    pub fn plan(&self) -> &Result<Plan, Refusal> {
        &self.plan
    }

    #[cfg(test)]
    pub fn is_ordinary(&self) -> bool {
        self.is_ordinary
    }

    #[cfg(test)]
    pub fn set_also(&mut self, with_also: bool, snapshot: &Snapshot) {
        self.with_also = with_also;
        self.update(snapshot);
    }
}

/// `snapshot` gives the last known state each time it is called. `below`: how many dialogs under this one close with it, once
/// the change is confirmed.
pub fn open(
    snapshot: impl Fn(&App) -> Option<Snapshot> + 'static,
    goal: Goal,
    confirm: Confirm,
    below: usize,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<Preview>> {
    let first = snapshot(cx)?;
    let preview = cx.new(|_| Preview::new(&first, goal));
    let snapshot = Rc::new(snapshot);
    let shown = preview.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let preview = shown.read(cx);
        let label = preview.plan.as_ref().map_or(preview.label().into(), Plan::confirm);
        // It closes the dialog, unless there is nothing to confirm.
        let on_confirm = {
            let (preview, confirm) = (shown.clone(), confirm.clone());
            move |cx: &App| {
                let request = confirm.as_ref().zip(preview.read(cx).request());
                request.map(|(confirm, request)| confirm(request)).is_some()
            }
        };
        let is_possible = confirm.is_some() && preview.request().is_some();
        let on_also = {
            let (preview, snapshot) = (shown.clone(), snapshot.clone());
            move |checked: &bool, _: &mut Window, cx: &mut App| {
                let Some(snapshot) = snapshot(cx) else { return };
                preview.update(cx, |preview, cx| {
                    preview.with_also = *checked;
                    preview.update(&snapshot);
                    cx.notify();
                });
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
                // The tests press it by this name.
                div().debug_selector(|| "confirm".into()).child(
                    look::evident(Button::new("confirm"), cx).label(label).disabled(!is_possible).on_click(
                        move |_, window, cx| {
                            if on_confirm(cx) {
                                (0..=below).for_each(|_| window.close_dialog(cx));
                            }
                        },
                    ),
                ),
            );
        dialog
            .title(look::dialog_title(preview.title(), cx))
            .close_button(false)
            .w(px(500.))
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            // A key pressed by mistake changes nothing: only the button does.
            .on_ok(|_, _, _| false)
            .child(look::dialog_body(content(preview, confirm.is_some(), on_also, cx), window, cx))
            .footer(footer)
    });
    Some(preview)
}

fn content(
    preview: &Preview,
    can_change: bool,
    on_also: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let muted = cx.theme().muted_foreground;
    let body = v_flex().gap_3().text_sm();
    let plan = match &preview.plan {
        Ok(plan) => plan,
        Err(Refusal::NothingToDo) if matches!(preview.goal, Goal::Undo(_)) => {
            return body.child(look::notice("nothing-to-undo", text::NOTHING_TO_UNDO, false, cx));
        }
        Err(refusal) => {
            return body.child(look::notice("refusal", text::not_possible(refusal), true, cx));
        }
    };
    let effects = plan.effects.iter().enumerate().map(|(ix, effect)| {
        let names = effect.names.iter().enumerate().map(|(line, name)| {
            // Labels made in a loop need an id each, or a screen reader finds only the first one.
            Label::new(format!("• {name}")).id(SharedString::from(format!("effect {ix} {line}")))
        });
        v_flex()
            .gap_1()
            .child(Label::new(effect.text).id(("effect", ix)))
            .child(v_flex().id(("names", ix)).pl_2().max_h(px(180.)).overflow_y_scroll().children(names))
    });
    let warnings = plan.warnings.iter().enumerate();
    let warnings = warnings.map(|(ix, warning)| look::notice(("warning", ix), warning.clone(), true, cx));
    let notes = plan.notes.iter().enumerate();
    let notes = notes.map(|(ix, note)| Label::new(note.clone()).id(("note", ix)).text_color(muted));
    let also = preview.also.as_ref().map(|also| {
        Checkbox::new("also").label(text::also(also)).checked(preview.with_also).on_change(on_also)
    });
    body.children(effects).children(warnings).children(notes).children(also).child(if !can_change {
        look::notice("only-preview", text::ONLY_PREVIEW, false, cx)
    } else if preview.busy {
        look::notice("busy", text::BUSY, true, cx)
    } else {
        look::notice("permission", preview.permission(), false, cx)
    })
}
