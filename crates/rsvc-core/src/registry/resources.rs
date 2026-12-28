//! Decoders for Windows hardware resource registry values:
//! `REG_RESOURCE_LIST` (8), `REG_FULL_RESOURCE_DESCRIPTOR` (9), and
//! `REG_RESOURCE_REQUIREMENTS_LIST` (10), using 64-bit WDK layouts.
//!
//! Input comes from arbitrary registry values, so every length and count is checked against the
//! remaining bytes before reading or looping.

use std::fmt;

/// Size of the fixed header of `CM_FULL_RESOURCE_DESCRIPTOR` (including `CM_PARTIAL_RESOURCE_LIST`).
const FULL_HEADER_SIZE: usize = 16;
/// Size of `CM_PARTIAL_RESOURCE_DESCRIPTOR` on 64-bit WDK with `#include <pshpack4.h>`.
const PARTIAL_DESCRIPTOR_SIZE: usize = 20;
/// Size of the fixed header of `IO_RESOURCE_REQUIREMENTS_LIST` before `List[0]`.
const REQ_HEADER_SIZE: usize = 32;
/// Size of the fixed header of `IO_RESOURCE_LIST` before `Descriptors[0]`.
const IO_LIST_HEADER_SIZE: usize = 8;
/// Size of `IO_RESOURCE_DESCRIPTOR` on 64-bit WDK.
const IO_DESCRIPTOR_SIZE: usize = 32;

const CM_RESOURCE_TYPE_NULL: u8 = 0;
const CM_RESOURCE_TYPE_PORT: u8 = 1;
const CM_RESOURCE_TYPE_INTERRUPT: u8 = 2;
const CM_RESOURCE_TYPE_MEMORY: u8 = 3;
const CM_RESOURCE_TYPE_DMA: u8 = 4;
const CM_RESOURCE_TYPE_DEVICE_SPECIFIC: u8 = 5;
const CM_RESOURCE_TYPE_BUS_NUMBER: u8 = 6;
const CM_RESOURCE_TYPE_MEMORY_LARGE: u8 = 7;
const CM_RESOURCE_TYPE_CONFIG_DATA: u8 = 128;
const CM_RESOURCE_TYPE_DEVICE_PRIVATE: u8 = 129;

/// Interrupt descriptor flag: message-signaled interrupt rather than line-based.
pub const CM_RESOURCE_INTERRUPT_MESSAGE: u16 = 0x0002;
/// Interrupt descriptor flag: edge-triggered (latched) when set, level-sensitive when clear.
pub const CM_RESOURCE_INTERRUPT_LATCHED: u16 = 0x0001;

const CM_RESOURCE_MEMORY_LARGE_40: u16 = 0x0200;
const CM_RESOURCE_MEMORY_LARGE_48: u16 = 0x0400;
const CM_RESOURCE_MEMORY_LARGE_64: u16 = 0x0800;
const CM_RESOURCE_MEMORY_LARGE_MASK: u16 =
    CM_RESOURCE_MEMORY_LARGE_40 | CM_RESOURCE_MEMORY_LARGE_48 | CM_RESOURCE_MEMORY_LARGE_64;

/// Why a resource buffer could not be decoded. Callers fall back to showing raw bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceError {
    /// Input ended before the expected header, descriptor, or payload was complete.
    Truncated,
    /// A declared count or total list size did not fit in the available bytes.
    LengthMismatch,
    /// A `CmResourceTypeMemoryLarge` descriptor had an invalid size-shift flag combination.
    InvalidMemoryLargeFlags(u16),
    /// Extra bytes remained after decoding all declared structures.
    TrailingBytes(usize),
}

impl fmt::Display for ResourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("Resource data ended unexpectedly."),
            Self::LengthMismatch => f.write_str("Resource count or size does not fit the data."),
            Self::InvalidMemoryLargeFlags(flags) => {
                write!(f, "Invalid large memory flags (0x{flags:04x}).")
            }
            Self::TrailingBytes(count) => {
                write!(f, "Unexpected trailing data ({count} bytes).")
            }
        }
    }
}

impl std::error::Error for ResourceError {}

/// Windows `INTERFACE_TYPE` bus classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceType {
    Undefined,
    Internal,
    Isa,
    Eisa,
    MicroChannel,
    TurboChannel,
    Pci,
    Vme,
    NuBus,
    Pcmcia,
    CBus,
    Mpi,
    Mpsa,
    ProcessorInternal,
    InternalPower,
    PnpIsa,
    Pnp,
    Vmcs,
    Acpi,
    Unknown(i32),
}

