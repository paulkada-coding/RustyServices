//! An in-memory registry for tests across crates, without touching Windows and without randomness.

use crate::{
    registry::{
        KeyInfo, MOST_DATA, MOST_ENTRIES, MOST_WHOLE, RegistrySource,
        path::{KeyPath, Name, Root},
        security::{Account, Applies, Descriptor, Entry, KEY_ALL_ACCESS, KEY_READ},
        too_many_entries,
        value::{Kind, ValueSeen},
        zero_name_error,
    },
    source::{Problem, SourceError},
};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Debug)]
struct StoredValue {
    name: Name,
    kind: Kind,
    data: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
struct Node {
    name: Name,
    class: Name,
    written: u64,
    link: Option<Name>,
    error: Option<SourceError>,
    security: Option<Descriptor>,
    effective: HashMap<String, Result<u32, SourceError>>,
    children: Vec<Node>,
    child_exact: HashMap<Name, usize>,
    child_upper: HashMap<Box<[u16]>, usize>,
    values: Vec<StoredValue>,
    value_exact: HashMap<Name, usize>,
    value_upper: HashMap<Box<[u16]>, usize>,
}

impl Node {
    fn child_index(&self, name: &Name) -> Option<usize> {
        self.child_exact.get(name).or_else(|| self.child_upper.get(&name.upper_key())).copied()
    }

    fn child(&self, name: &Name) -> Option<&Self> {
        self.child_index(name).map(|ix| &self.children[ix])
    }

    fn child_mut(&mut self, name: &Name) -> Option<&mut Self> {
        let ix = self.child_index(name)?;
        Some(&mut self.children[ix])
    }

    fn ensure_child(&mut self, name: &Name) -> &mut Self {
        let ix = if let Some(&ix) = self.child_exact.get(name) {
            ix
        } else {
            let ix = self.children.len();
            self.children.push(Self { name: name.clone(), ..Self::default() });
            self.child_exact.insert(name.clone(), ix);
            self.child_upper.entry(name.upper_key()).or_insert(ix);
            ix
        };
        &mut self.children[ix]
    }

    fn remove_child(&mut self, name: &Name) {
        let Some(ix) = self.child_index(name) else { return };
        self.children.remove(ix);
        self.child_exact.clear();
        self.child_upper.clear();
        for (pos, child) in self.children.iter().enumerate() {
            self.child_exact.insert(child.name.clone(), pos);
            self.child_upper.entry(child.name.upper_key()).or_insert(pos);
        }
    }

    fn value_index(&self, name: &Name) -> Option<usize> {
        self.value_exact.get(name).or_else(|| self.value_upper.get(&name.upper_key())).copied()
    }
}

/// An invented registry in memory implementing [`RegistrySource`].
#[derive(Clone, Debug)]
pub struct Invented {
    roots: [Node; 5],
    forbidden: bool,
}

impl Default for Invented {
    fn default() -> Self {
        Self::new()
    }
}

impl Invented {
    /// Starts with the five empty roots.
    pub fn new() -> Self {
        Self { roots: std::array::from_fn(|_| Node::default()), forbidden: false }
    }

    /// Ensures `path` and all its ancestor keys exist.
    pub fn add_key(&mut self, path: &KeyPath) -> &mut Self {
        self.ensure_node(path);
        self
    }

    /// Sets or replaces a value under `path`, creating missing keys along the way.
    pub fn set_value(
        &mut self,
        path: &KeyPath,
        name: impl Into<Name>,
        kind: Kind,
        data: impl Into<Vec<u8>>,
    ) -> &mut Self {
        let name = name.into();
        let data = data.into();
        let node = self.ensure_node(path);
        if let Some(&ix) = node.value_exact.get(&name) {
            node.values[ix] = StoredValue { name, kind, data };
        } else {
            let ix = node.values.len();
            node.value_exact.insert(name.clone(), ix);
            node.value_upper.entry(name.upper_key()).or_insert(ix);
            node.values.push(StoredValue { name, kind, data });
        }
        self
    }

    /// Sets the last-write file time (UTC) of `path`, creating missing keys along the way.
    pub fn written(&mut self, path: &KeyPath, written: u64) -> &mut Self {
        self.ensure_node(path).written = written;
        self
    }

    /// Sets the class name of `path`, creating missing keys along the way.
    pub fn class(&mut self, path: &KeyPath, class: impl Into<Name>) -> &mut Self {
        self.ensure_node(path).class = class.into();
        self
    }

    /// Makes `path` report [`SourceError::Denied`]. The key remains listed by its parent.
    pub fn deny(&mut self, path: &KeyPath) -> &mut Self {
        self.ensure_node(path).error = Some(SourceError::Denied);
        self
    }

