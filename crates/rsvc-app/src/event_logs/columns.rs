//! Columns and Group by menus for the Event logs tab, plus reading and writing the user's columns file in
//! `%LOCALAPPDATA%\RustyServices`.

use crate::event_logs::{EventLogs, words};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Context, WeakEntity, Window};
use rsvc_core::event_view::{ColumnSpec, EventColumn, EventSort, MAX_COLUMNS_FILE_BYTES};
use std::{
    fs::{self, File},
    io::Read as _,
    path::Path,
};

const FILE_NAME: &str = "event-columns.txt";

/// Reads the user's saved columns file, returning `None` if missing, unreadable, larger than 16 KB, or not
/// valid UTF-8. Never call on the UI thread.
pub fn read_file(folder: &Path) -> Option<String> {
    let file = File::open(folder.join(FILE_NAME)).ok()?;
    if file.metadata().ok()?.len() > MAX_COLUMNS_FILE_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_COLUMNS_FILE_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_COLUMNS_FILE_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Writes the user's saved columns file. Failures are ignored so a read-only folder never interrupts the user.
/// Never call on the UI thread.
pub fn write_file(folder: &Path, content: &str) {
    let _ = fs::create_dir_all(folder);
    let _ = fs::write(folder.join(FILE_NAME), content.as_bytes());
}

/// Fills a popup menu with every column (checked if visible; the last visible one disabled) and "Restore
/// defaults".
pub fn fill_columns_menu(
    menu: PopupMenu,
    visible: &[ColumnSpec],
    sort: Option<EventSort>,
    view: WeakEntity<EventLogs>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let mut menu = menu.accessibility_label(words::COLUMNS);
    let only_one = visible.len() <= 1;
    for col in EventColumn::ALL {
        let shown = visible.iter().any(|spec| spec.column == col);
        let view = view.clone();
        menu =
            menu.item(PopupMenuItem::new(col.label()).checked(shown).disabled(shown && only_one).on_click(
                move |_, _, cx| {
                    view.update(cx, |this, cx| this.toggle_column(col, cx)).ok();
                },
            ));
    }
    let restore = view.clone();
    let shown = visible.to_vec();
    menu.separator()
        .item(PopupMenuItem::new(words::RESTORE_DEFAULTS).on_click(move |_, _, cx| {
            restore.update(cx, |this, cx| this.restore_default_columns(cx)).ok();
        }))
        .submenu(words::sort_by_button(sort), window, cx, move |menu, _, _| {
            fill_sort_menu(menu, sort, &shown, view.clone())
        })
}

/// Fills the "Sort by" menu, which does by keyboard what a click on a header does: the visible columns, then the
/// two ways.
pub fn fill_sort_menu(
    menu: PopupMenu,
    sort: Option<EventSort>,
    visible: &[ColumnSpec],
    view: WeakEntity<EventLogs>,
) -> PopupMenu {
    let set = |label: &'static str, next: Option<EventSort>| {
        let view = view.clone();
        PopupMenuItem::new(label).checked(sort == next).on_click(move |_, _, cx| {
            view.update(cx, |this, cx| this.set_sort(next, cx)).ok();
        })
    };
    let mut menu = menu.accessibility_label(words::SORT_BY).item(set(words::NEWEST_FIRST, None)).separator();
    for column in visible.iter().map(|spec| spec.column).filter(|column| column.can_sort()) {
        let descending = sort.is_some_and(|sort| sort.column == column && sort.descending);
        let next = EventSort { column, descending };
        menu = menu.item(set(column.label(), Some(next)));
    }
    menu = menu.separator();
    for (label, descending) in [(words::ASCENDING, false), (words::DESCENDING, true)] {
        let item = match sort {
            Some(sort) => set(label, Some(EventSort { descending, ..sort })),
            None => PopupMenuItem::new(label).disabled(true),
        };
        menu = menu.item(item);
    }
    menu
}

/// Fills the "Group by" menu: None, every sortable column, then "Expand all" and "Collapse all".
pub fn fill_group_menu(
    menu: PopupMenu,
    group_by: Option<EventColumn>,
    has_groups: bool,
    view: WeakEntity<EventLogs>,
) -> PopupMenu {
    let none_view = view.clone();
    let mut menu = menu
        .accessibility_label(words::GROUP_BY)
        .item(PopupMenuItem::new(words::GROUP_NONE).checked(group_by.is_none()).on_click(move |_, _, cx| {
            none_view.update(cx, |this, cx| this.set_group_by(None, cx)).ok();
        }))
        .separator();
    for col in EventColumn::ALL.into_iter().filter(|col| col.can_sort()) {
        let view = view.clone();
        menu = menu.item(PopupMenuItem::new(col.label()).checked(group_by == Some(col)).on_click(
            move |_, _, cx| {
                view.update(cx, |this, cx| this.set_group_by(Some(col), cx)).ok();
            },
        ));
    }
    let expand_view = view.clone();
    menu.separator()
        .item(PopupMenuItem::new(words::EXPAND_ALL).disabled(!has_groups).on_click(move |_, _, cx| {
            expand_view.update(cx, |this, cx| this.expand_all_groups(cx)).ok();
        }))
        .item(PopupMenuItem::new(words::COLLAPSE_ALL).disabled(!has_groups).on_click(move |_, _, cx| {
            view.update(cx, |this, cx| this.collapse_all_groups(cx)).ok();
        }))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: keeps test macros clean.
    use super::{FILE_NAME, MAX_COLUMNS_FILE_BYTES, read_file, write_file};
    use std::{fs, path::PathBuf};

    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsvc-cols-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn columns_file_round_trip_missing_oversized_and_invalid_utf8() {
        let dir = TempFolder::new("round-trip");
        assert_eq!(read_file(&dir.0), None);

        let content = "level\t120\ntime\t155\n";
        write_file(&dir.0, content);
        assert_eq!(read_file(&dir.0).as_deref(), Some(content));

        // Oversized (> 16 KB) is ignored.
        let huge = "a".repeat(MAX_COLUMNS_FILE_BYTES + 1);
        fs::write(dir.0.join(FILE_NAME), huge).unwrap();
        assert_eq!(read_file(&dir.0), None);

        // Invalid UTF-8 is ignored.
        fs::write(dir.0.join(FILE_NAME), [0xFF, 0xFE, 0x00]).unwrap();
        assert_eq!(read_file(&dir.0), None);

        // Failed write (target is a directory) does not panic.
        let blocked = TempFolder::new("blocked");
        fs::create_dir_all(blocked.0.join(FILE_NAME)).unwrap();
        write_file(&blocked.0, content);
        assert_eq!(read_file(&blocked.0), None);
    }
}
