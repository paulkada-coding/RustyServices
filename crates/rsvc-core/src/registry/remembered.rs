//! What the Registry tab remembers across runs: last selected key, column widths, tree width, and font.
//!
//! Pure JSON serialization and validation. Any missing, corrupted, unknown-version, or out-of-range field
//! falls back to its default without failing.

use crate::registry::path::KeyPath;
use serde::Serialize;
use serde_json::Value;

/// Current on-disk JSON schema version.
pub const FORMAT_VERSION: u32 = 1;

/// Minimum allowed width for the Name and Kind columns.
pub const MIN_COLUMN_WIDTH: f32 = 60.0;
/// Minimum allowed width for the Data column.
pub const MIN_DATA_COLUMN_WIDTH: f32 = 200.0;
/// Maximum plausible width for any column.
pub const MAX_COLUMN_WIDTH: f32 = 4_000.0;

/// Default width of the left key-tree pane (in logical pixels).
pub const DEFAULT_TREE_WIDTH: f32 = 280.0;
pub const MIN_TREE_WIDTH: f32 = 160.0;
pub const MAX_TREE_WIDTH: f32 = 600.0;

/// Allowed user-selected font sizes (in logical pixels).
pub const MIN_FONT_SIZE: u8 = 8;
pub const MAX_FONT_SIZE: u8 = 24;

const MAX_KEY_BYTES: usize = 32_768;
const MAX_FONT_FAMILY_BYTES: usize = 256;

/// Persisted UI preferences for the Registry tab.
///
/// Each slot in `columns` is `None` until the user explicitly drags that column (so the Data column
/// keeps auto-filling the window width on any screen size unless dragged).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Remembered {
    pub version: u32,
    pub key: Option<String>,
    pub columns: [Option<f32>; 3],
    pub tree_width: f32,
    pub font_family: Option<String>,
    pub font_size: Option<u8>,
}

impl Default for Remembered {
    fn default() -> Self {
        Self {
            version: FORMAT_VERSION,
            key: None,
            columns: [None; 3],
            tree_width: DEFAULT_TREE_WIDTH,
            font_family: None,
            font_size: None,
        }
    }
}

impl Remembered {
    /// Parses `registry.json`. Damaged JSON or an unknown format version returns [`Self::default`];
    /// individual missing or absurd fields fall back to their own defaults while keeping the valid ones.
    pub fn from_json(text: &str) -> Self {
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
            return Self::default();
        };
        let Some(version) = map.get("version").and_then(Value::as_u64) else {
            return Self::default();
        };
        if version != u64::from(FORMAT_VERSION) {
            return Self::default();
        }

        let key = map.get("key").and_then(Value::as_str).and_then(valid_key);
        let columns = parse_columns(map.get("columns"));
        let tree_width = map
            .get("tree_width")
            .and_then(as_finite_f32)
            .filter(|w| (MIN_TREE_WIDTH..=MAX_TREE_WIDTH).contains(w))
            .unwrap_or(DEFAULT_TREE_WIDTH);
        let font_family = map.get("font_family").and_then(Value::as_str).and_then(valid_font_family);
        let font_size = map.get("font_size").and_then(Value::as_u64).and_then(valid_font_size);

