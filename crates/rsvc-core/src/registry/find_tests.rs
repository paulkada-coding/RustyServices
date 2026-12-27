use super::{Found, MAX_FOUND, Query, Search, What};
use crate::{
    registry::{
        KeyInfo, MOST_DATA, RegistrySource,
        demo::Invented,
        path::{KeyPath, Name},
        value::{Kind, ValueSeen},
    },
    source::SourceError,
};
use std::sync::Arc;

fn path(text: &str) -> KeyPath {
    KeyPath::parse(text).unwrap()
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

fn run_all(reg: &mut Invented, from: &KeyPath, query: Query) -> (Vec<Found>, Search) {
    let mut search = Search::new(from, query);
    let mut all = Vec::new();
    loop {
        let step = search.step(reg);
        all.extend(step.found);
        if step.done {
            break;
        }
    }
    (all, search)
}

#[test]
fn skips_starting_key_name_but_searches_its_values_and_descendants() {
    let mut reg = Invented::new();
    let start = path(r"HKLM\MatchMe");
    let child = path(r"HKLM\MatchMe\SubMatchMe");
    reg.set_value(&start, "MatchMe", Kind::SZ, utf16z("contains matchme")).set_value(
        &child,
        "Other",
        Kind::SZ,
        utf16z("nothing"),
    );

    let query = Query { text: "MATCHME".into(), keys: true, values: true, data: true, whole: false };
    let (found, search) = run_all(&mut reg, &start, query);

    assert_eq!(
        found,
        vec![
            Found { key: start.clone(), what: What::Value(Name::from("MatchMe")) },
            Found { key: start, what: What::Data(Name::from("MatchMe")) },
            Found { key: child, what: What::Key },
        ]
    );
    assert_eq!(search.keys_read(), 2);
    assert_eq!(search.closed(), 0);
    assert!(!search.reached_limit());
}

#[test]
fn matches_case_like_name_and_respects_whole() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Case");
    let umlaut = path(r"HKLM\Case\ÄÖÜ");
    let sharp = path(r"HKLM\Case\Straße");
    let partial = path(r"HKLM\Case\PrefixÄÖÜSuffix");
    reg.add_key(&umlaut).add_key(&sharp).add_key(&partial).set_value(
        &base,
        "List",
        Kind::MULTI_SZ,
        utf16_multi(&["alpha", "äöü", "äöü extra"]),
    );

    // 1:1 Unicode case folding works, `ß` does not fold to `SS`.
    let q_sub = Query { text: "äöü".into(), keys: true, values: false, data: true, whole: false };
    let (sub_found, _) = run_all(&mut reg, &base, q_sub);
    assert_eq!(
        sub_found,
        vec![
            Found { key: base.clone(), what: What::Data(Name::from("List")) },
            Found { key: umlaut.clone(), what: What::Key },
            Found { key: partial, what: What::Key },
        ]
    );

    let q_whole = Query { text: "äöü".into(), keys: true, values: false, data: true, whole: true };
    let (whole_found, _) = run_all(&mut reg, &base, q_whole);
    assert_eq!(
        whole_found,
        vec![
            Found { key: base.clone(), what: What::Data(Name::from("List")) },
            Found { key: umlaut, what: What::Key },
        ]
    );

    let q_ss = Query { text: "SS".into(), keys: true, values: true, data: true, whole: false };
    let (ss_found, _) = run_all(&mut reg, &base, q_ss);
    assert!(ss_found.is_empty());

    // Whole match against a MULTI_SZ fails when only a substring of an element matches.
    let q_no_whole = Query { text: "extra".into(), keys: false, values: false, data: true, whole: true };
    let (none, _) = run_all(&mut reg, &base, q_no_whole);
    assert!(none.is_empty());
}

