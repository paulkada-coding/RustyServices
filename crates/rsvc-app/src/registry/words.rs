//! Every text of the Registry tab, in one place so translations can be added later.

use rsvc_core::{
    registry::{
        export::Exported,
        path::{KeyPath, Name, Root},
        print::Printed,
        shown::visible,
        tree::{Inside, Line, LineState},
        value::{Kind, thousands},
    },
    source::SourceError,
    time::LocalTime,
};
use rsvc_engine::registry_long::ExportFormat;

pub const TAB: &str = "Registry";
pub const TREE: &str = "Registry keys";
pub const VALUES_TABLE: &str = "Registry values";
pub const DETAILS: &str = "Details";

pub const BACK: &str = "Back";
pub const BACK_HINT: &str = "Back (Alt+Left)";
pub const FORWARD: &str = "Forward";
pub const FORWARD_HINT: &str = "Forward (Alt+Right)";
pub const ADDRESS: &str = "Address";
pub const ADDRESS_PLACEHOLDER: &str = r"HKEY_LOCAL_MACHINE\…";
pub const COPY_KEY_NAME: &str = "Copy key name";
pub const REFRESH: &str = "Refresh (F5)";
pub const MORE: &str = "More";

pub const GO_TO_HKLM: &str = "Go to HKEY_LOCAL_MACHINE";
pub const GO_TO_HKCU: &str = "Go to HKEY_CURRENT_USER";
pub const GO_TO_32: &str = "Go to the 32-bit one";
pub const GO_TO_64: &str = "Go to the 64-bit one";
pub const OPEN_REGEDIT: &str = "Open Registry Editor";
/// In place of "Show in Registry", for a startup app that is a file in a folder or belongs to a package.
pub const NOT_IN_REGISTRY: &str = "Not in the registry";
pub const NEW_WINDOW: &str = "New window";
pub const FONT: &str = "Font";
pub const SHOW_IN_REGISTRY: &str = "Show in Registry";
pub const WINDOW_TITLE: &str = "Registry — RustyWinAdmin";

pub const FONT_TITLE: &str = "Font";
pub const FONT_FAMILY: &str = "Font family";
pub const FONT_SEARCH_PLACEHOLDER: &str = "Search fonts…";
pub const FONT_SIZE: &str = "Size";
pub const FONT_PREVIEW: &str = "Preview";
pub const FONT_PREVIEW_SAMPLE: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE — AaBbCc 0123456789";
pub const FONT_DEFAULT: &str = "Default";
pub const FONT_APPLY: &str = "Apply";
pub const FONT_CANCEL: &str = "Cancel";
pub const FONT_NO_MATCH: &str = "No matching font";
pub const FONT_SYSTEM_DEFAULT: &str = "(Default)";

pub const EXPAND: &str = "Expand";
pub const COLLAPSE: &str = "Collapse";

pub const COLUMN_NAME: &str = "Name";
pub const COLUMN_KIND: &str = "Kind";
pub const COLUMN_DATA: &str = "Data";

pub const DEFAULT_NAME: &str = "(Default)";
pub const VALUE_NOT_SET: &str = "(value not set)";

pub const COPY_NAME: &str = "Copy name";
pub const COPY_DATA: &str = "Copy data";
pub const COPY_BOTH: &str = "Copy both";

pub const FIELD_KIND: &str = "Kind";
pub const FIELD_SIZE: &str = "Size";
pub const FIELD_DATA: &str = "Data";
pub const FIELD_DECIMAL: &str = "Decimal";
pub const FIELD_HEX: &str = "Hexadecimal";

pub const FIELD_KEY: &str = "Key";
pub const FIELD_CONTAINS: &str = "Contains";
pub const FIELD_WRITTEN: &str = "Last written";
pub const FIELD_CLASS: &str = "Class";
pub const FIELD_LINK: &str = "Link target";
pub const FIELD_WRITTEN_IN: &str = "Written in";

pub const READING: &str = "Reading…";
pub const DENIED: &str = "Access denied";
pub const FORBIDDEN: &str = "Registry editing has been disabled by your administrator";
pub const NOT_A_KEY: &str = "Not a key of the registry";
pub const KEY_GONE: &str = "This key is not there any more";
pub const DECEIVING_NOTICE: &str = "It has characters that cannot be seen: they are shown as signs";
pub const READING_TO_COPY: &str = "Reading value to copy…";
pub const COPY_INTERRUPTED: &str = "Nothing was copied: another value was selected";
pub const VALUE_OVER_LIMIT: &str = "This value is larger than 1 MB and was not read automatically.";
pub const TEXT_TRUNCATED: &str = "Showing the first 10,000 characters; the rest are not shown.";

