//! The dialog of the settings: one box for each subject, with the name of a choice on the left and the choice on the
//! right.

use super::MainWindow;
use crate::{look, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, button::Button, dialog::DialogFooter,
    h_flex, label::Label, switch::Switch, v_flex,
};
use gpui_kit::*;
use rsvc_engine::updates::Ask;
use rsvc_platform::{console::Console, replacement::Replacement};

impl MainWindow {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Another program may have changed it since the start.
        self.replace_consoles(None, cx);
        let view = cx.weak_entity();
        // The dialog reads this window, which is busy until the end of the click.
        window.defer(cx, move |window, cx| open(view, window, cx));
    }

    fn console_rows(&self, view: &WeakEntity<Self>, cx: &App) -> Vec<Div> {
        Console::ALL
            .map(|console| {
                let (id, name, opens) = match console {
                    Console::Services => ("replace-services", text::REPLACE_SERVICES, text::SERVICES_OPENS),
                    Console::TaskScheduler => ("replace-tasks", text::REPLACE_TASKS, text::TASKS_OPENS),
                    Console::EventViewer => ("replace-events", text::REPLACE_EVENTS, text::EVENTS_OPENS),
                };
                let wanted = self.can_replace(console);
                let is_on = matches!(self.replacement, Some(Replacement::On(now)) if now.has(console));
                // The name, with the reason when it cannot be chosen.
                let in_words = text::replace_console(console, self.replacement, self.can_change);
                let reason = in_words.strip_prefix(name).map(str::trim).filter(|reason| !reason.is_empty());
                let below = reason
                    .map_or_else(|| opens.to_string(), |reason| reason.trim_matches(['(', ')']).to_string());
                let view = view.clone();
                let switch = Switch::new(id)
                    .accessibility_label(in_words)
                    .checked(is_on)
                    .disabled(wanted.is_none())
                    .on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.replace_consoles(wanted, cx)).ok();
                    });
                line(
                    id,
                    name,
                    Some((below, false)),
                    div().debug_selector(move || id.into()).child(switch),
                    cx,
                )
            })
            .into()
    }

    fn update_rows(&self, view: &WeakEntity<Self>, cx: &App) -> Vec<Div> {
        let (is_possible, is_quiet, automatic) = self.update_choices();
        let is_off = !is_possible || !is_quiet;
        let ask = |view: &WeakEntity<Self>, ask: Ask, cx: &mut App| {
            view.update(cx, |this, cx| this.ask_updates(ask, cx)).ok();
        };
        let switch = Switch::new("check-always")
            .accessibility_label(text::with_reason(text::CHECK_ALWAYS, is_possible))
            .checked(automatic)
            .disabled(is_off)
            .on_click({
                let view = view.clone();
                move |next, _, cx| ask(&view, Ask::Automatic(*next), cx)
            });
        let check = Button::new("check-now")
            .debug_selector(|| "check-now".into())
            .outline()
            .small()
            .label(text::CHECK_NOW)
            .accessibility_label(text::with_reason(text::CHECK_NOW, is_possible))
            .disabled(is_off)
            .on_click({
                let view = view.clone();
                move |_, _, cx| ask(&view, Ask::Check, cx)
            });
        // What the status bar also says, or why nothing can be done here.
        let answer =
            self.updates.status().or_else(|| (!is_possible).then(|| (text::ONLY_INSTALLED.into(), false)));
        vec![
            line(
                "check-always-name",
                text::CHECK_ALWAYS,
                None,
                div().debug_selector(|| "check-always".into()).child(switch),
                cx,
            ),
            line("version", text::version(), answer, check, cx),
        ]
    }
}

/// A line of a box: what it is about, what there is to know about it, and the choice.
fn line(
    id: &'static str,
    name: impl Into<SharedString>,
    below: Option<(String, bool)>,
    choice: impl IntoElement,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let below = below.map(|(text, is_trouble)| {
        let color = if is_trouble { theme.danger } else { theme.muted_foreground };
        Label::new(text).id((id, 1_usize)).text_xs().text_color(color)
    });
    let name = v_flex().flex_1().min_w_0().child(Label::new(name.into()).id((id, 0_usize))).children(below);
    h_flex().w_full().px_3().py_2().gap_3().justify_between().child(name).child(choice)
}

/// A title and its lines in a box.
fn section(title: &'static str, lines: Vec<Div>, cx: &App) -> Div {
    let border = cx.theme().border;
    let lines = lines
        .into_iter()
        .enumerate()
        .map(|(ix, line)| if ix == 0 { line } else { line.border_t_1().border_color(border) });
    let frame = v_flex().border_1().border_color(border).rounded(cx.theme().radius).children(lines);
    v_flex().child(look::caption(title, cx).px_0()).child(frame)
}

fn open(view: WeakEntity<MainWindow>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let Some(main) = view.upgrade() else { return dialog };
        let main = main.read(cx);
        let content = v_flex()
            .text_sm()
            .gap_2()
            .child(section(text::WINDOWS_TOOLS, main.console_rows(&view, cx), cx))
            .child(section(text::UPDATES, main.update_rows(&view, cx), cx));
        let close = Button::new("close-settings").outline().label(text::CLOSE);
        dialog
            .title(look::dialog_title(text::SETTINGS, cx))
            .close_button(false)
            .w(px(520.))
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            .on_ok(|_, _, _| false)
            .child(look::dialog_body(content, window, cx))
            .footer(DialogFooter::new().child(close.on_click(|_, window, cx| window.close_dialog(cx))))
    });
}
