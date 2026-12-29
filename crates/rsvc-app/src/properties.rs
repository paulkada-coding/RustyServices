//! What can be chosen about a service: how it starts, the account it runs as, and what Windows does if it fails. Nothing is changed from here: the
//! choices become a change like the others, with its preview.

use crate::{icons, look, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Side, Sizable as _, WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    menu::{DropdownMenu as _, PopupMenuItem},
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    account::{self, AccountKind},
    change::{self, Change, Refusal, START_TYPES},
    model::{Loadable, OnFailure, RecoveryAction, ServiceName, Snapshot, StartType},
    row::{EntryId, EntryKind, start_text},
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
    /// `None`: one that cannot be changed.
    account: Option<AccountKind>,
    /// What is written as the name of the user.
    user: String,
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
            account: None,
            user: String::new(),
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

    /// What is different from `before`, except the account, which depends on the service.
    fn changes(&self, before: &Self) -> Vec<Change> {
        let start_type =
            (self.start_type != before.start_type).then_some(Change::SetStartType(self.start_type));
        let before = Self {
            start_type: self.start_type,
            account: self.account,
            user: self.user.clone(),
            ..before.clone()
        };
        let on_failure = (*self != before).then(|| Change::SetOnFailure(self.on_failure()));
        start_type.into_iter().chain(on_failure).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Failure,
}

impl Page {
    const ALL: [Self; 2] = [Self::General, Self::Failure];

    fn name(self) -> &'static str {
        match self {
            Self::General => text::GENERAL,
            Self::Failure => text::IF_IT_FAILS,
        }
    }
}

pub struct Properties {
    page: Page,
    /// What it runs. This app does not change it.
    program: String,
    service: ServiceName,
    name: Arc<str>,
    /// Has to be told apart from "nothing can be chosen", which has its reasons in the details.
    can_set_start: bool,
    can_set_failure: bool,
    can_set_account: Result<(), Refusal>,
    /// The present one.
    account: String,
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
        let mut choices = Choices::new(config.start_type, &recovery.on_failure);
        choices.account = AccountKind::of(&config.account, name);
        if choices.account == Some(AccountKind::User) {
            choices.user = config.account.clone();
        }
        Some(Self {
            page: Page::General,
            program: config.command.clone(),
            service: name.clone(),
            can_set_account: change::can_set_account(snapshot, &entry),
            account: config.account.clone(),
            name: service.status.display_name.clone(),
            can_set_start,
            can_set_failure: offers.on_failure,
            command: recovery.command,
            before: choices.clone(),
            choices,
        })
    }

    pub fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    /// Empty also when the name of the user is not complete.
    pub fn changes(&self) -> Vec<Change> {
        let mut changes = self.choices.changes(&self.before);
        if let (Ok(()), Some(kind)) = (&self.can_set_account, self.choices.account) {
            let pc = std::env::var("COMPUTERNAME").unwrap_or_default();
            let wanted = kind.account(&self.service);
            let wanted = wanted.unwrap_or_else(|| account::from_text(&self.choices.user, &pc));
            if AccountKind::of(&wanted, &self.service) != Some(kind) {
                return Vec::new();
            } else if !account::is_same(&wanted, &self.account, &self.service) {
                changes.push(Change::SetAccount(wanted));
            }
        }
        changes
    }

    #[cfg(test)]
    pub fn choose_account(&mut self, kind: AccountKind, user: &str) {
        self.choices.account = Some(kind);
        self.choices.user = user.into();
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
    let user = cx.new(|cx| {
        let present = form.read(cx).choices.user.clone();
        InputState::new(window, cx).placeholder(text::USER_EXAMPLE).default_value(present)
    });
    let written = form.downgrade();
    let typing = cx.subscribe(&user, move |user, event, cx| {
        if matches!(event, InputEvent::Change) {
            let name = user.read(cx).value().to_string();
            written
                .update(cx, |form, cx| {
                    form.choices.user = name;
                    cx.notify();
                })
                .ok();
        }
    });
    let (shown, preview) = (form.clone(), Rc::new(preview));
    window.open_dialog(cx, move |dialog, window, cx| {
        // It lasts as long as the dialog.
        let _ = &typing;
        let properties = shown.read(cx);
        let changes = properties.changes();
        let (entry, preview) = (EntryId::Service(properties.service.clone()), preview.clone());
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
        let page = match properties.page {
            Page::General => general(properties, &shown, &user, cx),
            Page::Failure => failure(properties, &shown, cx),
        };
        dialog
            .title(look::dialog_heading(
                heading(
                    EntryKind::Service,
                    text::properties_of(&properties.name),
                    Some(properties.service.to_string()),
                    cx,
                ),
                cx,
            ))
            .close_button(false)
            .w(px(560.))
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            .on_ok(|_, _, _| false)
            // The buttons do not move when another page is shown.
            .child(look::dialog_body(
                v_flex().gap_3().text_sm().child(tabs(properties, &shown)).child(page.min_h(px(258.))),
                window,
                cx,
            ))
            .footer(footer)
    });
    form
}

