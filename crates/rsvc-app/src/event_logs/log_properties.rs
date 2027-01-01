//! The properties of a log, in a window of their own, and what can be chosen about it. Nothing is changed from here: the choices
//! become a change like the others, with its preview.

use crate::{
    event_logs::{EventLogs, changes, changes::LogsEvent, words},
    icons, look,
    properties::{Choice, card, choice_menu, hint, line},
    window::panel,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    change::{Change, Refusal},
    log_change::{LogSettings, LogState, check_settings, default_path, is_always_on, when_full},
    log_properties::{LogProperties, WhenFull},
    logs::{LogName, Place},
    model::Loadable,
    source::SourceError,
};
use rsvc_engine::LogRequest;

/// The log whose properties are shown, and what is known of them.
pub(super) type Shown = Option<(LogName, Loadable<LogProperties>)>;

const MEGABYTE: f64 = 1_048_576.;

/// What the user can choose. Empty until the engine has read the log.
pub(super) struct LogForm {
    log: LogName,
    before: Option<LogState>,
    is_on: bool,
    when_full: WhenFull,
    /// In MB.
    size: Entity<InputState>,
    path: Entity<InputState>,
    _typing: [Subscription; 2],
}

/// "20", "1.5". Without the 4 KB that Windows adds.
fn megabytes(bytes: u64) -> String {
    let text = format!("{:.2}", bytes as f64 / MEGABYTE);
    text.trim_end_matches('0').trim_end_matches('.').into()
}

fn bytes_of(megabytes: &str) -> Option<u64> {
    let text = megabytes.trim().replace(',', ".");
    let is_number = text.chars().all(|c| c.is_ascii_digit() || c == '.') && text.len() <= 12;
    let value: f64 = text.parse().ok().filter(|_| is_number)?;
    Some((value * MEGABYTE) as u64)
}

impl LogForm {
    fn new(log: LogName, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = || cx.new(|cx| InputState::new(window, cx));
        let (size, path) = (input(), input());
        let _typing = [&size, &path].map(|input| {
            cx.subscribe(input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        });
        Self { log, before: None, is_on: true, when_full: WhenFull::Overwrite, size, path, _typing }
    }

    /// Shows what the log is now, unless the user has already chosen something else.
    fn update(&mut self, state: &LogState, window: &mut Window, cx: &mut Context<Self>) {
        if self.before.as_ref() == Some(state) || self.is_touched(cx) {
            return;
        }
        let settings = &state.settings;
        (self.is_on, self.when_full) = (settings.is_on, settings.when_full);
        self.size.update(cx, |input, cx| input.set_value(megabytes(settings.max_bytes), window, cx));
        self.path.update(cx, |input, cx| input.set_value(settings.path.to_string(), window, cx));
        self.before = Some(state.clone());
        cx.notify();
    }

    fn bytes(&self, cx: &App) -> Option<u64> {
        bytes_of(&self.size.read(cx).value())
    }

    /// `None`: what is written is not a size.
    fn wanted(&self, cx: &App) -> Option<LogSettings> {
        Some(LogSettings {
            is_on: self.is_on,
            max_bytes: self.bytes(cx)?,
            when_full: self.when_full,
            path: self.path.read(cx).value().trim().into(),
        })
    }

    /// Also with something wrong: it would be lost.
    fn is_touched(&self, cx: &App) -> bool {
        let Some(before) = &self.before else { return false };
        self.wanted(cx).is_none_or(|wanted| !before.settings.is_same(&wanted))
    }

    /// `None`: nothing is different, or it cannot be done.
    pub(super) fn change(&self, cx: &App) -> Option<Change> {
        let (before, wanted) = (self.before.as_ref()?, self.wanted(cx)?);
        check_settings(&self.log, before, &wanted).is_ok().then_some(Change::SetLog(wanted))
    }

    /// Why what was chosen cannot be done.
    pub(super) fn refusal(&self, cx: &App) -> Option<Refusal> {
        let (before, wanted) = (self.before.as_ref()?, self.wanted(cx)?);
        let refusal = check_settings(&self.log, before, &wanted).err()?;
        // Of the last two there is already a line, whatever is chosen.
        let is_said = matches!(refusal, Refusal::NothingToDo | Refusal::ByPolicy | Refusal::TurnOffFirst);
        (!is_said).then_some(refusal)
    }

    #[cfg(test)]
    pub(super) fn choose(
        &mut self,
        is_on: bool,
        megabytes: &str,
        when_full: WhenFull,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.is_on, self.when_full) = (is_on, when_full);
        self.size.update(cx, |input, cx| input.set_value(megabytes.to_owned(), window, cx));
        cx.notify();
    }
}

