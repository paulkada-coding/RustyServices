//! Incremental search over a registry branch through [`Walk`].

use crate::registry::{
    RegistrySource,
    path::{KeyPath, Name},
    value::{Kind, Meaning, ValueSeen, meaning, utf16_units},
    walk::{Step, Walk},
};

/// Maximum number of matches collected before a [`Search`] stops.
pub const MAX_FOUND: usize = 10_000;

/// What to look for and where to look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub keys: bool,
    pub values: bool,
    pub data: bool,
    pub whole: bool,
}

/// Which part of a key matched the query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Key,
    Value(Name),
    Data(Name),
}

/// One match returned by [`Search::step`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub key: KeyPath,
    pub what: What,
}

/// Output of one [`Search::step`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchStep {
    pub found: Vec<Found>,
    pub done: bool,
}

/// Searches a registry branch one key per [`step`](Self::step) so callers can show progress and cancel.
#[derive(Clone, Debug)]
pub struct Search {
    query: Query,
    /// Uppercased UTF-16 needle, matching `Name`'s 1:1 case folding.
    needle: Vec<u16>,
    number: Option<u64>,
    bytes: Option<Vec<u8>>,
    walk: Walk,
    at_start: bool,
    keys_read: usize,
    closed: usize,
    not_searched: usize,
    links_not_followed: usize,
    found_count: usize,
    reached_limit: bool,
    done: bool,
}

impl Search {
    /// Starts a search below `from`. The starting key itself is not matched as a key, though its values are.
    pub fn new(from: &KeyPath, query: Query) -> Self {
        let needle: Vec<u16> = query.text.encode_utf16().map(upper_unit).collect();
        let number = parse_number(&query.text);
        let bytes = parse_bytes(&query.text);
        let empty = needle.is_empty() || (!query.keys && !query.values && !query.data);

        let walk = if !query.values && !query.data {
            Walk::new(from).without_values()
        } else if !query.data {
            Walk::new(from).with_value_limit(0)
        } else {
            Walk::new(from)
        };

        Self {
            query,
            needle,
            number,
            bytes,
            walk,
            at_start: true,
            keys_read: 0,
            closed: 0,
            not_searched: 0,
            links_not_followed: 0,
            found_count: 0,
            reached_limit: false,
            done: empty,
        }
    }

    /// Number of keys that were opened during the search.
    pub fn keys_read(&self) -> usize {
        self.keys_read
    }

    /// Number of keys that could not be opened or whose values or subkeys failed to list.
    pub fn closed(&self) -> usize {
        self.closed
    }

    /// Number of values whose full data could not be read for searching (over `MOST_WHOLE` or failed).
    pub fn not_searched(&self) -> usize {
        self.not_searched
    }

    /// Number of symbolic links skipped because following them would create a cycle.
    pub fn links_not_followed(&self) -> usize {
        self.links_not_followed
    }

    /// Total number of matches returned so far.
    pub fn found_count(&self) -> usize {
        self.found_count
    }

    /// `true` if the search stopped because [`MAX_FOUND`] matches were reached.
    pub fn reached_limit(&self) -> bool {
        self.reached_limit
    }

    /// `true` once the search has finished or hit [`MAX_FOUND`].
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Advances the search by one key.
    pub fn step(&mut self, source: &mut (impl RegistrySource + ?Sized)) -> SearchStep {
        if self.done {
            return SearchStep { found: Vec::new(), done: true };
        }

        let Some(step) = self.walk.next(source) else {
            self.done = true;
            return SearchStep { found: Vec::new(), done: true };
        };

        let is_start = self.at_start;
        self.at_start = false;
        let mut found = Vec::new();

        match step {
            Step::Closed { .. } => {
                self.closed += 1;
            }
            Step::Key { path, values, keys_error, link_not_followed, .. } => {
                self.keys_read += 1;
                if link_not_followed {
                    self.links_not_followed += 1;
                }
                if values.is_err() || keys_error.is_some() {
                    self.closed += 1;
                }

                // Never match the starting key itself; only keys inside it.
                if !is_start
                    && self.query.keys
                    && let Some(name) = path.name()
                    && match_units(name.units(), &self.needle, self.query.whole)
                {
                    self.record(&mut found, Found { key: path.clone(), what: What::Key });
                }

                if let Ok(values) = values {
                    for value in values {
                        if self.reached_limit {
                            break;
                        }
                        if self.query.values
                            && match_units(value.name.units(), &self.needle, self.query.whole)
                        {
                            self.record(
                                &mut found,
                                Found { key: path.clone(), what: What::Value(value.name.clone()) },
                            );
                        }
                        if self.reached_limit {
                            break;
                        }
                        if self.query.data {
                            let matched = if value.is_whole() {
                                self.match_data(&value)
                            } else {
                                // Values over MOST_DATA arrive short from `values`; read them whole here.
                                match source.whole(&path, &value.name) {
                                    Ok(full) => {
                                        if !full.is_whole() {
                                            self.not_searched += 1;
                                        }
                                        self.match_data(&full)
                                    }
                                    Err(_) => {
                                        self.not_searched += 1;
                                        self.match_data(&value)
                                    }
                                }
                            };
                            if matched {
                                self.record(
                                    &mut found,
                                    Found { key: path.clone(), what: What::Data(value.name) },
                                );
                            }
                        }
                    }
                }
            }
        }

        if self.reached_limit || self.walk.is_done() {
            self.done = true;
        }
        SearchStep { found, done: self.done }
    }