/// A large icon, what the window is about and, for an entry that exists, the name for the programs.
pub fn heading(kind: EntryKind, title: String, name: Option<String>, cx: &App) -> Div {
    let theme = cx.theme();
    let icon = Icon::new(icons::kind(kind)).size_6().text_color(theme.muted_foreground);
    let name = name.map(|name| {
        Label::new(name)
            .id("name-of-entry")
            .text_xs()
            .font_weight(FontWeight::NORMAL)
            .text_color(theme.muted_foreground)
    });
    let names = v_flex().min_w_0().gap_1().child(Label::new(title).id("properties-of")).children(name);
    let ground = h_flex().size_10().flex_none().justify_center().rounded(theme.radius).bg(theme.muted);
    h_flex().gap_3().pr_6().child(ground.child(icon)).child(names)
}

fn tabs(properties: &Properties, form: &Entity<Properties>) -> TabBar {
    let form = form.clone();
    let tabs = Page::ALL.map(|page| Tab::new().label(page.name()).aria_label(page.name()));
    TabBar::new("pages")
        .underline()
        .selected_index(properties.page as usize)
        .children(tabs)
        .on_click(move |ix: &usize, _, cx| form.update(cx, |form, cx| form.show(Page::ALL[*ix], cx)))
}

/// The account, with the name and the hints that it needs.
fn account_lines(
    properties: &Properties,
    form: &Entity<Properties>,
    user: &Entity<InputState>,
    cx: &App,
) -> Vec<Div> {
    let kind = match (&properties.can_set_account, properties.choices.account) {
        (Ok(()), Some(kind)) => kind,
        (reason, _) => {
            let present = words::account(&properties.account, &properties.service);
            let reason = reason.as_ref().err().map(|reason| hint("account-reason", reason.to_string(), cx));
            let present = Label::new(present).id("account");
            return vec![line(text::RUNS_AS, v_flex().items_end().child(present).children(reason))];
        }
    };
    let options = AccountKind::ALL.map(|kind| Choice {
        value: kind,
        icon: Some(icons::account(kind)),
        label: text::account_kind(kind).into(),
    });
    let choice =
        menu(text::RUNS_AS, options.into(), kind, form, |choices, kind| choices.account = Some(kind));
    let mut lines = vec![line(text::RUNS_AS, choice)];
    if kind == AccountKind::User {
        let name = div()
            .w(px(250.))
            .debug_selector(|| "user".into())
            .child(Input::new(user).small().aria_label(text::USER_NAME));
        let hints = [("user-hint", text::USER_HINT), ("password-hint", text::PASSWORD_HINT)];
        let hints = hints.map(|(id, text)| hint(id, text.into(), cx));
        let hints = v_flex().pb_2().gap_1().children(hints);
        lines.push(v_flex().child(line(text::USER_NAME, name)).child(hints));
    }
    lines
}

fn general(properties: &Properties, form: &Entity<Properties>, user: &Entity<InputState>, cx: &App) -> Div {
    let choices = &properties.choices;
    let start_type = if properties.can_set_start {
        let options = START_TYPES.map(|start_type| Choice {
            value: start_type,
            icon: Some(icons::start_type(start_type)),
            label: start_text(start_type, false).into(),
        });
        menu(text::START_TYPE, options.into(), choices.start_type, form, |choices, start_type| {
            choices.start_type = start_type;
        })
        .into_any_element()
    } else {
        Label::new(start_text(choices.start_type, false)).id("start-type").into_any_element()
    };
    let mut lines = vec![line(text::START_TYPE, start_type)];
    lines.extend(account_lines(properties, form, user, cx));
    let program = Label::new(properties.program.clone()).id("program").selectable(true).text_xs();
    let program = div().max_w(px(340.)).text_color(cx.theme().muted_foreground).child(program);
    v_flex().gap_3().child(card(lines, cx)).child(card(vec![line(text::FIELD_COMMAND, program).py_2()], cx))
}