impl InterfaceType {
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            -1 => Self::Undefined,
            0 => Self::Internal,
            1 => Self::Isa,
            2 => Self::Eisa,
            3 => Self::MicroChannel,
            4 => Self::TurboChannel,
            5 => Self::Pci,
            6 => Self::Vme,
            7 => Self::NuBus,
            8 => Self::Pcmcia,
            9 => Self::CBus,
            10 => Self::Mpi,
            11 => Self::Mpsa,
            12 => Self::ProcessorInternal,
            13 => Self::InternalPower,
            14 => Self::PnpIsa,
            15 => Self::Pnp,
            16 => Self::Vmcs,
            17 => Self::Acpi,
            other => Self::Unknown(other),
        }
    }

    /// Plain-English name of the interface or bus.
    pub fn words(self) -> String {
        match self {
            Self::Undefined => "Undefined".into(),
            Self::Internal => "Internal".into(),
            Self::Isa => "ISA".into(),
            Self::Eisa => "EISA".into(),
            Self::MicroChannel => "Micro Channel".into(),
            Self::TurboChannel => "Turbo Channel".into(),
            Self::Pci => "PCI".into(),
            Self::Vme => "VME".into(),
            Self::NuBus => "NuBus".into(),
            Self::Pcmcia => "PCMCIA".into(),
            Self::CBus => "C-Bus".into(),
            Self::Mpi => "MPI".into(),
            Self::Mpsa => "MPSA".into(),
            Self::ProcessorInternal => "Processor Internal".into(),
            Self::InternalPower => "Internal Power".into(),
            Self::PnpIsa => "PnP ISA".into(),
            Self::Pnp => "PnP".into(),
            Self::Vmcs => "VMCS".into(),
            Self::Acpi => "ACPI".into(),
            Self::Unknown(raw) => format!("Unknown interface ({raw})"),
        }
    }
}

/// Windows `CM_SHARE_DISPOSITION`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareDisposition {
    Undetermined,
    DeviceExclusive,
    DriverExclusive,
    Shared,
    Unknown(u8),
}

impl ShareDisposition {
    pub fn from_raw(raw: u8) -> Self {
        match raw {
            0 => Self::Undetermined,
            1 => Self::DeviceExclusive,
            2 => Self::DriverExclusive,
            3 => Self::Shared,
            other => Self::Unknown(other),
        }
    }

    /// Plain-English description of how the resource is shared.
    pub fn words(self) -> String {
        match self {
            Self::Undetermined => "Undetermined".into(),
            Self::DeviceExclusive => "Device exclusive".into(),
            Self::DriverExclusive => "Driver exclusive".into(),
            Self::Shared => "Shared".into(),
            Self::Unknown(raw) => format!("Unknown ({raw})"),
        }
    }
}

/// Decoded `CM_RESOURCE_LIST` (`REG_RESOURCE_LIST`, kind 8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceList {
    pub list: Vec<FullDescriptor>,
}

/// Decoded `CM_FULL_RESOURCE_DESCRIPTOR` (`REG_FULL_RESOURCE_DESCRIPTOR`, kind 9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullDescriptor {
    pub interface: InterfaceType,
    pub bus_number: u32,
    pub version: u16,
    pub revision: u16,
    pub descriptors: Vec<PartialDescriptor>,
}

/// Decoded `CM_PARTIAL_RESOURCE_DESCRIPTOR`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialDescriptor {
    pub share: ShareDisposition,
    pub flags: u16,
    pub kind: PartialKind,
}

/// Payload of a [`PartialDescriptor`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartialKind {
    Null,
    Port { start: u64, length: u32 },
    Interrupt { level: u16, group: u16, vector: u32, affinity: u64, message_count: Option<u16> },
    Memory { start: u64, length: u64, large: bool },
    Dma { channel: u32, port: u32 },
    DeviceSpecific { data: Vec<u8> },
    BusNumber { start: u32, length: u32 },
    DevicePrivate { data: [u32; 3] },
    Other { raw_type: u8, payload: [u8; 16] },
}

/// Decoded `IO_RESOURCE_REQUIREMENTS_LIST` (`REG_RESOURCE_REQUIREMENTS_LIST`, kind 10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequirementsList {
    pub interface: InterfaceType,
    pub bus_number: u32,
    pub slot_number: u32,
    pub alternatives: Vec<AlternativeList>,
}

/// Decoded `IO_RESOURCE_LIST` inside a [`RequirementsList`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlternativeList {
    pub version: u16,
    pub revision: u16,
    pub descriptors: Vec<IoDescriptor>,
}

