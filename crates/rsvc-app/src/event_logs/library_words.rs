//! Every word about views and saved logs.

use rsvc_core::source::Problem;

pub const SUMMARY: &str = "Summary";
pub const VIEWS: &str = "Views";
pub const SAVED_LOGS: &str = "Saved logs";
pub const ALL_USERS: &str = "All users";
pub const PROBLEMS: &str = "Problems of this PC";
pub const PROBLEMS_ABOUT: &str =
    "Critical events, errors and warnings of every administrative log that is on.";

pub const NEW_VIEW: &str = "New view";
pub const IMPORT_VIEW: &str = "Import view…";
pub const OPEN_LOG_FILE: &str = "Open log file…";
pub const OPEN_LOG: &str = "Open log…";
pub const NEW_VIEW_FOLDER: &str = "New folder in Views";
pub const NEW_SAVED_FOLDER: &str = "New folder in Saved logs";
pub const NEW_FOLDER: &str = "New folder…";
pub const MORE: &str = "What can be done with the chosen item";
pub const SHARED_NOTE: &str = "Shared by every user of this PC: here it can only be read.";
pub const PROBLEMS_NOTE: &str = "Ready made: it cannot be changed, only copied.";

pub const EDIT: &str = "Edit…";
pub const COPY_VIEW: &str = "Copy…";
pub const COPY_TO_MINE: &str = "Copy to my saved logs…";
pub const EXPORT: &str = "Export…";
pub const DELETE_VIEW: &str = "Delete…";
pub const EDIT_LOG: &str = "Rename or move…";
pub const REMOVE_LOG: &str = "Remove from the list…";
pub const RENAME_FOLDER: &str = "Rename…";
pub const REMOVE_FOLDER: &str = "Remove folder…";

pub const NAME: &str = "Name";
pub const DESCRIPTION: &str = "Description";
pub const FOLDER: &str = "Folder";
pub const EVENTS: &str = "Events";
pub const FILE: &str = "File";
pub const CHOOSE_EVENTS: &str = "Choose events…";
pub const CHOOSE_FILE: &str = "Choose file…";
pub const NO_EVENTS_CHOSEN: &str = "Not chosen yet.";
pub const BY_HAND: &str = "Written as XML.";

pub const SAVE: &str = "Save";
pub const CREATE: &str = "Create";
pub const RENAME: &str = "Rename";
pub const DELETE: &str = "Delete";
pub const REMOVE: &str = "Remove";
pub const WAITING: &str = "Saving…";

pub const TITLE_NEW_VIEW: &str = "New view";
pub const TITLE_EDIT_VIEW: &str = "Edit view";
pub const TITLE_ADD_LOG: &str = "Add a saved log";
pub const TITLE_EDIT_LOG: &str = "Saved log";
pub const TITLE_NEW_FOLDER: &str = "New folder";
pub const TITLE_RENAME_FOLDER: &str = "Rename folder";
pub const TITLE_DELETE_VIEW: &str = "Delete view";
pub const TITLE_REMOVE_LOG: &str = "Remove saved log";
pub const TITLE_REMOVE_FOLDER: &str = "Remove folder";
pub const TITLE_SAVE_AS_VIEW: &str = "Save as view";

pub const SAVE_AS_VIEW: &str = "Save as view";
pub const SAVE_VIEW: &str = "Save view";

pub const READING_LIBRARY: &str = "Reading your views and saved logs…";
pub const VIEW_GONE: &str = "This view is no longer there.";
pub const NO_ADMIN_LOG: &str = "No administrative log is on, so there is nothing to look in.";
pub const LIBRARY_UNKNOWN: &str = "The views could not be read.";
pub const EMPTY_VIEW: &str = "No event matches this view.";
pub const EMPTY_FILE: &str = "This file has no events.";
pub const DENIED_VIEW: &str = "Access denied. Windows refuses these events.";
pub const DENIED_FILE: &str = "Access denied. Your account cannot read this file.";