pub const FIND: &str = "Find";
pub const FIND_PLACEHOLDER: &str = "Search the registry";
pub const FIND_STOP: &str = "Stop";
pub const FIND_KEYS: &str = "Look in the names of the keys";
pub const FIND_VALUES: &str = "Look in the names of the values";
pub const FIND_DATA: &str = "Look in the data of the values";
pub const FIND_WHOLE: &str = "Whole text only";
pub const FIND_FROM_START: &str = "Search from the start, not from this key";
pub const FIND_NEXT_HINT: &str = "Next match (F3)";
pub const FIND_PREV_HINT: &str = "Previous match (Shift+F3)";
pub const FIND_RESULTS: &str = "Search results";
pub const FIND_COL_KEY: &str = "Key";
pub const FIND_COL_IN: &str = "Found in";
pub const FIND_COL_NAME: &str = "Name";
pub const FIND_WHAT_KEY: &str = "Key";
pub const FIND_WHAT_VALUE: &str = "Value name";
pub const FIND_WHAT_DATA: &str = "Data";

pub const EXPORT: &str = "Export";
pub const EXPORT_EVERYTHING: &str = "Everything";
pub const EXPORT_REG5: &str = "Registration file (.reg)";
pub const EXPORT_REG4: &str = "Registration file for Windows 9x and NT 4 (.reg)";
pub const EXPORT_TXT: &str = "Text (.txt)";
pub const EXPORT_PREVIEW_TITLE: &str = "Export registry key";
pub const EXPORT_EVERYTHING_TITLE: &str = "Export everything";
pub const EXPORT_FIELD_KEY: &str = "Key";
pub const EXPORT_FIELD_KEYS: &str = "Keys";
pub const EXPORT_FIELD_FORMAT: &str = "Format";
pub const EXPORT_WARNING: &str = concat!(
    "Every program you run can read the saved file, ",
    "and the exported keys may hold passwords or other secrets."
);
pub const EXPORT_EVERYTHING_WARNING: &str = concat!(
    "Exports HKEY_LOCAL_MACHINE and HKEY_USERS into one file, as Registry Editor does. ",
    "This can take several minutes and hundreds of megabytes."
);
pub const EXPORT_CHOOSE_FILE: &str = "Choose file";
pub const EXPORT_CANCEL: &str = "Cancel";
pub const EXPORT_STOP: &str = "Stop";
pub const EXPORT_SHOW_REPORT: &str = "Show details";
pub const EXPORT_REPORT_TITLE: &str = "Export details";
pub const EXPORT_REPORT_CLOSE: &str = "Close";
pub const EXPORT_CLOSED_HEADING: &str = "Keys that could not be read";
pub const EXPORT_TOO_BIG_HEADING: &str = "Values too large to export";
pub const EXPORT_LINKS_HEADING: &str = "Symbolic links not followed";
pub const EXPORT_STOPPED: &str = "Export stopped.";
pub const EXPORT_ALREADY_RUNNING: &str = "An export is already running.";

pub const PRINT: &str = "Print";
pub const PRINT_THIS_BRANCH: &str = "This branch";
pub const PRINT_EVERYTHING: &str = "Everything";
pub const PRINT_PREVIEW_TITLE: &str = "Print registry key";
pub const PRINT_EVERYTHING_TITLE: &str = "Print everything";
pub const PRINT_CHOOSE_PRINTER: &str = "Choose printer";
pub const PRINT_CLOSED_NOTICE: &str = "Closed keys are left out and counted.";
pub const PRINT_EVERYTHING_WARNING: &str = concat!(
    "Prints HKEY_LOCAL_MACHINE and HKEY_USERS, as Registry Editor does. ",
    "This can be tens of thousands of pages."
);
pub const PRINT_STOP: &str = "Stop";
pub const PRINT_REPORT_TITLE: &str = "Print details";
pub const PRINT_STOPPED: &str = "Print stopped.";
pub const PRINT_ALREADY_RUNNING: &str = "A print job is already running.";

pub const VIEW_AS_TEXT: &str = "As text";
pub const VIEW_AS_TABLE: &str = "As table";
pub const VIEW_AS_BYTES: &str = "As bytes";
pub const BYTES_WIDTH: &str = "Width";
pub const BYTES_DUMP: &str = "Bytes";

