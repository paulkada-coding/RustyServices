//! What a change would do, shown before making it. This version stops here: nothing can be changed yet.

use crate::text;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, WindowExt as _,
    alert::Alert,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    label::Label,
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    change::{self, Change, Plan, Refusal},
    model::Snapshot,
    row::EntryId,
};

pub struct Preview {
    entry: EntryId,
    change: Change,
    /// The user also wants the change that the plan suggests.
    with_also: bool,
    also: Option<Change>,
    plan: Result<Plan, Refusal>,
}

impl Preview {
    fn new(snapshot: &Snapshot, entry: EntryId, change: Change) -> Self {
        let plan = Err(Refusal::StillReading);
        let mut preview = Self { entry, change, with_also: false, also: None, plan };
        preview.update(snapshot);
        preview
    }

    /// The services can change while the preview is open: it always shows what would happen now.
    pub fn update(&mut self, snapshot: &Snapshot) {
        self.plan = change::plan(snapshot, &self.entry, &[self.change]);
        self.also = self.plan.as_ref().ok().and_then(|plan| plan.also);
        if let Some(also) = self.also.filter(|_| self.with_also) {
            self.plan = change::plan(snapshot, &self.entry, &[self.change, also]);
        }
    }

    fn title(&self) -> String {
        self.plan.as_ref().map_or_else(|_| self.change.label().into(), Plan::title)
    }

    #[cfg(test)]
    pub fn plan(&self) -> &Result<Plan, Refusal> {
        &self.plan
    }

    #[cfg(test)]
    pub fn set_also(&mut self, with_also: bool, snapshot: &Snapshot) {
        self.with_also = with_also;
        self.update(snapshot);
    }
}

/// `snapshot` gives the last known state each time it is called.
pub fn open(
    snapshot: impl Fn(&App) -> Option<Snapshot> + 'static,
    entry: EntryId,
    change: Change,
    window: &mut Window,
    cx: &mut App,
) -> Option<Entity<Preview>> {
    let first = snapshot(cx)?;
    let preview = cx.new(|_| Preview::new(&first, entry, change));
    let snapshot = std::rc::Rc::new(snapshot);
    let shown = preview.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let preview = shown.read(cx);
        let confirm = preview.plan.as_ref().map_or(change.label().into(), Plan::confirm);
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
            .child(Button::new("confirm").primary().label(confirm).disabled(true));
        dialog
            .title(preview.title())
            .w(px(500.))
            // Enter confirms, and there is nothing to confirm yet.
            .on_ok(|_, _, _| false)
            .child(content(preview, on_also, cx))
            .footer(footer)
    });
    Some(preview)
}

fn content(preview: &Preview, on_also: impl Fn(&bool, &mut Window, &mut App) + 'static, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let body = v_flex().gap_3().text_sm();
    let plan = match &preview.plan {
        Ok(plan) => plan,
        Err(refusal) => return body.child(Alert::warning("refusal", text::not_possible(refusal))),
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
    let warnings = warnings.map(|(ix, warning)| Alert::warning(("warning", ix), warning.clone()));
    let notes = plan.notes.iter().enumerate();
    let notes = notes.map(|(ix, note)| Label::new(note.clone()).id(("note", ix)).text_color(muted));
    let also = preview.also.map(|also| {
        Checkbox::new("also").label(text::also(also)).checked(preview.with_also).on_change(on_also)
    });
    body.children(effects)
        .children(warnings)
        .children(notes)
        .children(also)
        .child(Alert::info("only-preview", text::ONLY_PREVIEW))
}