    /// Makes `path` fail with `code`. The key remains listed by its parent.
    pub fn fail(&mut self, path: &KeyPath, code: u32) -> &mut Self {
        let problem = Problem { code, message: format!("Invented error {code}.").into() };
        self.ensure_node(path).error = Some(SourceError::Failed(problem));
        self
    }

    /// Marks `path` as a symbolic link leading to `target`.
    pub fn link(&mut self, path: &KeyPath, target: impl Into<Name>) -> &mut Self {
        self.ensure_node(path).link = Some(target.into());
        self
    }

    /// Removes `path` and everything below it. Does nothing for a root.
    pub fn remove(&mut self, path: &KeyPath) -> &mut Self {
        let Some((last, ancestors)) = path.names.split_last() else { return self };
        let mut node = &mut self.roots[root_index(path.root)];
        for part in ancestors {
            let Some(next) = node.child_mut(part) else { return self };
            node = next;
        }
        node.remove_child(last);
        self
    }

    /// Simulates `DisableRegistryTools` being set by an administrator.
    pub fn forbid(&mut self) -> &mut Self {
        self.forbidden = true;
        self
    }

    /// Sets the security descriptor returned by [`RegistrySource::security`] for `path`.
    pub fn security(&mut self, path: &KeyPath, descriptor: Descriptor) -> &mut Self {
        self.ensure_node(path).security = Some(descriptor);
        self
    }

    /// Sets the result returned by [`RegistrySource::effective`] for `(path, account)`.
    pub fn effective(
        &mut self,
        path: &KeyPath,
        account: &str,
        result: Result<u32, SourceError>,
    ) -> &mut Self {
        self.ensure_node(path).effective.insert(account.to_lowercase(), result);
        self
    }