#[test]
fn searches_weird_texts_numbers_and_bytes() {
    let mut reg = Invented::new();
    let k = path(r"HKLM\Data");
    reg.set_value(&k, "NoZero", Kind::SZ, utf16_raw("hidden value"))
        .set_value(&k, "MiddleZero", Kind::SZ, utf16z("before\0after"))
        .set_value(&k, "Expand", Kind::EXPAND_SZ, utf16z(r"%SystemRoot%\after"))
        .set_value(&k, "MultiNoZero", Kind::MULTI_SZ, utf16_raw("one\0after"))
        .set_value(&k, "Dword", Kind::DWORD, 60u32.to_le_bytes())
        .set_value(&k, "DwordBe", Kind::DWORD_BIG_ENDIAN, 60u32.to_be_bytes())
        .set_value(&k, "Qword", Kind::QWORD, 60u64.to_le_bytes())
        .set_value(&k, "BigQword", Kind::QWORD, 0x0123_4567_89ab_cdefu64.to_le_bytes())
        .set_value(&k, "ShortDword", Kind::DWORD, [0x3f, 0x00])
        .set_value(&k, "Bin", Kind::BINARY, [0x10, 0x3f, 0x00, 0xa1, 0x20])
        .set_value(&k, "ExactBin", Kind::BINARY, [0x3f, 0x00, 0xa1]);

    // Text with zero inside, without final zero, EXPAND_SZ, and MULTI_SZ without final zero.
    let (after, _) = run_all(
        &mut reg,
        &k,
        Query { text: "after".into(), keys: false, values: false, data: true, whole: false },
    );
    let after_names: Vec<_> = after
        .into_iter()
        .map(|f| match f.what {
            What::Data(n) => n,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(after_names, vec![Name::from("MiddleZero"), Name::from("Expand"), Name::from("MultiNoZero")]);

    let (no_zero, _) = run_all(
        &mut reg,
        &k,
        Query { text: "hidden value".into(), keys: false, values: false, data: true, whole: true },
    );
    assert_eq!(no_zero, vec![Found { key: k.clone(), what: What::Data(Name::from("NoZero")) }]);

    // Decimal and 0x hex numbers match DWORD, DWORD_BIG_ENDIAN, and QWORD.
    for text in ["60", "0x3c", "0X003C"] {
        let (nums, _) = run_all(
            &mut reg,
            &k,
            Query { text: text.into(), keys: false, values: false, data: true, whole: false },
        );
        let names: Vec<_> = nums
            .into_iter()
            .map(|f| match f.what {
                What::Data(n) => n,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(names, vec![Name::from("Dword"), Name::from("DwordBe"), Name::from("Qword")], "{text}");
    }

    let (big, _) = run_all(
        &mut reg,
        &k,
        Query { text: "0x0123456789abcdef".into(), keys: false, values: false, data: true, whole: false },
    );
    assert_eq!(big, vec![Found { key: k.clone(), what: What::Data(Name::from("BigQword")) }]);

    // Hex byte sequences with spaces or commas; at least two bytes required.
    for text in ["3f 00 a1", "3F, 00, A1", "3f,00,a1"] {
        let (bins, _) = run_all(
            &mut reg,
            &k,
            Query { text: text.into(), keys: false, values: false, data: true, whole: false },
        );
        assert_eq!(
            bins,
            vec![
                Found { key: k.clone(), what: What::Data(Name::from("Bin")) },
                Found { key: k.clone(), what: What::Data(Name::from("ExactBin")) },
            ],
            "{text}"
        );
    }

    // Whole byte match requires exact length.
    let (exact_bin, _) = run_all(
        &mut reg,
        &k,
        Query { text: "3f 00 a1".into(), keys: false, values: false, data: true, whole: true },
    );
    assert_eq!(exact_bin, vec![Found { key: k.clone(), what: What::Data(Name::from("ExactBin")) }]);

    // Single byte is NOT treated as a byte pattern.
    let (one_byte, _) = run_all(
        &mut reg,
        &k,
        Query { text: "3f".into(), keys: false, values: false, data: true, whole: false },
    );
    assert!(one_byte.is_empty());

    // Invalid DWORD (2 bytes) can still be found as bytes.
    let (short_dw, _) = run_all(
        &mut reg,
        &k,
        Query { text: "3f 00".into(), keys: false, values: false, data: true, whole: true },
    );
    assert_eq!(short_dw, vec![Found { key: k, what: What::Data(Name::from("ShortDword")) }]);
}

#[test]
fn counts_closed_keys_and_stops_at_ten_thousand_matches() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Many");
    reg.deny(&path(r"HKLM\Many\Locked"));
    for ix in 0..10_050 {
        reg.add_key(&base.child(&Name::from(format!("Item{ix:05}").as_str())));
    }

    let query = Query { text: "Item".into(), keys: true, values: false, data: false, whole: false };
    let (found, search) = run_all(&mut reg, &base, query);

    assert_eq!(found.len(), MAX_FOUND);
    assert_eq!(search.found_count(), MAX_FOUND);
    assert!(search.reached_limit());
    assert!(search.is_done());
    assert_eq!(search.closed(), 1);
    assert!(search.keys_read() < 10_050);

    // Stepping after completion does nothing.
    let extra = search.clone().step(&mut reg);
    assert!(extra.done && extra.found.is_empty());
}

#[test]
fn empty_query_or_no_targets_finishes_immediately() {
    let mut reg = Invented::example();
    let base = path(r"HKLM\SOFTWARE");

    let empty = Query { text: String::new(), keys: true, values: true, data: true, whole: false };
    let (found, search) = run_all(&mut reg, &base, empty);
    assert!(found.is_empty());
    assert_eq!(search.keys_read(), 0);

    let none = Query { text: "Example".into(), keys: false, values: false, data: false, whole: false };
    let (found, search) = run_all(&mut reg, &base, none);
    assert!(found.is_empty());
    assert_eq!(search.keys_read(), 0);
}

#[test]
fn searches_values_over_most_data_via_whole_and_counts_not_searched() {
    let mut reg = Invented::new();
    let key = path(r"HKLM\Large");
    let mut big_text = [b'A', 0].repeat(MOST_DATA / 2);
    big_text.extend(utf16z("NEEDLE"));
    reg.set_value(&key, "BigText", Kind::SZ, big_text);

    // Over 1 MB value is read whole and matched.
    let q = Query { text: "needle".into(), keys: false, values: false, data: true, whole: false };
    let (found, search) = run_all(&mut reg, &key, q.clone());
    assert_eq!(found, vec![Found { key: key.clone(), what: What::Data(Name::from("BigText")) }]);
    assert_eq!(search.not_searched(), 0);

    // When `whole` fails or returns short data, `not_searched()` counts it.
    struct FailingWhole(Invented, bool);
    impl RegistrySource for FailingWhole {
        fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
            self.0.key(key)
        }
        fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
            self.0.keys(key)
        }
        fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
            self.0.values(key, most)
        }
        fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
            self.0.value(key, name)
        }
        fn whole(&mut self, _key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
            if self.1 {
                Err(SourceError::Denied)
            } else {
                Ok(ValueSeen {
                    name: name.clone(),
                    kind: Kind::SZ,
                    size: MOST_DATA + 100,
                    data: Arc::from([]),
                })
            }
        }
        fn is_forbidden(&mut self) -> bool {
            false
        }
    }

    for fail in [false, true] {
        let mut src = FailingWhole(reg.clone(), fail);
        let mut search = Search::new(&key, q.clone());
        let step = search.step(&mut src);
        assert!(step.done && step.found.is_empty());
        assert_eq!(search.not_searched(), 1);
    }
}