/// The settings, each with what changes it.
fn render_form(form: &Entity<LogForm>, cx: &App) -> Option<Div> {
    let shown = form.read(cx);
    let state = shown.before.as_ref()?;
    let policy = state.by_policy;
    let is_always_on = state.settings.is_on && is_always_on(&shown.log);
    let is_on = {
        let form = form.clone();
        Checkbox::new("log-is-on")
            .label(words::STATE_ON)
            .checked(shown.is_on)
            .disabled(policy.is_on || is_always_on)
            .on_change(move |checked: &bool, _: &mut Window, cx: &mut App| {
                form.update(cx, |form, cx| {
                    form.is_on = *checked;
                    cx.notify();
                });
            })
    };
    let size = h_flex()
        .gap_2()
        .child(div().w(px(110.)).debug_selector(|| "log-size".into()).child(
            Input::new(&shown.size).small().disabled(policy.max_bytes).aria_label(words::LARGEST_SIZE),
        ))
        .child(words::MEGABYTES);
    let when = {
        let form = form.clone();
        let options = [WhenFull::Overwrite, WhenFull::Archive, WhenFull::Stop];
        let options = options.map(|value| Choice { value, icon: None, label: when_full(value).into() });
        choice_menu(
            words::WHEN_FULL,
            options.into(),
            shown.when_full,
            move |_| !policy.when_full,
            move |value, _, cx| {
                form.update(cx, |form, cx| {
                    form.when_full = value;
                    cx.notify();
                });
            },
        )
    };
    let usual = default_path(&shown.log);
    let is_elsewhere = !shown.path.read(cx).value().trim().eq_ignore_ascii_case(&usual);
    let back = (is_elsewhere && !policy.path).then(|| {
        let input = shown.path.clone();
        Button::new("log-usual-file")
            .debug_selector(|| "log-usual-file".into())
            .outline()
            .xsmall()
            .label(words::USUAL_FILE)
            .accessibility_label(words::USUAL_FILE)
            .on_click(move |_, window, cx| {
                input.update(cx, |input, cx| input.set_value(usual.clone(), window, cx));
            })
    });
    let file = Input::new(&shown.path).small().disabled(policy.path).aria_label(words::FILE_OF_LOG);
    let file = v_flex()
        .w_full()
        .py_2()
        .gap_2()
        .child(h_flex().justify_between().child(words::FILE_OF_LOG).children(back))
        .child(div().w_full().debug_selector(|| "log-file".into()).child(file));
    let is_any_by_policy = policy.is_on || policy.max_bytes || policy.when_full || policy.path;
    let is_direct_on = state.kind.is_direct() && state.settings.is_on;
    let refusal = shown.refusal(cx).map(|refusal| hint("log-refused", refusal.to_string(), cx));
    let always_on = is_always_on.then(|| hint("log-always-on", Refusal::AlwaysOn.to_string(), cx));
    let hints = [
        (shown.bytes(cx).is_none(), "log-not-a-size", words::NOT_A_SIZE),
        (is_any_by_policy, "log-by-policy", words::BY_POLICY),
        (is_direct_on, "log-direct-first-off", words::DIRECT_FIRST_OFF),
    ];
    let hints =
        hints.into_iter().filter(|(is_said, ..)| *is_said).map(|(_, id, text)| hint(id, text.into(), cx));
    let lines = vec![
        line(words::STATE_OF_LOG, is_on),
        line(words::LARGEST_SIZE, size),
        line(words::WHEN_FULL, when),
        file,
    ];
    Some(
        v_flex()
            .w_full()
            .gap_2()
            .text_sm()
            .child(look::caption(words::SETTINGS, cx).px_0().pt_0())
            .child(card(lines, cx))
            .children(refusal)
            .children(always_on)
            .children(hints),
    )
}