    /// A deterministic registry containing normal keys, every strange case from `docs/registry.md`, and a
    /// key with 30,000 subkeys.
    pub fn example() -> Self {
        let mut reg = Self::new();
        let p = |root, parts: &[&str]| KeyPath {
            root,
            names: parts.iter().copied().map(Name::from).collect::<Vec<_>>().into(),
        };

        // Normal keys and standard kinds.
        let sync = p(Root::LocalMachine, &["SOFTWARE", "Example", "Sync"]);
        reg.set_value(&sync, "", Kind::SZ, utf16z(r"C:\Example\sync.exe"))
            .set_value(&sync, "Folder", Kind::SZ, utf16z(r"C:\Example"))
            .set_value(&sync, "Path", Kind::EXPAND_SZ, utf16z(r"%SystemRoot%\System32"))
            .set_value(&sync, "Interval", Kind::DWORD, 60u32.to_le_bytes())
            .set_value(&sync, "Reversed", Kind::DWORD_BIG_ENDIAN, 60u32.to_be_bytes())
            .set_value(&sync, "Large", Kind::QWORD, 1_000_000_000_000u64.to_le_bytes())
            .set_value(
                &sync,
                "Key",
                Kind::BINARY,
                (0..2048).map(|i| ((i * 37) & 0xFF) as u8).collect::<Vec<_>>(),
            )
            .set_value(&sync, "EmptyBinary", Kind::BINARY, Vec::new())
            .set_value(&sync, "Huge", Kind::BINARY, vec![0xAB; MOST_DATA + 64])
            .set_value(&sync, "Items", Kind::MULTI_SZ, utf16_multi(&["first", "", "third"]))
            .set_value(&sync, "Resources", Kind::RESOURCE_LIST, [1, 0, 0, 0])
            .written(&sync, 134_426_898_590_000_000)
            .class(&sync, "ExampleClass")
            .security(
                &sync,
                Descriptor {
                    owner: Some(Account::named("S-1-5-18", r"NT AUTHORITY\SYSTEM")),
                    group: Some(Account::named("S-1-5-18", r"NT AUTHORITY\SYSTEM")),
                    entries: vec![
                        Entry {
                            account: Account::named("S-1-5-18", r"NT AUTHORITY\SYSTEM"),
                            allow: true,
                            rights: KEY_ALL_ACCESS,
                            inherited: true,
                            applies: Applies::ThisKeyAndSubkeys,
                        },
                        Entry {
                            account: Account::named("S-1-5-32-544", r"BUILTIN\Administrators"),
                            allow: true,
                            rights: KEY_ALL_ACCESS,
                            inherited: true,
                            applies: Applies::ThisKeyAndSubkeys,
                        },
                        Entry {
                            account: Account::named("S-1-5-32-545", r"BUILTIN\Users"),
                            allow: true,
                            rights: KEY_READ,
                            inherited: true,
                            applies: Applies::ThisKeyAndSubkeys,
                        },
                        Entry {
                            account: Account::unknown("S-1-5-21-1-2-3-999"),
                            allow: false,
                            rights: KEY_ALL_ACCESS,
                            inherited: false,
                            applies: Applies::ThisKeyOnly,
                        },
                    ],
                    protected: false,
                    no_list: false,
                    unknown_entries: 0,
                },
            );

        // 32-bit view and HKCU counterpart.
        reg.set_value(
            &p(Root::LocalMachine, &["SOFTWARE", "WOW6432Node", "Example", "Sync"]),
            "Arch",
            Kind::SZ,
            utf16z("32-bit"),
        )
        .set_value(
            &p(Root::CurrentUser, &["Software", "Example", "Sync"]),
            "UserSetting",
            Kind::DWORD,
            1u32.to_le_bytes(),
        );

        // Every strange case from `docs/registry.md`.
        let strange = p(Root::LocalMachine, &["SOFTWARE", "Strange"]);
        reg.set_value(&strange, "UnnamedKind", Kind(0x12), [0xDE, 0xAD, 0xBE, 0xEF])
            .set_value(&strange, "KindNone", Kind::NONE, [0x01, 0x02])
            .set_value(&strange, "NoZero", Kind::SZ, utf16_raw("without terminator"))
            .set_value(&strange, "OddText", Kind::SZ, [0x41, 0x00, 0x42])
            .set_value(&strange, "MiddleZero", Kind::SZ, utf16z("before\0after"))
            .set_value(&strange, "ShortDword", Kind::DWORD, [0x01, 0x02])
            .set_value(&strange, "ShortQword", Kind::QWORD, [0x01, 0x02, 0x03, 0x04])
            .set_value(&strange, "Controls", Kind::SZ, utf16z("line1\r\nline2\t\u{202E}txt.exe"))
            .set_value(&strange, "EmptyText", Kind::SZ, Vec::new())
            .set_value(&strange, Name::from("hidden\0value"), Kind::SZ, utf16z("secret"))
            .add_key(&strange.child(&Name::from("look\t\u{202E}gpj.exe")))
            .add_key(&strange.child(&Name::from_units([0x0041, 0xD800, 0x0042])))
            .add_key(&strange.child(&Name::from("hidden\0key")));

        // Access denied, link, Perflib-like failure, and HKEY_CLASSES_ROOT backing places.
        reg.deny(&p(Root::LocalMachine, &["SECURITY"]))
            .add_key(&p(Root::LocalMachine, &["SYSTEM", "ControlSet001", "Services"]))
            .link(
                &p(Root::LocalMachine, &["SYSTEM", "CurrentControlSet"]),
                r"\Registry\Machine\SYSTEM\ControlSet001",
            )
            .add_key(&p(Root::LocalMachine, &["SYSTEM", "CurrentControlSet", "Services"]))
            .fail(
                &p(
                    Root::LocalMachine,
                    &["SOFTWARE", "Microsoft", "Windows NT", "CurrentVersion", "Perflib", "009"],
                ),
                1010,
            )
            .add_key(&p(Root::ClassesRoot, &[".example"]))
            .add_key(&p(Root::CurrentUser, &["Software", "Classes", ".example"]))
            .add_key(&p(Root::LocalMachine, &["SOFTWARE", "Classes", ".example"]))
            .add_key(&p(Root::Users, &[".DEFAULT"]))
            .add_key(&p(Root::CurrentConfig, &["System"]));

        // A key with 30,000 subkeys, matching the scale of `HKEY_CLASSES_ROOT\Interface`.
        let interface = reg.ensure_node(&p(Root::ClassesRoot, &["Interface"]));
        interface.children.reserve(30_000);
        interface.child_exact.reserve(30_000);
        interface.child_upper.reserve(30_000);
        for ix in 0..30_000 {
            let name = Name::from(format!("K{ix:05}").as_str());
            interface.child_exact.insert(name.clone(), ix);
            interface.child_upper.entry(name.upper_key()).or_insert(ix);
            interface.children.push(Node { name, ..Node::default() });
        }

        reg
    }

    fn ensure_node(&mut self, path: &KeyPath) -> &mut Node {
        let mut node = &mut self.roots[root_index(path.root)];
        for part in path.names.iter() {
            node = node.ensure_child(part);
        }
        node
    }

    fn find(&self, path: &KeyPath) -> Result<&Node, SourceError> {
        if path.names.iter().any(Name::has_zero) {
            return Err(zero_name_error());
        }
        let mut node = &self.roots[root_index(path.root)];
        if let Some(error) = &node.error {
            return Err(error.clone());
        }
        for part in path.names.iter() {
            node = node.child(part).ok_or(SourceError::NotFound)?;
            if let Some(error) = &node.error {
                return Err(error.clone());
            }
        }
        Ok(node)
    }

    fn exists(&self, path: &KeyPath) -> bool {
        !matches!(self.find(path), Err(SourceError::NotFound))
    }