        Self { version: FORMAT_VERSION, key, columns, tree_width, font_family, font_size }
    }

    /// Returns a sanitized copy with valid version and bounded fields.
    pub fn sanitized(&self) -> Self {
        let mut columns = [None; 3];
        for (ix, &width) in self.columns.iter().enumerate() {
            let min = if ix == 2 { MIN_DATA_COLUMN_WIDTH } else { MIN_COLUMN_WIDTH };
            if let Some(width) = width
                && width.is_finite()
                && (min..=MAX_COLUMN_WIDTH).contains(&width)
            {
                columns[ix] = Some(width.round());
            }
        }
        let tree_width =
            if self.tree_width.is_finite() && (MIN_TREE_WIDTH..=MAX_TREE_WIDTH).contains(&self.tree_width) {
                self.tree_width.round()
            } else {
                DEFAULT_TREE_WIDTH
            };
        Self {
            version: FORMAT_VERSION,
            key: self.key.as_deref().and_then(valid_key),
            columns,
            tree_width,
            font_family: self.font_family.as_deref().and_then(valid_font_family),
            font_size: self.font_size.filter(|s| (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(s)),
        }
    }

    /// Serializes a sanitized copy to pretty JSON.
    pub fn to_json(&self) -> String {
        let clean = self.sanitized();
        serde_json::to_string_pretty(&clean).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Returns the parsed remembered [`KeyPath`], if valid.
    pub fn key_path(&self) -> Option<KeyPath> {
        self.key.as_deref().and_then(KeyPath::parse)
    }
}

fn as_finite_f32(value: &Value) -> Option<f32> {
    let number = value.as_f64()?;
    let narrow = number as f32;
    narrow.is_finite().then_some(narrow)
}

fn parse_columns(value: Option<&Value>) -> [Option<f32>; 3] {
    let mut out = [None; 3];
    let Some(Value::Array(items)) = value else {
        return out;
    };
    for (ix, slot) in out.iter_mut().enumerate() {
        let min = if ix == 2 { MIN_DATA_COLUMN_WIDTH } else { MIN_COLUMN_WIDTH };
        if let Some(width) = items.get(ix).and_then(as_finite_f32)
            && (min..=MAX_COLUMN_WIDTH).contains(&width)
        {
            *slot = Some(width);
        }
    }
    out
}

fn valid_key(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_KEY_BYTES {
        return None;
    }
    let parsed = KeyPath::parse(raw)?;
    Some(parsed.text())
}

fn valid_font_family(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_FONT_FAMILY_BYTES || trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn valid_font_size(raw: u64) -> Option<u8> {
    let size = u8::try_from(raw).ok()?;
    (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&size).then_some(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_preserves_valid_values_and_null_columns() {
        let state = Remembered {
            version: FORMAT_VERSION,
            key: Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft".into()),
            columns: [Some(250.0), None, Some(480.0)],
            tree_width: 320.0,
            font_family: Some("Consolas".into()),
            font_size: Some(15),
        };
        let json = state.to_json();
        assert!(json.contains("null"), "{json}");
        assert_eq!(Remembered::from_json(&json), state);
    }

    #[test]
    fn damaged_or_unknown_version_falls_back_to_defaults() {
        assert_eq!(Remembered::from_json("not json at all"), Remembered::default());
        assert_eq!(Remembered::from_json("[]"), Remembered::default());
        assert_eq!(
            Remembered::from_json(r#"{"version": 99, "tree_width": 350, "font_size": 14}"#),
            Remembered::default()
        );
        assert_eq!(Remembered::from_json(r#"{"tree_width": 350}"#), Remembered::default());
    }

    #[test]
    fn absurd_numbers_and_bad_fields_fall_back_only_for_that_part() {
        let json = r#"{
            "version": 1,
            "key": "not a registry path",
            "columns": [300, -50, 99999],
            "tree_width": 50000,
            "font_family": "Segoe UI",
            "font_size": 99
        }"#;
        let parsed = Remembered::from_json(json);
        assert_eq!(parsed.key, None);
        assert_eq!(parsed.columns, [Some(300.0), None, None]);
        assert_eq!(parsed.tree_width, DEFAULT_TREE_WIDTH);
        assert_eq!(parsed.font_family.as_deref(), Some("Segoe UI"));
        assert_eq!(parsed.font_size, None);

        let too_small = r#"{
            "version": 1,
            "key": "HKLM\\SOFTWARE",
            "columns": [10, 120, 50],
            "tree_width": 10,
            "font_family": "bad\nname",
            "font_size": 4
        }"#;
        let parsed = Remembered::from_json(too_small);
        assert_eq!(parsed.key.as_deref(), Some(r"HKEY_LOCAL_MACHINE\SOFTWARE"));
        assert_eq!(parsed.columns, [None, Some(120.0), None]);
        assert_eq!(parsed.tree_width, DEFAULT_TREE_WIDTH);
        assert_eq!(parsed.font_family, None);
        assert_eq!(parsed.font_size, None);
    }

    #[test]
    fn sanitize_bounds_extreme_in_memory_values() {
        let dirty = Remembered {
            version: 0,
            key: Some(r"HKCU\Software".into()),
            columns: [Some(f32::NAN), Some(120.4), Some(99_999.0)],
            tree_width: f32::INFINITY,
            font_family: Some("  Cascadia Code  ".into()),
            font_size: Some(30),
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.version, FORMAT_VERSION);
        assert_eq!(clean.key.as_deref(), Some(r"HKEY_CURRENT_USER\Software"));
        assert_eq!(clean.columns, [None, Some(120.0), None]);
        assert_eq!(clean.tree_width, DEFAULT_TREE_WIDTH);
        assert_eq!(clean.font_family.as_deref(), Some("Cascadia Code"));
        assert_eq!(clean.font_size, None);
    }
}
