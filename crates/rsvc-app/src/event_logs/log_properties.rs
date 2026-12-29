//! The properties of a log, in a window of their own. Only to read.

use crate::{
    event_logs::{EventLogs, words},
    icons, look,
    window::panel,
};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    button::Button,
    dialog::DialogFooter,
    label::Label,
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    log_properties::LogProperties,
    logs::{LogName, Place},
    model::Loadable,
    source::SourceError,
};
use rsvc_engine::LogRequest;

/// The log whose properties are shown, and what is known of them.
pub(super) type Shown = Option<(LogName, Loadable<LogProperties>)>;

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
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            window.open_dialog(cx, move |dialog, window, cx| {
                let closed = view.downgrade();
                let height = look::dialog_room(window).min(px(520.));
                let footer = DialogFooter::new().w_full().child(div().flex_1()).child(
                    Button::new("log-properties-close")
                        .debug_selector(|| "log-properties-close".into())
                        .outline()
                        .label(words::CLOSE)
                        .accessibility_label(words::CLOSE)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                );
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
                            .child(render(&view.read(cx).properties, cx)),
                    )
                    .footer(footer)
            });
        });
        cx.notify();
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

/// The menu of a log in the tree.
pub(super) fn fill_menu(menu: PopupMenu, log: Option<LogName>, view: WeakEntity<EventLogs>) -> PopupMenu {
    // A menu without lines is not opened: a folder has none.
    let Some(log) = log.filter(|log| !matches!(log.place(), Place::View(_))) else { return menu };
    menu.item(PopupMenuItem::new(words::PROPERTIES).on_click(move |_, window, cx| {
        let log = log.clone();
        view.update(cx, |this, cx| this.show_properties(log, window, cx)).ok();
    }))
}

fn render(shown: &Shown, cx: &App) -> Div {
    let Some((log, properties)) = shown else { return v_flex() };
    let muted = cx.theme().muted_foreground;
    let note = |id: &'static str, text: String| Label::new(text).id(id).text_sm().text_color(muted);
    let column = v_flex().w_full().gap_3().pr_2();
    match properties {
        Loadable::Pending => column.child(note("log-properties-reading", words::READING.into())),
        Loadable::Ready(properties) => {
            let boxes = words::properties(log, properties);
            column
                .children(boxes.into_iter().map(|(title, fields)| panel::titled(title, fields, cx)))
                .child(note("log-properties-note", words::PROPERTIES_ONLY_READ.into()))
        }
        unreadable => {
            let why = crate::text::loadable(unreadable, |_| String::new());
            column.child(look::notice("log-properties-failed", why, true, cx))
        }
    }
}