    fn read_one(&self, key: &KeyPath, name: &Name, limit: usize) -> Result<ValueSeen, SourceError> {
        if name.has_zero() {
            return Err(zero_name_error());
        }
        let node = self.find(key)?;
        let ix = node.value_index(name).ok_or(SourceError::NotFound)?;
        let value = &node.values[ix];
        let data: Arc<[u8]> =
            if value.data.len() > limit { Arc::from([]) } else { Arc::from(value.data.as_slice()) };
        Ok(ValueSeen { name: value.name.clone(), kind: value.kind, size: value.data.len(), data })
    }

    fn places(&self, path: &KeyPath) -> Vec<KeyPath> {
        if path.root != Root::ClassesRoot {
            return Vec::new();
        }
        let mut places = Vec::new();
        for (root, software) in [(Root::CurrentUser, "Software"), (Root::LocalMachine, "SOFTWARE")] {
            let mut names = Vec::with_capacity(path.names.len() + 2);
            names.push(Name::from(software));
            names.push(Name::from("Classes"));
            names.extend(path.names.iter().cloned());
            let candidate = KeyPath { root, names: names.into() };
            if self.exists(&candidate) {
                places.push(candidate);
            }
        }
        places
    }
}

impl RegistrySource for Invented {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        let node = self.find(key)?;
        Ok(KeyInfo {
            keys: node.children.len(),
            values: node.values.len(),
            class: node.class.clone(),
            written: node.written,
            link: node.link.clone(),
            places: self.places(key),
        })
    }

    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
        let node = self.find(key)?;
        if node.children.len() > MOST_ENTRIES {
            return Err(too_many_entries("keys"));
        }
        Ok(node.children.iter().map(|child| child.name.clone()).collect())
    }

    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
        let node = self.find(key)?;
        if node.values.len() > MOST_ENTRIES {
            return Err(too_many_entries("values"));
        }
        let most = most.min(MOST_DATA);
        Ok(node
            .values
            .iter()
            .map(|value| {
                let data: Arc<[u8]> = if value.data.len() > MOST_DATA {
                    Arc::from([])
                } else {
                    Arc::from(&value.data[..value.data.len().min(most)])
                };
                ValueSeen { name: value.name.clone(), kind: value.kind, size: value.data.len(), data }
            })
            .collect())
    }

    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.read_one(key, name, MOST_DATA)
    }

    fn whole(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.read_one(key, name, MOST_WHOLE)
    }

    fn is_forbidden(&mut self) -> bool {
        self.forbidden
    }

    fn security(&mut self, key: &KeyPath) -> Result<Descriptor, SourceError> {
        let node = self.find(key)?;
        Ok(node.security.clone().unwrap_or_else(default_descriptor))
    }

    fn effective(&mut self, key: &KeyPath, account: &str) -> Result<u32, SourceError> {
        let node = self.find(key)?;
        let lower = account.trim().to_lowercase();
        if let Some(result) = node.effective.get(&lower) {
            return result.clone();
        }
        let desc = node.security.as_ref().cloned().unwrap_or_else(default_descriptor);
        if desc.no_list {
            return Ok(KEY_ALL_ACCESS);
        }
        let mut allowed = 0u32;
        let mut denied = 0u32;
        for entry in &desc.entries {
            if entry.applies == Applies::SubkeysOnly {
                continue;
            }
            let matches = entry.account.sid.eq_ignore_ascii_case(&lower)
                || entry.account.name.as_deref().is_some_and(|n| n.to_lowercase() == lower);
            if matches {
                if entry.allow {
                    allowed |= entry.rights;
                } else {
                    denied |= entry.rights;
                }
            }
        }
        Ok(allowed & !denied)
    }
}

fn default_descriptor() -> Descriptor {
    Descriptor {
        owner: Some(Account::named("S-1-5-18", r"NT AUTHORITY\SYSTEM")),
        group: Some(Account::named("S-1-5-18", r"NT AUTHORITY\SYSTEM")),
        entries: vec![
            Entry {
                account: Account::named("S-1-5-18", r"NT AUTHORITY\SYSTEM"),
                allow: true,
                rights: KEY_ALL_ACCESS,
                inherited: true,
                applies: Applies::ThisKeyAndSubkeys,
            },
            Entry {
                account: Account::named("S-1-5-32-545", r"BUILTIN\Users"),
                allow: true,
                rights: KEY_READ,
                inherited: true,
                applies: Applies::ThisKeyAndSubkeys,
            },
        ],
        protected: false,
        no_list: false,
        unknown_entries: 0,
    }
}

fn root_index(root: Root) -> usize {
    match root {
        Root::ClassesRoot => 0,
        Root::CurrentUser => 1,
        Root::LocalMachine => 2,
        Root::Users => 3,
        Root::CurrentConfig => 4,
    }
}

fn utf16_raw(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn utf16_multi(items: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for item in items {
        bytes.extend(item.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    bytes.extend(0u16.to_le_bytes());
    bytes
}