pub const RES_COL_KIND: &str = "Kind";
pub const RES_COL_RANGE: &str = "Addresses / Numbers";
pub const RES_COL_SHARE: &str = "Share";
pub const RES_COL_FLAGS: &str = "Flags";
pub const RES_COL_OPTION: &str = "Option";

pub const FAVORITES: &str = "Favorites";
pub const NO_FAVORITES: &str = "No favorites";

pub const PERMISSIONS: &str = "Permissions";
pub const PERM_TITLE: &str = "Permissions";
pub const PERM_CLOSE: &str = "Close";
pub const PERM_OWNER: &str = "Owner";
pub const PERM_NO_OWNER: &str = "No owner";
pub const PERM_GROUP: &str = "Group";
pub const PERM_INHERITANCE: &str = "Inheritance";
pub const PERM_INHERITED_FROM_ABOVE: &str = "Inherited from above";
pub const PERM_NOT_INHERITED: &str = "Not inherited from above";
pub const PERM_NO_LIST: &str = "No permission list: everyone can do everything.";
pub const PERM_EMPTY_LIST: &str = "Empty permission list: nobody has access.";
pub const PERM_COL_WHO: &str = "Who";
pub const PERM_COL_TYPE: &str = "Allow / Deny";
pub const PERM_COL_WHAT: &str = "What";
pub const PERM_COL_APPLIES: &str = "Applies to";
pub const PERM_COL_INHERITED: &str = "Inherited";
pub const PERM_ALLOW: &str = "Allow";
pub const PERM_DENY: &str = "Deny";
pub const PERM_YES: &str = "Yes";
pub const PERM_NO: &str = "No";
pub const PERM_EFFECTIVE: &str = "Effective access";
pub const PERM_ACCOUNT_PLACEHOLDER: &str = r"Account name or SID (e.g. BUILTIN\Users)";
pub const PERM_CHECK: &str = "Check";
pub const PERM_AUDITING_NOTE: &str = "Auditing is shown by Windows only with administrator rights.";

/// Visible name of a tree line: the root name or the leaf key name rendered safely.
pub fn line_name(path: &KeyPath) -> String {
    match path.name() {
        Some(name) => visible(name.units()),
        None => path.root.name().to_owned(),
    }
}

/// Visible name of a value, or `(Default)` for the unnamed value.
pub fn value_name(name: &Name) -> String {
    if name.is_empty() { DEFAULT_NAME.to_owned() } else { visible(name.units()) }
}

/// Tooltip shown on a symbolic link key in the tree.
pub fn link_tooltip(target: &Name) -> String {
    format!("Link to {}", visible(target.units()))
}

/// Label announced by a screen reader for one line of the tree.
pub fn tree_line_a11y(line: &Line, reading: bool) -> String {
    let name = line_name(&line.path);
    let mut parts = vec![name];
    if let Some(target) = &line.state.link {
        parts.push(link_tooltip(target));
    }
    match &line.state {
        LineState { open: true, .. } => parts.push("open".into()),
        LineState { inside: Inside::Denied, .. } => parts.push(DENIED.into()),
        LineState { inside: Inside::Failed(problem), .. } => parts.push(problem.to_string()),
        LineState { inside: Inside::Nothing, .. } => {}
        LineState { inside: Inside::Some | Inside::NotKnown, .. } => parts.push("closed".into()),
    }
    if reading {
        parts.push(READING.into());
    }
    parts.join(", ")
}

/// Label for switching between `HKEY_CURRENT_USER` and `HKEY_LOCAL_MACHINE`.
pub fn go_to_counterpart(path: &KeyPath) -> Option<(&'static str, KeyPath)> {
    let target = path.counterpart()?;
    let label = match target.root {
        Root::LocalMachine => GO_TO_HKLM,
        Root::CurrentUser => GO_TO_HKCU,
        _ => return None,
    };
    Some((label, target))
}

/// Label for switching between the 64-bit and 32-bit (`WOW6432Node`) views.
pub fn go_to_other_view(path: &KeyPath) -> Option<(&'static str, KeyPath)> {
    let target = path.other_view()?;
    let is_32_now = path.names.get(1).is_some_and(|second| second.same(&Name::from("WOW6432Node")));
    let label = if is_32_now { GO_TO_64 } else { GO_TO_32 };
    Some((label, target))
}

