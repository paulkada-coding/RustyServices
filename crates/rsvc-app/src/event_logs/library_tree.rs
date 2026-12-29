//! The branches of the tree that are not logs: "Summary", the views and the saved logs, and what each row of the
//! tree stands for.

use crate::event_logs::library_words as words;
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;
use rsvc_core::{
    event_library::{Folder, ItemId, Library, Shelf},
    logs::LogName,
    text::fold,
};
use std::{collections::HashSet, sync::Arc};

const SUMMARY_ID: &str = "m:";
const PROBLEMS_ID: &str = "p:";
const VIEW_PREFIX: &str = "v:";
const SAVED_PREFIX: &str = "s:";
/// Of the logs: the same as in `tree.rs`.
const LOG_PREFIX: &str = "l:";
const LIBRARY_FOLDER: &str = "f:lib:";

/// What a row of the tree stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Summary,
    Log(LogName),
    Problems,
    View(ItemId),
    Saved(ItemId),
    /// With an empty path, "Views", "Saved logs", or "All users" inside one of them.
    Folder(Shelf, Folder),
}

pub fn item_of(id: &str) -> Option<Item> {
    if id == SUMMARY_ID {
        Some(Item::Summary)
    } else if id == PROBLEMS_ID {
        Some(Item::Problems)
    } else if let Some(name) = id.strip_prefix(LOG_PREFIX) {
        Some(Item::Log(LogName(name.into())))
    } else if let Some(file) = id.strip_prefix(VIEW_PREFIX) {
        Some(Item::View(ItemId(file.into())))
    } else if let Some(file) = id.strip_prefix(SAVED_PREFIX) {
        Some(Item::Saved(ItemId(file.into())))
    } else {
        let rest = id.strip_prefix(LIBRARY_FOLDER)?;
        let mut parts = rest.splitn(3, ':');
        let shelf = match parts.next()? {
            "v" => Shelf::Views,
            "s" => Shelf::SavedLogs,
            _ => return None,
        };
        let is_shared = parts.next()? == "s";
        let path = parts.next()?.split('/').filter(|name| !name.is_empty()).map(Arc::from).collect();
        Some(Item::Folder(shelf, Folder { is_shared, path }))
    }
}

pub fn summary_item_id() -> SharedString {
    SUMMARY_ID.into()
}

pub fn problems_item_id() -> SharedString {
    PROBLEMS_ID.into()
}

pub fn view_item_id(id: &ItemId) -> SharedString {
    format!("{VIEW_PREFIX}{}", id.0).into()
}

pub fn saved_item_id(id: &ItemId) -> SharedString {
    format!("{SAVED_PREFIX}{}", id.0).into()
}

/// Without the `f:` that all folders of the tree have: it is what [`super::tree::folder_id_of`] gives.
pub fn folder_key(shelf: Shelf, folder: &Folder) -> String {
    let shelf = match shelf {
        Shelf::Views => "v",
        Shelf::SavedLogs => "s",
    };
    let owner = if folder.is_shared { "s" } else { "u" };
    format!("lib:{shelf}:{owner}:{}", folder.path.join("/"))
}

fn matches(words_searched: &[String], name: &str) -> bool {
    let name = fold(name);
    words_searched.iter().all(|word| name.contains(word))
}

struct Branch<'a> {
    shelf: Shelf,
    /// Every folder, also those that only hold another.
    folders: Vec<Folder>,
    /// Folder, row, name.
    items: Vec<(&'a Folder, SharedString, &'a str)>,
    searched: &'a [String],
    expanded: &'a HashSet<String>,
}

