//! Iterative depth-first traversal over a [`RegistrySource`], one key at a time.
//!
//! Keeps only the current path and unvisited sibling names in memory so large branches (such as
//! `HKEY_CLASSES_ROOT\Interface`) can be walked, paused, and stopped without retaining visited keys.

use crate::{
    registry::{
        KeyInfo, MOST_DATA, RegistrySource,
        path::{KeyPath, Name, Root},
        value::ValueSeen,
    },
    source::SourceError,
};

/// Maximum depth below a root that [`Walk`] descends into, matching the Windows registry limit.
pub const MAX_DEPTH: usize = 512;

/// One key visited by [`Walk::next`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// The key was opened. Values and subkeys are read independently, so either can fail on its own.
    Key {
        path: KeyPath,
        info: KeyInfo,
        values: Result<Vec<ValueSeen>, SourceError>,
        keys_error: Option<SourceError>,
        /// `true` when this key is a symbolic link that was not followed to prevent a cycle.
        link_not_followed: bool,
    },
    /// The key itself could not be opened (access denied, gone, or another error).
    Closed { path: KeyPath, error: SourceError },
}

#[derive(Clone, Debug)]
enum LinkTarget {
    Path(KeyPath),
    Raw(Name),
}

impl LinkTarget {
    fn from_name(name: &Name) -> Self {
        match String::from_utf16(name.units()).ok().and_then(|text| KeyPath::parse(&text)) {
            Some(path) => Self::Path(path),
            None => Self::Raw(name.clone()),
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Path(a), Self::Path(b)) => a.same(b),
            (Self::Raw(a), Self::Raw(b)) => a.same(b),
            _ => false,
        }
    }

    fn is_self_or_ancestor(&self, current: &KeyPath) -> bool {
        match self {
            Self::Path(target) => current.starts_with(target),
            Self::Raw(_) => false,
        }
    }
}

/// Depth-first, non-recursive walker over a registry branch in the order returned by the source.
#[derive(Clone, Debug)]
pub struct Walk {
    root: Root,
    /// Path segments of the key last visited (initially the starting key).
    current: Vec<Name>,
    /// Number of segments in the starting key.
    base_len: usize,
    /// `frames[k]` holds remaining unvisited children of `current[..base_len + k]` in reverse order.
    frames: Vec<Vec<Name>>,
    /// `(depth, target)` for symbolic links already followed higher up on the current path.
    active_links: Vec<(usize, LinkTarget)>,
    started: bool,
    /// `Some(limit)` reads values up to `limit` bytes; `None` skips reading values altogether.
    value_limit: Option<usize>,
    keys_read: usize,
    closed: usize,
    values_failed: usize,
    keys_failed: usize,
    links_not_followed: usize,
}

impl Walk {
    /// Starts a walk at `from`, reading values up to [`MOST_DATA`] bytes.
    pub fn new(from: &KeyPath) -> Self {
        let current = from.names.to_vec();
        let base_len = current.len();
        Self {
            root: from.root,
            current,
            base_len,
            frames: Vec::new(),
            active_links: Vec::new(),
            started: false,
            value_limit: Some(MOST_DATA),
            keys_read: 0,
            closed: 0,
            values_failed: 0,
            keys_failed: 0,
            links_not_followed: 0,
        }
    }

    /// Limits how many bytes of each value are requested from the source.
    pub fn with_value_limit(mut self, most: usize) -> Self {
        self.value_limit = Some(most);
        self
    }

    /// Skips reading values when the caller only inspects keys.
    pub fn without_values(mut self) -> Self {
        self.value_limit = None;
        self
    }

    /// Number of keys that were opened.
    pub fn keys_read(&self) -> usize {
        self.keys_read
    }

    /// Number of keys that could not be opened.
    pub fn closed(&self) -> usize {
        self.closed
    }

    /// Number of opened keys whose values could not be listed.
    pub fn values_failed(&self) -> usize {
        self.values_failed
    }

    /// Number of opened keys whose subkeys could not be listed.
    pub fn keys_failed(&self) -> usize {
        self.keys_failed
    }

    /// Number of symbolic links skipped because following them would create a cycle.
    pub fn links_not_followed(&self) -> usize {
        self.links_not_followed
    }

    /// `true` once every reachable key in the branch has been yielded.
    pub fn is_done(&self) -> bool {
        self.started && self.frames.iter().all(Vec::is_empty)
    }

    /// Visits the next key in depth-first order, or returns `None` when the branch is finished.
    pub fn next(&mut self, source: &mut (impl RegistrySource + ?Sized)) -> Option<Step> {
        if !self.started {
            self.started = true;
        } else if !self.advance() {
            return None;
        }

        let path = KeyPath { root: self.root, names: self.current.as_slice().into() };
        let info = match source.key_quick(&path) {
            Ok(info) => info,
            Err(error) => {
                self.closed += 1;
                return Some(Step::Closed { path, error });
            }
        };
        self.keys_read += 1;

        // Follow symbolic links (matching `regedit` and `reg export`), stopping only when the target is
        // this key, an ancestor on the current path, or a target already followed higher up on the path.
        let link_target = info.link.as_ref().map(LinkTarget::from_name);
        let cycle = link_target.as_ref().is_some_and(|target| {
            target.is_self_or_ancestor(&path) || self.active_links.iter().any(|(_, seen)| seen.same(target))
        });
        if cycle {
            self.links_not_followed += 1;
            return Some(Step::Key {
                path,
                info,
                values: Ok(Vec::new()),
                keys_error: None,
                link_not_followed: true,
            });
        }

        let values = if let Some(limit) = self.value_limit {
            let result = source.values(&path, limit);
            if result.is_err() {
                self.values_failed += 1;
            }
            result
        } else {
            Ok(Vec::new())
        };

        let keys_error = if self.current.len() < MAX_DEPTH {
            match source.keys(&path) {
                Ok(mut children) => {
                    if !children.is_empty() {
                        if let Some(target) = link_target {
                            self.active_links.push((self.current.len(), target));
                        }
                        // Reverse so `pop()` yields children in the exact order Windows returned them.
                        children.reverse();
                        self.frames.push(children);
                    }
                    None
                }
                Err(error) => {
                    self.keys_failed += 1;
                    Some(error)
                }
            }
        } else {
            None
        };

        Some(Step::Key { path, info, values, keys_error, link_not_followed: false })
    }

    fn advance(&mut self) -> bool {
        while let Some(last) = self.frames.last_mut() {
            if let Some(child) = last.pop() {
                // Release large sibling buffers as soon as the last sibling is popped.
                if last.is_empty() {
                    *last = Vec::new();
                }
                let parent_len = self.base_len + self.frames.len() - 1;
                self.current.truncate(parent_len);
                // Drop link targets from subtrees we have now left.
                self.active_links.retain(|(depth, _)| *depth <= parent_len);
                self.current.push(child);
                return true;
            }
            self.frames.pop();
        }
        self.current.clear();
        self.active_links.clear();
        false
    }
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
