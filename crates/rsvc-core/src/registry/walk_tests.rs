use super::{MAX_DEPTH, Step, Walk};
use crate::{
    registry::{
        KeyInfo, RegistrySource,
        demo::Invented,
        path::{KeyPath, Name, Root},
        value::{Kind, ValueSeen},
    },
    source::{Problem, SourceError},
};

fn path(text: &str) -> KeyPath {
    KeyPath::parse(text).unwrap()
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Wrapper that records every call made to an inner source, and can inject per-operation errors.
struct SpySource {
    inner: Invented,
    log: Vec<String>,
    fail_values: Option<KeyPath>,
    fail_keys: Option<KeyPath>,
}

impl SpySource {
    fn new(inner: Invented) -> Self {
        Self { inner, log: Vec::new(), fail_values: None, fail_keys: None }
    }
}

impl RegistrySource for SpySource {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        self.log.push(format!("key:{}", key.text()));
        self.inner.key(key)
    }

    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
        self.log.push(format!("keys:{}", key.text()));
        if self.fail_keys.as_ref() == Some(key) {
            return Err(SourceError::Failed(Problem { code: 123, message: "keys failed".into() }));
        }
        self.inner.keys(key)
    }

    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
        self.log.push(format!("values:{}:{most}", key.text()));
        if self.fail_values.as_ref() == Some(key) {
            return Err(SourceError::Denied);
        }
        self.inner.values(key, most)
    }

    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.inner.value(key, name)
    }

    fn is_forbidden(&mut self) -> bool {
        self.inner.is_forbidden()
    }
}

#[test]
fn depth_first_preserves_source_order_and_reads_values_before_subkeys() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Branch");
    // Unsorted order on purpose: Z, a, M.
    reg.set_value(&base, "RootVal", Kind::SZ, utf16z("root"))
        .add_key(&path(r"HKLM\Branch\Z"))
        .add_key(&path(r"HKLM\Branch\Z\Second"))
        .add_key(&path(r"HKLM\Branch\Z\First"))
        .add_key(&path(r"HKLM\Branch\a"))
        .add_key(&path(r"HKLM\Branch\M"))
        .add_key(&path(r"HKLM\Branch\M\Leaf"));

    let mut spy = SpySource::new(reg);
    let mut walk = Walk::new(&base);
    let mut visited = Vec::new();
    while let Some(step) = walk.next(&mut spy) {
        match step {
            Step::Key { path, .. } => visited.push(path.text()),
            Step::Closed { path, .. } => panic!("unexpected closed key {}", path.text()),
        }
    }

    assert_eq!(
        visited,
        vec![
            r"HKEY_LOCAL_MACHINE\Branch",
            r"HKEY_LOCAL_MACHINE\Branch\Z",
            r"HKEY_LOCAL_MACHINE\Branch\Z\Second",
            r"HKEY_LOCAL_MACHINE\Branch\Z\First",
            r"HKEY_LOCAL_MACHINE\Branch\a",
            r"HKEY_LOCAL_MACHINE\Branch\M",
            r"HKEY_LOCAL_MACHINE\Branch\M\Leaf",
        ]
    );
    assert!(walk.is_done());
    assert_eq!(walk.next(&mut spy), None);
    assert_eq!(walk.keys_read(), 7);
    assert_eq!(walk.closed(), 0);

    // Values are read before subkeys on the starting key.
    assert_eq!(spy.log[0], r"key:HKEY_LOCAL_MACHINE\Branch");
    assert!(spy.log[1].starts_with(r"values:HKEY_LOCAL_MACHINE\Branch:"));
    assert_eq!(spy.log[2], r"keys:HKEY_LOCAL_MACHINE\Branch");
}

/// Source wrapper that resolves symbolic links dynamically (like Windows), so link cycles and dangling
/// links behave just as they do on a live registry.
struct ResolvingSource {
    inner: Invented,
    links: Vec<(KeyPath, Name)>,
}