impl EventLogs {
    /// Alt+Enter, and the button.
    pub(super) fn show_open_log_properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A view has none: it is not a log.
        if let Some(log) = self.open_log.clone().filter(|log| !matches!(log.place(), Place::View(_))) {
            self.show_properties(log, window, cx);
        }
    }

    pub(super) fn show_properties(&mut self, log: LogName, window: &mut Window, cx: &mut Context<Self>) {
        self.properties = Some((log.clone(), Loadable::Pending));
        (self.send)(LogRequest::Properties(log.clone()));
        self.form = log.is_log().then(|| {
            cx.emit(LogsEvent::Know(log.clone()));
            let log = log.clone();
            cx.new(|cx| LogForm::new(log, window, cx))
        });
        self.fill_form(cx);
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            window.open_dialog(cx, move |dialog, window, cx| {
                let closed = view.downgrade();
                let height = look::dialog_room(window).min(px(520.));
                let form = view.read(cx).form.clone();
                let clear = form.as_ref().map(|form| {
                    let (view, log) = (view.downgrade(), form.read(cx).log.clone());
                    Button::new("log-properties-clear")
                        .debug_selector(|| "log-properties-clear".into())
                        .outline()
                        .icon(icons::DELETE)
                        .label(words::CLEAR_LOG)
                        .accessibility_label(words::CLEAR_LOG)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.ask_change(log.clone(), Change::ClearLog, 1, cx))
                                .ok();
                        })
                });
                let next = form.as_ref().map(|form| {
                    let (view, log) = (view.downgrade(), form.read(cx).log.clone());
                    let change = form.read(cx).change(cx);
                    div().debug_selector(|| "log-properties-continue".into()).child(
                        look::evident(Button::new("log-properties-continue"), cx)
                            .label(crate::text::CONTINUE)
                            .disabled(change.is_none())
                            .on_click(move |_, _, cx| {
                                let Some(change) = change.clone() else { return };
                                view.update(cx, |this, cx| this.ask_change(log.clone(), change, 1, cx)).ok();
                            }),
                    )
                });
                let footer = DialogFooter::new().w_full().children(clear).child(div().flex_1()).child(
                    Button::new("log-properties-close")
                        .debug_selector(|| "log-properties-close".into())
                        .outline()
                        .label(words::CLOSE)
                        .accessibility_label(words::CLOSE)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                );
                let footer = footer.children(next);
                dialog
                    .title(look::dialog_title(words::PROPERTIES, cx))
                    .close_button(false)
                    .w(px(560.))
                    .margin_top(look::DIALOG_TOP)
                    .bg(cx.theme().popover)
                    .on_close(move |_, window, cx| {
                        closed.update(cx, |this, cx| this.focus(window, cx)).ok();
                    })
                    .child(
                        div()
                            .id("log-properties")
                            .debug_selector(|| "log-properties".into())
                            .max_h(height)
                            .overflow_y_scroll()
                            .child(render(view.read(cx), cx)),
                    )
                    .footer(footer)
            });
        });
        cx.notify();
    }

    /// When the engine says what the log is now.
    pub(super) fn fill_form(&mut self, cx: &mut Context<Self>) {
        self.later(cx, |this, window, cx| {
            let Some(form) = this.form.clone() else { return };
            if let Some(state) = this.state_of(&form.read(cx).log.clone()).cloned() {
                form.update(cx, |form, cx| form.update(&state, window, cx));
            }
        });
    }

    pub(super) fn on_properties(
        &mut self,
        log: LogName,
        properties: Result<LogProperties, SourceError>,
        cx: &mut Context<Self>,
    ) {
        if let Some((shown, known)) = &mut self.properties
            && *shown == log
        {
            *known = Loadable::from(properties);
            cx.notify();
        }
    }

    pub(super) fn render_properties_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        self.open_log.as_ref().filter(|log| !matches!(log.place(), Place::View(_)))?;
        Some(
            Button::new("log-properties-open")
                .debug_selector(|| "log-properties-open".into())
                .outline()
                .icon(icons::PROPERTIES)
                .accessibility_label(words::PROPERTIES)
                .tooltip(words::PROPERTIES_HINT)
                .on_click(cx.listener(|this, _, window, cx| this.show_open_log_properties(window, cx))),
        )
    }
}

/// The menu of a log in the tree. `is_on`: `None` if it is not known.
pub(super) fn fill_menu(
    menu: PopupMenu,
    log: LogName,
    is_on: Option<bool>,
    view: WeakEntity<EventLogs>,
) -> PopupMenu {
    changes::fill_menu(menu, &log, is_on, &view).item(PopupMenuItem::new(words::PROPERTIES).on_click(
        move |_, window, cx| {
            let log = log.clone();
            view.update(cx, |this, cx| this.show_properties(log, window, cx)).ok();
        },
    ))
}

fn render(logs: &EventLogs, cx: &App) -> Div {
    let Some((log, properties)) = &logs.properties else { return v_flex() };
    let form = logs.form.as_ref().and_then(|form| render_form(form, cx));
    let trouble = logs.trouble_of(log).map(|why| look::notice("log-form-failed", why, true, cx));
    let muted = cx.theme().muted_foreground;
    let note = |id: &'static str, text: String| Label::new(text).id(id).text_sm().text_color(muted);
    let column = v_flex().w_full().gap_3().pr_2();
    match properties {
        Loadable::Pending => column.child(note("log-properties-reading", words::READING.into())),
        Loadable::Ready(properties) => {
            let mut boxes = words::properties(log, properties).into_iter();
            let first = boxes.next();
            // The form says the same, and lets change it.
            let has_form = form.is_some();
            let boxes = boxes.filter(|(title, _)| !has_form || *title != words::SETTINGS);
            let boxes = boxes.map(|(title, mut fields)| {
                fields.retain(|(name, _)| !has_form || *name != words::FILE_OF_LOG);
                (title, fields)
            });
            let titled = |(title, fields)| panel::titled(title, fields, cx);
            column.children(first.map(titled)).children(form).children(boxes.map(titled)).children(trouble)
        }
        unreadable => {
            let why = crate::text::loadable(unreadable, |_| String::new());
            column
                .child(look::notice("log-properties-failed", why, true, cx))
                .children(form)
                .children(trouble)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{bytes_of, megabytes};

    #[test]
    fn sizes_are_written_in_megabytes() {
        for (bytes, text) in
            [(20 << 20, "20"), ((20 << 20) + 4096, "20"), (3 << 19, "1.5"), (100 << 20, "100")]
        {
            assert_eq!(megabytes(bytes), text);
        }
        assert_eq!((bytes_of(" 1,5 "), bytes_of("64")), (Some(3 << 19), Some(64 << 20)));
        for bad in ["", "a", "-1", "1 000", "1e9", "nan", "1.2.3", "9999999999999"] {
            assert_eq!(bytes_of(bad), None, "{bad}");
        }
    }
}