/// Decoded `IO_RESOURCE_DESCRIPTOR`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoDescriptor {
    pub option: u8,
    pub share: ShareDisposition,
    pub flags: u16,
    pub kind: IoKind,
}

impl IoDescriptor {
    /// Human-readable description of `Option` (`Required`, `Preferred`, `Default`, `Alternative`).
    pub fn option_words(&self) -> String {
        if self.option == 0 {
            return "Required".into();
        }
        let mut parts = Vec::new();
        if self.option & 0x01 != 0 {
            parts.push("Preferred");
        }
        if self.option & 0x02 != 0 {
            parts.push("Default");
        }
        if self.option & 0x08 != 0 {
            parts.push("Alternative");
        }
        let known = 0x01 | 0x02 | 0x08;
        let unknown = self.option & !known;
        if unknown == 0 && !parts.is_empty() {
            return parts.join(", ");
        }
        if parts.is_empty() {
            format!("0x{:02x}", self.option)
        } else {
            format!("{}, 0x{unknown:02x}", parts.join(", "))
        }
    }
}

/// Payload of an [`IoDescriptor`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IoKind {
    Null,
    Port {
        length: u32,
        alignment: u32,
        min_address: u64,
        max_address: u64,
    },
    Interrupt {
        min_vector: u32,
        max_vector: u32,
        affinity_policy: u16,
        group: u16,
        priority_policy: u32,
        targeted_processors: u64,
    },
    Memory {
        length: u64,
        alignment: u64,
        min_address: u64,
        max_address: u64,
        large: bool,
    },
    Dma {
        min_channel: u32,
        max_channel: u32,
    },
    BusNumber {
        length: u32,
        min_bus: u32,
        max_bus: u32,
    },
    ConfigData {
        priority: u32,
    },
    DevicePrivate {
        data: [u32; 3],
    },
    Other {
        raw_type: u8,
        payload: [u8; 24],
    },
}

/// Decodes a `REG_RESOURCE_LIST` (`CM_RESOURCE_LIST`).
pub fn decode_resource_list(data: &[u8]) -> Result<ResourceList, ResourceError> {
    let mut cursor = Cursor::new(data);
    let count = usize::try_from(cursor.read_u32()?).map_err(|_| ResourceError::LengthMismatch)?;
    if count > cursor.remaining() / FULL_HEADER_SIZE {
        return Err(ResourceError::LengthMismatch);
    }
    let mut list = Vec::with_capacity(count);
    for _ in 0..count {
        list.push(read_full_descriptor(&mut cursor)?);
    }
    cursor.finish()?;
    Ok(ResourceList { list })
}

/// Decodes a `REG_FULL_RESOURCE_DESCRIPTOR` (`CM_FULL_RESOURCE_DESCRIPTOR`).
pub fn decode_full_descriptor(data: &[u8]) -> Result<FullDescriptor, ResourceError> {
    let mut cursor = Cursor::new(data);
    let full = read_full_descriptor(&mut cursor)?;
    cursor.finish()?;
    Ok(full)
}

/// Decodes a `REG_RESOURCE_REQUIREMENTS_LIST` (`IO_RESOURCE_REQUIREMENTS_LIST`).
pub fn decode_requirements_list(data: &[u8]) -> Result<RequirementsList, ResourceError> {
    if data.len() < REQ_HEADER_SIZE {
        return Err(ResourceError::Truncated);
    }
    let mut cursor = Cursor::new(data);
    let list_size = usize::try_from(cursor.read_u32()?).map_err(|_| ResourceError::LengthMismatch)?;
    if list_size != data.len() {
        return Err(ResourceError::LengthMismatch);
    }
    let interface = InterfaceType::from_raw(cursor.read_i32()?);
    let bus_number = cursor.read_u32()?;
    let slot_number = cursor.read_u32()?;
    // Reserved[3]: 12 bytes.
    let _ = cursor.read_exact::<12>()?;
    let alt_count = usize::try_from(cursor.read_u32()?).map_err(|_| ResourceError::LengthMismatch)?;
    if alt_count > cursor.remaining() / IO_LIST_HEADER_SIZE {
        return Err(ResourceError::LengthMismatch);
    }

    let mut alternatives = Vec::with_capacity(alt_count);
    for _ in 0..alt_count {
        let version = cursor.read_u16()?;
        let revision = cursor.read_u16()?;
        let count = usize::try_from(cursor.read_u32()?).map_err(|_| ResourceError::LengthMismatch)?;
        if count > cursor.remaining() / IO_DESCRIPTOR_SIZE {
            return Err(ResourceError::LengthMismatch);
        }
        let mut descriptors = Vec::with_capacity(count);
        for _ in 0..count {
            descriptors.push(read_io_descriptor(&mut cursor)?);
        }
        alternatives.push(AlternativeList { version, revision, descriptors });
    }
    cursor.finish()?;
    Ok(RequirementsList { interface, bus_number, slot_number, alternatives })
}