fn failure(properties: &Properties, form: &Entity<Properties>, cx: &App) -> Div {
    let choices = &properties.choices;
    if !properties.can_set_failure {
        let reason = Label::new(text::FAILURE_NOT_KNOWN).id("failure-reason");
        return v_flex().child(reason.text_color(cx.theme().muted_foreground));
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
        let actions = actions.into_iter().map(|action| Choice {
            value: action,
            icon: Some(icons::recovery(action)),
            label: words::recovery_action(action).into(),
        });
        let name = text::FAILURES[ix];
        let what = menu(name, actions.collect(), action, form, move |choices, action| {
            set_action(choices, ix, action);
        });
        let when = (action != RecoveryAction::Nothing).then(|| {
            let options = with(&DELAYS, delay).into_iter();
            let options =
                options.map(|delay| Choice { value: delay, icon: None, label: text::delay(delay).into() });
            menu(text::FAILURE_DELAYS[ix], options.collect(), delay, form, move |choices, delay| {
                choices.steps[ix].1 = delay;
            })
        });
        line(name, h_flex().gap_2().child(what).children(when))
    });
    let mut lines: Vec<Div> = steps.collect();
    if !choices.does_nothing() {
        let options = with(&FORGET_AFTER, choices.forget_after).into_iter();
        let options =
            options.map(|time| Choice { value: time, icon: None, label: text::forget_after(time).into() });
        let present = choices.forget_after;
        let forget_after = menu(text::START_OVER, options.collect(), present, form, |choices, time| {
            choices.forget_after = time;
        });
        lines.push(line(text::START_OVER, forget_after));
        let form = form.clone();
        let on_errors = Checkbox::new("on-errors")
            .label(text::ON_ERRORS)
            .checked(choices.on_errors)
            .on_change(move |checked: &bool, _: &mut Window, cx: &mut App| {
                form.update(cx, |form, cx| {
                    form.choices.on_errors = *checked;
                    cx.notify();
                });
            });
        lines.push(h_flex().min_h(LINE).child(on_errors));
    }
    let command = (!properties.command.is_empty())
        .then(|| hint("command", text::its_command(&properties.command), cx).px_1());
    v_flex().gap_3().child(card(lines, cx)).children(command)
}

/// The usual choices, with the present one even if it is not among them.
pub fn with<T: Copy + PartialEq>(usual: &[T], present: T) -> Vec<T> {
    let extra = (!usual.contains(&present)).then_some(present);
    usual.iter().copied().chain(extra).collect()
}

pub const LINE: Pixels = px(42.);

/// Lines about the same thing, in a box with a thin line between them.
pub fn card(lines: Vec<Div>, cx: &App) -> Div {
    let theme = cx.theme();
    let lines = lines.into_iter().enumerate();
    v_flex()
        .w_full()
        .px_3()
        .rounded(theme.radius)
        .bg(theme.table_even)
        .border_1()
        .border_color(theme.border)
        .children(
            lines.map(|(ix, line)| line.when(ix > 0, |line| line.border_t_1().border_color(theme.border))),
        )
}

/// The name on the left, what can be chosen on the right.
pub fn line(name: &'static str, value: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .justify_between()
        .gap_4()
        .min_h(LINE)
        .child(div().flex_none().child(name))
        .child(div().min_w_0().child(value))
}

/// Screen readers tell the texts apart by their identifier.
pub fn hint(id: &'static str, text: String, cx: &App) -> Label {
    Label::new(text).id(id).text_xs().text_color(cx.theme().muted_foreground)
}

pub struct Choice<T> {
    pub value: T,
    pub icon: Option<assets::IconName>,
    pub label: SharedString,
}

fn menu<T: Copy + PartialEq + 'static>(
    name: &'static str,
    options: Vec<Choice<T>>,
    present: T,
    form: &Entity<Properties>,
    set: impl Fn(&mut Choices, T) + 'static,
) -> impl IntoElement {
    let form = form.clone();
    choice_menu(
        name,
        options,
        present,
        |_| true,
        move |value, _, cx| {
            form.update(cx, |form, cx| {
                set(&mut form.choices, value);
                cx.notify();
            });
        },
    )
}

/// A button that shows the present choice and opens the others. Those that are not possible are switched off.
pub fn choice_menu<T: Copy + PartialEq + 'static>(
    name: &'static str,
    options: Vec<Choice<T>>,
    present: T,
    is_possible: impl Fn(T) -> bool + 'static,
    set: impl Fn(T, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let shown = options.iter().find(|option| option.value == present);
    let (icon, label) = shown.map_or((None, SharedString::default()), |it| (it.icon, it.label.clone()));
    let set = Rc::new(set);
    Button::new(name)
        .outline()
        .small()
        .accessibility_label(format!("{name}: {label}"))
        .when_some(icon, |button, icon| button.icon(Icon::new(icon)))
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            // On the left there are the icons.
            options.iter().fold(menu.check_side(Side::Right), |menu, option| {
                let (set, value) = (set.clone(), option.value);
                let item = PopupMenuItem::new(option.label.clone()).checked(value == present);
                let item = item.when_some(option.icon, |item, icon| item.icon(Icon::new(icon)));
                let item = item.disabled(!is_possible(value));
                menu.item(item.on_click(move |_, window, cx| set(value, window, cx)))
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
