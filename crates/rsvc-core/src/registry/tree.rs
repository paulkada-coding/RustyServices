//! State of the registry key tree on the left, without any drawing.
//!
//! Used directly on the UI thread, so every operation avoids O(n^2) work and frees memory when a large
//! branch is closed.

use crate::{
    registry::{
        KeyInfo,
        path::{KeyPath, Name, Root, cmp_names},
    },
    source::{Problem, SourceError},
};
use std::{cmp::Ordering, ops::Range};

/// One visible line of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub path: KeyPath,
    pub depth: usize,
    pub state: LineState,
    /// Marked on refresh so `to_ask` queries the arrow again while keeping the previous one visible.
    stale: bool,
}

/// What is known about a line's arrow, expansion, and link target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineState {
    pub open: bool,
    pub inside: Inside,
    /// Where it leads, if the key is a symbolic link.
    pub link: Option<Name>,
}

/// Whether a key has subkeys, or why that could not be learned. Denied is never shown as nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Inside {
    #[default]
    NotKnown,
    Nothing,
    Some,
    Denied,
    Failed(Problem),
}

/// Visible lines of the registry tree.
#[derive(Clone, Debug)]
pub struct Tree {
    lines: Vec<Line>,
    /// Keys that were opened and whose children have not arrived yet.
    reading: Vec<KeyPath>,
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

impl Tree {
    /// Starts with the five roots, all closed.
    pub fn new() -> Self {
        let lines = Root::ALL
            .into_iter()
            .map(|root| Line {
                path: KeyPath::root(root),
                depth: 0,
                state: LineState::default(),
                stale: false,
            })
            .collect();
        Self { lines, reading: Vec::new() }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Finds `path` by exact units first, falling back to case-insensitive matching for user-typed paths.
    pub fn line_of(&self, path: &KeyPath) -> Option<usize> {
        let depth = path.depth();
        self.lines.iter().position(|line| line.depth == depth && line.path == *path).or_else(|| {
            self.lines
                .iter()
                .position(|line| line.depth == depth && line.path.root == path.root && line.path.same(path))
        })
    }

    pub fn parent_line(&self, line: usize) -> Option<usize> {
        let depth = self.lines.get(line)?.depth;
        if depth == 0 {
            return None;
        }
        self.lines[..line].iter().rposition(|other| other.depth < depth)
    }

    /// Marks `path` as open. Returns `true` if its children must be read from the source.
    pub fn open(&mut self, path: &KeyPath) -> bool {
        let Some(ix) = self.line_of(path) else { return false };
        let line = &mut self.lines[ix];
        if line.state.open || (!line.stale && matches!(line.state.inside, Inside::Nothing | Inside::Denied)) {
            return false;
        }
        line.state.open = true;
        line.stale = false;
        let canonical = line.path.clone();
        if !self.reading.contains(&canonical) {
            self.reading.push(canonical);
        }
        true
    }

    /// Prepares the tree for a refresh (`F5`): returns every open key in line order so its children can be
    /// read again, and marks every other line stale so its arrow is checked again while keeping the old one.
    pub fn refresh(&mut self) -> Vec<KeyPath> {
        let mut open = Vec::new();
        for line in &mut self.lines {
            if line.state.open {
                line.stale = false;
                open.push(line.path.clone());
            } else {
                line.stale = true;
            }
        }
        for path in &open {
            if !self.reading.contains(path) {
                self.reading.push(path.clone());
            }
        }
        open
    }

    /// Collapses `path` and forgets everything below it, freeing the memory.
    pub fn close(&mut self, path: &KeyPath) {
        let Some(ix) = self.line_of(path) else { return };
        let canonical = self.lines[ix].path.clone();
        self.lines[ix].state.open = false;
        self.drop_descendants(ix, &canonical);
    }

    /// Applies the subkeys read for `path`. Ignored if the key is no longer open; on refresh (`F5`), open
    /// descendants that still exist remain open with their state intact.
    pub fn children(&mut self, path: &KeyPath, result: Result<Vec<Name>, SourceError>) {
        let Some(ix) = self.line_of(path) else { return };
        if !self.lines[ix].state.open {
            return;
        }
        let canonical = self.lines[ix].path.clone();
        let base_depth = self.lines[ix].depth;
        self.lines[ix].stale = false;
        self.reading.retain(|pending| pending != &canonical);
        match result {
            Err(SourceError::NotFound) => self.gone(&canonical),
            Err(SourceError::Denied) => {
                self.lines[ix].state.open = false;
                self.lines[ix].state.inside = Inside::Denied;
                self.drop_descendants(ix, &canonical);
            }
            Err(SourceError::Failed(problem)) => {
                self.lines[ix].state.open = false;
                self.lines[ix].state.inside = Inside::Failed(problem);
                self.drop_descendants(ix, &canonical);
            }
            Ok(mut names) => {
                names.sort_by(cmp_names);
                names.dedup();
                if names.is_empty() {
                    self.lines[ix].state.open = false;
                    self.lines[ix].state.inside = Inside::Nothing;
                    self.drop_descendants(ix, &canonical);
                    return;
                }
                self.lines[ix].state.inside = Inside::Some;
                self.replace_children(ix, &canonical, base_depth + 1, names);
            }
        }
    }

    /// Records the arrow and link answer for `path`.
    pub fn inside(&mut self, path: &KeyPath, info: Result<KeyInfo, SourceError>) {
        let Some(ix) = self.line_of(path) else { return };
        match info {
            Ok(info) => {
                self.lines[ix].stale = false;
                self.lines[ix].state.link = info.link;
                if info.keys > 0 {
                    self.lines[ix].state.inside = Inside::Some;
                } else {
                    self.lines[ix].state.inside = Inside::Nothing;
                    if self.lines[ix].state.open {
                        let canonical = self.lines[ix].path.clone();
                        self.lines[ix].state.open = false;
                        self.drop_descendants(ix, &canonical);
                    }
                }
            }
            Err(SourceError::NotFound) => {
                let canonical = self.lines[ix].path.clone();
                self.gone(&canonical);
            }
            Err(SourceError::Denied) => {
                self.lines[ix].stale = false;
                self.lines[ix].state.inside = Inside::Denied;
                if self.lines[ix].state.open {
                    let canonical = self.lines[ix].path.clone();
                    self.lines[ix].state.open = false;
                    self.drop_descendants(ix, &canonical);
                }
            }
            Err(SourceError::Failed(problem)) => {
                self.lines[ix].stale = false;
                self.lines[ix].state.inside = Inside::Failed(problem);
                if self.lines[ix].state.open {
                    let canonical = self.lines[ix].path.clone();
                    self.lines[ix].state.open = false;
                    self.drop_descendants(ix, &canonical);
                }
            }
        }
    }

    /// Lines in `range` whose arrow is unknown or stale after a refresh.
    pub fn to_ask(&self, range: Range<usize>) -> Vec<KeyPath> {
        let start = range.start.min(self.lines.len());
        let end = range.end.min(self.lines.len());
        if start >= end {
            return Vec::new();
        }
        self.lines[start..end]
            .iter()
            .filter(|line| !line.state.open && (line.state.inside == Inside::NotKnown || line.stale))
            .map(|line| line.path.clone())
            .collect()
    }

    /// Removes `path` and everything below it because the key no longer exists.
    pub fn gone(&mut self, path: &KeyPath) {
        let Some(ix) = self.line_of(path) else { return };
        let parent = self.parent_line(ix);
        let canonical = self.lines[ix].path.clone();
        self.reading.retain(|pending| !pending.starts_with_exact(&canonical));
        let end = subtree_end(&self.lines, ix);
        self.lines.drain(ix..end);
        if let Some(parent_ix) = parent {
            let parent_depth = self.lines[parent_ix].depth;
            let has_more = self.lines.get(parent_ix + 1).is_some_and(|next| next.depth > parent_depth);
            if !has_more && !self.reading.contains(&self.lines[parent_ix].path) {
                self.lines[parent_ix].state.open = false;
                self.lines[parent_ix].state.inside = Inside::Nothing;
            }
        }
        self.shrink();
    }

    /// `true` if `path` was opened and its children have not arrived yet.
    pub fn is_reading(&self, path: &KeyPath) -> bool {
        self.line_of(path).is_some_and(|ix| self.reading.contains(&self.lines[ix].path))
    }

    fn replace_children(&mut self, ix: usize, parent: &KeyPath, child_depth: usize, names: Vec<Name>) {
        let end = subtree_end(&self.lines, ix);
        if end == ix + 1 {
            let added = names.into_iter().map(|name| Line {
                path: parent.child(&name),
                depth: child_depth,
                state: LineState::default(),
                stale: false,
            });
            self.lines.splice(ix + 1..ix + 1, added);
            return;
        }
        // Both the old direct children and `names` are sorted by `cmp_names`, so a linear merge preserves
        // open subtrees without hashing 30,000 keys.
        let old: Vec<Line> = self.lines.drain(ix + 1..end).collect();
        let mut built = Vec::with_capacity(old.len().max(names.len()));
        let mut old_iter = old.into_iter().peekable();
        for name in names {
            loop {
                let order =
                    old_iter.peek().and_then(|line| line.path.name()).map(|old| cmp_names(&name, old));
                match order {
                    Some(Ordering::Greater) => {
                        if let Some(removed) = old_iter.next() {
                            self.forget_reading(&removed.path);
                        }
                        while let Some(removed) = old_iter.next_if(|line| line.depth > child_depth) {
                            self.forget_reading(&removed.path);
                        }
                    }
                    Some(Ordering::Equal) => {
                        if let Some(kept) = old_iter.next() {
                            built.push(kept);
                        }
                        while let Some(kept) = old_iter.next_if(|line| line.depth > child_depth) {
                            built.push(kept);
                        }
                        break;
                    }
                    Some(Ordering::Less) | None => {
                        built.push(Line {
                            path: parent.child(&name),
                            depth: child_depth,
                            state: LineState::default(),
                            stale: false,
                        });
                        break;
                    }
                }
            }
        }
        for removed in old_iter {
            self.forget_reading(&removed.path);
        }
        self.lines.splice(ix + 1..ix + 1, built);
        self.shrink();
    }

    fn drop_descendants(&mut self, ix: usize, canonical: &KeyPath) {
        self.reading.retain(|pending| !pending.starts_with_exact(canonical));
        let end = subtree_end(&self.lines, ix);
        if end > ix + 1 {
            self.lines.drain(ix + 1..end);
            self.shrink();
        }
    }

    fn forget_reading(&mut self, path: &KeyPath) {
        if !self.reading.is_empty() {
            self.reading.retain(|pending| pending != path);
        }
    }

    fn shrink(&mut self) {
        if self.lines.capacity() > self.lines.len().saturating_mul(2) + 64 {
            self.lines.shrink_to_fit();
        }
    }
}

/// First index after `ix` that is no longer a descendant of `lines[ix]`.
fn subtree_end(lines: &[Line], ix: usize) -> usize {
    let depth = lines[ix].depth;
    lines[ix + 1..].iter().position(|line| line.depth <= depth).map_or(lines.len(), |offset| ix + 1 + offset)
}
