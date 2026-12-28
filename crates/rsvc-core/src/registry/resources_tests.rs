use super::{
    CM_RESOURCE_INTERRUPT_LATCHED, CM_RESOURCE_INTERRUPT_MESSAGE, InterfaceType, IoKind, PartialKind,
    ResourceError, ShareDisposition, decode_full_descriptor, decode_requirements_list, decode_resource_list,
};

fn push_full_header(buf: &mut Vec<u8>, iface: i32, bus: u32, ver: u16, rev: u16, count: u32) {
    buf.extend_from_slice(&iface.to_le_bytes());
    buf.extend_from_slice(&bus.to_le_bytes());
    buf.extend_from_slice(&ver.to_le_bytes());
    buf.extend_from_slice(&rev.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
}

fn push_partial(buf: &mut Vec<u8>, kind: u8, share: u8, flags: u16, body: [u8; 16]) {
    buf.push(kind);
    buf.push(share);
    buf.extend_from_slice(&flags.to_le_bytes());
    buf.extend_from_slice(&body);
}

fn push_io_desc(buf: &mut Vec<u8>, option: u8, kind: u8, share: u8, flags: u16, body: [u8; 24]) {
    buf.push(option);
    buf.push(kind);
    buf.push(share);
    buf.push(0); // Spare1
    buf.extend_from_slice(&flags.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // Spare2
    buf.extend_from_slice(&body);
}

fn body16(parts: &[&[u8]]) -> [u8; 16] {
    let mut out = [0u8; 16];
    let mut pos = 0;
    for part in parts {
        out[pos..pos + part.len()].copy_from_slice(part);
        pos += part.len();
    }
    out
}

fn body24(parts: &[&[u8]]) -> [u8; 24] {
    let mut out = [0u8; 24];
    let mut pos = 0;
    for part in parts {
        out[pos..pos + part.len()].copy_from_slice(part);
        pos += part.len();
    }
    out
}

#[test]
fn decodes_full_descriptor_with_every_partial_kind() {
    let mut buf = Vec::new();
    // PCI bus 2, version 1.1, 9 partial descriptors.
    push_full_header(&mut buf, 5, 2, 1, 1, 9);

    // 0: Port (start=0x3F8, length=8), DeviceExclusive.
    push_partial(&mut buf, 1, 1, 0x0001, body16(&[&0x3F8u64.to_le_bytes(), &8u32.to_le_bytes()]));

    // 1: Line interrupt (level=11, group=2, vector=0x31, affinity=0x0000_0001_0000_00FF), Shared.
    let affinity = 0x0000_0001_0000_00FFu64;
    push_partial(
        &mut buf,
        2,
        3,
        CM_RESOURCE_INTERRUPT_LATCHED,
        body16(&[&11u16.to_le_bytes(), &2u16.to_le_bytes(), &0x31u32.to_le_bytes(), &affinity.to_le_bytes()]),
    );

    // 2: Message-signaled interrupt (group=3, count=4, vector=0x80, affinity=0x0F).
    push_partial(
        &mut buf,
        2,
        3,
        CM_RESOURCE_INTERRUPT_MESSAGE,
        body16(&[&3u16.to_le_bytes(), &4u16.to_le_bytes(), &0x80u32.to_le_bytes(), &0x0Fu64.to_le_bytes()]),
    );

    // 3: Normal memory (start=0xFEC0_0000, length=0x1000).
    push_partial(&mut buf, 3, 1, 0, body16(&[&0xFEC0_0000u64.to_le_bytes(), &0x1000u32.to_le_bytes()]));

    // 4: Large memory 40-bit (flags=0x0200 -> length << 8).
    push_partial(
        &mut buf,
        7,
        2,
        0x0200,
        body16(&[&0x0000_0010_0000_0000u64.to_le_bytes(), &0x0001_0000u32.to_le_bytes()]),
    );

    // 5: Large memory 64-bit (flags=0x0800 -> length << 32).
    push_partial(
        &mut buf,
        7,
        1,
        0x0800,
        body16(&[&0x0000_0020_0000_0000u64.to_le_bytes(), &2u32.to_le_bytes()]),
    );

    // 6: DMA (channel=3, port=0).
    push_partial(&mut buf, 4, 1, 0, body16(&[&3u32.to_le_bytes(), &0u32.to_le_bytes()]));

    // 7: BusNumber (start=1, length=4).
    push_partial(&mut buf, 6, 3, 0, body16(&[&1u32.to_le_bytes(), &4u32.to_le_bytes()]));

    // 8: DeviceSpecific with 5 trailing bytes.
    push_partial(&mut buf, 5, 0, 0, body16(&[&5u32.to_le_bytes()]));
    buf.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x42]);

    let full = decode_full_descriptor(&buf).unwrap();
    assert_eq!(full.interface, InterfaceType::Pci);
    assert_eq!(full.interface.words(), "PCI");
    assert_eq!(full.bus_number, 2);
    assert_eq!((full.version, full.revision), (1, 1));
    assert_eq!(full.descriptors.len(), 9);

    assert_eq!(full.descriptors[0].share, ShareDisposition::DeviceExclusive);
    assert_eq!(full.descriptors[0].share.words(), "Device exclusive");
    assert_eq!(full.descriptors[0].kind, PartialKind::Port { start: 0x3F8, length: 8 });

    assert_eq!(
        full.descriptors[1].kind,
        PartialKind::Interrupt { level: 11, group: 2, vector: 0x31, affinity, message_count: None }
    );
    assert_eq!(
        full.descriptors[2].kind,
        PartialKind::Interrupt { level: 0, group: 3, vector: 0x80, affinity: 0x0F, message_count: Some(4) }
    );
    assert_eq!(
        full.descriptors[3].kind,
        PartialKind::Memory { start: 0xFEC0_0000, length: 0x1000, large: false }
    );
    assert_eq!(
        full.descriptors[4].kind,
        PartialKind::Memory { start: 0x10_0000_0000, length: 0x0100_0000, large: true }
    );
    assert_eq!(
        full.descriptors[5].kind,
        PartialKind::Memory { start: 0x20_0000_0000, length: 2u64 << 32, large: true }
    );
    assert_eq!(full.descriptors[6].kind, PartialKind::Dma { channel: 3, port: 0 });
    assert_eq!(full.descriptors[7].kind, PartialKind::BusNumber { start: 1, length: 4 });
    assert_eq!(
        full.descriptors[8].kind,
        PartialKind::DeviceSpecific { data: vec![0xDE, 0xAD, 0xBE, 0xEF, 0x42] }
    );
}

