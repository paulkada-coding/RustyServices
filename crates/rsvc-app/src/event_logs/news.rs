//! The line that says that the open log has new events, and the buttons to read it again and to open the Event
//! Viewer of Windows.

use crate::{
    event_logs::{EventLogs, words},
    icons,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    live_region::LiveRegion,
};
use gpui_kit::*;
use rsvc_core::logs::Place;
use rsvc_platform::console;

impl EventLogs {
    /// Reads the open log again, from the newest event.
    pub(crate) fn show_new_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(log) = self.open_log.clone() else {
            return;
        };
        self.open(log.clone(), true, cx);
        self.refresh_info(&log);
        self.table.update(cx, |table, cx| table.scroll_to_row(0, cx));
        // The button goes away: the keyboard needs another place.
        self.focus_table(window, cx);
    }

    fn open_event_viewer(&mut self, cx: &mut Context<Self>) {
        self.help_error = None;
        let (sender, result) = async_channel::bounded(1);
        // It can wait for the user to answer the permission prompt, so it gets a thread of its own.
        std::thread::spawn(move || {
            let _ = sender.send_blocking(console::open_event_viewer());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(problem)) = result.recv().await {
                this.update(cx, |this, cx| {
                    this.help_error = Some(crate::text::cannot_open(&problem));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_refresh(&self, cx: &mut Context<Self>) -> [Button; 2] {
        let refresh = Button::new("logs-refresh")
            .debug_selector(|| "logs-refresh".into())
            .ghost()
            .icon(IconName::RefreshCw)
            .accessibility_label(words::REFRESH)
            .tooltip(words::REFRESH)
            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)));
        let viewer = Button::new("open-event-viewer")
            .debug_selector(|| "open-event-viewer".into())
            .ghost()
            .icon(icons::OPEN_OUTSIDE)
            .accessibility_label(words::OPEN_EVENT_VIEWER)
            .tooltip(words::OPEN_EVENT_VIEWER)
            .on_click(cx.listener(|this, _, _, cx| this.open_event_viewer(cx)));
        [refresh, viewer]
    }

    /// Above the list, which does not move: the events arrive while somebody reads it.
    pub(super) fn render_news(&self, cx: &mut Context<Self>) -> Option<Div> {
        // A file does not change.
        let is_file = self.open_log.as_ref().is_some_and(|log| matches!(log.place(), Place::File(_)));
        if self.new_events == 0 || is_file {
            return None;
        }
        let theme = cx.theme();
        let message = words::new_events(self.new_events, self.is_filtered());
        Some(
            h_flex()
                .debug_selector(|| "new-events".into())
                .w_full()
                .flex_none()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .bg(theme.muted)
                .border_b_1()
                .border_color(theme.border)
                .child(Icon::new(IconName::Info).small().flex_none().text_color(theme.primary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(LiveRegion::new("new-events-message", message).truncate().text_sm()),
                )
                .child(
                    Button::new("show-new-events")
                        .debug_selector(|| "show-new-events".into())
                        .outline()
                        .xsmall()
                        .label(words::SHOW_NEW)
                        .accessibility_label(words::SHOW_NEW)
                        .on_click(cx.listener(|this, _, window, cx| this.show_new_events(window, cx))),
                ),
        )
    }
}