fn read_full_descriptor(cursor: &mut Cursor<'_>) -> Result<FullDescriptor, ResourceError> {
    if cursor.remaining() < FULL_HEADER_SIZE {
        return Err(ResourceError::Truncated);
    }
    let interface = InterfaceType::from_raw(cursor.read_i32()?);
    let bus_number = cursor.read_u32()?;
    let version = cursor.read_u16()?;
    let revision = cursor.read_u16()?;
    let count = usize::try_from(cursor.read_u32()?).map_err(|_| ResourceError::LengthMismatch)?;
    if count > cursor.remaining() / PARTIAL_DESCRIPTOR_SIZE {
        return Err(ResourceError::LengthMismatch);
    }
    let mut descriptors = Vec::with_capacity(count);
    for _ in 0..count {
        descriptors.push(read_partial_descriptor(cursor)?);
    }
    Ok(FullDescriptor { interface, bus_number, version, revision, descriptors })
}

fn read_partial_descriptor(cursor: &mut Cursor<'_>) -> Result<PartialDescriptor, ResourceError> {
    let raw = cursor.read_exact::<PARTIAL_DESCRIPTOR_SIZE>()?;
    let raw_type = raw[0];
    let share = ShareDisposition::from_raw(raw[1]);
    let flags = u16::from_le_bytes([raw[2], raw[3]]);
    let body = &raw[4..20];

    let kind = match raw_type {
        CM_RESOURCE_TYPE_NULL => PartialKind::Null,
        CM_RESOURCE_TYPE_PORT => PartialKind::Port { start: le_u64(body, 0), length: le_u32(body, 8) },
        CM_RESOURCE_TYPE_INTERRUPT => {
            if flags & CM_RESOURCE_INTERRUPT_MESSAGE != 0 {
                // 64-bit WDK MessageInterrupt.Raw: USHORT Group, USHORT MessageCount, ULONG Vector, KAFFINITY.
                PartialKind::Interrupt {
                    level: 0,
                    group: le_u16(body, 0),
                    vector: le_u32(body, 4),
                    affinity: le_u64(body, 8),
                    message_count: Some(le_u16(body, 2)),
                }
            } else {
                // 64-bit WDK Interrupt: USHORT Level, USHORT Group, ULONG Vector, KAFFINITY.
                PartialKind::Interrupt {
                    level: le_u16(body, 0),
                    group: le_u16(body, 2),
                    vector: le_u32(body, 4),
                    affinity: le_u64(body, 8),
                    message_count: None,
                }
            }
        }
        CM_RESOURCE_TYPE_MEMORY => {
            PartialKind::Memory { start: le_u64(body, 0), length: u64::from(le_u32(body, 8)), large: false }
        }
        CM_RESOURCE_TYPE_MEMORY_LARGE => {
            let shift = memory_large_shift(flags)?;
            PartialKind::Memory {
                start: le_u64(body, 0),
                length: u64::from(le_u32(body, 8)) << shift,
                large: true,
            }
        }
        CM_RESOURCE_TYPE_DMA => PartialKind::Dma { channel: le_u32(body, 0), port: le_u32(body, 4) },
        CM_RESOURCE_TYPE_DEVICE_SPECIFIC => {
            let data_size = usize::try_from(le_u32(body, 0)).map_err(|_| ResourceError::LengthMismatch)?;
            // Device-specific payload immediately follows this 20-byte descriptor.
            let bytes = cursor.read_bytes(data_size)?;
            PartialKind::DeviceSpecific { data: bytes.to_vec() }
        }
        CM_RESOURCE_TYPE_BUS_NUMBER => {
            PartialKind::BusNumber { start: le_u32(body, 0), length: le_u32(body, 4) }
        }
        CM_RESOURCE_TYPE_DEVICE_PRIVATE => {
            PartialKind::DevicePrivate { data: [le_u32(body, 0), le_u32(body, 4), le_u32(body, 8)] }
        }
        other => {
            let mut payload = [0u8; 16];
            payload.copy_from_slice(body);
            PartialKind::Other { raw_type: other, payload }
        }
    };

    Ok(PartialDescriptor { share, flags, kind })
}

