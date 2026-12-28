//! From a service or a task to its events: the log opens with a filter already made.

use crate::event_logs::{EventLogs, filter::FilterDraft};
use gpui_kit::*;
use rsvc_core::{
    event_about::About,
    event_filter::{Filter, Query},
    logs::{LogName, Node},
};
use std::{collections::HashSet, rc::Rc, sync::Arc};

impl EventLogs {
    /// Takes the place of the filter that the log had: the line above the list says which one is there.
    pub fn show_about(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        let log = about.log();
        let query = Query::Fields(Filter { about: Some(about.clone()), ..Default::default() });
        let draft = FilterDraft { about: Some(about), ..Default::default() };
        self.filters.insert(log.clone(), super::LogFilter { query: Arc::new(query), draft, refused: None });
        Rc::make_mut(&mut self.filtered_logs).insert(log.clone());
        // Before anything that looks at what is chosen in the tree, or that would open the log of before.
        self.open(log.clone(), false, cx);
        self.to_reveal = Some(log);
        self.filter.update(cx, |filter, cx| filter.set_value("", window, cx));
        self.rebuild_tree(cx);
        self.focus_table(window, cx);
    }

    /// Whether the open log is filtered only by a task.
    pub(super) fn is_history(&self) -> bool {
        let query = self.open_log.as_ref().and_then(|log| self.filters.get(log)).map(|filter| &*filter.query);
        let Some(Query::Fields(filter)) = query else { return false };
        let only = Filter { about: filter.about.clone(), ..Default::default() };
        matches!(only.about, Some(About::Task(_))) && *filter == only
    }

    /// Opens the folders around the log to show. Whether the tree has to scroll to it.
    pub(super) fn reveal(&mut self, all: &[Node]) -> bool {
        let is_there = self.to_reveal.as_ref().is_some_and(|log| open_folders(all, log, &mut self.expanded));
        if is_there {
            self.forget_revealed();
        }
        is_there
    }

    /// While the logs are being read some leave the tree, and the others move: until then it is brought back into sight.
    pub(super) fn forget_revealed(&mut self) {
        if self.logs.iter().all(|log| !log.info.is_pending()) {
            self.to_reveal = None;
        }
    }
}

/// Whether the log is there.
fn open_folders(nodes: &[Node], log: &LogName, expanded: &mut HashSet<String>) -> bool {
    nodes.iter().any(|node| match node {
        Node::Leaf { log: leaf, .. } => leaf == log,
        Node::Folder { id, children, .. } => {
            let is_there = open_folders(children, log, expanded);
            if is_there {
                expanded.insert(id.clone());
            }
            is_there
        }
    })
}