pub const VIEW_NEEDS_LOGS: &str = "Choose at least one log.";
pub const VIEW_NEEDS_SIDS: &str =
    "In a view a user has to be written as a SID, such as S-1-5-18: a name would find nothing.";
pub const XML_ONLY_NOTICE: &str = concat!(
    "This view was written as XML, or has parts that the fields cannot say: ",
    "it can be changed only as XML.",
);
pub const WRONG_FILE: &str = "Only .evtx, .evt and .etl files can be opened.";
pub const REFUSED_A11Y: &str = "Logs of this view that could not be read";

pub const LOGS: &str = "Logs";
pub const FIND_LOGS: &str = "Find a log to add…";
pub const CHOOSE_SHOWN: &str = "Choose all shown";
pub const CHOOSE_NONE: &str = "Choose none";
pub const NO_LOG_MATCHES: &str = "No log matches the search.";

pub fn logs_chosen(count: usize) -> String {
    match count {
        0 => "No log chosen.".into(),
        1 => "1 log chosen.".into(),
        n => format!("{n} logs chosen."),
    }
}

pub fn copy_name(name: &str) -> String {
    format!("{name} (copy)")
}

pub fn delete_view(name: &str) -> String {
    format!("Delete the view “{name}”? It cannot be undone. The events stay in their logs.")
}

pub fn remove_log(name: &str) -> String {
    format!("Remove “{name}” from the list? The file with the events is not deleted.")
}

pub fn remove_view_folder(name: &str) -> String {
    format!("Remove the folder “{name}” with every view inside it? It cannot be undone.")
}

pub fn remove_log_folder(name: &str) -> String {
    format!(
        "Remove the folder “{name}” with every saved log inside it from the list? \
         The files with the events are not deleted."
    )
}

pub fn change_failed(problem: &Problem) -> String {
    format!("This could not be saved: {problem}")
}

pub fn view_failed(problem: &Problem) -> String {
    format!("These events could not be read: {problem}")
}

pub fn file_failed(problem: &Problem) -> String {
    format!("This file could not be read: {problem}")
}

pub fn import_failed(problem: &Problem) -> String {
    format!("This view could not be imported: {problem}")
}

pub fn export_failed(problem: &Problem) -> String {
    format!("The view could not be exported: {problem}")
}

pub fn exported(file: &str) -> String {
    format!("View exported to {file}.")
}

pub fn chooser_failed(reason: &str) -> String {
    format!("Windows could not show the files: {reason}")
}

pub fn library_failed(why: &str) -> String {
    format!("The views and saved logs could not be read: {why}")
}

pub fn unreadable(count: usize) -> String {
    match count {
        1 => "1 view, saved log or folder could not be read:".into(),
        n => format!("{n} views, saved logs or folders could not be read:"),
    }
}

pub fn and_more(count: usize) -> String {
    format!("and {count} more")
}

/// The line above the events of a saved log. `computer`: of the newest event read, when it is known.
pub fn saved_log_note(path: &str, computer: Option<&str>) -> String {
    match computer {
        Some(computer) => format!("This is a saved log, a file: {path}. Its events are from {computer}."),
        None => format!("This is a saved log, a file: {path}. Each event says from which PC it is."),
    }
}

pub fn refused(count: usize) -> String {
    match count {
        1 => "1 log of this view could not be read.".into(),
        n => format!("{n} logs of this view could not be read."),
    }
}

pub fn refused_short(count: usize) -> String {
    match count {
        1 => "1 log refused".into(),
        n => format!("{n} logs refused"),
    }
}

pub fn view_refused(reason: &str) -> String {
    format!("The view is shown without your filter, which cannot be used. {reason}")
}

pub fn filtered_by_logs(count: usize) -> String {
    match count {
        1 => "1 log".into(),
        n => format!("{n} logs"),
    }
}

pub fn view_filter_title(name: &str) -> String {
    format!("Events of {name}")
}
