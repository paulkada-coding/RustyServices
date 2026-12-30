//! The tree of logs on the left side of the Event logs tab: filtering by name, building widget items, and
//! drawing each folder and leaf with its count, off state or lock icon.

use crate::{
    event_logs::{
        library_tree::{self, Item},
        words,
    },
    icons, look,
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, h_flex,
    list::ListItem,
    tree::{TreeEntry, TreeItem},
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    logs::{LogInfo, LogName, Node},
    model::Loadable,
    text::fold,
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

const FOLDER_PREFIX: &str = "f:";
const LEAF_PREFIX: &str = "l:";

pub fn folder_item_id(id: &str) -> SharedString {
    format!("{FOLDER_PREFIX}{id}").into()
}

pub fn leaf_item_id(log: &LogName) -> SharedString {
    format!("{LEAF_PREFIX}{}", log.0).into()
}

pub fn folder_id_of(item_id: &str) -> Option<&str> {
    item_id.strip_prefix(FOLDER_PREFIX)
}

pub fn log_of_entry(entry: &TreeEntry) -> Option<LogName> {
    entry.item().id.as_ref().strip_prefix(LEAF_PREFIX).map(|name| LogName(name.into()))
}

/// Filters `nodes` by space-separated words matched against the full log name, ignoring case and accents.
pub fn filter_nodes(nodes: &[Node], query: &str) -> Vec<Node> {
    let words: Vec<String> = fold(query).split_whitespace().map(Into::into).collect();
    if words.is_empty() {
        return nodes.to_vec();
    }
    filter_with_words(nodes, &words)
}

fn filter_with_words(nodes: &[Node], words: &[String]) -> Vec<Node> {
    let mut kept = Vec::new();
    for node in nodes {
        match node {
            Node::Folder { id, label, children } => {
                let children = filter_with_words(children, words);
                if !children.is_empty() {
                    kept.push(Node::Folder { id: id.clone(), label: label.clone(), children });
                }
            }
            Node::Leaf { label, log } => {
                let folded = fold(&log.0);
                if words.iter().all(|word| folded.contains(word)) {
                    kept.push(Node::Leaf { label: label.clone(), log: log.clone() });
                }
            }
        }
    }
    kept
}

/// Converts pure tree nodes into `TreeItem`s. When `expand_all` is true (during a search), every folder opens.
pub fn to_items(nodes: &[Node], expanded: &HashSet<String>, expand_all: bool) -> Vec<TreeItem> {
    nodes
        .iter()
        .map(|node| match node {
            Node::Folder { id, label, children } => TreeItem::new(folder_item_id(id), label.clone())
                .folder(true)
                .expanded(expand_all || expanded.contains(id))
                .children(to_items(children, expanded, expand_all)),
            Node::Leaf { label, log } => TreeItem::new(leaf_item_id(log), label.clone()),
        })
        .collect()
}

/// Draws one row of the tree: folder arrow + icon, or log name with its filter mark, event count, "off" or
/// lock icon. A row that is not a log has its own icon, and its mark when its id is in `marked`.
pub fn render_item(
    ix: usize,
    entry: &TreeEntry,
    is_selected: bool,
    infos: &Rc<HashMap<LogName, Loadable<LogInfo>>>,
    filtered: &Rc<HashSet<LogName>>,
    marked: &Rc<HashSet<SharedString>>,
    cx: &App,
) -> ListItem {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let indent = px(entry.depth() as f32 * 14. + 6.);

    let mut leaf_a11y = None;
    let row = if entry.is_folder() {
        let chevron = if entry.is_expanded() { IconName::ChevronDown } else { IconName::ChevronRight };
        let folder = if entry.is_expanded() { IconName::FolderOpen } else { IconName::Folder };
        h_flex()
            .w_full()
            .gap_1()
            .items_center()
            .child(Icon::new(chevron).xsmall().flex_none().text_color(muted))
            .child(Icon::new(folder).xsmall().flex_none().text_color(muted))
            .child(div().flex_1().min_w_0().truncate().text_sm().child(entry.item().label.clone()))
    } else if let Some(icon) = library_icon(&entry.item().id) {
        let is_filtered = marked.contains(&entry.item().id);
        leaf_a11y = Some(words::tree_leaf_a11y(&entry.item().label, None, is_filtered));
        let filter_mark = is_filtered.then(|| {
            div()
                .debug_selector(move || format!("log-filtered-{ix}"))
                .flex_none()
                .child(Icon::new(icons::FILTER).xsmall().text_color(theme.primary))
        });
        h_flex()
            .w_full()
            .gap_1()
            .items_center()
            .child(Icon::new(icon).xsmall().flex_none().text_color(muted))
            .child(div().flex_1().min_w_0().truncate().text_sm().child(entry.item().label.clone()))
            .children(filter_mark)
    } else {
        let log = log_of_entry(entry);
        let info = log.as_ref().and_then(|log| infos.get(log));
        let is_filtered = log.as_ref().is_some_and(|log| filtered.contains(log));
        leaf_a11y = Some(words::tree_leaf_a11y(&entry.item().label, info, is_filtered));
        let (is_off, is_denied, count) = match info {
            Some(Loadable::Denied) => (false, true, None),
            Some(Loadable::Ready(info)) => {
                let denied = matches!(info.events, Loadable::Denied);
                let count = match info.events {
                    Loadable::Ready(count) => Some(words::number(count)),
                    Loadable::Failed(_) => Some(words::UNKNOWN.to_owned()),
                    Loadable::Pending | Loadable::Denied => None,
                };
                (!info.is_on, denied, count)
            }
            Some(Loadable::Failed(_)) => (false, false, Some(words::UNKNOWN.to_owned())),
            Some(Loadable::Pending) | None => (false, false, None),
        };
        let filter_mark = is_filtered.then(|| {
            div()
                .debug_selector(move || format!("log-filtered-{ix}"))
                .flex_none()
                .child(Icon::new(icons::FILTER).xsmall().text_color(theme.primary))
        });
        let off = is_off.then(|| div().flex_none().text_xs().text_color(muted).child(words::OFF));
        let lock = is_denied.then(|| Icon::new(icons::LOCK).xsmall().flex_none().text_color(muted));
        let count = count.map(|n| div().flex_none().text_xs().text_color(muted).child(n));
        h_flex()
            .w_full()
            .gap_1()
            .items_center()
            // Align leaf text past the folder chevron space.
            .pl(px(14.))
            .child(div().flex_1().min_w_0().truncate().text_sm().child(entry.item().label.clone()))
            .children(filter_mark)
            .children(off)
            .children(lock)
            .children(count)
    };

    ListItem::new(ix)
        .when_some(leaf_a11y, |item, label| item.aria_label(label))
        .h(px(32.))
        .when(is_selected, |item| item.suffix(|_, cx| look::mark(cx)))
        .child(div().w_full().pl(indent).pr_2().debug_selector(move || format!("log-tree-{ix}")).child(row))
}

/// The icon of "Summary", of a view or of a saved log.
fn library_icon(id: &str) -> Option<gpui_kit::assets::IconName> {
    match library_tree::item_of(id)? {
        Item::Summary => Some(icons::SUMMARY),
        Item::Problems | Item::View(_) => Some(icons::VIEW),
        Item::Saved(_) => Some(icons::SAVED_LOG),
        Item::Log(_) | Item::Folder(..) => None,
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`.
    use super::{LogInfo, LogName, filter_nodes, to_items};
    use rsvc_core::{
        logs::{Log, LogKind, tree},
        model::Loadable,
    };
    use std::collections::HashSet;

    fn log(name: &str) -> Log {
        Log {
            name: LogName(name.into()),
            info: Loadable::Ready(LogInfo {
                kind: LogKind::Operational,
                is_on: true,
                events: Loadable::Ready(5),
            }),
        }
    }

    #[test]
    fn filter_matches_by_name_and_opens_found_folders() {
        let logs = [
            log("System"),
            log("Application"),
            log("Microsoft-Windows-TaskScheduler/Operational"),
            log("Microsoft-Windows-WLAN-AutoConfig/Operational"),
        ];
        let nodes = tree(&logs, false);
        let filtered = filter_nodes(&nodes, "taskscheduler");
        assert_eq!(filtered.len(), 1);
        let items = to_items(&filtered, &HashSet::new(), true);
        assert!(items[0].is_expanded());
        assert!(items[0].children[0].is_expanded());
        assert!(items[0].children[0].children[0].is_expanded());

        let none = filter_nodes(&nodes, "no-such-log");
        assert!(none.is_empty());
    }
}
