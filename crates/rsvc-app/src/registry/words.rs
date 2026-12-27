//! Every text of the Registry tab, in one place so translations can be added later.

use rsvc_core::{
    registry::{
        path::{KeyPath, Name, Root},
        shown::visible,
        tree::{Inside, Line, LineState},
        value::{Kind, thousands},
    },
    source::SourceError,
    time::LocalTime,
};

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

/// Notice below a byte dump that stopped at the preview limit.
pub fn bytes_not_shown(shown: usize, total: usize) -> String {
    let hidden = total.saturating_sub(shown);
    format!("{} more {} not shown.", thousands(hidden), if hidden == 1 { "byte" } else { "bytes" })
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
