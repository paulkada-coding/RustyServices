//! "Save events": the window to choose format and content, and the progress of the saving.

#![expect(dead_code, reason = "only the frame: the page is still to be written")]

use gpui_kit::*;
use rsvc_core::{
    event_filter::Query,
    event_view::EventColumn,
    logs::{LogKind, LogName},
};
use rsvc_engine::{LogAnswer, LogJob};
use std::{rc::Rc, sync::Arc};

/// What is in the tab when the user asks to save.
#[derive(Clone, Debug)]
pub struct ToSave {
    pub log: LogName,
    /// As it is called in the tree: the file gets its name.
    pub name: String,
    pub kind: LogKind,
    pub query: Option<Arc<Query>>,
    /// By number. Empty: "Chosen events" is not offered.
    pub chosen: Vec<u64>,
    /// Those shown, in their order.
    pub columns: Vec<EventColumn>,
}

pub struct Saver {
    ask: Rc<dyn Fn(LogJob)>,
}

impl Saver {
    pub fn new(ask: Rc<dyn Fn(LogJob)>, _cx: &mut Context<Self>) -> Self {
        Self { ask }
    }

    /// Opens the window.
    pub fn open(&mut self, _what: ToSave, _window: &mut Window, cx: &mut Context<Self>) {
        let _ = &self.ask;
        cx.notify();
    }

    /// Only the answers about saving.
    pub fn apply(&mut self, _answer: LogAnswer, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// Added to the status bar; `true` for a problem.
    pub fn status(&self) -> Option<(String, bool)> {
        None
    }
}
