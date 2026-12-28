//! Registry roots, raw UTF-16 names, and key paths.

use std::{cmp::Ordering, fmt, sync::Arc};

/// The five predefined roots shown in the tree, in the same order as `regedit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Root {
    ClassesRoot,
    CurrentUser,
    LocalMachine,
    Users,
    CurrentConfig,
}

impl Root {
    pub const ALL: [Self; 5] =
        [Self::ClassesRoot, Self::CurrentUser, Self::LocalMachine, Self::Users, Self::CurrentConfig];

    pub fn name(self) -> &'static str {
        match self {
            Self::ClassesRoot => "HKEY_CLASSES_ROOT",
            Self::CurrentUser => "HKEY_CURRENT_USER",
            Self::LocalMachine => "HKEY_LOCAL_MACHINE",
            Self::Users => "HKEY_USERS",
            Self::CurrentConfig => "HKEY_CURRENT_CONFIG",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::ClassesRoot => "HKCR",
            Self::CurrentUser => "HKCU",
            Self::LocalMachine => "HKLM",
            Self::Users => "HKU",
            Self::CurrentConfig => "HKCC",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|root| text.eq_ignore_ascii_case(root.name()) || text.eq_ignore_ascii_case(root.short()))
    }
}

impl fmt::Display for Root {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Raw UTF-16 units of a key or value name.
///
/// Windows names can hold unpaired surrogates or zero characters and must round-trip untouched, so they
/// cannot be stored as a UTF-8 `String`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Name(Arc<[u16]>);

impl Name {
    pub fn from_units(units: impl Into<Arc<[u16]>>) -> Self {
        Self(units.into())
    }

    pub fn units(&self) -> &[u16] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has_zero(&self) -> bool {
        self.0.contains(&0)
    }

    /// Case-insensitive equality using simple 1:1 uppercasing, without accent folding.
    ///
    /// Non-ASCII units never fold into ASCII. This is an approximation for user-typed paths, not exact
    /// Windows kernel matching, so callers must prefer exact equality whenever raw names are available.
    pub fn same(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().zip(other.0.iter()).all(|(&a, &b)| a == b || upper_unit(a) == upper_unit(b))
    }

    /// Uppercased units, for case-insensitive indexing in memory.
    pub(crate) fn upper_key(&self) -> Box<[u16]> {
        self.0.iter().map(|&unit| upper_unit(unit)).collect()
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        Self(units.into())
    }
}

impl From<&Self> for Name {
    fn from(name: &Self) -> Self {
        name.clone()
    }
}

/// Total order for sorting keys and values: case-insensitive first, then raw UTF-16 units so distinct names
/// never compare equal.
pub fn cmp_names(a: &Name, b: &Name) -> Ordering {
    a.0.iter()
        .map(|&unit| upper_unit(unit))
        .cmp(b.0.iter().map(|&unit| upper_unit(unit)))
        .then_with(|| a.0.cmp(&b.0))
}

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

/// A root and zero or more subkey names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyPath {
    pub root: Root,
    pub names: Arc<[Name]>,
}

impl KeyPath {
    pub fn root(root: Root) -> Self {
        Self { root, names: Arc::from([]) }
    }

    pub fn child(&self, name: &Name) -> Self {
        let mut names = Vec::with_capacity(self.names.len() + 1);
        names.extend(self.names.iter().cloned());
        names.push(name.clone());
        Self { root: self.root, names: names.into() }
    }

    pub fn parent(&self) -> Option<Self> {
        let len = self.names.len().checked_sub(1)?;
        Some(Self { root: self.root, names: self.names[..len].into() })
    }

    pub fn name(&self) -> Option<&Name> {
        self.names.last()
    }

    pub fn depth(&self) -> usize {
        self.names.len()
    }

    pub fn starts_with(&self, prefix: &Self) -> bool {
        self.root == prefix.root
            && self.names.len() >= prefix.names.len()
            && self.names.iter().zip(prefix.names.iter()).all(|(a, b)| a.same(b))
    }

    /// Exact prefix match on raw units, for paths that already come from the tree.
    pub(crate) fn starts_with_exact(&self, prefix: &Self) -> bool {
        self.root == prefix.root && self.names.starts_with(&prefix.names)
    }

    /// Case-insensitive path equality, checking from the leaf so siblings diverge immediately.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.root == other.root
            && self.names.len() == other.names.len()
            && self.names.iter().rev().zip(other.names.iter().rev()).all(|(a, b)| a.same(b))
    }

    /// Full path with the long root name, exact except for invalid UTF-16, for the clipboard.
    pub fn text(&self) -> String {
        let mut out = self.root.name().to_owned();
        for name in self.names.iter() {
            out.push('\\');
            out.push_str(&String::from_utf16_lossy(name.units()));
        }
        out
    }

    /// Parses a path typed in the address bar or copied from another tool.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).unwrap_or(text).trim();
        let text = text.strip_suffix('\\').unwrap_or(text);
        if text.is_empty() {
            return None;
        }
        let (root, rest) = if let Some(kernel) = text.strip_prefix('\\') {
            let mut parts = kernel.split('\\');
            if !parts.next()?.eq_ignore_ascii_case("REGISTRY") {
                return None;
            }
            let hive = parts.next()?;
            let root = if hive.eq_ignore_ascii_case("MACHINE") {
                Root::LocalMachine
            } else if hive.eq_ignore_ascii_case("USER") {
                Root::Users
            } else {
                return None;
            };
            (root, parts)
        } else {
            let mut parts = text.split('\\');
            let first = parts.next()?;
            let root_part = if first.eq_ignore_ascii_case("Computer") { parts.next()? } else { first };
            (Root::parse(root_part)?, parts)
        };
        let mut names = Vec::new();
        for part in rest {
            if part.is_empty() {
                return None;
            }
            names.push(Name::from(part));
        }
        Some(Self { root, names: names.into() })
    }

    /// The corresponding key in the 32-bit view under `HKLM\SOFTWARE\WOW6432Node`, and back.
    pub fn other_view(&self) -> Option<Self> {
        if self.root != Root::LocalMachine {
            return None;
        }
        let first = self.names.first()?;
        if !first.same(&Name::from("SOFTWARE")) {
            return None;
        }
        let wow = Name::from("WOW6432Node");
        let mut names = Vec::with_capacity(self.names.len() + 1);
        names.push(first.clone());
        if self.names.get(1).is_some_and(|second| second.same(&wow)) {
            names.extend(self.names[2..].iter().cloned());
        } else {
            names.push(wow);
            names.extend(self.names[1..].iter().cloned());
        }
        Some(Self { root: self.root, names: names.into() })
    }

    /// The same path under `HKEY_LOCAL_MACHINE` if this is `HKEY_CURRENT_USER`, and the other way round.
    pub fn counterpart(&self) -> Option<Self> {
        let root = match self.root {
            Root::CurrentUser => Root::LocalMachine,
            Root::LocalMachine => Root::CurrentUser,
            _ => return None,
        };
        Some(Self { root, names: self.names.clone() })
    }
}