impl Branch<'_> {
    fn is_searching(&self) -> bool {
        !self.searched.is_empty()
    }

    fn folder(&self, folder: &Folder, label: &str) -> TreeItem {
        let key = folder_key(self.shelf, folder);
        TreeItem::new(super::tree::folder_item_id(&key), label.to_owned())
            .folder(true)
            .expanded(self.is_searching() || self.expanded.contains(&key))
    }

    /// Folders first, then the items, both by name. While searching only what is found, and the folders around it.
    fn children(&self, parent: &Folder) -> Vec<TreeItem> {
        let mut folders: Vec<&Folder> = self
            .folders
            .iter()
            .filter(|folder| {
                folder.is_shared == parent.is_shared
                    && folder.path.len() == parent.path.len() + 1
                    && folder.path.starts_with(&parent.path)
            })
            .collect();
        folders.sort_by_cached_key(|folder| folder.path.last().map(|name| fold(name)));
        let mut out = Vec::new();
        for folder in folders {
            let children = self.children(folder);
            if self.is_searching() && children.is_empty() {
                continue;
            }
            let label = folder.path.last().map_or("", |name| &**name);
            out.push(self.folder(folder, label).children(children));
        }
        let mut items: Vec<_> = self
            .items
            .iter()
            .filter(|(folder, _, name)| *folder == parent && matches(self.searched, name))
            .collect();
        items.sort_by_cached_key(|(_, _, name)| fold(name));
        out.extend(items.into_iter().map(|(_, id, name)| TreeItem::new(id.clone(), (*name).to_owned())));
        out
    }

    /// The whole branch. `first`: put before everything else.
    fn root(&self, label: &str, first: Option<TreeItem>) -> Option<TreeItem> {
        let user = Folder { is_shared: false, path: Vec::new() };
        let shared = Folder { is_shared: true, path: Vec::new() };
        let mut children: Vec<TreeItem> = first.into_iter().collect();
        children.extend(self.children(&user));
        let of_all = self.children(&shared);
        if !of_all.is_empty() {
            children.push(self.folder(&shared, words::ALL_USERS).children(of_all));
        }
        (!self.is_searching() || !children.is_empty()).then(|| self.folder(&user, label).children(children))
    }
}

fn all_folders<'a>(listed: &'a [Folder], used: impl Iterator<Item = &'a Folder>) -> Vec<Folder> {
    let mut folders: Vec<Folder> = Vec::new();
    for folder in listed.iter().chain(used) {
        for len in 1..=folder.path.len() {
            folders.push(Folder { is_shared: folder.is_shared, path: folder.path[..len].to_vec() });
        }
    }
    folders.sort();
    folders.dedup();
    folders
}

/// What goes before the logs ("Summary" and the views) and after them (the saved logs).
pub fn branches(
    library: Option<&Library>,
    search: &str,
    expanded: &HashSet<String>,
) -> (Vec<TreeItem>, Vec<TreeItem>) {
    let searched: Vec<String> = fold(search).split_whitespace().map(Into::into).collect();
    let empty = Library::default();
    let library = library.unwrap_or(&empty);

    let views = Branch {
        shelf: Shelf::Views,
        folders: all_folders(&library.view_folders, library.views.iter().map(|view| &view.folder)),
        items: library
            .views
            .iter()
            .map(|view| (&view.folder, view_item_id(&view.id), view.draft.name.as_str()))
            .collect(),
        searched: &searched,
        expanded,
    };
    let saved = Branch {
        shelf: Shelf::SavedLogs,
        folders: all_folders(&library.saved_folders, library.saved.iter().map(|log| &log.folder)),
        items: library
            .saved
            .iter()
            .map(|log| (&log.folder, saved_item_id(&log.id), log.draft.name.as_str()))
            .collect(),
        searched: &searched,
        expanded,
    };

    let mut before = Vec::new();
    if matches(&searched, words::SUMMARY) {
        before.push(TreeItem::new(summary_item_id(), words::SUMMARY));
    }
    let problems =
        matches(&searched, words::PROBLEMS).then(|| TreeItem::new(problems_item_id(), words::PROBLEMS));
    before.extend(views.root(words::VIEWS, problems));
    (before, saved.root(words::SAVED_LOGS, None).into_iter().collect())
}