/// Plain-English kind together with its Windows constant name (`REG_…`).
pub fn kind_detail(kind: Kind) -> String {
    if kind.0 <= 11 { format!("{} ({})", kind.words(), kind.name()) } else { kind.words() }
}

/// Byte count with comma thousands separators.
pub fn bytes(count: usize) -> String {
    if count == 1 { "1 byte".into() } else { format!("{} bytes", thousands(count)) }
}

/// Status bar and key details summary: `"4 values · 12 keys"`.
pub fn counts(values: usize, keys: usize) -> String {
    format!("{} · {}", count(values, "value", "values"), count(keys, "key", "keys"))
}

/// Status bar count when only the values were read.
pub fn values_only(values: usize) -> String {
    count(values, "value", "values")
}

fn count(number: usize, one: &str, many: &str) -> String {
    let word = if number == 1 { one } else { many };
    format!("{} {word}", thousands(number))
}

/// Status bar timestamp of the last read.
pub fn read_at(hour: u32, minute: u32, second: u32) -> String {
    format!("read at {hour:02}:{minute:02}:{second:02}")
}

/// Status bar message when an address points to a key that does not exist.
pub fn no_such_key(path: &KeyPath) -> String {
    format!("There is no key {}", visible_path(path))
}

/// Status bar message when a key cannot be opened.
pub fn denied_key(path: &KeyPath) -> String {
    format!("{DENIED}: {}", visible_path(path))
}

/// Title shown while a newly selected key is still being read, so stale content is never under its name.
pub fn reading_key(path: &KeyPath) -> String {
    format!("Reading {}…", visible_path(path))
}

/// Error message for a failed value read or copy.
pub fn source_error(error: &SourceError) -> String {
    match error {
        SourceError::Denied => DENIED.into(),
        SourceError::NotFound => KEY_GONE.into(),
        SourceError::Failed(problem) => problem.to_string(),
        SourceError::InvalidQuery(reason) => reason.to_string(),
    }
}

/// Full path rendered with visible signs for control or deceptive characters.
pub fn visible_path(path: &KeyPath) -> String {
    let mut out = path.root.name().to_owned();
    for name in path.names.iter() {
        out.push('\\');
        out.push_str(&visible(name.units()));
    }
    out
}

/// Converts a Windows UTC file time (100 ns intervals since 1601-01-01) to local time, if valid.
pub fn local_file_time(file_time: u64) -> Option<LocalTime> {
    let utc = LocalTime::from_file_time(file_time)?;
    let offset = rsvc_platform::clock::utc_offset(utc).unwrap_or(0);
    Some(utc.plus_minutes(offset))
}

/// Current local time as `(hour, minute, second)` for the status bar.
pub fn local_hms() -> (u32, u32, u32) {
    let secs =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |dur| dur.as_secs());
    let second = (secs % 60) as u32;
    let file_time = secs.saturating_add(11_644_473_600).saturating_mul(10_000_000);
    let local = local_file_time(file_time).unwrap_or_else(rsvc_platform::clock::now);
    (local.hour, local.minute, second)
}

/// Progress line below the search results while a search is running.
pub fn find_searching(keys_read: usize, found: usize) -> String {
    format!(
        "Searching… {} {} read, {} found",
        thousands(keys_read),
        if keys_read == 1 { "key" } else { "keys" },
        thousands(found),
    )
}

/// Summary line below the search results when a search finishes, stops, or hits the match limit.
/// Never says "Not found" alone if any key was closed, not searched, or the search was stopped.
pub fn find_summary(
    keys_read: usize,
    found: usize,
    closed: usize,
    not_searched: usize,
    reached_limit: bool,
    stopped: bool,
) -> String {
    let key_word = if keys_read == 1 { "key" } else { "keys" };
    let incomplete = closed > 0 || not_searched > 0 || stopped || reached_limit;
    let mut parts = Vec::new();
    if reached_limit {
        parts.push(format!("The first {}. There are more.", thousands(found)));
    } else if found == 0 {
        if incomplete {
            parts.push("Not found in what could be read.".to_owned());
        } else {
            parts.push(format!("Not found in {} {key_word}.", thousands(keys_read)));
        }
    } else if closed > 0 || not_searched > 0 || stopped {
        parts.push(format!("{} found.", thousands(found)));
    } else {
        parts.push(format!("{} found in {} {key_word}.", thousands(found), thousands(keys_read)));
    }
    if stopped && !reached_limit {
        parts.push(format!("Stopped after {} {key_word}.", thousands(keys_read)));
    }
    if closed > 0 {
        let closed_words = if closed == 1 { "key is closed" } else { "keys are closed" };
        parts.push(format!("{} {closed_words}.", thousands(closed)));
    }
    if not_searched > 0 {
        let skipped = if not_searched == 1 { "value was" } else { "values were" };
        parts.push(format!("{} {skipped} not searched.", thousands(not_searched)));
    }
    parts.join(" ")
}