impl ResolvingSource {
    fn resolve(&self, key: &KeyPath) -> Result<(KeyPath, Option<Name>), SourceError> {
        // Walk path prefixes and redirect through any link, up to a small hop limit for direct cycles.
        let mut current = KeyPath::root(key.root);
        let mut leaf_link = None;
        for (idx, part) in key.names.iter().enumerate() {
            current = current.child(part);
            let is_last = idx + 1 == key.names.len();
            let mut hops = 0;
            while let Some((_, target_name)) = self.links.iter().find(|(p, _)| p == &current) {
                if is_last && hops == 0 {
                    leaf_link = Some(target_name.clone());
                }
                hops += 1;
                if hops > 8 {
                    return Err(SourceError::Failed(Problem { code: 1921, message: "link loop".into() }));
                }
                let text = String::from_utf16_lossy(target_name.units());
                current = KeyPath::parse(&text).ok_or(SourceError::NotFound)?;
            }
        }
        Ok((current, leaf_link))
    }
}

impl RegistrySource for ResolvingSource {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        let (real, link) = self.resolve(key)?;
        let mut info = self.inner.key(&real)?;
        info.link = link;
        Ok(info)
    }

    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
        let (real, _) = self.resolve(key)?;
        self.inner.keys(&real)
    }

    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
        let (real, _) = self.resolve(key)?;
        self.inner.values(&real, most)
    }

    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        let (real, _) = self.resolve(key)?;
        self.inner.value(&real, name)
    }

    fn is_forbidden(&mut self) -> bool {
        self.inner.is_forbidden()
    }
}

#[test]
fn follows_normal_links_and_stops_on_parent_mutual_and_missing_links() {
    // 1. Normal link (and two sibling links to the same target): both are followed under their link paths.
    let mut reg = Invented::new();
    let target = path(r"HKLM\Target");
    reg.set_value(&target, "Val", Kind::DWORD, 1u32.to_le_bytes())
        .add_key(&path(r"HKLM\Target\Inside"))
        .add_key(&path(r"HKLM\Normal\First"))
        .add_key(&path(r"HKLM\Normal\Second"));
    let mut src = ResolvingSource {
        inner: reg,
        links: vec![
            (path(r"HKLM\Normal\First"), Name::from(r"\Registry\Machine\Target")),
            (path(r"HKLM\Normal\Second"), Name::from(r"\Registry\Machine\Target")),
        ],
    };

    let mut walk = Walk::new(&path(r"HKLM\Normal"));
    let mut seen = Vec::new();
    while let Some(step) = walk.next(&mut src) {
        let Step::Key { path, values, link_not_followed, .. } = step else {
            panic!("unexpected closed key");
        };
        assert!(!link_not_followed);
        seen.push((path.text(), values.unwrap().len()));
    }
    assert_eq!(
        seen,
        vec![
            (r"HKEY_LOCAL_MACHINE\Normal".into(), 0),
            (r"HKEY_LOCAL_MACHINE\Normal\First".into(), 1),
            (r"HKEY_LOCAL_MACHINE\Normal\First\Inside".into(), 0),
            (r"HKEY_LOCAL_MACHINE\Normal\Second".into(), 1),
            (r"HKEY_LOCAL_MACHINE\Normal\Second\Inside".into(), 0),
        ]
    );
    assert_eq!(walk.links_not_followed(), 0);

    // 2. Link to the parent is not followed and is counted.
    let mut parent_reg = Invented::new();
    parent_reg.add_key(&path(r"HKLM\Parent\Back"));
    let mut parent_src = ResolvingSource {
        inner: parent_reg,
        links: vec![(path(r"HKLM\Parent\Back"), Name::from(r"\Registry\Machine\Parent"))],
    };
    let mut walk = Walk::new(&path(r"HKLM\Parent"));
    let mut visited = Vec::new();
    while let Some(step) = walk.next(&mut parent_src) {
        let Step::Key { path, link_not_followed, .. } = step else { panic!("unexpected closed") };
        visited.push((path.text(), link_not_followed));
    }
    assert_eq!(
        visited,
        vec![(r"HKEY_LOCAL_MACHINE\Parent".into(), false), (r"HKEY_LOCAL_MACHINE\Parent\Back".into(), true),]
    );
    assert_eq!(walk.links_not_followed(), 1);

    // 3. Two links pointing to each other (entered from outside so neither target is an ancestor prefix).
    let mut mutual_reg = Invented::new();
    mutual_reg
        .add_key(&path(r"HKLM\Start\Enter"))
        .add_key(&path(r"HKLM\DirA\ToB"))
        .add_key(&path(r"HKLM\DirB\ToA"));
    let mut mutual_src = ResolvingSource {
        inner: mutual_reg,
        links: vec![
            (path(r"HKLM\Start\Enter"), Name::from(r"\Registry\Machine\DirA")),
            (path(r"HKLM\DirA\ToB"), Name::from(r"\Registry\Machine\DirB")),
            (path(r"HKLM\DirB\ToA"), Name::from(r"\Registry\Machine\DirA")),
        ],
    };
    let mut walk = Walk::new(&path(r"HKLM\Start"));
    let mut mutual_seen = Vec::new();
    while let Some(step) = walk.next(&mut mutual_src) {
        let Step::Key { path, link_not_followed, .. } = step else { panic!("unexpected closed") };
        mutual_seen.push((path.text(), link_not_followed));
    }
    assert_eq!(
        mutual_seen,
        vec![
            (r"HKEY_LOCAL_MACHINE\Start".into(), false),
            (r"HKEY_LOCAL_MACHINE\Start\Enter".into(), false),
            (r"HKEY_LOCAL_MACHINE\Start\Enter\ToB".into(), false),
            (r"HKEY_LOCAL_MACHINE\Start\Enter\ToB\ToA".into(), true),
        ]
    );
    assert_eq!(walk.links_not_followed(), 1);

    // 4. Link to a missing key reports Step::Closed(NotFound) and is counted in `closed()`.
    let mut dangling_reg = Invented::new();
    dangling_reg.add_key(&path(r"HKLM\Dangling\Ghost"));
    let mut dangling_src = ResolvingSource {
        inner: dangling_reg,
        links: vec![(path(r"HKLM\Dangling\Ghost"), Name::from(r"\Registry\Machine\DoesNotExist"))],
    };
    let mut walk = Walk::new(&path(r"HKLM\Dangling"));
    let step1 = walk.next(&mut dangling_src).unwrap();
    let step2 = walk.next(&mut dangling_src).unwrap();
    assert_eq!(walk.next(&mut dangling_src), None);
    assert!(matches!(step1, Step::Key { .. }));
    assert!(matches!(
        step2,
        Step::Closed { path, error: SourceError::NotFound }
            if path.text() == r"HKEY_LOCAL_MACHINE\Dangling\Ghost"
    ));
    assert_eq!(walk.closed(), 1);
    assert_eq!(walk.links_not_followed(), 0);
}

