use super::{Exported, Exporter, Format, MAX_CLOSED_PATHS};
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

fn to_utf16le_bom(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn run_export(reg: &mut Invented, from: &KeyPath, format: Format<'_>) -> (Vec<u8>, Exported) {
    let mut exporter = Exporter::new(std::slice::from_ref(from), format);
    let mut out = Vec::new();
    while exporter.step(reg, &mut out).unwrap() {}
    (out, exporter.into_report())
}

#[test]
fn reg5_matches_hand_written_output_for_every_kind_and_edge() {
    let mut reg = Invented::new();
    let root = path(r"HKLM\Test");

    // Values in deliberate unsorted order, covering every kind and every edge case.
    let wrap_bytes: Vec<u8> = (0u8..48).collect();
    let exact_edge_bytes: Vec<u8> = (0u8..22).collect();

    reg.set_value(&root, "", Kind::SZ, utf16z("default"))
        .set_value(&root, r#"Quote"And\Slash"#, Kind::SZ, utf16z("C:\\Dir\\\"Name\"\r\nLine2"))
        .set_value(&root, "EmptySz", Kind::SZ, [0, 0])
        .set_value(&root, "ZeroBytesSz", Kind::SZ, Vec::new())
        .set_value(&root, "NoZeroSz", Kind::SZ, utf16_raw("AB"))
        .set_value(&root, "OddSz", Kind::SZ, [0x41, 0x00, 0x42])
        .set_value(&root, "MidZeroSz", Kind::SZ, utf16z("A\0B"))
        .set_value(&root, "LineBreaks", Kind::SZ, utf16z("a\nb\r\nc\rd\n\n"))
        .set_value(&root, "Dword", Kind::DWORD, 60u32.to_le_bytes())
        .set_value(&root, "ShortDword", Kind::DWORD, [0x01, 0x02])
        .set_value(&root, "EmptyBin", Kind::BINARY, Vec::new())
        .set_value(&root, "ShortBin", Kind::BINARY, [0x3F, 0x00, 0xA1])
        .set_value(&root, "Wrap", Kind::BINARY, wrap_bytes)
        .set_value(&root, "Edge", Kind::BINARY, exact_edge_bytes)
        .set_value(&root, "None", Kind::NONE, [0x01, 0x02])
        .set_value(&root, "Expand", Kind::EXPAND_SZ, utf16z("%A%"))
        .set_value(&root, "DwordBe", Kind::DWORD_BIG_ENDIAN, 60u32.to_be_bytes())
        .set_value(&root, "Link", Kind::LINK, utf16_raw("X"))
        .set_value(&root, "Multi", Kind::MULTI_SZ, utf16_multi(&["a", "b"]))
        .set_value(&root, "ResList", Kind::RESOURCE_LIST, [0x01])
        .set_value(&root, "FullRes", Kind::FULL_RESOURCE_DESCRIPTOR, [0x02])
        .set_value(&root, "ReqList", Kind::RESOURCE_REQUIREMENTS_LIST, [0x03])
        .set_value(&root, "Qword", Kind::QWORD, 60u64.to_le_bytes())
        .set_value(&root, "Unnamed", Kind(0x12), [0xDE, 0xAD])
        // Subkeys in unsorted order: Z before A, with Z empty.
        .add_key(&path(r"HKLM\Test\Z"))
        .set_value(&path(r"HKLM\Test\A"), "Only", Kind::DWORD, 1u32.to_le_bytes());

    // Exact expected text with literal CR LF inside the REG_SZ value (not escaped).
    let expected = [
        "Windows Registry Editor Version 5.00\r\n",
        "\r\n",
        "[HKEY_LOCAL_MACHINE\\Test]\r\n",
        "@=\"default\"\r\n",
        "\"Quote\\\"And\\\\Slash\"=\"C:\\\\Dir\\\\\\\"Name\\\"\r\nLine2\"\r\n",
        "\"EmptySz\"=\"\"\r\n",
        "\"ZeroBytesSz\"=\"\"\r\n",
        "\"NoZeroSz\"=\"AB\"\r\n",
        "\"OddSz\"=\"A\"\r\n",
        "\"MidZeroSz\"=\"A\"\r\n",
        "\"LineBreaks\"=\"a\r\nb\r\nc\rd\r\n\r\n\"\r\n",
        "\"Dword\"=dword:0000003c\r\n",
        "\"ShortDword\"=hex(4):01,02\r\n",
        "\"EmptyBin\"=hex:\r\n",
        "\"ShortBin\"=hex:3f,00,a1\r\n",
        "\"Wrap\"=hex:00,01,02,03,04,05,06,07,08,09,0a,0b,0c,0d,0e,0f,10,11,12,13,14,15,\\\r\n",
        "  16,17,18,19,1a,1b,1c,1d,1e,1f,20,21,22,23,24,25,26,27,28,29,2a,2b,2c,2d,2e,\\\r\n",
        "  2f\r\n",
        "\"Edge\"=hex:00,01,02,03,04,05,06,07,08,09,0a,0b,0c,0d,0e,0f,10,11,12,13,14,15\r\n",
        "\"None\"=hex(0):01,02\r\n",
        "\"Expand\"=hex(2):25,00,41,00,25,00,00,00\r\n",
        "\"DwordBe\"=hex(5):00,00,00,3c\r\n",
        "\"Link\"=hex(6):58,00\r\n",
        "\"Multi\"=hex(7):61,00,00,00,62,00,00,00,00,00\r\n",
        "\"ResList\"=hex(8):01\r\n",
        "\"FullRes\"=hex(9):02\r\n",
        "\"ReqList\"=hex(a):03\r\n",
        "\"Qword\"=hex(b):3c,00,00,00,00,00,00,00\r\n",
        "\"Unnamed\"=hex(12):de,ad\r\n",
        "\r\n",
        "[HKEY_LOCAL_MACHINE\\Test\\Z]\r\n",
        "\r\n",
        "[HKEY_LOCAL_MACHINE\\Test\\A]\r\n",
        "\"Only\"=dword:00000001\r\n",
        "\r\n",
    ]
    .concat();

    let (actual, report) = run_export(&mut reg, &root, Format::Reg5);
    assert_eq!(actual, to_utf16le_bom(&expected));
    assert_eq!(report, Exported { keys: 3, values: 25, ..Exported::default() });
}

#[test]
fn reg5_preserves_unpaired_surrogates_in_key_and_value_names() {
    let mut reg = Invented::new();
    let bad_key = path(r"HKLM\Raw").child(&Name::from_units([u16::from(b'A'), 0xD800, u16::from(b'B')]));
    let bad_val = Name::from_units([u16::from(b'V'), 0xDC00]);
    reg.set_value(&bad_key, bad_val, Kind::DWORD, 7u32.to_le_bytes());

    let (actual, _) = run_export(&mut reg, &bad_key, Format::Reg5);

    let mut expected = Vec::new();
    expected.extend_from_slice(&0xFEFFu16.to_le_bytes());
    let mut units: Vec<u16> =
        "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_LOCAL_MACHINE\\Raw\\".encode_utf16().collect();
    units.extend_from_slice(&[u16::from(b'A'), 0xD800, u16::from(b'B')]);
    units.extend("]\r\n\"".encode_utf16());
    units.extend_from_slice(&[u16::from(b'V'), 0xDC00]);
    units.extend("\"=dword:00000007\r\n\r\n".encode_utf16());
    for unit in units {
        expected.extend_from_slice(&unit.to_le_bytes());
    }
    assert_eq!(actual, expected);
}

#[test]
fn reg4_uses_caller_code_page_including_expand_and_multi_sz() {
    // Simple Latin-1 encoder (replacing non-Latin-1 with '?').
    let latin1 = |units: &[u16]| -> Vec<u8> {
        units.iter().map(|&u| if u <= 0xFF { u as u8 } else { b'?' }).collect()
    };

    let mut reg = Invented::new();
    let root = path(r"HKLM\Ansi");
    reg.set_value(&root, "Café", Kind::SZ, utf16z("café\\1\nline2\rline3"))
        .set_value(&root, "OddSz", Kind::SZ, [0x41, 0x00, 0x42])
        .set_value(&root, "Exp", Kind::EXPAND_SZ, utf16z("%café%"))
        .set_value(&root, "Multi", Kind::MULTI_SZ, utf16_multi(&["é", "a"]))
        .set_value(&root, "OddExp", Kind::EXPAND_SZ, [0x41, 0x00, 0x42])
        .set_value(&root, "Dword", Kind::DWORD, 15u32.to_le_bytes())
        .set_value(&root, "Qword", Kind::QWORD, 15u64.to_le_bytes());

    let (actual, report) = run_export(&mut reg, &root, Format::Reg4 { encode: &latin1 });

    let mut expected = Vec::new();
    expected.extend_from_slice(b"REGEDIT4\r\n\r\n[HKEY_LOCAL_MACHINE\\Ansi]\r\n");
    expected.extend_from_slice(b"\"Caf\xe9\"=\"caf\xe9\\\\1\r\nline2\rline3\"\r\n");
    expected.extend_from_slice(b"\"OddSz\"=\"A\"\r\n");
    // "%café%\0" in Latin-1 is 25,63,61,66,e9,25,00.
    expected.extend_from_slice(b"\"Exp\"=hex(2):25,63,61,66,e9,25,00\r\n");
    // "é\0a\0\0" in Latin-1 is e9,00,61,00,00.
    expected.extend_from_slice(b"\"Multi\"=hex(7):e9,00,61,00,00\r\n");
    expected.extend_from_slice(b"\"OddExp\"=hex(2):41,00,42\r\n");
    expected.extend_from_slice(b"\"Dword\"=dword:0000000f\r\n");
    expected.extend_from_slice(b"\"Qword\"=hex(b):0f,00,00,00,00,00,00,00\r\n");
    expected.extend_from_slice(b"\r\n");

    assert_eq!(actual, expected);
    assert_eq!(report.keys, 1);
    assert_eq!(report.values, 7);
}

#[test]
fn text_export_aligns_at_column_19_and_formats_hex_dumps() {
    let mut reg = Invented::new();
    let key = path(r"HKLM\Text");
    let mut bytes = b"Hello, World!\x00\x7f\x80".to_vec();
    bytes.extend_from_slice(&[0x3F, 0x00, 0xA1]);

    reg.class(&key, "MyClass")
        .written(&key, 12345)
        .set_value(&key, "", Kind::SZ, utf16z("DefaultText"))
        .set_value(&key, "Num", Kind::DWORD, 60u32.to_le_bytes())
        .set_value(&key, "List", Kind::MULTI_SZ, utf16_multi(&["first", "second"]))
        .set_value(&key, "Raw", Kind::BINARY, bytes)
        .add_key(&path(r"HKLM\Text\Empty"));

    let fmt_time = |ft: u64| format!("FT:{ft}");
    let (actual, report) = run_export(&mut reg, &key, Format::Text { format_time: &fmt_time });

    let expected = [
        "Key Name:          HKEY_LOCAL_MACHINE\\Text\r\n",
        "Class Name:        MyClass\r\n",
        "Last Write Time:   FT:12345\r\n",
        "Value 0\r\n",
        "  Name:            <NO NAME>\r\n",
        "  Type:            REG_SZ\r\n",
        "  Data:            DefaultText\r\n",
        "\r\n",
        "Value 1\r\n",
        "  Name:            Num\r\n",
        "  Type:            REG_DWORD\r\n",
        "  Data:            0x3c\r\n",
        "\r\n",
        "Value 2\r\n",
        "  Name:            List\r\n",
        "  Type:            REG_MULTI_SZ\r\n",
        "  Data:            first\r\n",
        "                   second\r\n",
        "\r\n",
        "Value 3\r\n",
        "  Name:            Raw\r\n",
        "  Type:            REG_BINARY\r\n",
        "  Data:            \r\n",
        "00000000   48 65 6c 6c 6f 2c 20 57 - 6f 72 6c 64 21 00 7f 80  Hello, World!...\r\n",
        concat!(
            "00000010   3f 00 a1",
            "          ",
            "          ",
            "          ",
            "          ",
            "   ",
            "?..\r\n",
        ),
        "\r\n",
        "\r\n",
        "Key Name:          HKEY_LOCAL_MACHINE\\Text\\Empty\r\n",
        "Class Name:        <NO CLASS>\r\n",
        "Last Write Time:   FT:0\r\n",
        "\r\n",
    ]
    .concat();

    assert_eq!(actual, to_utf16le_bom(&expected));
    assert_eq!(report.keys, 2);
    assert_eq!(report.values, 4);
}

/// Wrapper that simulates values larger than `MOST_WHOLE` (or failing `whole`) without allocating 64 MB.
struct UnreadableWhole {
    inner: Invented,
    fail_all_whole: bool,
    whole_calls: usize,
}

impl RegistrySource for UnreadableWhole {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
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

    fn whole(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.whole_calls += 1;
        if self.fail_all_whole {
            return Ok(ValueSeen {
                name: name.clone(),
                kind: Kind::BINARY,
                size: MOST_DATA + 1,
                data: Arc::from([]),
            });
        }
        self.inner.whole(key, name)
    }

    fn is_forbidden(&mut self) -> bool {
        self.inner.is_forbidden()
    }
}

#[test]
fn exports_values_over_most_data_via_whole_and_reports_oversized_closed_and_links() {
    let mut reg = Invented::new();
    let root = path(r"HKLM\Limits");
    let big_bytes = vec![0xAA; MOST_DATA + 16];
    reg.set_value(&root, "Small", Kind::DWORD, 1u32.to_le_bytes()).set_value(
        &root,
        "OverOneMb",
        Kind::BINARY,
        big_bytes,
    );

    // 1. Value over MOST_DATA (1 MB) is fetched via `whole` and exported completely.
    let mut source = UnreadableWhole { inner: reg.clone(), fail_all_whole: false, whole_calls: 0 };
    let mut exporter = Exporter::new(std::slice::from_ref(&root), Format::Reg5);
    let mut out = Vec::new();
    while exporter.step(&mut source, &mut out).unwrap() {}
    let report = exporter.into_report();
    assert_eq!(source.whole_calls, 1);
    assert_eq!(report.keys, 1);
    assert_eq!(report.values, 2);
    assert_eq!(report.too_big, 0);
    assert!(report.too_big_values.is_empty());
    // Encoded output must contain the OverOneMb value header and bytes.
    let units: Vec<u16> = out[2..].as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    let text = String::from_utf16(&units).unwrap();
    assert!(text.contains("\"OverOneMb\"=hex:aa,aa,"));

    // 2. Values still short after `whole` are skipped and listed up to 100; closed and links cap at 100.
    let mut reg2 = Invented::new();
    let root2 = path(r"HKLM\Big");
    reg2.set_value(&root2, "Small", Kind::DWORD, 1u32.to_le_bytes());
    for ix in 0..105 {
        reg2.set_value(&root2, format!("TooBig{ix:03}").as_str(), Kind::BINARY, vec![0xBB; MOST_DATA + 1]);
    }
    for ix in 0..120 {
        reg2.deny(&root2.child(&Name::from(format!("Denied{ix:03}").as_str())));
    }
    // Cyclic links pointing back to the parent `HKLM\Big` are not followed and cap at 100 in `links`.
    for ix in 0..110 {
        reg2.link(&root2.child(&Name::from(format!("Link{ix:03}").as_str())), r"\Registry\Machine\Big");
    }

    let mut failing = UnreadableWhole { inner: reg2, fail_all_whole: true, whole_calls: 0 };
    let mut exporter = Exporter::new(std::slice::from_ref(&root2), Format::Reg5);
    let mut out = Vec::new();
    while exporter.step(&mut failing, &mut out).unwrap() {}
    let report = exporter.into_report();

    assert_eq!(report.values, 1);
    assert_eq!(report.too_big, 105);
    assert_eq!(report.too_big_values.len(), MAX_CLOSED_PATHS);
    assert_eq!(report.too_big_values[0], (root2.clone(), Name::from("TooBig000")));
    assert_eq!(report.too_big_values[99], (root2.clone(), Name::from("TooBig099")));
    assert_eq!(report.closed_count, 120);
    assert_eq!(report.closed.len(), MAX_CLOSED_PATHS);
    assert_eq!(report.closed[0], path(r"HKLM\Big\Denied000"));
    assert_eq!(report.closed[99], path(r"HKLM\Big\Denied099"));
    assert_eq!(report.links_count, 110);
    assert_eq!(report.links.len(), MAX_CLOSED_PATHS);
    assert_eq!(report.links[0], path(r"HKLM\Big\Link000"));
    assert_eq!(report.links[99], path(r"HKLM\Big\Link099"));

    // A normal (non-cyclic) link inside the branch IS followed and exported under the link's own path.
    let mut reg3 = Invented::new();
    let branch = path(r"HKLM\Branch");
    let normal_link = path(r"HKLM\Branch\Alias");
    reg3.link(&normal_link, r"\Registry\Machine\Target").set_value(
        &normal_link,
        "Inside",
        Kind::DWORD,
        9u32.to_le_bytes(),
    );
    let (link_out, link_report) = run_export(&mut reg3, &branch, Format::Reg5);
    assert_eq!(link_report.keys, 2);
    assert_eq!(link_report.values, 1);
    assert_eq!(link_report.links_count, 0);
    assert!(link_report.links.is_empty());
    let units: Vec<u16> = link_out[2..].as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    let link_text = String::from_utf16(&units).unwrap();
    assert!(link_text.contains("[HKEY_LOCAL_MACHINE\\Branch\\Alias]\r\n\"Inside\"=dword:00000009\r\n"));
}

#[test]
fn exporter_can_be_stopped_after_one_step() {
    let mut reg = Invented::new();
    let root = path(r"HKLM\Stop");
    reg.add_key(&path(r"HKLM\Stop\One")).add_key(&path(r"HKLM\Stop\Two"));

    let mut exporter = Exporter::new(std::slice::from_ref(&root), Format::Reg5);
    let mut out = Vec::new();
    assert!(exporter.step(&mut reg, &mut out).unwrap());
    assert!(!exporter.is_done());
    assert_eq!(exporter.report().keys, 1);
}

#[test]
fn exporter_writes_multiple_roots_with_one_header_and_one_report() {
    let mut reg = Invented::new();
    let hklm = path("HKLM");
    let hku = path("HKU");
    reg.set_value(&path(r"HKLM\A"), "One", Kind::DWORD, 1u32.to_le_bytes())
        .set_value(&path(r"HKU\B"), "Two", Kind::DWORD, 2u32.to_le_bytes())
        .deny(&path(r"HKU\Closed"));

    let mut exporter = Exporter::new(&[hklm, hku], Format::Reg5);
    let mut out = Vec::new();
    while exporter.step(&mut reg, &mut out).unwrap() {}
    let report = exporter.into_report();

    let units: Vec<u16> = out[2..].as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    let text = String::from_utf16(&units).unwrap();
    assert_eq!(text.matches("Windows Registry Editor Version 5.00").count(), 1);
    assert!(text.contains("[HKEY_LOCAL_MACHINE\\A]\r\n\"One\"=dword:00000001\r\n"));
    assert!(text.contains("[HKEY_USERS\\B]\r\n\"Two\"=dword:00000002\r\n"));
    // Keys: HKLM, HKLM\A, HKU, HKU\B (4); HKU\Closed is closed (1); values: 2.
    assert_eq!(report.keys, 4);
    assert_eq!(report.values, 2);
    assert_eq!(report.closed_count, 1);
}
