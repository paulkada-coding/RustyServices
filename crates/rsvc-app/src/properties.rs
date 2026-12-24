//! What can be chosen about a service: how it starts, and what Windows does if it fails. Nothing is changed from here: the
//! choices become a change like the others, with its preview.

use crate::{look, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    change::{self, Change, START_TYPES},
    model::{Loadable, OnFailure, RecoveryAction, ServiceName, Snapshot, StartType},
    row::{EntryId, start_text},
    words,
};
use std::{rc::Rc, sync::Arc};

/// As in the window of Windows: the first failure, the second and all the others.
const STEPS: usize = 3;
const MINUTE: u32 = 60_000;
const DAY: u32 = 86_400;
const DELAYS: [u32; 7] = [0, 30_000, MINUTE, 2 * MINUTE, 5 * MINUTE, 10 * MINUTE, 30 * MINUTE];
const FORGET_AFTER: [Option<u32>; 6] = [Some(0), Some(3600), Some(DAY), Some(7 * DAY), Some(30 * DAY), None];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choices {
    start_type: StartType,
    steps: [(RecoveryAction, u32); STEPS],
    forget_after: Option<u32>,
    on_errors: bool,
}

impl Choices {
    fn new(start_type: StartType, on_failure: &OnFailure) -> Self {
        let actions = &on_failure.actions;
        let last = actions.last().copied().unwrap_or((RecoveryAction::Nothing, 0));
        Self {
            start_type,
            steps: std::array::from_fn(|ix| actions.get(ix).copied().unwrap_or(last)),
            // Without actions there is no time to show: this is what is usually wanted with them.
            forget_after: if actions.is_empty() { Some(DAY) } else { on_failure.forget_after },
            on_errors: on_failure.on_errors,
        }
    }

    fn does_nothing(&self) -> bool {
        self.steps.iter().all(|(action, _)| *action == RecoveryAction::Nothing)
    }

    fn on_failure(&self) -> OnFailure {
        let (actions, forget_after) =
            if self.does_nothing() { (Vec::new(), None) } else { (self.steps.to_vec(), self.forget_after) };
        OnFailure { actions, forget_after, on_errors: self.on_errors }
    }

    /// What is different from `before`.
    fn changes(&self, before: &Self) -> Vec<Change> {
        let start_type =
            (self.start_type != before.start_type).then_some(Change::SetStartType(self.start_type));
        let before = Self { start_type: self.start_type, ..before.clone() };
        let on_failure = (*self != before).then(|| Change::SetOnFailure(self.on_failure()));
        start_type.into_iter().chain(on_failure).collect()
    }
}

pub struct Properties {
    entry: EntryId,
    name: Arc<str>,
    /// Has to be told apart from "nothing can be chosen", which has its reasons in the details.
    can_set_start: bool,
    can_set_failure: bool,
    /// It has a command to run if it fails. This app does not change it.
    command: String,
    before: Choices,
    choices: Choices,
}

impl Properties {
    /// `None` if the service is gone, or nothing about it can be changed.
    pub fn new(snapshot: &Snapshot, name: &ServiceName) -> Option<Self> {
        let service = snapshot.services.iter().find(|service| service.status.name == *name)?;
        let entry = EntryId::Service(name.clone());
        let offers = change::offers(snapshot, &entry);
        let can_set_start = offers.possible.iter().any(|change| matches!(change, Change::SetStartType(_)));
        let config = service.config.ready().filter(|_| can_set_start || offers.on_failure)?;
        let recovery = match &config.recovery {
            Loadable::Ready(recovery) => recovery.clone(),
            _ => Default::default(),
        };
        let choices = Choices::new(config.start_type, &recovery.on_failure);
        Some(Self {
            entry,
            name: service.status.display_name.clone(),
            can_set_start,
            can_set_failure: offers.on_failure,
            command: recovery.command,
            before: choices.clone(),
            choices,
        })
    }

    pub fn changes(&self) -> Vec<Change> {
        self.choices.changes(&self.before)
    }

    #[cfg(test)]
    pub fn choose(&mut self, start_type: StartType, step: usize, action: RecoveryAction) {
        self.choices.start_type = start_type;
        set_action(&mut self.choices, step, action);
    }
}