fn read_io_descriptor(cursor: &mut Cursor<'_>) -> Result<IoDescriptor, ResourceError> {
    let raw = cursor.read_exact::<IO_DESCRIPTOR_SIZE>()?;
    let option = raw[0];
    let raw_type = raw[1];
    let share = ShareDisposition::from_raw(raw[2]);
    let flags = u16::from_le_bytes([raw[4], raw[5]]);
    let body = &raw[8..32];

    let kind = match raw_type {
        CM_RESOURCE_TYPE_NULL => IoKind::Null,
        CM_RESOURCE_TYPE_PORT => IoKind::Port {
            length: le_u32(body, 0),
            alignment: le_u32(body, 4),
            min_address: le_u64(body, 8),
            max_address: le_u64(body, 16),
        },
        CM_RESOURCE_TYPE_INTERRUPT => IoKind::Interrupt {
            min_vector: le_u32(body, 0),
            max_vector: le_u32(body, 4),
            affinity_policy: le_u16(body, 8),
            group: le_u16(body, 10),
            priority_policy: le_u32(body, 12),
            targeted_processors: le_u64(body, 16),
        },
        CM_RESOURCE_TYPE_MEMORY => IoKind::Memory {
            length: u64::from(le_u32(body, 0)),
            alignment: u64::from(le_u32(body, 4)),
            min_address: le_u64(body, 8),
            max_address: le_u64(body, 16),
            large: false,
        },
        CM_RESOURCE_TYPE_MEMORY_LARGE => {
            let shift = memory_large_shift(flags)?;
            IoKind::Memory {
                length: u64::from(le_u32(body, 0)) << shift,
                alignment: u64::from(le_u32(body, 4)) << shift,
                min_address: le_u64(body, 8),
                max_address: le_u64(body, 16),
                large: true,
            }
        }
        CM_RESOURCE_TYPE_DMA => IoKind::Dma { min_channel: le_u32(body, 0), max_channel: le_u32(body, 4) },
        CM_RESOURCE_TYPE_BUS_NUMBER => {
            IoKind::BusNumber { length: le_u32(body, 0), min_bus: le_u32(body, 4), max_bus: le_u32(body, 8) }
        }
        CM_RESOURCE_TYPE_CONFIG_DATA => IoKind::ConfigData { priority: le_u32(body, 0) },
        CM_RESOURCE_TYPE_DEVICE_PRIVATE => {
            IoKind::DevicePrivate { data: [le_u32(body, 0), le_u32(body, 4), le_u32(body, 8)] }
        }
        other => {
            let mut payload = [0u8; 24];
            payload.copy_from_slice(body);
            IoKind::Other { raw_type: other, payload }
        }
    };

    Ok(IoDescriptor { option, share, flags, kind })
}

fn memory_large_shift(flags: u16) -> Result<u32, ResourceError> {
    match flags & CM_RESOURCE_MEMORY_LARGE_MASK {
        CM_RESOURCE_MEMORY_LARGE_40 => Ok(8),
        CM_RESOURCE_MEMORY_LARGE_48 => Ok(16),
        CM_RESOURCE_MEMORY_LARGE_64 => Ok(32),
        _ => Err(ResourceError::InvalidMemoryLargeFlags(flags)),
    }
}

fn le_u16(slice: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([slice[offset], slice[offset + 1]])
}

fn le_u32(slice: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([slice[offset], slice[offset + 1], slice[offset + 2], slice[offset + 3]])
}

fn le_u64(slice: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        slice[offset],
        slice[offset + 1],
        slice[offset + 2],
        slice[offset + 3],
        slice[offset + 4],
        slice[offset + 5],
        slice[offset + 6],
        slice[offset + 7],
    ])
}

/// Bounds-checked byte reader over untrusted registry blobs.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], ResourceError> {
        if len > self.remaining() {
            return Err(ResourceError::Truncated);
        }
        let slice = &self.data[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    fn read_exact<const N: usize>(&mut self) -> Result<[u8; N], ResourceError> {
        let bytes = self.read_bytes(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(bytes);
        Ok(out)
    }

    fn read_u16(&mut self) -> Result<u16, ResourceError> {
        Ok(u16::from_le_bytes(self.read_exact::<2>()?))
    }

    fn read_u32(&mut self) -> Result<u32, ResourceError> {
        Ok(u32::from_le_bytes(self.read_exact::<4>()?))
    }

    fn read_i32(&mut self) -> Result<i32, ResourceError> {
        Ok(i32::from_le_bytes(self.read_exact::<4>()?))
    }

    fn finish(&self) -> Result<(), ResourceError> {
        let extra = self.remaining();
        if extra != 0 { Err(ResourceError::TrailingBytes(extra)) } else { Ok(()) }
    }
}

#[cfg(test)]
#[path = "resources_tests.rs"]
mod tests;
