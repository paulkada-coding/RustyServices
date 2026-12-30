//! The logs that a view could not read: a yellow button in the bar with how many they are, and which and why in a dialog.

use crate::{
    event_logs::{EventLogs, library_words, words},
    look,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, WindowExt as _, button::Button, dialog::DialogFooter, label::Label,
    v_flex,
};
use gpui_kit::*;

impl EventLogs {
    pub(super) fn render_refused(&self, cx: &mut Context<Self>) -> Option<Button> {
        let count = self.refused.len();
        (count > 0).then(|| {
            let message = library_words::refused(count);
            let button = Button::new("refused-logs")
                .debug_selector(|| "refused-logs".into())
                .accessibility_label(message.clone())
                .tooltip(message)
                .on_click(cx.listener(|this, _, window, cx| this.show_refused(window, cx)));
            look::calling(button, cx)
                .icon(Icon::new(IconName::TriangleAlert).text_color(cx.theme().warning))
                .label(words::number(count as u64))
        })
    }

    fn show_refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            window.open_dialog(cx, move |dialog, window, cx| {
                let closed = view.downgrade();
                let footer = DialogFooter::new().w_full().child(div().flex_1()).child(
                    Button::new("refused-close")
                        .debug_selector(|| "refused-close".into())
                        .outline()
                        .label(words::CLOSE)
                        .accessibility_label(words::CLOSE)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                );
                let logs = view.read(cx);
                let title = look::dialog_title(library_words::refused(logs.refused.len()), cx);
                let muted = cx.theme().muted_foreground;
                let lines = logs.refused.iter().enumerate().map(|(ix, (log, problem))| {
                    let name = Label::new(logs.place_name(log)).id(("refused-name", ix));
                    let why = Label::new(problem.to_string()).id(("refused-why", ix));
                    v_flex()
                        .debug_selector(move || format!("refused-log-{ix}"))
                        .w_full()
                        .child(name.selectable(true).text_sm().font_weight(FontWeight::MEDIUM))
                        .child(why.selectable(true).text_sm().text_color(muted))
                });
                let lines = v_flex().w_full().gap_3().children(lines);
                dialog
                    .title(title)
                    .close_button(false)
                    .w(px(560.))
                    .margin_top(look::DIALOG_TOP)
                    .bg(cx.theme().popover)
                    .on_close(move |_, window, cx| {
                        closed.update(cx, |this, cx| this.focus(window, cx)).ok();
                    })
                    .child(look::dialog_body(lines, window, cx))
                    .footer(footer)
            });
        });
    }
}
