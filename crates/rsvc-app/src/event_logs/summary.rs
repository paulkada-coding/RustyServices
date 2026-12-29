//! The page "Summary": what happened on this PC, and the size of the logs.

#![expect(dead_code, reason = "only the frame: the page is still to be written")]

use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{event_library::Seen, logs::Log};
use rsvc_engine::{LogAnswer, LogJob};
use std::rc::Rc;

/// What the page asks to the tab.
#[derive(Clone, Debug, PartialEq)]
pub enum SummaryEvent {
    /// Opens a log, a view or a file.
    Open(rsvc_core::logs::LogName),
    /// Opens the events of one line of the summary: only this level, source and number, in this log.
    OpenKind { log: rsvc_core::logs::LogName, filter: Box<rsvc_core::event_filter::Filter> },
}

pub struct SummaryPage {
    ask: Rc<dyn Fn(LogJob)>,
    logs: Vec<Log>,
    seen: Vec<Seen>,
    is_shown: bool,
}

impl EventEmitter<SummaryEvent> for SummaryPage {}

impl SummaryPage {
    pub fn new(ask: Rc<dyn Fn(LogJob)>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { ask, logs: Vec::new(), seen: Vec::new(), is_shown: false }
    }

    /// The page comes into view. The first time it reads everything.
    pub fn on_show(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.is_shown, true) {
            self.refresh(cx);
        }
    }

    /// `F5`.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        (self.ask)(LogJob::Summary {
            summary: 1,
            logs: rsvc_core::event_library::administrative(&self.logs),
        });
        cx.notify();
    }

    /// Every time that something new is known of the logs, also of only some.
    pub fn set_logs(&mut self, logs: &[Log], cx: &mut Context<Self>) {
        self.logs = logs.to_vec();
        cx.notify();
    }

    pub fn set_seen(&mut self, seen: &[Seen], cx: &mut Context<Self>) {
        self.seen = seen.to_vec();
        cx.notify();
    }

    /// Only the answers about the summary and the sizes.
    pub fn apply(&mut self, _answer: LogAnswer, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// Left side of the status bar while the page is shown; `true` for a problem.
    pub fn status(&self) -> Vec<(String, bool)> {
        Vec::new()
    }
}

impl Render for SummaryPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().debug_selector(|| "event-summary".into()).when(self.seen.is_empty(), |page| page)
    }
}