#[test]
fn walk_uses_key_quick() {
    struct QuickSpy {
        inner: Invented,
        quick_calls: usize,
        full_calls: usize,
    }
    impl RegistrySource for QuickSpy {
        fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
            self.full_calls += 1;
            self.inner.key(key)
        }
        fn key_quick(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
            self.quick_calls += 1;
            self.inner.key(key)
        }
        fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
            self.inner.keys(key)
        }
        fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
            self.inner.values(key, most)
        }
        fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
            self.inner.value(key, name)
        }
        fn is_forbidden(&mut self) -> bool {
            false
        }
    }

    let mut reg = Invented::new();
    reg.add_key(&path(r"HKLM\Q\Sub"));
    let mut spy = QuickSpy { inner: reg, quick_calls: 0, full_calls: 0 };
    let mut walk = Walk::new(&path(r"HKLM\Q"));
    while walk.next(&mut spy).is_some() {}
    assert_eq!(spy.quick_calls, 2);
    assert_eq!(spy.full_calls, 0);
}

#[test]
fn depth_limit_stops_at_512_levels_without_recursion() {
    let mut reg = Invented::new();
    let mut cur = KeyPath::root(Root::LocalMachine);
    for ix in 1..=520 {
        cur = cur.child(&Name::from(format!("L{ix}").as_str()));
        reg.add_key(&cur);
    }

    let mut walk = Walk::new(&KeyPath::root(Root::LocalMachine));
    let mut max_depth = 0;
    let mut count = 0;
    while let Some(step) = walk.next(&mut reg) {
        let Step::Key { path, .. } = step else { panic!("unexpected closed key") };
        max_depth = max_depth.max(path.depth());
        count += 1;
    }

    assert_eq!(max_depth, MAX_DEPTH);
    // Root (depth 0) plus levels 1..=512.
    assert_eq!(count, MAX_DEPTH + 1);
    assert_eq!(walk.keys_read(), MAX_DEPTH + 1);
}