#[test]
fn decodes_resource_list_with_multiple_full_descriptors() {
    let mut buf = Vec::new();
    // 2 full descriptors: first has DeviceSpecific (3 bytes), second is ACPI with 1 Memory.
    buf.extend_from_slice(&2u32.to_le_bytes());

    push_full_header(&mut buf, 1, 0, 1, 0, 1); // ISA
    push_partial(&mut buf, 5, 0, 0, body16(&[&3u32.to_le_bytes()]));
    buf.extend_from_slice(&[1, 2, 3]);

    push_full_header(&mut buf, 17, 0, 1, 1, 1); // ACPI
    push_partial(&mut buf, 3, 3, 0, body16(&[&0x1000u64.to_le_bytes(), &0x200u32.to_le_bytes()]));

    let res = decode_resource_list(&buf).unwrap();
    assert_eq!(res.list.len(), 2);
    assert_eq!(res.list[0].interface, InterfaceType::Isa);
    assert_eq!(res.list[0].interface.words(), "ISA");
    assert_eq!(res.list[0].descriptors[0].kind, PartialKind::DeviceSpecific { data: vec![1, 2, 3] });
    assert_eq!(res.list[1].interface, InterfaceType::Acpi);
    assert_eq!(res.list[1].interface.words(), "ACPI");
    assert_eq!(
        res.list[1].descriptors[0].kind,
        PartialKind::Memory { start: 0x1000, length: 0x200, large: false }
    );
}