#[test]
fn searches_odd_length_and_cut_text_values_as_text() {
    let mut reg = Invented::new();
    let key = path(r"HKLM\Odd");
    let mut odd_sz = utf16_raw("HelloWorld");
    odd_sz.push(0x99);
    let mut odd_multi = utf16_raw("first\0second");
    odd_multi.push(0x77);
    reg.set_value(&key, "OddSz", Kind::SZ, odd_sz).set_value(&key, "OddMulti", Kind::MULTI_SZ, odd_multi);

    let (found, _) = run_all(
        &mut reg,
        &key,
        Query { text: "world".into(), keys: false, values: false, data: true, whole: false },
    );
    assert_eq!(found, vec![Found { key: key.clone(), what: What::Data(Name::from("OddSz")) }]);

    let (found_multi, _) = run_all(
        &mut reg,
        &key,
        Query { text: "SECOND".into(), keys: false, values: false, data: true, whole: true },
    );
    assert_eq!(found_multi, vec![Found { key: key.clone(), what: What::Data(Name::from("OddMulti")) }]);

    // Cut text with odd true size still matches on the units present in `data` and counts `not_searched`.
    struct CutTextSource;
    impl RegistrySource for CutTextSource {
        fn key(&mut self, _key: &KeyPath) -> Result<KeyInfo, SourceError> {
            Ok(KeyInfo::default())
        }
        fn keys(&mut self, _key: &KeyPath) -> Result<Vec<Name>, SourceError> {
            Ok(Vec::new())
        }
        fn values(&mut self, _key: &KeyPath, _most: usize) -> Result<Vec<ValueSeen>, SourceError> {
            Ok(vec![ValueSeen {
                name: Name::from("CutSz"),
                kind: Kind::EXPAND_SZ,
                size: 101,
                data: Arc::from(utf16_raw("partial match")),
            }])
        }
        fn value(&mut self, _key: &KeyPath, _name: &Name) -> Result<ValueSeen, SourceError> {
            Err(SourceError::NotFound)
        }
        fn whole(&mut self, _key: &KeyPath, _name: &Name) -> Result<ValueSeen, SourceError> {
            Err(SourceError::Denied)
        }
        fn is_forbidden(&mut self) -> bool {
            false
        }
    }

    let mut cut_src = CutTextSource;
    let mut search = Search::new(
        &key,
        Query { text: "partial".into(), keys: false, values: false, data: true, whole: false },
    );
    let step = search.step(&mut cut_src);
    assert!(step.done);
    assert_eq!(step.found, vec![Found { key, what: What::Data(Name::from("CutSz")) }]);
    assert_eq!(search.not_searched(), 1);
}

#[test]
fn follows_normal_link_and_counts_cyclic_link_not_followed() {
    let mut reg = Invented::new();
    let root = path(r"HKLM\Links");
    let ok_link = path(r"HKLM\Links\Alias");
    let loop_link = path(r"HKLM\Links\Back");
    reg.link(&ok_link, r"\Registry\Machine\Target")
        .set_value(&ok_link, "FoundHere", Kind::SZ, utf16z("secret"))
        .link(&loop_link, r"\Registry\Machine\Links")
        .set_value(&loop_link, "Hidden", Kind::SZ, utf16z("secret"));

    let (found, search) = run_all(
        &mut reg,
        &root,
        Query { text: "secret".into(), keys: false, values: false, data: true, whole: false },
    );
    assert_eq!(found, vec![Found { key: ok_link, what: What::Data(Name::from("FoundHere")) }]);
    assert_eq!(search.links_not_followed(), 1);
}