#[test]
fn denied_and_failed_keys_are_reported_and_counted() {
    let mut reg = Invented::new();
    let root = path(r"HKLM\Top");
    reg.add_key(&path(r"HKLM\Top\First"))
        .deny(&path(r"HKLM\Top\Secret"))
        .add_key(&path(r"HKLM\Top\Secret\Inside"))
        .fail(&path(r"HKLM\Top\Broken"), 1010)
        .add_key(&path(r"HKLM\Top\Last"));

    let mut walk = Walk::new(&root);
    let mut steps = Vec::new();
    while let Some(step) = walk.next(&mut reg) {
        steps.push(step);
    }

    assert_eq!(steps.len(), 5);
    assert!(matches!(&steps[0], Step::Key { path, .. } if path.text() == r"HKEY_LOCAL_MACHINE\Top"));
    assert!(matches!(&steps[1], Step::Key { path, .. } if path.text() == r"HKEY_LOCAL_MACHINE\Top\First"));
    assert!(matches!(
        &steps[2],
        Step::Closed { path, error: SourceError::Denied } if path.text() == r"HKEY_LOCAL_MACHINE\Top\Secret"
    ));
    assert!(matches!(
        &steps[3],
        Step::Closed { path, error: SourceError::Failed(p) }
            if path.text() == r"HKEY_LOCAL_MACHINE\Top\Broken" && p.code == 1010
    ));
    assert!(matches!(&steps[4], Step::Key { path, .. } if path.text() == r"HKEY_LOCAL_MACHINE\Top\Last"));

    assert_eq!(walk.keys_read(), 3);
    assert_eq!(walk.closed(), 2);
}

#[test]
fn values_and_keys_can_fail_independently() {
    let mut reg = Invented::new();
    let top = path(r"HKLM\Top");
    let child = path(r"HKLM\Top\Child");
    reg.set_value(&top, "V", Kind::DWORD, 1u32.to_le_bytes())
        .set_value(&child, "C", Kind::DWORD, 2u32.to_le_bytes())
        .add_key(&path(r"HKLM\Top\Child\Grand"));

    // Values fail on `Top`, but its subkeys are still walked; keys fail on `Child`, but its values arrive.
    let mut spy = SpySource::new(reg);
    spy.fail_values = Some(top.clone());
    spy.fail_keys = Some(child.clone());

    let mut walk = Walk::new(&top);
    let step1 = walk.next(&mut spy).unwrap();
    let step2 = walk.next(&mut spy).unwrap();
    assert_eq!(walk.next(&mut spy), None);

    match step1 {
        Step::Key { path, values, keys_error, .. } => {
            assert_eq!(path, top);
            assert_eq!(values, Err(SourceError::Denied));
            assert_eq!(keys_error, None);
        }
        other => panic!("unexpected {other:?}"),
    }
    match step2 {
        Step::Key { path, values, keys_error, .. } => {
            assert_eq!(path, child);
            assert_eq!(values.unwrap().len(), 1);
            assert!(matches!(keys_error, Some(SourceError::Failed(p)) if p.code == 123));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(walk.keys_read(), 2);
    assert_eq!(walk.closed(), 0);
    assert_eq!(walk.values_failed(), 1);
    assert_eq!(walk.keys_failed(), 1);
}

#[test]
fn without_values_and_value_limit_work_through_trait_object() {
    let mut reg = Invented::new();
    let key = path(r"HKLM\Test");
    reg.set_value(&key, "Data", Kind::BINARY, vec![1, 2, 3, 4, 5, 6]);

    let mut spy = SpySource::new(reg.clone());
    let mut walk = Walk::new(&key).without_values();
    let step = walk.next(&mut spy).unwrap();
    assert!(matches!(step, Step::Key { values: Ok(v), .. } if v.is_empty()));
    assert!(!spy.log.iter().any(|entry| entry.starts_with("values:")));

    // Works through `&mut dyn RegistrySource` and respects `with_value_limit`.
    let dyn_source: &mut dyn RegistrySource = &mut reg;
    let mut limited = Walk::new(&key).with_value_limit(3);
    let Step::Key { values: Ok(vals), .. } = limited.next(dyn_source).unwrap() else {
        panic!("expected values");
    };
    assert_eq!(vals[0].data.len(), 3);
    assert_eq!(vals[0].size, 6);
}