/// An action that waits starts from the same time as in the window of Windows.
fn set_action(choices: &mut Choices, step: usize, action: RecoveryAction) {
    let (before, delay) = choices.steps[step];
    let delay = if before == RecoveryAction::Nothing { MINUTE } else { delay };
    choices.steps[step] = if action == RecoveryAction::Nothing { (action, 0) } else { (action, delay) };
}

/// `preview` gets what the user chose.
pub fn open(
    properties: Properties,
    preview: impl Fn(EntryId, Vec<Change>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Properties> {
    let form = cx.new(|_| properties);
    let (shown, preview) = (form.clone(), Rc::new(preview));
    window.open_dialog(cx, move |dialog, _, cx| {
        let properties = shown.read(cx);
        let changes = properties.changes();
        let (entry, preview) = (properties.entry.clone(), preview.clone());
        let is_changed = !changes.is_empty();
        let footer = DialogFooter::new()
            .child(
                Button::new("close-properties")
                    .outline()
                    .label(text::CLOSE)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                div().debug_selector(|| "continue".into()).child(
                    look::evident(Button::new("continue"), cx)
                        .label(text::CONTINUE)
                        .disabled(!is_changed)
                        .on_click(move |_, window, cx| preview(entry.clone(), changes.clone(), window, cx)),
                ),
            );
        dialog
            .title(text::properties_of(&properties.name))
            .w(px(540.))
            .bg(cx.theme().popover)
            .on_ok(|_, _, _| false)
            .child(content(properties, &shown, cx))
            .footer(footer)
    });
    form
}

fn content(properties: &Properties, form: &Entity<Properties>, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let choices = &properties.choices;
    let start_type = if properties.can_set_start {
        let options = START_TYPES.map(|start_type| (start_type, start_text(start_type, false).to_owned()));
        menu(text::START_TYPE, options.into(), choices.start_type, form, |choices, start_type| {
            choices.start_type = start_type;
        })
        .into_any_element()
    } else {
        Label::new(start_text(choices.start_type, false)).into_any_element()
    };
    let body = v_flex().gap_2().text_sm().child(line(text::START_TYPE, start_type));
    let body = body.child(look::caption(text::IF_IT_FAILS, cx).px_0().pt_3());
    if !properties.can_set_failure {
        return body.child(Label::new(text::FAILURE_NOT_KNOWN).text_color(muted));
    }
    let steps = (0..STEPS).map(|ix| {
        let (action, delay) = choices.steps[ix];
        let mut actions = vec![RecoveryAction::Nothing, RecoveryAction::Restart, RecoveryAction::RestartPc];
        if !properties.command.is_empty() {
            actions.push(RecoveryAction::RunCommand);
        }
        if !actions.contains(&action) {
            actions.push(action);
        }
        let actions = actions.into_iter().map(|action| (action, words::recovery_action(action).to_owned()));
        let name = text::FAILURES[ix];
        let what = menu(name, actions.collect(), action, form, move |choices, action| {
            set_action(choices, ix, action);
        });
        let when = (action != RecoveryAction::Nothing).then(|| {
            let options = with(&DELAYS, delay).into_iter().map(|delay| (delay, text::delay(delay)));
            menu(text::FAILURE_DELAYS[ix], options.collect(), delay, form, move |choices, delay| {
                choices.steps[ix].1 = delay;
            })
        });
        line(name, h_flex().gap_2().child(what).children(when))
    });
    let options = with(&FORGET_AFTER, choices.forget_after).into_iter();
    let options = options.map(|time| (time, text::forget_after(time))).collect();
    let forget_after = menu(text::START_OVER, options, choices.forget_after, form, |choices, time| {
        choices.forget_after = time;
    });
    let on_errors = {
        let form = form.clone();
        Checkbox::new("on-errors").label(text::ON_ERRORS).checked(choices.on_errors).on_change(
            move |checked: &bool, _: &mut Window, cx: &mut App| {
                form.update(cx, |form, cx| {
                    form.choices.on_errors = *checked;
                    cx.notify();
                });
            },
        )
    };
    let command = (!properties.command.is_empty())
        .then(|| Label::new(text::its_command(&properties.command)).id("command").text_color(muted));
    body.children(steps)
        .when(!choices.does_nothing(), |body| {
            body.child(line(text::START_OVER, forget_after)).child(div().pt_1().child(on_errors))
        })
        .children(command)
        .child(Label::new(text::OTHER_PROPERTIES).id("others").text_color(muted).pt_2())
}

/// The usual choices, with the present one even if it is not among them.
fn with<T: Copy + PartialEq>(usual: &[T], present: T) -> Vec<T> {
    let extra = (!usual.contains(&present)).then_some(present);
    usual.iter().copied().chain(extra).collect()
}

fn line(name: &'static str, value: impl IntoElement) -> Div {
    h_flex().gap_3().min_h(px(28.)).child(div().w(px(150.)).flex_none().child(name)).child(value)
}

/// A button that shows the present choice and opens the others.
fn menu<T: Copy + PartialEq + 'static>(
    name: &'static str,
    options: Vec<(T, String)>,
    present: T,
    form: &Entity<Properties>,
    set: impl Fn(&mut Choices, T) + 'static,
) -> impl IntoElement {
    let label = options.iter().find(|(option, _)| *option == present);
    let label = label.map_or(String::new(), |(_, label)| label.clone());
    let (form, set) = (form.clone(), Rc::new(set));
    Button::new(name)
        .outline()
        .small()
        .accessibility_label(format!("{name}: {label}"))
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            options.iter().cloned().fold(menu, |menu, (option, label)| {
                let (form, set) = (form.clone(), set.clone());
                menu.item(PopupMenuItem::new(label).checked(option == present).on_click(move |_, _, cx| {
                    form.update(cx, |form, cx| {
                        set(&mut form.choices, option);
                        cx.notify();
                    });
                }))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::{Choices, DAY, MINUTE, set_action};
    use RecoveryAction::{Nothing, Restart, RestartPc};
    use rsvc_core::{
        change::Change,
        model::{OnFailure, RecoveryAction, StartType},
    };

    fn on_failure(actions: &[(RecoveryAction, u32)], forget_after: Option<u32>) -> OnFailure {
        OnFailure { actions: actions.to_vec(), forget_after, on_errors: true }
    }

    #[test]
    fn what_is_not_touched_is_not_changed() {
        for present in [
            on_failure(&[], None),
            on_failure(&[(Restart, 5)], None),
            on_failure(&[(Restart, 0), (Nothing, 7)], Some(0)),
            on_failure(&[(Nothing, 0); 5], Some(12)),
        ] {
            let before = Choices::new(StartType::Manual, &present);
            assert_eq!(before.changes(&before), []);
            let mut after = before.clone();
            after.start_type = StartType::Disabled;
            assert_eq!(after.changes(&before), [Change::SetStartType(StartType::Disabled)]);
        }
    }

    #[test]
    fn the_last_action_counts_for_the_others() {
        let before = Choices::new(StartType::Manual, &on_failure(&[(Restart, 5), (Nothing, 0)], Some(9)));
        let mut after = before.clone();
        set_action(&mut after, 0, RestartPc);
        let expected = on_failure(&[(RestartPc, 5), (Nothing, 0), (Nothing, 0)], Some(9));
        assert_eq!(after.changes(&before), [Change::SetOnFailure(expected)]);
    }

    #[test]
    fn from_nothing_and_back() {
        let before = Choices::new(StartType::Manual, &on_failure(&[], None));
        let mut after = before.clone();
        set_action(&mut after, 1, Restart);
        let expected = on_failure(&[(Nothing, 0), (Restart, MINUTE), (Nothing, 0)], Some(DAY));
        assert_eq!(after.on_failure(), expected);
        set_action(&mut after, 1, Nothing);
        assert_eq!(after.changes(&before), []);

        let before = Choices::new(StartType::Manual, &expected);
        set_action(&mut after, 0, Nothing);
        assert_eq!(after.changes(&before), [Change::SetOnFailure(on_failure(&[], None))]);
    }
}
