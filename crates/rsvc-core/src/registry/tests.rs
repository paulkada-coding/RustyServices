use super::{
    KeyInfo, MOST_DATA, MOST_ENTRIES, RegistrySource,
    demo::Invented,
    path::{KeyPath, Name, Root, cmp_names},
    shown::{is_deceiving, visible},
    tree::{Inside, Tree},
    value::{Kind, Meaning, ValueSeen, meaning, summary, thousands},
};
use crate::source::{Problem, SourceError};
use std::{cmp::Ordering, collections::HashSet, sync::Arc};

fn utf16_bytes(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

fn str_bytes(text: &str) -> Vec<u8> {
    utf16_bytes(&text.encode_utf16().collect::<Vec<_>>())
}

fn seen(kind: Kind, data: &[u8], size: usize) -> ValueSeen {
    ValueSeen { name: Name::from("V"), kind, size, data: Arc::from(data) }
}

#[test]
fn roots_have_the_windows_names_and_order() {
    assert_eq!(
        Root::ALL.map(Root::name),
        ["HKEY_CLASSES_ROOT", "HKEY_CURRENT_USER", "HKEY_LOCAL_MACHINE", "HKEY_USERS", "HKEY_CURRENT_CONFIG",]
    );
    assert_eq!(Root::ALL.map(Root::short), ["HKCR", "HKCU", "HKLM", "HKU", "HKCC"]);
    assert_eq!(Root::LocalMachine.to_string(), "HKEY_LOCAL_MACHINE");
}

#[test]
fn names_preserve_raw_units_and_have_a_total_order() {
    let empty = Name::from("");
    assert!(empty.is_empty() && !empty.has_zero());

    let raw = Name::from_units([0x0041, 0x0000, 0xD800]);
    assert_eq!(raw.units(), &[0x0041, 0x0000, 0xD800]);
    assert!(raw.has_zero() && !raw.is_empty());

    // Exact equality and hash keep case apart.
    let lower = Name::from("software");
    let upper = Name::from("SOFTWARE");
    assert_ne!(lower, upper);
    assert!(lower.same(&upper));
    let mut set = HashSet::new();
    set.insert(lower.clone());
    assert!(!set.contains(&upper));

    // Simple 1:1 Unicode uppercase without accent folding or multi-char expansion.
    assert!(Name::from("äöü").same(&Name::from("ÄÖÜ")));
    assert!(!Name::from("é").same(&Name::from("e")));
    assert!(!Name::from("é").same(&Name::from("e\u{0301}")));
    assert!(!Name::from("ß").same(&Name::from("SS")));
    assert!(Name::from("ß").same(&Name::from("ß")));
    assert!(Name::from_units([0xD800]).same(&Name::from_units([0xD800])));
    assert!(!Name::from_units([0xD800]).same(&Name::from_units([0xD801])));

    assert_eq!(cmp_names(&upper, &lower), Ordering::Less);
    assert_eq!(cmp_names(&lower, &upper), Ordering::Greater);
    assert_eq!(cmp_names(&lower, &lower), Ordering::Equal);
    let mut names = vec![Name::from("z"), Name::from("a"), Name::from("B"), Name::from("A"), Name::from("_")];
    names.sort_by(cmp_names);
    assert_eq!(
        names,
        vec![Name::from("A"), Name::from("a"), Name::from("B"), Name::from("z"), Name::from("_")]
    );
}

#[test]
fn key_paths_navigate_and_format_for_clipboard() {
    let hklm = KeyPath::root(Root::LocalMachine);
    assert_eq!(hklm.depth(), 0);
    assert_eq!(hklm.name(), None);
    assert_eq!(hklm.parent(), None);
    assert_eq!(hklm.text(), "HKEY_LOCAL_MACHINE");

    let sw = hklm.child(&Name::from("SOFTWARE"));
    let sync = sw.child(&Name::from("Example")).child(&Name::from("Sync"));
    assert_eq!(sync.depth(), 3);
    assert_eq!(sync.name(), Some(&Name::from("Sync")));
    assert_eq!(sync.parent().unwrap().parent(), Some(sw.clone()));
    assert!(sync.starts_with(&hklm));
    assert!(sync.starts_with(&KeyPath::parse(r"HKLM\software").unwrap()));
    assert!(!sync.starts_with(&KeyPath::root(Root::CurrentUser)));
    assert!(!sw.starts_with(&sync));
    assert_eq!(sync.text(), r"HKEY_LOCAL_MACHINE\SOFTWARE\Example\Sync");

    // Exact except for unpaired surrogates.
    let weird = hklm.child(&Name::from_units([u16::from(b'A'), 0, 0xD800, u16::from(b'B')]));
    assert_eq!(weird.text(), "HKEY_LOCAL_MACHINE\\A\0\u{FFFD}B");
}

#[test]
fn parse_accepts_every_documented_form_and_rejects_broken_ones() {
    let parse = |text| KeyPath::parse(text).map(|path| path.text());
    assert_eq!(parse(r"HKLM\SOFTWARE\Example").as_deref(), Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Example"));
    assert_eq!(
        parse(r#"  "  hkey_current_user\Software\App\ "  "#).as_deref(),
        Some(r"HKEY_CURRENT_USER\Software\App")
    );
    assert_eq!(parse(r"Computer\HKEY_LOCAL_MACHINE\SYSTEM").as_deref(), Some(r"HKEY_LOCAL_MACHINE\SYSTEM"));
    assert_eq!(parse(r"computer\hkcr\").as_deref(), Some("HKEY_CLASSES_ROOT"));
    assert_eq!(parse(r"HKU\.DEFAULT").as_deref(), Some(r"HKEY_USERS\.DEFAULT"));
    assert_eq!(parse("hkcc").as_deref(), Some("HKEY_CURRENT_CONFIG"));
    assert_eq!(parse(r"\REGISTRY\MACHINE").as_deref(), Some("HKEY_LOCAL_MACHINE"));
    assert_eq!(
        parse(r"\registry\machine\SYSTEM\CurrentControlSet\").as_deref(),
        Some(r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet")
    );
    assert_eq!(parse(r"\REGISTRY\USER\.DEFAULT").as_deref(), Some(r"HKEY_USERS\.DEFAULT"));

    for bad in [
        "",
        "   ",
        r"\",
        "Computer",
        r"Computer\",
        r"HKLM\\SOFTWARE",
        r"HKLM\SOFTWARE\\Example",
        r"HKLM\SOFTWARE\\",
        r"\REGISTRY",
        r"\REGISTRY\OTHER\X",
        r"\\REGISTRY\MACHINE",
        r"\REGISTRY\MACHINE\\X",
        r#" "HKLM\SOFTWARE"#,
        "UNKNOWN\\A",
    ] {
        assert_eq!(KeyPath::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn other_view_and_counterpart_map_both_ways() {
    let view = |text| KeyPath::parse(text).unwrap().other_view().map(|p| p.text());
    assert_eq!(view(r"HKLM\SOFTWARE").as_deref(), Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node"));
    assert_eq!(view(r"HKLM\SOFTWARE\WOW6432Node").as_deref(), Some(r"HKEY_LOCAL_MACHINE\SOFTWARE"));
    assert_eq!(
        view(r"HKLM\Software\Example\Sync").as_deref(),
        Some(r"HKEY_LOCAL_MACHINE\Software\WOW6432Node\Example\Sync")
    );
    assert_eq!(
        view(r"HKLM\software\wow6432node\Example\Sync").as_deref(),
        Some(r"HKEY_LOCAL_MACHINE\software\Example\Sync")
    );
    for none in [r"HKLM", r"HKLM\SYSTEM\ControlSet001", r"HKCU\SOFTWARE\Example", r"HKLM\SOFTWARE2\X"] {
        assert_eq!(view(none), None, "{none}");
    }

    let counter = |text| KeyPath::parse(text).unwrap().counterpart().map(|p| p.text());
    assert_eq!(counter(r"HKCU\Software\Example").as_deref(), Some(r"HKEY_LOCAL_MACHINE\Software\Example"));
    assert_eq!(counter(r"HKLM\Software\Example").as_deref(), Some(r"HKEY_CURRENT_USER\Software\Example"));
    assert_eq!(counter("HKCU").as_deref(), Some("HKEY_LOCAL_MACHINE"));
    assert_eq!(counter("HKLM").as_deref(), Some("HKEY_CURRENT_USER"));
    for none in ["HKCR\\CLSID", "HKU\\.DEFAULT", "HKCC\\System"] {
        assert_eq!(counter(none), None, "{none}");
    }
}

#[test]
fn shown_makes_deceiving_units_visible_on_one_line() {
    let plain: Vec<u16> = "Normal text 😀".encode_utf16().collect();
    assert_eq!(visible(&plain), "Normal text 😀");
    assert!(!is_deceiving(&plain));

    let controls: Vec<u16> = "a\0\t\n\r\x1f\x7fb".encode_utf16().collect();
    assert_eq!(visible(&controls), "a␀␉␊␍␟␡b");
    assert!(is_deceiving(&controls));
    assert!(!visible(&controls).contains(['\n', '\r']));

    let specials = [0x00AD, 0x061C, 0x180E, 0x200B, 0x200F, 0x202A, 0x202E, 0x2060, 0x206F, 0xFEFF, 0x0085];
    for unit in specials {
        assert_eq!(visible(&[unit]), format!("‹{unit:04X}›"));
        assert!(is_deceiving(&[unit]));
    }
    assert_eq!(visible(&[0x2028, 0x2029]), "‹2028›‹2029›");

    // D800 followed by DC00 is the valid pair U+10000; only unpaired surrogates are deceiving.
    let valid_pair = [u16::from(b'A'), 0xD800, 0xDC00, u16::from(b'B')];
    assert_eq!(visible(&valid_pair), "A\u{10000}B");
    assert!(!is_deceiving(&valid_pair));

    let high_alone = [u16::from(b'A'), 0xD800, u16::from(b'B')];
    assert_eq!(visible(&high_alone), "A‹D800›B");
    assert!(is_deceiving(&high_alone));

    let low_alone = [u16::from(b'A'), 0xDC00, u16::from(b'B')];
    assert_eq!(visible(&low_alone), "A‹DC00›B");
    assert!(is_deceiving(&low_alone));

    let reversed = [u16::from(b'A'), 0xDC00, 0xD800, u16::from(b'B')];
    assert_eq!(visible(&reversed), "A‹DC00›‹D800›B");
    assert!(is_deceiving(&reversed));
}

#[test]
fn kind_names_and_words() {
    let expected = [
        (0, "REG_NONE", "None"),
        (1, "REG_SZ", "Text"),
        (2, "REG_EXPAND_SZ", "Text with variables"),
        (3, "REG_BINARY", "Binary"),
        (4, "REG_DWORD", "Number, 32 bit"),
        (5, "REG_DWORD_BIG_ENDIAN", "Number, 32 bit, reversed"),
        (6, "REG_LINK", "Link"),
        (7, "REG_MULTI_SZ", "List of texts"),
        (8, "REG_RESOURCE_LIST", "Resource list"),
        (9, "REG_FULL_RESOURCE_DESCRIPTOR", "Resource descriptor"),
        (10, "REG_RESOURCE_REQUIREMENTS_LIST", "Resource requirements"),
        (11, "REG_QWORD", "Number, 64 bit"),
        (0x12, "0x00000012", "Unknown kind 0x00000012"),
    ];
    for (number, name, words) in expected {
        let kind = Kind(number);
        assert_eq!(kind.name(), name);
        assert_eq!(kind.words(), words);
    }
}

#[test]
fn values_meaning_summary_and_thousands() {
    assert_eq!(thousands(0), "0");
    assert_eq!(thousands(999), "999");
    assert_eq!(thousands(1000), "1,000");
    assert_eq!(thousands(2048), "2,048");
    assert_eq!(thousands(1_234_567), "1,234,567");

    // Numbers.
    let dword = seen(Kind::DWORD, &60u32.to_le_bytes(), 4);
    assert_eq!(meaning(dword.kind, &dword.data, dword.size), Meaning::Number32(60));
    assert_eq!(summary(&dword), "0x0000003c (60)");

    let be = seen(Kind::DWORD_BIG_ENDIAN, &60u32.to_be_bytes(), 4);
    assert_eq!(meaning(be.kind, &be.data, be.size), Meaning::Number32(60));
    assert_eq!(summary(&be), "0x0000003c (60)");

    let qword = seen(Kind::QWORD, &60u64.to_le_bytes(), 8);
    assert_eq!(meaning(qword.kind, &qword.data, qword.size), Meaning::Number64(60));
    assert_eq!(summary(&qword), "0x000000000000003c (60)");

    let bad_dword = seen(Kind::DWORD, &[0x01, 0x02], 2);
    assert_eq!(
        meaning(bad_dword.kind, &bad_dword.data, bad_dword.size),
        Meaning::Invalid("Not a valid 32-bit number")
    );
    assert_eq!(summary(&bad_dword), "Not a valid 32-bit number: 01 02");

    let bad_qword = seen(Kind::QWORD, &[1, 2, 3, 4], 4);
    assert_eq!(summary(&bad_qword), "Not a valid 64-bit number: 01 02 03 04");

    // Truncated number claims nothing false.
    let cut_dword = seen(Kind::DWORD, &[0x3c, 0x00], 4);
    assert!(!cut_dword.is_whole());
    assert_eq!(meaning(cut_dword.kind, &cut_dword.data, cut_dword.size), Meaning::Bytes);
    assert_eq!(summary(&cut_dword), "3c 00 … 4 bytes");

    // Texts: empty, normal, without final zero, double trailing zero, middle zero, odd length, cut.
    let empty_zero = seen(Kind::SZ, &[], 0);
    assert_eq!(meaning(Kind::SZ, &[], 0), Meaning::Text(vec![]));
    assert_eq!(summary(&empty_zero), "");
    assert_eq!(meaning(Kind::SZ, &[0, 0], 2), Meaning::Text(vec![]));
    assert_eq!(meaning(Kind::SZ, &[0, 0, 0, 0], 4), Meaning::Text(vec![0]));
    assert_eq!(summary(&seen(Kind::SZ, &[0, 0, 0, 0], 4)), "␀");

    let no_zero = str_bytes("hello");
    assert_eq!(summary(&seen(Kind::SZ, &no_zero, no_zero.len())), "hello");

    let middle = str_bytes("a\0b\0");
    assert_eq!(summary(&seen(Kind::SZ, &middle, middle.len())), "a␀b");

    let odd = seen(Kind::SZ, &[0x41, 0x00, 0x42], 3);
    assert_eq!(meaning(odd.kind, &odd.data, odd.size), Meaning::Invalid("Not a valid text"));
    assert_eq!(summary(&odd), "Not a valid text: 41 00 42");

    let long = str_bytes(&format!("{}\0", "x".repeat(300)));
    let long_summary = summary(&seen(Kind::SZ, &long, long.len()));
    assert_eq!(long_summary.chars().count(), 261);
    assert!(long_summary.ends_with('…'));

    // Truncated text does not strip a zero at the cut boundary and ends with "…".
    let cut_text = seen(Kind::SZ, &str_bytes("ab\0"), 100);
    assert_eq!(summary(&cut_text), "ab␀…");

    // Multi-string: standard, no final zeros, empty text in the middle, empty list, odd size.
    let multi = str_bytes("one\0\0two\0\0");
    assert_eq!(
        meaning(Kind::MULTI_SZ, &multi, multi.len()),
        Meaning::Texts(vec!["one".encode_utf16().collect(), vec![], "two".encode_utf16().collect()])
    );
    assert_eq!(summary(&seen(Kind::MULTI_SZ, &multi, multi.len())), "one ·  · two");

    let multi_no_end = str_bytes("one\0two");
    assert_eq!(summary(&seen(Kind::MULTI_SZ, &multi_no_end, multi_no_end.len())), "one · two");
    assert_eq!(meaning(Kind::MULTI_SZ, &[0, 0, 0, 0], 4), Meaning::Texts(vec![]));
    assert_eq!(meaning(Kind::MULTI_SZ, &[0, 0], 2), Meaning::Texts(vec![]));
    assert_eq!(meaning(Kind::MULTI_SZ, &[1], 1), Meaning::Invalid("Not a valid text"));

    // Binary, zero-length, over 64 bytes, and omitted >1 MB data.
    assert_eq!(summary(&seen(Kind::BINARY, &[], 0)), "(zero-length binary value)");
    assert_eq!(summary(&seen(Kind::BINARY, &[0x3F, 0x00, 0xA1], 3)), "3f 00 a1");
    let big_head: Vec<u8> = (0..64).collect();
    let big = summary(&seen(Kind::BINARY, &big_head, 2048));
    assert!(big.starts_with("00 01 02") && big.ends_with("3e 3f … 2,048 bytes"), "{big}");
    assert_eq!(summary(&seen(Kind::BINARY, &[], 2_000_000)), "… 2,000,000 bytes");
}

#[test]
fn tree_handles_denied_slow_repeated_gone_and_links() {
    let mut tree = Tree::new();
    assert_eq!(tree.lines().len(), 5);
    assert_eq!(tree.to_ask(0..10).len(), 5);

    let hklm = KeyPath::root(Root::LocalMachine);
    assert!(tree.open(&hklm));
    assert!(tree.is_reading(&hklm));
    assert!(!tree.open(&hklm), "already open");
    assert_eq!(tree.to_ask(0..5).len(), 4, "already reading HKLM");

    // Closing while reading discards a slow answer that arrives afterwards.
    tree.close(&hklm);
    assert!(!tree.is_reading(&hklm));
    tree.children(&hklm, Ok(vec![Name::from("SOFTWARE")]));
    assert_eq!(tree.lines().len(), 5);

    // Open again and deliver children out of order; tree sorts without case.
    assert!(tree.open(&hklm));
    tree.children(&hklm, Ok(vec![Name::from("SYSTEM"), Name::from("security"), Name::from("SOFTWARE")]));
    assert!(!tree.is_reading(&hklm));
    let names: Vec<_> = tree.lines()[3..6].iter().map(|line| line.path.name().unwrap().clone()).collect();
    assert_eq!(names, vec![Name::from("security"), Name::from("SOFTWARE"), Name::from("SYSTEM")]);
    assert_eq!(tree.parent_line(3), Some(2));
    assert_eq!(tree.parent_line(2), None);

    // Denied is never shown as Nothing, and cannot be opened.
    let security = KeyPath::parse(r"HKLM\SECURITY").unwrap();
    tree.inside(&security, Err(SourceError::Denied));
    assert_eq!(tree.lines()[tree.line_of(&security).unwrap()].state.inside, Inside::Denied);
    assert!(!tree.open(&security));

    // A link carries its target together with its Inside state.
    let system = KeyPath::parse(r"HKLM\SYSTEM").unwrap();
    assert!(tree.open(&system));
    tree.children(&system, Ok(vec![Name::from("CurrentControlSet")]));
    let ccs = KeyPath::parse(r"HKLM\SYSTEM\CurrentControlSet").unwrap();
    let target = Name::from(r"\Registry\Machine\SYSTEM\ControlSet001");
    tree.inside(&ccs, Ok(KeyInfo { keys: 4, link: Some(target.clone()), ..KeyInfo::default() }));
    let ccs_state = &tree.lines()[tree.line_of(&ccs).unwrap()].state;
    assert_eq!(ccs_state.inside, Inside::Some);
    assert_eq!(ccs_state.link.as_ref(), Some(&target));

    // F5 refresh keeps open descendants and their state, adds new siblings, and drops deleted ones.
    let software = KeyPath::parse(r"HKLM\SOFTWARE").unwrap();
    assert!(tree.open(&software));
    tree.children(&software, Ok(vec![Name::from("Example")]));
    let example = KeyPath::parse(r"HKLM\SOFTWARE\Example").unwrap();
    assert!(tree.open(&example));
    tree.children(&example, Ok(vec![Name::from("Sync")]));

    tree.children(&hklm, Ok(vec![Name::from("HARDWARE"), Name::from("SOFTWARE"), Name::from("SYSTEM")]));
    assert!(tree.line_of(&security).is_none());
    assert!(tree.line_of(&KeyPath::parse(r"HKLM\HARDWARE").unwrap()).is_some());
    assert!(tree.line_of(&KeyPath::parse(r"HKLM\SOFTWARE\Example\Sync").unwrap()).is_some());
    assert_eq!(tree.lines()[tree.line_of(&ccs).unwrap()].state.link.as_ref(), Some(&target));

    // Gone removes the key and all below it; if it was the only child, its parent becomes Nothing.
    tree.gone(&example);
    assert!(tree.line_of(&example).is_none());
    assert!(tree.line_of(&KeyPath::parse(r"HKLM\SOFTWARE\Example\Sync").unwrap()).is_none());
    let sw_state = &tree.lines()[tree.line_of(&software).unwrap()].state;
    assert_eq!(sw_state.inside, Inside::Nothing);
    assert!(!sw_state.open);

    // Failed state is kept and can be retried on open.
    let hw = KeyPath::parse(r"HKLM\HARDWARE").unwrap();
    tree.inside(&hw, Err(SourceError::Failed(Problem { code: 1010, message: "broken".into() })));
    assert!(matches!(tree.lines()[tree.line_of(&hw).unwrap()].state.inside, Inside::Failed(_)));
    assert!(tree.open(&hw));
}

#[test]
fn tree_handles_30000_children_and_frees_on_close() {
    let mut source = Invented::example();
    let mut tree = Tree::new();
    let hkcr = KeyPath::root(Root::ClassesRoot);
    assert!(tree.open(&hkcr));
    tree.children(&hkcr, source.keys(&hkcr));

    let interface = KeyPath::parse(r"HKCR\Interface").unwrap();
    assert!(tree.open(&interface));
    let keys = source.keys(&interface).unwrap();
    assert_eq!(keys.len(), 30_000);
    tree.children(&interface, Ok(keys));
    assert!(tree.lines().len() > 30_000);

    let first = interface.child(&Name::from("K00000"));
    let last = interface.child(&Name::from("K29999"));
    let first_ix = tree.line_of(&first).unwrap();
    let last_ix = tree.line_of(&last).unwrap();
    assert_eq!(last_ix - first_ix, 29_999);
    assert_eq!(tree.parent_line(last_ix), tree.line_of(&interface));
    assert_eq!(tree.to_ask(first_ix..first_ix + 50).len(), 50);

    // Open one child, refresh all 30,000, and verify it stays open.
    assert!(tree.open(&first));
    tree.children(&first, Ok(vec![Name::from("ProxyStubClsid32")]));
    tree.children(&interface, source.keys(&interface));
    assert!(tree.line_of(&first.child(&Name::from("ProxyStubClsid32"))).is_some());

    // Closing frees everything below.
    tree.close(&interface);
    assert!(tree.lines().len() < 20);
    assert!(tree.line_of(&first).is_none());
}

#[test]
fn invented_example_has_every_strange_case_and_enforces_limits() {
    let mut reg = Invented::example();
    assert!(!reg.is_forbidden());

    // Strange values and keys.
    let strange = KeyPath::parse(r"HKLM\SOFTWARE\Strange").unwrap();
    let values = reg.values(&strange, 64).unwrap();
    let by_name = |name: &str| values.iter().find(|v| v.name == Name::from(name)).unwrap();
    assert_eq!(by_name("UnnamedKind").kind, Kind(0x12));
    assert_eq!(by_name("KindNone").kind, Kind::NONE);
    assert_eq!(summary(by_name("NoZero")), "without terminator");
    assert!(summary(by_name("OddText")).starts_with("Not a valid text"));
    assert_eq!(summary(by_name("MiddleZero")), "before␀after");
    assert!(summary(by_name("ShortDword")).starts_with("Not a valid 32-bit number"));
    assert!(summary(by_name("ShortQword")).starts_with("Not a valid 64-bit number"));
    assert!(is_deceiving(&match meaning(
        by_name("Controls").kind,
        &by_name("Controls").data,
        by_name("Controls").size,
    ) {
        Meaning::Text(units) => units,
        other => panic!("{other:?}"),
    }));
    assert_eq!(summary(by_name("EmptyText")), "");

    // Zero-character value and key are listed by their parent, but cannot be opened directly.
    let zero_value = Name::from("hidden\0value");
    assert!(values.iter().any(|v| v.name == zero_value));
    assert!(matches!(reg.value(&strange, &zero_value), Err(SourceError::Failed(p)) if p.code == 0));

    let subkeys = reg.keys(&strange).unwrap();
    let zero_key = Name::from("hidden\0key");
    assert!(subkeys.contains(&zero_key));
    assert!(subkeys.iter().any(|name| is_deceiving(name.units())));
    assert!(matches!(
        reg.key(&strange.child(&zero_key)),
        Err(SourceError::Failed(problem))
            if problem.code == 0
                && &*problem.message
                    == "Its name holds a zero character, and the usual functions of Windows cannot open it."
    ));

    // Denied, failed, link, HKCR places, and >1 MB value.
    assert_eq!(reg.key(&KeyPath::parse(r"HKLM\SECURITY").unwrap()), Err(SourceError::Denied));
    assert!(matches!(
        reg.key(&KeyPath::parse(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Perflib\009").unwrap()),
        Err(SourceError::Failed(problem)) if problem.code == 1010
    ));
    let ccs = reg.key(&KeyPath::parse(r"HKLM\SYSTEM\CurrentControlSet").unwrap()).unwrap();
    assert_eq!(ccs.link, Some(Name::from(r"\Registry\Machine\SYSTEM\ControlSet001")));

    let classes = reg.key(&KeyPath::parse(r"HKCR\.example").unwrap()).unwrap();
    assert_eq!(
        classes.places,
        vec![
            KeyPath::parse(r"HKCU\Software\Classes\.example").unwrap(),
            KeyPath::parse(r"HKLM\SOFTWARE\Classes\.example").unwrap(),
        ]
    );

    let sync = KeyPath::parse(r"HKLM\SOFTWARE\Example\Sync").unwrap();
    let sync_info = reg.key(&sync).unwrap();
    assert_eq!(sync_info.written, 134_426_898_590_000_000);
    assert_eq!(sync_info.class, Name::from("ExampleClass"));
    let huge = reg.value(&sync, &Name::from("Huge")).unwrap();
    assert_eq!(huge.size, MOST_DATA + 64);
    assert!(huge.data.is_empty() && !huge.is_whole());

    // Builder mutations: add_key, written, class, remove, and forbid.
    let custom = KeyPath::parse(r"HKCU\Custom").unwrap();
    reg.add_key(&custom).written(&custom, 42).class(&custom, "MyClass");
    let custom_info = reg.key(&custom).unwrap();
    assert_eq!(custom_info.written, 42);
    assert_eq!(custom_info.class, Name::from("MyClass"));
    reg.remove(&sync);
    assert_eq!(reg.key(&sync), Err(SourceError::NotFound));
    reg.forbid();
    assert!(reg.is_forbidden());

    // Beyond MOST_ENTRIES fails with code 0.
    let mut big = Invented::new();
    let many = KeyPath::parse(r"HKCU\Many").unwrap();
    for ix in 0..=MOST_ENTRIES {
        big.set_value(&many, format!("V{ix}").as_str(), Kind::NONE, Vec::new());
    }
    assert!(matches!(big.values(&many, 0), Err(SourceError::Failed(problem)) if problem.code == 0));
}

#[test]
fn tree_refresh_rechecks_stale_arrows_and_allows_reopening() {
    let mut tree = Tree::new();
    let hklm = KeyPath::root(Root::LocalMachine);
    assert!(tree.open(&hklm));
    tree.children(
        &hklm,
        Ok(vec![Name::from("Empty"), Name::from("Failed"), Name::from("Open"), Name::from("Secret")]),
    );
    let empty = KeyPath::parse(r"HKLM\Empty").unwrap();
    let failed = KeyPath::parse(r"HKLM\Failed").unwrap();
    let open = KeyPath::parse(r"HKLM\Open").unwrap();
    let secret = KeyPath::parse(r"HKLM\Secret").unwrap();

    tree.inside(&empty, Ok(KeyInfo::default()));
    tree.inside(&failed, Err(SourceError::Failed(Problem { code: 1010, message: "err".into() })));
    tree.inside(&secret, Err(SourceError::Denied));
    assert!(tree.open(&open));
    tree.children(&open, Ok(vec![Name::from("Leaf")]));
    let leaf = KeyPath::parse(r"HKLM\Open\Leaf").unwrap();
    tree.inside(&leaf, Ok(KeyInfo::default()));

    // Before refresh, known closed arrows are not asked again and denied/empty cannot be opened.
    let hklm_ix = tree.line_of(&hklm).unwrap();
    assert!(tree.to_ask(hklm_ix..hklm_ix + 6).is_empty());
    assert!(!tree.open(&empty) && !tree.open(&secret));

    // Refresh returns open keys in line order and marks closed lines stale while keeping their arrows drawn.
    let to_read = tree.refresh();
    assert_eq!(to_read, vec![hklm.clone(), open.clone()]);
    assert_eq!(tree.lines()[tree.line_of(&empty).unwrap()].state.inside, Inside::Nothing);
    assert_eq!(tree.lines()[tree.line_of(&secret).unwrap()].state.inside, Inside::Denied);
    assert!(matches!(tree.lines()[tree.line_of(&failed).unwrap()].state.inside, Inside::Failed(_)));

    // `children` of a refreshed key keeps existing children's arrows (never resets them to NotKnown).
    tree.children(
        &hklm,
        Ok(vec![Name::from("Empty"), Name::from("Failed"), Name::from("Open"), Name::from("Secret")]),
    );
    assert_eq!(tree.lines()[tree.line_of(&empty).unwrap()].state.inside, Inside::Nothing);
    assert_eq!(tree.lines()[tree.line_of(&secret).unwrap()].state.inside, Inside::Denied);

    // `to_ask` returns all stale closed lines until `inside` answers for each.
    let asked = tree.to_ask(hklm_ix..hklm_ix + 6);
    assert_eq!(asked, vec![empty.clone(), failed.clone(), leaf.clone(), secret.clone()]);
    tree.inside(&failed, Ok(KeyInfo { keys: 1, ..KeyInfo::default() }));
    assert_eq!(tree.lines()[tree.line_of(&failed).unwrap()].state.inside, Inside::Some);
    assert!(!tree.to_ask(hklm_ix..hklm_ix + 6).contains(&failed));

    // Stale denied and empty lines may be opened again; once answered, they are no longer stale.
    assert!(tree.open(&secret));
    tree.children(&secret, Ok(vec![Name::from("NowVisible")]));
    assert_eq!(tree.lines()[tree.line_of(&secret).unwrap()].state.inside, Inside::Some);
    assert!(tree.line_of(&secret.child(&Name::from("NowVisible"))).is_some());

    assert!(tree.open(&empty));
    tree.children(&empty, Ok(Vec::new()));
    assert_eq!(tree.lines()[tree.line_of(&empty).unwrap()].state.inside, Inside::Nothing);
    assert!(!tree.open(&empty), "no longer stale after answer");
}

#[test]
fn tree_inside_with_no_keys_closes_an_open_line() {
    let mut tree = Tree::new();
    let hklm = KeyPath::root(Root::LocalMachine);
    assert!(tree.open(&hklm));
    tree.children(&hklm, Ok(vec![Name::from("SOFTWARE")]));
    let software = KeyPath::parse(r"HKLM\SOFTWARE").unwrap();
    assert!(tree.open(&software));
    tree.children(&software, Ok(vec![Name::from("Child")]));
    let child = KeyPath::parse(r"HKLM\SOFTWARE\Child").unwrap();
    assert!(tree.line_of(&child).is_some());

    tree.inside(&software, Ok(KeyInfo { keys: 0, ..KeyInfo::default() }));
    let sw_state = &tree.lines()[tree.line_of(&software).unwrap()].state;
    assert!(!sw_state.open);
    assert_eq!(sw_state.inside, Inside::Nothing);
    assert!(tree.line_of(&child).is_none());
}

#[test]
fn tree_and_invented_keep_similar_unicode_siblings_apart() {
    let pairs =
        [(Name::from("Runs"), Name::from("Run\u{17F}")), (Name::from("\u{3C2}"), Name::from("\u{3C3}"))];
    assert!(!pairs[0].0.same(&pairs[0].1));
    assert!(pairs[1].0.same(&pairs[1].1));

    for (first, second) in pairs {
        assert_ne!(first, second);
        assert_eq!(cmp_names(&first, &second), Ordering::Less);

        // Tree: both have a line, each opens and closes alone, and each receives its own `inside`,
        // including after `refresh`.
        let mut tree = Tree::new();
        let hklm = KeyPath::root(Root::LocalMachine);
        let hklm_ix = tree.line_of(&hklm).unwrap();
        let path_a = hklm.child(&first);
        let path_b = hklm.child(&second);

        assert!(tree.open(&hklm));
        tree.children(&hklm, Ok(vec![second.clone(), first.clone()]));
        let ix_a = tree.line_of(&path_a).unwrap();
        let ix_b = tree.line_of(&path_b).unwrap();
        assert_eq!((ix_a, ix_b), (hklm_ix + 1, hklm_ix + 2));

        // Open and close each alone.
        assert!(tree.open(&path_a));
        assert!(tree.is_reading(&path_a));
        assert!(!tree.is_reading(&path_b));
        assert!(!tree.lines()[tree.line_of(&path_b).unwrap()].state.open);
        tree.children(&path_a, Ok(vec![Name::from("OnlyA")]));
        assert!(tree.line_of(&path_a.child(&Name::from("OnlyA"))).is_some());
        assert!(!tree.lines()[tree.line_of(&path_b).unwrap()].state.open);

        assert!(tree.open(&path_b));
        tree.children(&path_b, Ok(vec![Name::from("OnlyB")]));
        assert!(tree.line_of(&path_a.child(&Name::from("OnlyA"))).is_some());
        assert!(tree.line_of(&path_b.child(&Name::from("OnlyB"))).is_some());

        tree.close(&path_a);
        assert!(!tree.lines()[tree.line_of(&path_a).unwrap()].state.open);
        assert!(tree.line_of(&path_a.child(&Name::from("OnlyA"))).is_none());
        assert!(tree.lines()[tree.line_of(&path_b).unwrap()].state.open);
        assert!(tree.line_of(&path_b.child(&Name::from("OnlyB"))).is_some());

        tree.close(&path_b);
        assert!(!tree.lines()[tree.line_of(&path_b).unwrap()].state.open);
        assert!(tree.line_of(&path_b.child(&Name::from("OnlyB"))).is_none());

        // Each receives its own `inside`.
        tree.inside(&path_a, Ok(KeyInfo { keys: 1, ..KeyInfo::default() }));
        tree.inside(&path_b, Err(SourceError::Denied));
        assert_eq!(tree.lines()[tree.line_of(&path_a).unwrap()].state.inside, Inside::Some);
        assert_eq!(tree.lines()[tree.line_of(&path_b).unwrap()].state.inside, Inside::Denied);

        // After `refresh`, both stay separate and each receives its own `inside` again.
        assert_eq!(tree.refresh(), vec![hklm.clone()]);
        tree.children(&hklm, Ok(vec![second.clone(), first.clone()]));
        assert_eq!(tree.lines()[tree.line_of(&path_a).unwrap()].state.inside, Inside::Some);
        assert_eq!(tree.lines()[tree.line_of(&path_b).unwrap()].state.inside, Inside::Denied);
        assert_eq!(tree.to_ask(hklm_ix..hklm_ix + 3), vec![path_a.clone(), path_b.clone()]);

        tree.inside(&path_a, Ok(KeyInfo::default()));
        tree.inside(&path_b, Ok(KeyInfo { keys: 2, ..KeyInfo::default() }));
        assert_eq!(tree.lines()[tree.line_of(&path_a).unwrap()].state.inside, Inside::Nothing);
        assert_eq!(tree.lines()[tree.line_of(&path_b).unwrap()].state.inside, Inside::Some);
        assert!(tree.to_ask(hklm_ix..hklm_ix + 3).is_empty());

        // Refresh also preserves an open sibling while the other stays closed and stale.
        assert!(tree.open(&path_b));
        tree.children(&path_b, Ok(vec![Name::from("AfterRefresh")]));
        assert_eq!(tree.refresh(), vec![hklm.clone(), path_b.clone()]);
        tree.children(&hklm, Ok(vec![second.clone(), first.clone()]));
        tree.children(&path_b, Ok(vec![Name::from("AfterRefresh")]));
        assert!(!tree.lines()[tree.line_of(&path_a).unwrap()].state.open);
        assert!(tree.lines()[tree.line_of(&path_b).unwrap()].state.open);
        assert!(tree.line_of(&path_b.child(&Name::from("AfterRefresh"))).is_some());
        tree.inside(&path_a, Ok(KeyInfo { keys: 1, ..KeyInfo::default() }));
        assert_eq!(tree.lines()[tree.line_of(&path_a).unwrap()].state.inside, Inside::Some);
        assert!(tree.lines()[tree.line_of(&path_b).unwrap()].state.open);

        // Invented holds both keys under the same parent, each with its own values.
        let mut reg = Invented::new();
        reg.set_value(&path_a, "Shared", Kind::SZ, str_bytes("first\0"))
            .set_value(&path_b, "Shared", Kind::SZ, str_bytes("second\0"))
            .set_value(&path_b, "Extra", Kind::DWORD, 2u32.to_le_bytes());
        assert_eq!(reg.keys(&hklm).unwrap(), vec![first, second]);
        assert_eq!(reg.key(&path_a).unwrap().values, 1);
        assert_eq!(reg.key(&path_b).unwrap().values, 2);

        let vals_a = reg.values(&path_a, 64).unwrap();
        let vals_b = reg.values(&path_b, 64).unwrap();
        assert_eq!(vals_a.len(), 1);
        assert_eq!(vals_b.len(), 2);
        assert_eq!(summary(&vals_a[0]), "first");
        assert_eq!(summary(&vals_b[0]), "second");
        assert_eq!(summary(&reg.value(&path_a, &Name::from("Shared")).unwrap()), "first");
        assert_eq!(summary(&reg.value(&path_b, &Name::from("Shared")).unwrap()), "second");
        assert_eq!(reg.value(&path_a, &Name::from("Extra")), Err(SourceError::NotFound));
        assert_eq!(summary(&reg.value(&path_b, &Name::from("Extra")).unwrap()), "0x00000002 (2)");
    }
}
