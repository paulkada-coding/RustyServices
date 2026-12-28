//! Types, rules, tree state, and an in-memory registry for the Registry tab. No Windows calls here.

pub mod binary;
pub mod demo;
pub mod export;
pub mod find;
pub mod path;
pub mod print;
pub mod remembered;
pub mod resources;
pub mod security;
pub mod shown;
pub mod target;
pub mod tree;
pub mod value;
pub mod walk;

#[cfg(test)]
mod tests;

use crate::{
    registry::{
        path::{KeyPath, Name},
        value::ValueSeen,
    },
    source::{Problem, SourceError},
};

/// Largest value read automatically: 1 MB.
pub const MOST_DATA: usize = 1024 * 1024;
/// Largest value read whole on demand (export and search): 64 MB.
pub const MOST_WHOLE: usize = 64 * 1024 * 1024;
/// Beyond this many keys or values in one key, enumeration stops with an error.
pub const MOST_ENTRIES: usize = 200_000;

/// Error returned when a key or value name holds a zero character, which the usual Windows functions cannot
/// open.
pub fn zero_name_error() -> SourceError {
    SourceError::Failed(Problem {
        code: 0,
        message: "Its name holds a zero character, and the usual functions of Windows cannot open it.".into(),
    })
}

/// Error returned when a key holds more than [`MOST_ENTRIES`] subkeys or values.
pub fn too_many_entries(what: &str) -> SourceError {
    let message = format!("This key has more than {MOST_ENTRIES} {what}: the rest were not read.");
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

/// Metadata about a single open key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyInfo {
    pub keys: usize,
    pub values: usize,
    pub class: Name,
    /// Last write time as a Windows file time in UTC (100 ns intervals since 1601-01-01).
    pub written: u64,
    /// Where it leads, if this key is a symbolic link.
    pub link: Option<Name>,
    /// Only for `HKEY_CLASSES_ROOT`: where it is really written, the user's classes first.
    pub places: Vec<KeyPath>,
}

/// Used by one worker thread. The tests use [`demo::Invented`].
pub trait RegistrySource {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError>;
    /// Like [`key`](Self::key), skipping extra lookups (such as `HKEY_CLASSES_ROOT` backing places)
    /// that bulk walks do not need.
    fn key_quick(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        self.key(key)
    }
    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError>;
    /// The data of each value up to `most` bytes.
    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError>;
    /// Reads one value, keeping at most [`MOST_DATA`] bytes (1 MB).
    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError>;
    /// Reads one value whole, keeping at most [`MOST_WHOLE`] bytes (64 MB).
    fn whole(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.value(key, name)
    }
    /// `true`: `regedit` is forbidden by an administrator, and this app follows.
    fn is_forbidden(&mut self) -> bool;
    /// Reads owner, group, and DACL of `key`.
    fn security(&mut self, _key: &KeyPath) -> Result<security::Descriptor, SourceError> {
        Err(SourceError::Failed(Problem { code: 0, message: "not read here".into() }))
    }
    /// Computes the effective access mask of `account` on `key`.
    fn effective(&mut self, _key: &KeyPath, _account: &str) -> Result<u32, SourceError> {
        Err(SourceError::Failed(Problem { code: 0, message: "not read here".into() }))
    }
}