/// Display name of an export file format.
pub fn export_format(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Reg5 => EXPORT_REG5,
        ExportFormat::Reg4 => EXPORT_REG4,
        ExportFormat::Text => EXPORT_TXT,
    }
}

/// Status bar text while an export is running.
pub fn export_running(keys: usize) -> String {
    let key_word = if keys == 1 { "key" } else { "keys" };
    format!("Exporting… {} {key_word}", thousands(keys))
}

/// Status bar text after an export completes.
pub fn export_done(exported: &Exported) -> String {
    let key_word = if exported.keys == 1 { "key" } else { "keys" };
    let mut parts = vec![format!("Exported {} {key_word}.", thousands(exported.keys))];
    if exported.closed_count > 0 {
        parts.push(format!("{} could not be read.", thousands(exported.closed_count)));
    }
    if exported.too_big > 0 {
        let word = if exported.too_big == 1 { "value was" } else { "values were" };
        parts.push(format!("{} {word} too large.", thousands(exported.too_big)));
    }
    if exported.links_count > 0 {
        let word = if exported.links_count == 1 { "link was" } else { "links were" };
        parts.push(format!("{} {word} not followed.", thousands(exported.links_count)));
    }
    parts.join(" ")
}

/// Status bar text when an export fails (other than user cancellation).
pub fn export_failed(message: &str) -> String {
    format!("Export failed: {message}")
}

/// Tail line in the export report when more than 100 items were omitted.
pub fn export_more(shown: usize, total: usize) -> String {
    format!("and {} more", thousands(total.saturating_sub(shown)))
}

/// Tail line below a decoded resource table capped at 200 rows.
pub fn resources_more(hidden: usize) -> String {
    format!("and {} more: see the bytes", thousands(hidden))
}

/// Notice in Permissions when the DACL contains ACE types this app does not decode.
pub fn perm_unknown_entries(count: u32) -> String {
    if count == 1 {
        "1 entry of a kind this app does not know is not shown.".to_owned()
    } else {
        format!("{} entries of a kind this app does not know are not shown.", thousands(count as usize))
    }
}

/// Status bar text while the Windows printer dialog is open.
pub const PRINT_CHOOSING: &str = "Choosing a printer…";

/// Status bar text while a print job is running.
pub fn print_running(keys: usize, pages: usize) -> String {
    if keys == 0 && pages == 0 {
        return "Printing…".to_owned();
    }
    let key_word = if keys == 1 { "key" } else { "keys" };
    let page_word = if pages == 1 { "page" } else { "pages" };
    format!("Printing… {} {key_word}, {} {page_word}", thousands(keys), thousands(pages))
}

/// Status bar text after a print job completes.
pub fn print_done(printed: &Printed) -> String {
    let key_word = if printed.keys == 1 { "key" } else { "keys" };
    let page_word = if printed.pages == 1 { "page" } else { "pages" };
    let mut parts = vec![format!(
        "Printed {} {key_word} ({} {page_word}).",
        thousands(printed.keys),
        thousands(printed.pages)
    )];
    if printed.closed_count > 0 {
        parts.push(format!("{} could not be read.", thousands(printed.closed_count)));
    }
    if printed.too_big > 0 {
        let word = if printed.too_big == 1 { "value was" } else { "values were" };
        parts.push(format!("{} {word} too large.", thousands(printed.too_big)));
    }
    if printed.links_count > 0 {
        let word = if printed.links_count == 1 { "link was" } else { "links were" };
        parts.push(format!("{} {word} not followed.", thousands(printed.links_count)));
    }
    parts.join(" ")
}

/// Status bar text when a print job fails.
pub fn print_failed(message: &str) -> String {
    format!("Print failed: {message}")
}

/// Status bar text shown once when `registry.json` cannot be saved.
pub fn remembered_write_failed(message: &str) -> String {
    format!("Could not save Registry settings: {message}")
}