    fn record(&mut self, found: &mut Vec<Found>, item: Found) {
        if self.found_count >= MAX_FOUND {
            self.reached_limit = true;
            return;
        }
        found.push(item);
        self.found_count += 1;
        if self.found_count >= MAX_FOUND {
            self.reached_limit = true;
        }
    }

    fn match_data(&self, value: &ValueSeen) -> bool {
        match meaning(value.kind, &value.data, value.size) {
            Meaning::Text(units) => match_units(&units, &self.needle, self.query.whole),
            Meaning::Texts(items) => {
                items.iter().any(|item| match_units(item, &self.needle, self.query.whole))
            }
            Meaning::Number32(n) => self.number == Some(u64::from(n)),
            Meaning::Number64(n) => self.number == Some(n),
            Meaning::Bytes => self.match_bytes(value),
            Meaning::Invalid(_) => {
                // Odd-length or truncated text kinds are still searched as text on the units present.
                let text_matched = match value.kind {
                    Kind::SZ | Kind::EXPAND_SZ | Kind::LINK => {
                        match_units(&utf16_units(&value.data), &self.needle, self.query.whole)
                    }
                    Kind::MULTI_SZ => utf16_units(&value.data)
                        .split(|&unit| unit == 0)
                        .any(|item| match_units(item, &self.needle, self.query.whole)),
                    _ => false,
                };
                text_matched || self.match_bytes(value)
            }
        }
    }

    fn match_bytes(&self, value: &ValueSeen) -> bool {
        let Some(pattern) = self.bytes.as_deref() else {
            return false;
        };
        if self.query.whole {
            value.is_whole() && value.data.as_ref() == pattern
        } else {
            value.data.windows(pattern.len()).any(|window| window == pattern)
        }
    }
}

fn match_units(haystack: &[u16], needle: &[u16], whole: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    if whole {
        return haystack.len() == needle.len()
            && haystack.iter().zip(needle).all(|(&h, &n)| upper_unit(h) == n);
    }
    haystack.windows(needle.len()).any(|win| win.iter().zip(needle).all(|(&h, &n)| upper_unit(h) == n))
}

/// Same 1:1 uppercasing rule as [`Name::same`](crate::registry::path::Name::same).
fn upper_unit(unit: u16) -> u16 {
    if unit < 128 {
        return if (u16::from(b'a')..=u16::from(b'z')).contains(&unit) { unit - 32 } else { unit };
    }
    if let Some(c) = char::from_u32(u32::from(unit)) {
        let mut upper = c.to_uppercase();
        if let (Some(first), None) = (upper.next(), upper.next())
            && let Ok(code) = u16::try_from(u32::from(first))
            && code >= 128
        {
            return code;
        }
    }
    unit
}

/// Parses a decimal or `0x`-prefixed hexadecimal unsigned 64-bit number.
fn parse_number(text: &str) -> Option<u64> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return u64::from_str_radix(hex, 16).ok();
    }
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Parses at least two 2-digit hexadecimal bytes separated by spaces or commas (e.g. `"3f 00 a1"`).
fn parse_bytes(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.is_empty() || text.starts_with(',') || text.ends_with(',') {
        return None;
    }
    // Reject empty comma-separated items such as `"3f,,00"` or `"3f, ,00"`.
    let mut bytes = Vec::new();
    for group in text.split(',') {
        let group = group.trim();
        if group.is_empty() {
            return None;
        }
        for token in group.split_ascii_whitespace() {
            if token.len() != 2 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            bytes.push(u8::from_str_radix(token, 16).ok()?);
        }
    }
    (bytes.len() >= 2).then_some(bytes)
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
