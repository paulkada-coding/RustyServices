//! The button that reads the open log again, which says how many events are new, and the one that opens the Event
//! Viewer of Windows.

use crate::{
    event_logs::{EventLogs, words},
    icons, look,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName,
    button::{Button, ButtonVariants as _},
    live_region::LiveRegion,
};
use gpui_kit::*;
use rsvc_core::logs::Place;
use rsvc_platform::console;

impl EventLogs {
    /// The button, or F5 while there are new events: the list starts again from the newest one.
    fn refresh_from_button(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_news = self.has_news();
        self.refresh(cx);
        if had_news {
            self.table.update(cx, |table, cx| table.scroll_to_row(0, cx));
            self.focus_table(window, cx);
        }
    }

    fn has_news(&self) -> bool {
        // A file does not change.
        let is_file = self.open_log.as_ref().is_some_and(|log| matches!(log.place(), Place::File(_)));
        self.new_events > 0 && !is_file
    }

    fn open_event_viewer(&mut self, cx: &mut Context<Self>) {
        self.help_error = None;
        let (sender, result) = async_channel::bounded(1);
        // It can wait for the user to answer the permission prompt, so it gets a thread of its own.
        std::thread::spawn(move || {
            let _ = sender.send_blocking(console::open(console::Console::EventViewer));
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

    /// The list does not move when events arrive, because somebody may be reading it: the button turns yellow, with their number.
    pub(super) fn render_refresh(&self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let news = self.has_news().then(|| words::new_events(self.new_events, self.is_filtered()));
        let icon = Icon::new(IconName::RefreshCw);
        let hint = match &news {
            Some(news) => format!("{}: {news}", words::REFRESH),
            None => words::REFRESH.to_owned(),
        };
        let refresh = Button::new("logs-refresh")
            .debug_selector(|| "logs-refresh".into())
            .accessibility_label(hint.clone())
            .tooltip(hint)
            .on_click(cx.listener(|this, _, window, cx| this.refresh_from_button(window, cx)));
        let refresh = match news {
            None => refresh.ghost().icon(icon).into_any_element(),
            Some(news) => {
                let button = look::calling(refresh, cx)
                    .icon(icon.text_color(cx.theme().warning))
                    .label(words::number(self.new_events as u64));
                // A screen reader says the news when they arrive; who sees has the number.
                let spoken = LiveRegion::new("new-events-message", news);
                div()
                    .debug_selector(|| "new-events".into())
                    .relative()
                    .flex_none()
                    .child(button)
                    .child(div().absolute().size(px(1.)).overflow_hidden().opacity(0.).child(spoken))
                    .into_any_element()
            }
        };
        let viewer = Button::new("open-event-viewer")
            .debug_selector(|| "open-event-viewer".into())
            .ghost()
            .icon(icons::OPEN_OUTSIDE)
            .accessibility_label(words::OPEN_EVENT_VIEWER)
            .tooltip(words::OPEN_EVENT_VIEWER)
            .on_click(cx.listener(|this, _, _, cx| this.open_event_viewer(cx)));
        [refresh, viewer.into_any_element()]
    }
}