#[test]
fn decodes_requirements_list_with_alternatives_and_64bit_descriptors() {
    let mut buf = Vec::new();
    // Reserve 4 bytes for ListSize; fill it once assembled.
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&5i32.to_le_bytes()); // PCI
    buf.extend_from_slice(&3u32.to_le_bytes()); // BusNumber
    buf.extend_from_slice(&7u32.to_le_bytes()); // SlotNumber
    buf.extend_from_slice(&[0u8; 12]); // Reserved[3]
    buf.extend_from_slice(&2u32.to_le_bytes()); // AlternativeLists = 2

    // Alternative 0: 3 descriptors (Port, Interrupt, Large Memory 48-bit).
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&3u32.to_le_bytes());
    push_io_desc(
        &mut buf,
        0x00, // Required
        1,    // Port
        1,    // DeviceExclusive
        0x0001,
        body24(&[
            &0x20u32.to_le_bytes(),
            &0x20u32.to_le_bytes(),
            &0x1000u64.to_le_bytes(),
            &0xFFFFu64.to_le_bytes(),
        ]),
    );
    push_io_desc(
        &mut buf,
        0x01, // Preferred
        2,    // Interrupt
        3,    // Shared
        0,
        body24(&[
            &0x30u32.to_le_bytes(),
            &0x3Fu32.to_le_bytes(),
            &2u16.to_le_bytes(), // AffinityPolicy
            &1u16.to_le_bytes(), // Group
            &3u32.to_le_bytes(), // PriorityPolicy
            &0x0000_0000_0000_00AAu64.to_le_bytes(),
        ]),
    );
    push_io_desc(
        &mut buf,
        0x08, // Alternative
        7,    // MemoryLarge
        1,
        0x0400, // 48-bit -> << 16
        body24(&[
            &4u32.to_le_bytes(),
            &2u32.to_le_bytes(),
            &0x1_0000_0000u64.to_le_bytes(),
            &0x2_0000_0000u64.to_le_bytes(),
        ]),
    );

    // Alternative 1: 2 descriptors (DMA, BusNumber).
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&2u32.to_le_bytes());
    push_io_desc(&mut buf, 0x09, 4, 1, 0, body24(&[&0u32.to_le_bytes(), &7u32.to_le_bytes()]));
    push_io_desc(
        &mut buf,
        0x02,
        6,
        3,
        0,
        body24(&[&4u32.to_le_bytes(), &1u32.to_le_bytes(), &10u32.to_le_bytes()]),
    );

    let total_size = u32::try_from(buf.len()).unwrap();
    buf[0..4].copy_from_slice(&total_size.to_le_bytes());

    let req = decode_requirements_list(&buf).unwrap();
    assert_eq!(req.interface, InterfaceType::Pci);
    assert_eq!((req.bus_number, req.slot_number), (3, 7));
    assert_eq!(req.alternatives.len(), 2);

    let alt0 = &req.alternatives[0].descriptors;
    assert_eq!(alt0[0].option_words(), "Required");
    assert_eq!(
        alt0[0].kind,
        IoKind::Port { length: 0x20, alignment: 0x20, min_address: 0x1000, max_address: 0xFFFF }
    );
    assert_eq!(alt0[1].option_words(), "Preferred");
    assert_eq!(
        alt0[1].kind,
        IoKind::Interrupt {
            min_vector: 0x30,
            max_vector: 0x3F,
            affinity_policy: 2,
            group: 1,
            priority_policy: 3,
            targeted_processors: 0xAA,
        }
    );
    assert_eq!(alt0[2].option_words(), "Alternative");
    assert_eq!(
        alt0[2].kind,
        IoKind::Memory {
            length: 4u64 << 16,
            alignment: 2u64 << 16,
            min_address: 0x1_0000_0000,
            max_address: 0x2_0000_0000,
            large: true,
        }
    );

    let alt1 = &req.alternatives[1].descriptors;
    assert_eq!(alt1[0].option_words(), "Preferred, Alternative");
    assert_eq!(alt1[0].kind, IoKind::Dma { min_channel: 0, max_channel: 7 });
    assert_eq!(alt1[1].option_words(), "Default");
    assert_eq!(alt1[1].kind, IoKind::BusNumber { length: 4, min_bus: 1, max_bus: 10 });
}

#[test]
fn rejects_hostile_counts_truncation_bad_flags_and_trailing_bytes() {
    // Huge count in a tiny buffer fails immediately without looping.
    assert_eq!(decode_resource_list(&u32::MAX.to_le_bytes()), Err(ResourceError::LengthMismatch));
    assert_eq!(decode_resource_list(&[1, 0]), Err(ResourceError::Truncated));

    let mut huge_partials = Vec::new();
    push_full_header(&mut huge_partials, 0, 0, 1, 1, u32::MAX);
    assert_eq!(decode_full_descriptor(&huge_partials), Err(ResourceError::LengthMismatch));

    // DeviceSpecific claiming more bytes than remain.
    let mut bad_dev_spec = Vec::new();
    push_full_header(&mut bad_dev_spec, 0, 0, 1, 1, 1);
    push_partial(&mut bad_dev_spec, 5, 0, 0, body16(&[&100u32.to_le_bytes()]));
    bad_dev_spec.extend_from_slice(&[1, 2, 3]);
    assert_eq!(decode_full_descriptor(&bad_dev_spec), Err(ResourceError::Truncated));

    // MemoryLarge with no shift flag or two shift flags.
    for bad_flags in [0x0000u16, 0x0600] {
        let mut bad_large = Vec::new();
        push_full_header(&mut bad_large, 0, 0, 1, 1, 1);
        push_partial(&mut bad_large, 7, 1, bad_flags, body16(&[]));
        assert_eq!(
            decode_full_descriptor(&bad_large),
            Err(ResourceError::InvalidMemoryLargeFlags(bad_flags))
        );
    }

    // Trailing unparsed bytes are rejected.
    let mut with_tail = Vec::new();
    push_full_header(&mut with_tail, 0, 0, 1, 1, 0);
    with_tail.push(0x99);
    assert_eq!(decode_full_descriptor(&with_tail), Err(ResourceError::TrailingBytes(1)));

    // RequirementsList: wrong ListSize, huge AlternativeLists, huge descriptor count.
    assert_eq!(decode_requirements_list(&[0u8; 10]), Err(ResourceError::Truncated));
    let mut bad_size = vec![0u8; 32];
    bad_size[0..4].copy_from_slice(&999u32.to_le_bytes());
    assert_eq!(decode_requirements_list(&bad_size), Err(ResourceError::LengthMismatch));

    let mut huge_alts = vec![0u8; 32];
    huge_alts[0..4].copy_from_slice(&32u32.to_le_bytes());
    huge_alts[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(decode_requirements_list(&huge_alts), Err(ResourceError::LengthMismatch));

    let mut huge_io_descs = vec![0u8; 40];
    huge_io_descs[0..4].copy_from_slice(&40u32.to_le_bytes());
    huge_io_descs[28..32].copy_from_slice(&1u32.to_le_bytes());
    huge_io_descs[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(decode_requirements_list(&huge_io_descs), Err(ResourceError::LengthMismatch));
}

#[test]
fn interface_and_share_words_cover_unknown_values() {
    assert_eq!(InterfaceType::from_raw(-1).words(), "Undefined");
    assert_eq!(InterfaceType::from_raw(99).words(), "Unknown interface (99)");
    assert_eq!(ShareDisposition::from_raw(0).words(), "Undetermined");
    assert_eq!(ShareDisposition::from_raw(2).words(), "Driver exclusive");
    assert_eq!(ShareDisposition::from_raw(7).words(), "Unknown (7)");
}
