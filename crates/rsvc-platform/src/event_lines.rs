//! Reads the list of Windows event logs, their settings, blocks of event lines (without XML) and sentences by
//! bookmark. It only reads: no function here writes, clears, enables or exports a log.

use crate::{
    account,
    error::source_error,
    event_log::{self, Event, LONGEST_SENTENCE, LONGEST_XML, PATIENCE},
};
use rsvc_core::{
    event_filter::{MAX_PUBLISHER_ITEMS, MAX_PUBLISHERS as MAX_SOURCE_LIST},
    log_event::clean_inline,
    logs::{LogInfo, LogKind},
    model::Loadable,
    source::{Problem, SourceError},
};
use std::collections::{HashMap, HashSet, VecDeque};
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, WIN32_ERROR},
        System::EventLog::{
            EVT_FORMAT_MESSAGE_FLAGS, EVT_HANDLE, EVT_PUBLISHER_METADATA_PROPERTY_ID, EVT_SYSTEM_PROPERTY_ID,
            EVT_VARIANT, EvtChannelConfigClassicEventlog, EvtChannelConfigEnabled,
            EvtChannelConfigOwningPublisher, EvtChannelConfigType, EvtChannelLoggingConfigAutoBackup,
            EvtChannelLoggingConfigLogFilePath, EvtChannelLoggingConfigMaxSize,
            EvtChannelLoggingConfigRetention, EvtChannelTypeAdmin, EvtChannelTypeAnalytic,
            EvtChannelTypeDebug, EvtChannelTypeOperational, EvtCreateBookmark, EvtCreateRenderContext,
            EvtFormatMessage, EvtFormatMessageEvent, EvtFormatMessageId, EvtFormatMessageKeyword,
            EvtFormatMessageLevel, EvtFormatMessageOpcode, EvtFormatMessageTask, EvtGetChannelConfigProperty,
            EvtGetExtendedStatus, EvtGetLogInfo, EvtGetObjectArrayProperty, EvtGetObjectArraySize,
            EvtGetPublisherMetadataProperty, EvtLogCreationTime, EvtLogFileSize, EvtLogFull,
            EvtLogLastAccessTime, EvtLogLastWriteTime, EvtLogNumberOfLogRecords, EvtNext, EvtNextChannelPath,
            EvtNextPublisherId, EvtOpenChannelConfig, EvtOpenChannelEnum, EvtOpenChannelPath, EvtOpenLog,
            EvtOpenPublisherEnum, EvtOpenPublisherMetadata, EvtPublisherMetadataKeywordMessageID,
            EvtPublisherMetadataKeywordName, EvtPublisherMetadataKeywordValue, EvtPublisherMetadataKeywords,
            EvtPublisherMetadataTaskMessageID, EvtPublisherMetadataTaskName, EvtPublisherMetadataTaskValue,
            EvtPublisherMetadataTasks, EvtQuery, EvtQueryChannelPath, EvtQueryForwardDirection,
            EvtQueryReverseDirection, EvtRender, EvtRenderContextSystem, EvtRenderContextValues,
            EvtRenderEventValues, EvtSeek, EvtSeekRelativeToBookmark, EvtSeekStrict, EvtSystemActivityID,
            EvtSystemChannel, EvtSystemComputer, EvtSystemEventID, EvtSystemEventRecordId, EvtSystemKeywords,
            EvtSystemLevel, EvtSystemOpcode, EvtSystemProcessID, EvtSystemProviderName,
            EvtSystemRelatedActivityID, EvtSystemTask, EvtSystemThreadID, EvtSystemTimeCreated,
            EvtSystemUserID, EvtSystemVersion, EvtVarTypeBoolean, EvtVarTypeByte, EvtVarTypeEvtHandle,
            EvtVarTypeFileTime, EvtVarTypeGuid, EvtVarTypeHexInt32, EvtVarTypeHexInt64, EvtVarTypeInt32,
            EvtVarTypeInt64, EvtVarTypeNull, EvtVarTypeSid, EvtVarTypeString, EvtVarTypeUInt16,
            EvtVarTypeUInt32, EvtVarTypeUInt64,
        },
    },
    core::{GUID, HSTRING, Owned, PCWSTR, w},
};

/// How many event handles are taken from Windows in one call.
const TOGETHER: usize = 64;
/// Maximum buffer size for `EvtRender(EvtRenderEventValues)`, in bytes.
const MAX_VALUES_BYTES: usize = 1024 * 1024;
/// Maximum length of a channel name in UTF-16 units.
const MAX_CHANNEL_NAME: usize = 4096;
/// Maximum characters kept from `EvtGetExtendedStatus`.
const MAX_EXTENDED_STATUS: usize = 1_000;
/// Maximum buffer size for `EvtGetObjectArrayProperty` string values, in bytes.
const MAX_ARRAY_PROP_BYTES: usize = 64 * 1024;
/// Maximum number of publisher metadata handles (and failures) cached while a log is open.
const MAX_PUBLISHERS: usize = 200;
/// Maximum number of formatted task, opcode and keyword names cached while a log is open.
const MAX_NAMES: usize = 5_000;

/// XPath queries for the extra system attributes not included in `EvtRenderContextSystem`.
const EXTRA_PATHS: [PCWSTR; 6] = [
    w!("Event/System/Execution/@ProcessorID"),
    w!("Event/System/Execution/@SessionID"),
    w!("Event/System/Execution/@KernelTime"),
    w!("Event/System/Execution/@UserTime"),
    w!("Event/System/Execution/@ProcessorTime"),
    w!("Event/System/Provider/@EventSourceName"),
];

/// Extra raw fields of one event line, read only when requested.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawMore {
    pub version: Option<u32>,
    pub task: Option<u32>,
    pub task_name: Option<String>,
    pub opcode: Option<u32>,
    pub opcode_name: Option<String>,
    pub keyword_names: Vec<String>,
    pub channel: Option<String>,
    pub computer: Option<String>,
    pub user_sid: Option<String>,
    pub process_id: Option<u32>,
    pub thread_id: Option<u32>,
    pub processor_id: Option<u32>,
    pub session_id: Option<u32>,
    pub kernel_time: Option<u64>,
    pub user_time: Option<u64>,
    pub processor_time: Option<u64>,
    pub activity_id: Option<u128>,
    pub related_activity_id: Option<u128>,
    pub event_source_name: Option<String>,
}

/// Raw system properties of one event, before local-time conversion and string interning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawLine {
    pub number: u64,
    pub file_time: u64,
    pub level: u8,
    pub keywords: u64,
    pub source: String,
    pub id: u32,
    pub more: Option<Box<RawMore>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawBlock {
    pub lines: Vec<RawLine>,
    pub unreadable: usize,
    pub is_end: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawSentence {
    Text(String),
    Missing(Problem),
    Gone,
}

/// Complete raw data read from Windows for one event, before XML parsing and SID resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawEvent {
    pub xml: String,
    pub sentence: RawSentence,
    pub level_name: Option<String>,
    pub task_name: Option<String>,
    pub opcode_name: Option<String>,
    pub keyword_names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawEventRead {
    Ready(Box<RawEvent>),
    Gone,
    Failed(Problem),
}

/// Raw task category declared by an event publisher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawTask {
    pub value: u32,
    pub name: String,
}

/// Raw keyword declared by an event publisher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawKeyword {
    pub mask: u64,
    pub name: String,
}

/// Tasks and keywords declared by one event publisher.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawPublisherDetails {
    pub tasks: Vec<RawTask>,
    pub keywords: Vec<RawKeyword>,
}

/// Every event source (publisher) registered on this PC, at most 10,000.
pub fn publishers() -> Result<Vec<String>, SourceError> {
    // SAFETY: no external pointer; Windows returns a valid enumeration handle on success.
    let list = unsafe { Owned::new(EvtOpenPublisherEnum(None, 0).map_err(source_error)?) };
    let mut names = Vec::new();
    while names.len() < MAX_SOURCE_LIST {
        let next = event_log::text(MAX_CHANNEL_NAME, |buffer, used| {
            // SAFETY: the handle is live, the buffer lives until the end of the call, and its length is passed.
            unsafe { EvtNextPublisherId(*list, Some(buffer), used) }
        });
        match next {
            Ok(name) => names.push(name),
            Err(SourceError::Failed(problem)) if problem.code == ERROR_NO_MORE_ITEMS.0 => break,
            Err(error) => return Err(error),
        }
    }
    Ok(names)
}

/// Tasks and keywords declared by one event source, at most 1,000 each.
pub fn publisher_details(source: &str) -> Result<RawPublisherDetails, SourceError> {
    let name = HSTRING::from(source);
    // SAFETY: `name` lives until the end of the call. Null path uses the registered publisher metadata.
    let publisher = unsafe {
        Owned::new(EvtOpenPublisherMetadata(None, &name, PCWSTR::null(), 0, 0).map_err(source_error)?)
    };
    let tasks = read_publisher_tasks(*publisher);
    let keywords = read_publisher_keywords(*publisher);
    Ok(RawPublisherDetails { tasks, keywords })
}

fn publisher_array(
    publisher: EVT_HANDLE,
    property: EVT_PUBLISHER_METADATA_PROPERTY_ID,
) -> Option<Owned<EVT_HANDLE>> {
    let mut value = EVT_VARIANT::default();
    let mut used = 0u32;
    // SAFETY: `publisher` is live, `value` lives until the end of the call, and its byte size is passed.
    unsafe {
        EvtGetPublisherMetadataProperty(
            publisher,
            property,
            0,
            size_of::<EVT_VARIANT>() as u32,
            Some(&mut value),
            &mut used,
        )
        .ok()?;
    }
    if value.Type != EvtVarTypeEvtHandle.0 as u32 {
        return None;
    }
    // SAFETY: `Type` was checked to be `EvtVarTypeEvtHandle` (non-array).
    let raw = unsafe { value.Anonymous.EvtHandleVal };
    if raw.is_invalid() {
        return None;
    }
    // SAFETY: Windows returned a valid object-array handle, closed once on drop.
    Some(unsafe { Owned::new(raw) })
}

fn read_array_property(
    array: EVT_HANDLE,
    property: EVT_PUBLISHER_METADATA_PROPERTY_ID,
    index: u32,
    buffer: &mut Vec<u64>,
) -> Option<(&EVT_VARIANT, usize, usize)> {
    const { assert!(align_of::<EVT_VARIANT>() <= align_of::<u64>()) };
    let mut used = 0u32;
    for attempt in 0..2 {
        let size = (buffer.len() * size_of::<u64>()) as u32;
        // SAFETY: `array` is live, `buffer` lives until the end of the call, and `size` is its byte length.
        let res = unsafe {
            EvtGetObjectArrayProperty(
                array.0,
                property.0 as u32,
                index,
                0,
                size,
                Some(buffer.as_mut_ptr().cast()),
                &mut used,
            )
        };
        match res {
            Ok(()) => break,
            Err(error)
                if attempt == 0
                    && error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && (used as usize) <= MAX_ARRAY_PROP_BYTES =>
            {
                let words = (used as usize).div_ceil(size_of::<u64>());
                buffer.resize(words, 0);
            }
            Err(_) => return None,
        }
    }
    let bytes = (used as usize).min(buffer.len() * size_of::<u64>());
    if bytes < size_of::<EVT_VARIANT>() {
        return None;
    }
    let buf_start = buffer.as_ptr() as usize;
    let buf_end = buf_start + bytes;
    // SAFETY: `buffer` is `u64`-aligned (>= `EVT_VARIANT`) and holds at least one `EVT_VARIANT`.
    let variant = unsafe { &*buffer.as_ptr().cast::<EVT_VARIANT>() };
    Some((variant, buf_start, buf_end))
}

fn format_message_id(publisher: EVT_HANDLE, message_id: u32) -> Option<String> {
    if message_id == 0 || message_id == u32::MAX {
        return None;
    }
    let text = event_log::text(MAX_CHANNEL_NAME, |buffer, used| {
        // SAFETY: `publisher` and `buffer` live until the end of the call, and buffer length is passed.
        unsafe {
            EvtFormatMessage(
                Some(publisher),
                None,
                message_id,
                None,
                EvtFormatMessageId.0,
                Some(buffer),
                used,
            )
        }
    })
    .ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn read_publisher_tasks(publisher: EVT_HANDLE) -> Vec<RawTask> {
    let Some(array) = publisher_array(publisher, EvtPublisherMetadataTasks) else {
        return Vec::new();
    };
    let mut count = 0u32;
    // SAFETY: `*array` is a valid object-array handle and `count` lives until the end of the call.
    if unsafe { EvtGetObjectArraySize(array.0, &mut count) }.is_err() {
        return Vec::new();
    }
    let limit = (count as usize).min(MAX_PUBLISHER_ITEMS);
    let mut tasks = Vec::with_capacity(limit);
    let mut buffer = vec![0u64; 64];
    for ix in 0..limit as u32 {
        let Some(value) = read_array_property(*array, EvtPublisherMetadataTaskValue, ix, &mut buffer)
            .and_then(|(v, s, e)| read_opt_u32(v, s, e))
        else {
            continue;
        };
        if value == 0 {
            continue;
        }
        let msg_id = read_array_property(*array, EvtPublisherMetadataTaskMessageID, ix, &mut buffer)
            .and_then(|(v, s, e)| read_opt_u32(v, s, e));
        let formatted = msg_id.and_then(|id| format_message_id(publisher, id));
        let name = formatted.or_else(|| {
            read_array_property(*array, EvtPublisherMetadataTaskName, ix, &mut buffer)
                .and_then(|(v, s, e)| read_opt_string(v, s, e))
        });
        let name = name.unwrap_or_else(|| value.to_string());
        tasks.push(RawTask { value, name });
    }
    tasks
}

fn read_publisher_keywords(publisher: EVT_HANDLE) -> Vec<RawKeyword> {
    let Some(array) = publisher_array(publisher, EvtPublisherMetadataKeywords) else {
        return Vec::new();
    };
    let mut count = 0u32;
    // SAFETY: `*array` is a valid object-array handle and `count` lives until the end of the call.
    if unsafe { EvtGetObjectArraySize(array.0, &mut count) }.is_err() {
        return Vec::new();
    }
    let limit = (count as usize).min(MAX_PUBLISHER_ITEMS);
    let mut keywords = Vec::with_capacity(limit);
    let mut buffer = vec![0u64; 64];
    for ix in 0..limit as u32 {
        let Some(mask) = read_array_property(*array, EvtPublisherMetadataKeywordValue, ix, &mut buffer)
            .and_then(|(v, s, e)| read_opt_u64(v, s, e))
        else {
            continue;
        };
        if mask == 0 {
            continue;
        }
        let msg_id = read_array_property(*array, EvtPublisherMetadataKeywordMessageID, ix, &mut buffer)
            .and_then(|(v, s, e)| read_opt_u32(v, s, e));
        let formatted = msg_id.and_then(|id| format_message_id(publisher, id));
        let name = formatted.or_else(|| {
            read_array_property(*array, EvtPublisherMetadataKeywordName, ix, &mut buffer)
                .and_then(|(v, s, e)| read_opt_string(v, s, e))
        });
        let name = name.unwrap_or_else(|| format!("0x{mask:X}"));
        keywords.push(RawKeyword { mask, name });
    }
    keywords
}

fn extended_status() -> Option<String> {
    let text = event_log::text(MAX_CHANNEL_NAME, |buffer, used| {
        // SAFETY: `buffer` lives until the end of the call and its length is passed.
        WIN32_ERROR(unsafe { EvtGetExtendedStatus(Some(buffer), used) }).ok()
    })
    .ok()?;
    let cleaned = clean_inline(&text, MAX_EXTENDED_STATUS);
    (!cleaned.is_empty()).then_some(cleaned)
}

fn is_query_error_code(code: u32) -> bool {
    matches!(code, 13 | 87 | 15000..=15001 | 15008 | 15013..=15021 | 15026)
}

/// Not found (1168), or the results are of before the log was cleared (15011), or have no such position (15012).
/// Any other refusal of a seek does not say that the event is no longer there.
fn is_gone_code(code: u32) -> bool {
    matches!(code, 1168 | 15011 | 15012)
}

/// Every event log channel registered on this PC.
pub fn channel_names() -> Result<Vec<String>, SourceError> {
    // SAFETY: no external pointer; Windows returns a valid enumeration handle on success.
    let list = unsafe { Owned::new(EvtOpenChannelEnum(None, 0).map_err(source_error)?) };
    let mut names = Vec::new();
    loop {
        let next = event_log::text(MAX_CHANNEL_NAME, |buffer, used| {
            // SAFETY: the handle is live, the buffer lives until the end of the call, and its length is passed.
            unsafe { EvtNextChannelPath(*list, Some(buffer), used) }
        });
        match next {
            Ok(name) => names.push(name),
            Err(SourceError::Failed(problem)) if problem.code == ERROR_NO_MORE_ITEMS.0 => return Ok(names),
            Err(error) => return Err(error),
        }
    }
}

/// Type, enabled flag and number of records of one channel.
pub fn channel_info(name: &str) -> Result<LogInfo, SourceError> {
    let channel = HSTRING::from(name);
    // SAFETY: the channel name lives until the end of the call.
    let config = unsafe { Owned::new(EvtOpenChannelConfig(None, &channel, 0).map_err(source_error)?) };
    let kind_val = channel_property(*config, EvtChannelConfigType)?;
    let kind = if kind_val.Type == EvtVarTypeUInt32.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt32` (non-array).
        let raw = unsafe { kind_val.Anonymous.UInt32Val };
        if raw == EvtChannelTypeAdmin.0 as u32 {
            LogKind::Admin
        } else if raw == EvtChannelTypeOperational.0 as u32 {
            LogKind::Operational
        } else if raw == EvtChannelTypeAnalytic.0 as u32 {
            LogKind::Analytic
        } else if raw == EvtChannelTypeDebug.0 as u32 {
            LogKind::Debug
        } else {
            return Err(SourceError::Failed(Problem { code: 0, message: "Unknown log type.".into() }));
        }
    } else {
        return Err(SourceError::Failed(Problem { code: 0, message: "Unexpected log type.".into() }));
    };

    let enabled_val = channel_property(*config, EvtChannelConfigEnabled)?;
    let is_on = if enabled_val.Type == EvtVarTypeBoolean.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeBoolean` (non-array).
        unsafe { enabled_val.Anonymous.BooleanVal.as_bool() }
    } else {
        return Err(SourceError::Failed(Problem { code: 0, message: "Unexpected log state.".into() }));
    };

    // SAFETY: the channel name lives until the end of the call.
    let events = match unsafe { EvtOpenLog(None, &channel, EvtOpenChannelPath.0) } {
        Ok(handle) => {
            // SAFETY: Windows returned this handle, and it is closed once on drop.
            let log = unsafe { Owned::new(handle) };
            let mut value = EVT_VARIANT::default();
            let mut used = 0;
            // SAFETY: `value` lives until the end of the call and its byte size is passed.
            let info = unsafe {
                EvtGetLogInfo(
                    *log,
                    EvtLogNumberOfLogRecords,
                    size_of::<EVT_VARIANT>() as u32,
                    Some(&mut value),
                    &mut used,
                )
            };
            match info {
                Ok(()) if value.Type == EvtVarTypeUInt64.0 as u32 => {
                    // SAFETY: `Type` was checked to be `EvtVarTypeUInt64` (non-array).
                    Loadable::Ready(unsafe { value.Anonymous.UInt64Val })
                }
                Ok(()) => Loadable::Failed(Problem { code: 0, message: "Unexpected event count.".into() }),
                Err(error) => Loadable::from(Err(source_error(error))),
            }
        }
        Err(error) => Loadable::from(Err(source_error(error))),
    };

    Ok(LogInfo { kind, is_on, events })
}

/// The settings of a log, and what Windows says of its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawProperties {
    pub is_classic: bool,
    pub publisher: Option<String>,
    pub path: Option<String>,
    pub max_bytes: u64,
    /// The old events are not overwritten.
    pub keeps: bool,
    /// A full log is put aside, and a new one started.
    pub archives: bool,
    pub file: Result<RawLogFile, SourceError>,
}

/// `None`: Windows has no value for it. The times are file times.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawLogFile {
    pub bytes: Option<u64>,
    pub created: Option<u64>,
    pub written: Option<u64>,
    pub opened: Option<u64>,
    pub events: Option<u64>,
    pub is_full: Option<bool>,
}

pub fn channel_properties(name: &str) -> Result<RawProperties, SourceError> {
    let channel = HSTRING::from(name);
    // SAFETY: the channel name lives until the end of the call.
    let config = unsafe { Owned::new(EvtOpenChannelConfig(None, &channel, 0).map_err(source_error)?) };
    let text = |property| {
        let (values, bytes) = values(|size, buffer, used| {
            // SAFETY: `config` is live, and `buffer` has room for `size` bytes.
            unsafe { EvtGetChannelConfigProperty(*config, property, 0, size, buffer, used) }
        })?;
        let start = values.as_ptr() as usize;
        Ok::<_, SourceError>(read_opt_string(&values[0], start, start + bytes))
    };
    let flag = |property| read_bool(&channel_property(*config, property)?).ok_or_else(unexpected);
    let max_bytes = read_opt_u64(&channel_property(*config, EvtChannelLoggingConfigMaxSize)?, 0, 0);
    Ok(RawProperties {
        is_classic: flag(EvtChannelConfigClassicEventlog)?,
        publisher: text(EvtChannelConfigOwningPublisher)?,
        path: text(EvtChannelLoggingConfigLogFilePath)?,
        max_bytes: max_bytes.ok_or_else(unexpected)?,
        keeps: flag(EvtChannelLoggingConfigRetention)?,
        archives: flag(EvtChannelLoggingConfigAutoBackup)?,
        file: log_file(&channel),
    })
}

fn log_file(channel: &HSTRING) -> Result<RawLogFile, SourceError> {
    // SAFETY: the channel name lives until the end of the call, and the handle is closed once on drop.
    let log = unsafe { Owned::new(EvtOpenLog(None, channel, EvtOpenChannelPath.0).map_err(source_error)?) };
    let info = |property| {
        let mut value = EVT_VARIANT::default();
        let mut used = 0;
        let size = size_of::<EVT_VARIANT>() as u32;
        // SAFETY: `log` is live, `value` lives until the end of the call, and its byte size is passed.
        unsafe { EvtGetLogInfo(*log, property, size, Some(&mut value), &mut used).map_err(source_error)? };
        Ok::<_, SourceError>(value)
    };
    let time = |property| {
        let value = info(property)?;
        if value.Type != EvtVarTypeFileTime.0 as u32 {
            return Ok(None);
        }
        // SAFETY: `Type` was checked to be `EvtVarTypeFileTime` (non-array).
        Ok::<_, SourceError>(Some(unsafe { value.Anonymous.FileTimeVal }))
    };
    let number = |property| Ok::<_, SourceError>(read_opt_u64(&info(property)?, 0, 0));
    Ok(RawLogFile {
        bytes: number(EvtLogFileSize)?,
        created: time(EvtLogCreationTime)?,
        written: time(EvtLogLastWriteTime)?,
        opened: time(EvtLogLastAccessTime)?,
        events: number(EvtLogNumberOfLogRecords)?,
        is_full: read_bool(&info(EvtLogFull)?),
    })
}

fn read_bool(value: &EVT_VARIANT) -> Option<bool> {
    // SAFETY: `Type` is checked to be `EvtVarTypeBoolean` (non-array).
    (value.Type == EvtVarTypeBoolean.0 as u32).then(|| unsafe { value.Anonymous.BooleanVal.as_bool() })
}

fn unexpected() -> SourceError {
    SourceError::Failed(Problem { code: 0, message: "Unexpected answer of Windows.".into() })
}

/// The answer of Windows, with the texts that it points to after it, and how many bytes it is.
fn values(
    mut call: impl FnMut(u32, Option<*mut EVT_VARIANT>, &mut u32) -> windows::core::Result<()>,
) -> Result<(Vec<EVT_VARIANT>, usize), SourceError> {
    let mut buffer = vec![EVT_VARIANT::default(); 64];
    let mut used = 0;
    loop {
        let size = size_of_val(buffer.as_slice());
        match call(size as u32, Some(buffer.as_mut_ptr()), &mut used) {
            Ok(()) => return Ok((buffer, size.min(used as usize))),
            Err(error)
                if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && (used as usize) > size
                    && (used as usize) <= MAX_ARRAY_PROP_BYTES =>
            {
                buffer = vec![EVT_VARIANT::default(); (used as usize).div_ceil(size_of::<EVT_VARIANT>())];
            }
            Err(error) => return Err(source_error(error)),
        }
    }
}

fn channel_property(
    config: EVT_HANDLE,
    property: windows::Win32::System::EventLog::EVT_CHANNEL_CONFIG_PROPERTY_ID,
) -> Result<EVT_VARIANT, SourceError> {
    let mut value = EVT_VARIANT::default();
    let mut used = 0;
    // SAFETY: `config` is live, `value` lives until the end of the call, and its byte size is passed.
    unsafe {
        EvtGetChannelConfigProperty(
            config,
            property,
            0,
            size_of::<EVT_VARIANT>() as u32,
            Some(&mut value),
            &mut used,
        )
        .map_err(source_error)?;
    }
    Ok(value)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum NameKey {
    Task(Definition, Option<u32>),
    Opcode(Definition, Option<u32>, Option<u32>),
    Keywords(Definition, u64),
}

/// Source, event ID and version. Windows looks for the names there first: the same code of the same source can
/// have a name in one event, and none in another.
type Definition = (String, u32, Option<u32>);

enum CachedName {
    Single(Option<String>),
    Many(Vec<String>),
}

/// An open event log result set, with a second result set and publisher cache for formatting sentences.
pub struct Channel {
    name: String,
    flags: u32,
    /// Analytic and debug logs, where Windows refuses `EvtSeek`.
    is_direct: bool,
    results: Owned<EVT_HANDLE>,
    context: Owned<EVT_HANDLE>,
    extra_context: Option<Owned<EVT_HANDLE>>,
    seeker: Option<Owned<EVT_HANDLE>>,
    buffer: Vec<u64>,
    extra_buffer: Vec<u64>,
    publishers: HashMap<String, Result<Owned<EVT_HANDLE>, Problem>>,
    names: HashMap<NameKey, CachedName>,
    pending_error: Option<SourceError>,
}

impl Channel {
    pub fn open(name: &str, kind: LogKind, more: bool, query: Option<&str>) -> Result<Self, SourceError> {
        let direction = if kind.is_direct() { EvtQueryForwardDirection } else { EvtQueryReverseDirection };
        // Never set `EvtQueryTolerateQueryErrors`: refused filters must report an error.
        let flags = EvtQueryChannelPath.0 | direction.0;
        let results = match query {
            None => {
                let path = HSTRING::from(name);
                let all = HSTRING::from("*");
                // SAFETY: both strings live until the end of the call.
                unsafe { Owned::new(EvtQuery(None, &path, &all, flags).map_err(source_error)?) }
            }
            Some(xml) => {
                let query_text = HSTRING::from(xml);
                // SAFETY: null path tells Windows to read target log paths from the `QueryList` XML;
                // `query_text` lives until the end of the call.
                match unsafe { EvtQuery(None, PCWSTR::null(), &query_text, flags) } {
                    // SAFETY: Windows returned a valid query handle, closed once on drop.
                    Ok(handle) => unsafe { Owned::new(handle) },
                    Err(error) => {
                        let detail = extended_status();
                        let mapped = source_error(error);
                        if mapped == SourceError::Denied {
                            return Err(SourceError::Denied);
                        }
                        let is_refusal = detail.is_some()
                            || matches!(&mapped, SourceError::Failed(p) if is_query_error_code(p.code));
                        if is_refusal {
                            let reason = detail.unwrap_or_else(|| Problem::from(mapped).to_string());
                            return Err(SourceError::InvalidQuery(reason.into()));
                        }
                        return Err(mapped);
                    }
                }
            }
        };
        // SAFETY: `None` with `EvtRenderContextSystem` requests all system properties.
        let context = unsafe {
            let context = EvtCreateRenderContext(None, EvtRenderContextSystem.0).map_err(source_error)?;
            Owned::new(context)
        };
        let extra_context = if more {
            // SAFETY: `EXTRA_PATHS` is a static array of null-terminated UTF-16 paths.
            let handle = unsafe {
                EvtCreateRenderContext(Some(&EXTRA_PATHS), EvtRenderContextValues.0).map_err(source_error)?
            };
            // SAFETY: Windows returned this handle, and it is closed once on drop.
            Some(unsafe { Owned::new(handle) })
        } else {
            None
        };
        Ok(Self {
            name: name.into(),
            flags,
            is_direct: kind.is_direct(),
            results,
            context,
            extra_context,
            seeker: None,
            buffer: vec![0u64; 1024],
            extra_buffer: if more { vec![0u64; 256] } else { Vec::new() },
            publishers: HashMap::new(),
            names: HashMap::new(),
            pending_error: None,
        })
    }

    pub fn next(&mut self, count: usize) -> Result<RawBlock, SourceError> {
        if let Some(error) = self.pending_error.take() {
            return Err(error);
        }
        let mut lines = Vec::with_capacity(count.min(2048));
        let mut unreadable = 0;
        let mut is_end = false;

        while lines.len() + unreadable < count {
            let remaining = count - (lines.len() + unreadable);
            let wanted = remaining.min(TOGETHER);
            let mut handles = [0isize; TOGETHER];
            let mut returned = 0;
            // SAFETY: `self.results` is live and the slice length is passed with it.
            let next = unsafe { EvtNext(*self.results, &mut handles[..wanted], PATIENCE, 0, &mut returned) };
            // SAFETY: Windows returned `returned` valid event handles; each is wrapped so it is closed once.
            let events: Vec<Event> = handles[..(returned as usize).min(wanted)]
                .iter()
                .map(|handle| Event { event: unsafe { Owned::new(EVT_HANDLE(*handle)) } })
                .collect();
            match next {
                Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => {
                    is_end = true;
                    break;
                }
                Err(error) => {
                    let error = source_error(error);
                    if lines.is_empty() && unreadable == 0 {
                        return Err(error);
                    }
                    self.pending_error = Some(error);
                    break;
                }
                Ok(()) if events.is_empty() => {
                    is_end = true;
                    break;
                }
                Ok(()) => {}
            }
            let want_more = self.extra_context.is_some();
            for event in &events {
                match render_system(*self.context, event, &mut self.buffer, want_more) {
                    Some(mut line) => {
                        if let (Some(extra_ctx), Some(more)) =
                            (self.extra_context.as_ref().map(|h| **h), line.more.as_deref_mut())
                        {
                            render_extra(extra_ctx, event, &mut self.extra_buffer, more);
                            let definition = (line.source.clone(), line.id, more.version);
                            more.task_name = self.cached_task_name(event, &definition, more.task);
                            more.opcode_name =
                                self.cached_opcode_name(event, &definition, more.task, more.opcode);
                            more.keyword_names = self.cached_keyword_names(event, &definition, line.keywords);
                        }
                        lines.push(line);
                    }
                    None => unreadable += 1,
                }
            }
        }
        Ok(RawBlock { lines, unreadable, is_end })
    }

    /// Formats sentences for the given event record numbers, in the order asked. Never fails as a whole for one
    /// event.
    pub fn sentences(&mut self, numbers: &[u64]) -> Result<Vec<(u64, RawSentence)>, SourceError> {
        self.visit_records(numbers, |this, found| match found {
            Some((event, source)) => this.format_sentence(event, source),
            None => RawSentence::Gone,
        })
    }

    /// Reads complete XML, sentence and formatted field names for the given record numbers, in the order asked.
    /// Never fails as a whole for one event.
    pub fn events(&mut self, numbers: &[u64]) -> Result<Vec<(u64, RawEventRead)>, SourceError> {
        self.visit_records(numbers, |this, found| match found {
            Some((event, source)) => this.read_raw_event(event, source),
            None => RawEventRead::Gone,
        })
    }

    /// Asks for the requested record numbers with queries, in place of seeking to them, which analytic and debug logs
    /// do not allow.
    fn visit_by_query<T>(
        &mut self,
        numbers: &[u64],
        mut read: impl FnMut(&mut Self, Option<(&Event, &str)>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        let wanted: HashSet<u64> = numbers.iter().copied().collect();
        let mut found = HashMap::with_capacity(wanted.len());
        let path = HSTRING::from(self.name.as_str());
        for query in record_queries(numbers) {
            let query = HSTRING::from(query);
            // SAFETY: both strings live until the end of the call.
            let results = unsafe { EvtQuery(None, &path, &query, self.flags).map_err(source_error)? };
            // SAFETY: Windows returned this handle, and it is closed once on drop.
            let results = unsafe { Owned::new(results) };
            loop {
                let mut handles = [0isize; TOGETHER];
                let mut returned = 0;
                // SAFETY: `results` is live and the slice length is passed with it.
                let next = unsafe { EvtNext(*results, &mut handles, PATIENCE, 0, &mut returned) };
                // SAFETY: Windows returned `returned` valid event handles; each is closed once.
                let events: Vec<Event> = handles[..(returned as usize).min(TOGETHER)]
                    .iter()
                    .map(|handle| Event { event: unsafe { Owned::new(EVT_HANDLE(*handle)) } })
                    .collect();
                match next {
                    Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => break,
                    Err(error) => return Err(source_error(error)),
                    Ok(()) if events.is_empty() => break,
                    Ok(()) => {}
                }
                for event in &events {
                    let Some(line) = render_system(*self.context, event, &mut self.buffer, false) else {
                        continue;
                    };
                    if wanted.contains(&line.number) && !found.contains_key(&line.number) {
                        let value = read(self, Some((event, &line.source)));
                        found.insert(line.number, value);
                    }
                }
            }
        }
        Ok(numbers
            .iter()
            .map(|number| (*number, found.remove(number).unwrap_or_else(|| read(self, None))))
            .collect())
    }

    /// Seeks to each requested record number by bookmark and calls `read` with the event and its source name, or
    /// `None` if the event is gone.
    fn visit_records<T>(
        &mut self,
        numbers: &[u64],
        mut read: impl FnMut(&mut Self, Option<(&Event, &str)>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        if numbers.is_empty() {
            return Ok(Vec::new());
        }
        if self.is_direct {
            return self.visit_by_query(numbers, read);
        }
        if self.seeker.is_none() {
            let path = HSTRING::from(self.name.as_str());
            let query = HSTRING::from("*");
            // SAFETY: both strings live until the end of the call.
            let handle = unsafe { EvtQuery(None, &path, &query, self.flags).map_err(source_error)? };
            // SAFETY: Windows returned this handle, and it is closed once on drop.
            self.seeker = Some(unsafe { Owned::new(handle) });
        }
        let Some(seeker) = self.seeker.as_ref().map(|handle| **handle) else {
            return Ok(Vec::new());
        };

        let mut results = Vec::with_capacity(numbers.len());
        let mut queued: VecDeque<(Event, u64, String)> = VecDeque::new();

        for (ix, &wanted) in numbers.iter().enumerate() {
            if queued.iter().any(|(_, number, _)| *number == wanted) {
                while queued.front().is_some_and(|(_, number, _)| *number != wanted) {
                    queued.pop_front();
                }
            } else {
                queued.clear();
                let xml = bookmark_xml(&self.name, wanted);
                let xml = HSTRING::from(xml.as_str());
                // SAFETY: `xml` lives until the end of the call.
                let bookmark = match unsafe { EvtCreateBookmark(&xml) } {
                    // SAFETY: Windows returned this handle, and it is closed once on drop.
                    Ok(handle) => unsafe { Owned::new(handle) },
                    Err(_) => {
                        results.push((wanted, read(self, None)));
                        continue;
                    }
                };
                let flags = EvtSeekRelativeToBookmark.0 | EvtSeekStrict.0;
                // SAFETY: `seeker` and `bookmark` are live handles.
                if let Err(error) = unsafe { EvtSeek(seeker, 0, Some(*bookmark), None, flags) } {
                    let error = source_error(error);
                    if !matches!(&error, SourceError::Failed(problem) if is_gone_code(problem.code)) {
                        return Err(error);
                    }
                    results.push((wanted, read(self, None)));
                    continue;
                }
                let batch = (numbers.len() - ix).min(TOGETHER);
                let mut handles = [0isize; TOGETHER];
                let mut returned = 0;
                // SAFETY: `seeker` is live and the slice length is passed with it.
                let next = unsafe { EvtNext(seeker, &mut handles[..batch], PATIENCE, 0, &mut returned) };
                // SAFETY: Windows returned `returned` valid event handles; each is closed once.
                let events: Vec<Event> = handles[..(returned as usize).min(batch)]
                    .iter()
                    .map(|handle| Event { event: unsafe { Owned::new(EVT_HANDLE(*handle)) } })
                    .collect();
                if next.is_err() && events.is_empty() {
                    results.push((wanted, read(self, None)));
                    continue;
                }
                for event in events {
                    if let Some(line) = render_system(*self.context, &event, &mut self.buffer, false) {
                        queued.push_back((event, line.number, line.source));
                    }
                }
            }

            if let Some((event, _, source)) = queued.pop_front().filter(|(_, number, _)| *number == wanted) {
                let value = read(self, Some((&event, &source)));
                results.push((wanted, value));
            } else {
                results.push((wanted, read(self, None)));
            }
        }
        Ok(results)
    }

    fn with_publisher<R>(
        &mut self,
        source: &str,
        use_handle: impl FnOnce(Result<EVT_HANDLE, &Problem>) -> R,
    ) -> R {
        if source.is_empty() {
            let problem = Problem { code: 0, message: "No source.".into() };
            return use_handle(Err(&problem));
        }
        if !self.publishers.contains_key(source) {
            let opened = open_publisher(source);
            if self.publishers.len() < MAX_PUBLISHERS {
                self.publishers.insert(source.to_owned(), opened);
            } else {
                return match &opened {
                    Ok(publisher) => use_handle(Ok(**publisher)),
                    Err(problem) => use_handle(Err(problem)),
                };
            }
        }
        match self.publishers.get(source) {
            Some(Ok(publisher)) => use_handle(Ok(**publisher)),
            Some(Err(problem)) => use_handle(Err(problem)),
            None => {
                let problem = Problem { code: 0, message: "No source.".into() };
                use_handle(Err(&problem))
            }
        }
    }

    fn cached_task_name(
        &mut self,
        event: &Event,
        definition: &Definition,
        task: Option<u32>,
    ) -> Option<String> {
        let key = NameKey::Task(definition.clone(), task);
        if let Some(CachedName::Single(name)) = self.names.get(&key) {
            return name.clone();
        }
        let name = self.with_publisher(&definition.0, |publisher| match publisher {
            Ok(publisher) => format_name(publisher, event, EvtFormatMessageTask),
            Err(_) => None,
        });
        if self.names.len() < MAX_NAMES {
            self.names.insert(key, CachedName::Single(name.clone()));
        }
        name
    }

    fn cached_opcode_name(
        &mut self,
        event: &Event,
        definition: &Definition,
        task: Option<u32>,
        opcode: Option<u32>,
    ) -> Option<String> {
        let key = NameKey::Opcode(definition.clone(), task, opcode);
        if let Some(CachedName::Single(name)) = self.names.get(&key) {
            return name.clone();
        }
        let name = self.with_publisher(&definition.0, |publisher| match publisher {
            Ok(publisher) => format_name(publisher, event, EvtFormatMessageOpcode),
            Err(_) => None,
        });
        if self.names.len() < MAX_NAMES {
            self.names.insert(key, CachedName::Single(name.clone()));
        }
        name
    }

    fn cached_keyword_names(&mut self, event: &Event, definition: &Definition, keywords: u64) -> Vec<String> {
        let key = NameKey::Keywords(definition.clone(), keywords);
        if let Some(CachedName::Many(names)) = self.names.get(&key) {
            return names.clone();
        }
        let names = self.with_publisher(&definition.0, |publisher| match publisher {
            Ok(publisher) => format_keywords(publisher, event),
            Err(_) => Vec::new(),
        });
        if self.names.len() < MAX_NAMES {
            self.names.insert(key, CachedName::Many(names.clone()));
        }
        names
    }

    fn format_sentence(&mut self, event: &Event, source: &str) -> RawSentence {
        self.with_publisher(source, |publisher| match publisher {
            Ok(publisher) => format_with(publisher, event),
            Err(problem) => RawSentence::Missing(problem.clone()),
        })
    }

    fn read_raw_event(&mut self, event: &Event, source: &str) -> RawEventRead {
        let xml = match event.xml() {
            Ok(xml) => xml,
            Err(error) => return RawEventRead::Failed(error.into()),
        };
        self.with_publisher(source, |publisher| {
            let (sentence, level_name, task_name, opcode_name, keyword_names) = match publisher {
                Ok(publisher) => (
                    format_with(publisher, event),
                    format_name(publisher, event, EvtFormatMessageLevel),
                    format_name(publisher, event, EvtFormatMessageTask),
                    format_name(publisher, event, EvtFormatMessageOpcode),
                    format_keywords(publisher, event),
                ),
                Err(problem) => (RawSentence::Missing(problem.clone()), None, None, None, Vec::new()),
            };
            RawEventRead::Ready(Box::new(RawEvent {
                xml,
                sentence,
                level_name,
                task_name,
                opcode_name,
                keyword_names,
            }))
        })
    }
}

fn open_publisher(source: &str) -> Result<Owned<EVT_HANDLE>, Problem> {
    let name = HSTRING::from(source);
    // SAFETY: `name` lives until the end of the call. Null path uses the registered publisher metadata.
    let handle = unsafe { EvtOpenPublisherMetadata(None, &name, PCWSTR::null(), 0, 0) }
        .map_err(|error| Problem::from(source_error(error)))?;
    // SAFETY: Windows returned this handle, and it is closed once on drop.
    Ok(unsafe { Owned::new(handle) })
}

fn format_with(publisher: EVT_HANDLE, event: &Event) -> RawSentence {
    // Allow up to `LONGEST_XML` so a sentence longer than `LONGEST_SENTENCE` is cut rather than an error.
    let formatted = event_log::text(LONGEST_XML, |buffer, used| {
        // SAFETY: handles and buffer live until the end of the call, and the buffer length is passed.
        unsafe {
            EvtFormatMessage(
                Some(publisher),
                Some(*event.event),
                0,
                None,
                EvtFormatMessageEvent.0,
                Some(buffer),
                used,
            )
        }
    });
    match formatted {
        // Keep one extra character past `LONGEST_SENTENCE` so callers know when a long sentence was cut.
        Ok(text) => RawSentence::Text(cut_chars(text, LONGEST_SENTENCE + 1)),
        Err(error) => RawSentence::Missing(error.into()),
    }
}

fn format_name(publisher: EVT_HANDLE, event: &Event, what: EVT_FORMAT_MESSAGE_FLAGS) -> Option<String> {
    let text = event_log::text(MAX_CHANNEL_NAME, |buffer, used| {
        // SAFETY: handles and buffer live until the end of the call, and the buffer length is passed.
        unsafe { EvtFormatMessage(Some(publisher), Some(*event.event), 0, None, what.0, Some(buffer), used) }
    })
    .ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn format_keywords(publisher: EVT_HANDLE, event: &Event) -> Vec<String> {
    let Ok(units) = event_log::units(MAX_CHANNEL_NAME, |buffer, used| {
        // SAFETY: handles and buffer live until the end of the call, and the buffer length is passed.
        unsafe {
            EvtFormatMessage(
                Some(publisher),
                Some(*event.event),
                0,
                None,
                EvtFormatMessageKeyword.0,
                Some(buffer),
                used,
            )
        }
    }) else {
        return Vec::new();
    };
    split_multi_utf16(&units)
}

/// Splits a double-zero-terminated UTF-16 sequence returned by `EvtFormatMessageKeyword` into individual names.
fn split_multi_utf16(units: &[u16]) -> Vec<String> {
    let mut names = Vec::new();
    for part in units.split(|&unit| unit == 0) {
        if part.is_empty() {
            break;
        }
        let text = String::from_utf16_lossy(part);
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            names.push(trimmed.to_owned());
        }
    }
    names
}

fn cut_chars(text: String, longest: usize) -> String {
    match text.char_indices().nth(longest) {
        Some((byte_ix, _)) => text[..byte_ix].to_owned(),
        None => text,
    }
}

/// Renders `context` values of `event` into `buffer`, growing it up to 1 MB if needed.
fn render_values<'a>(
    context: EVT_HANDLE,
    event: &Event,
    buffer: &'a mut Vec<u64>,
) -> Option<(&'a [EVT_VARIANT], usize, usize)> {
    const { assert!(align_of::<EVT_VARIANT>() <= align_of::<u64>()) };
    let mut used = 0u32;
    let mut properties = 0u32;

    for attempt in 0..2 {
        let size = (buffer.len() * size_of::<u64>()) as u32;
        // SAFETY: handles and `buffer` live until the end of the call; `size` is `buffer`'s byte length.
        let rendered = unsafe {
            EvtRender(
                Some(context),
                *event.event,
                EvtRenderEventValues.0,
                size,
                Some(buffer.as_mut_ptr().cast()),
                &mut used,
                &mut properties,
            )
        };
        match rendered {
            Ok(()) => break,
            Err(error)
                if attempt == 0
                    && error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && (used as usize) <= MAX_VALUES_BYTES =>
            {
                let words = (used as usize).div_ceil(size_of::<u64>());
                buffer.resize(words, 0);
            }
            Err(_) => return None,
        }
    }

    let bytes = (used as usize).min(buffer.len() * size_of::<u64>());
    let max_variants = bytes / size_of::<EVT_VARIANT>();
    let count = (properties as usize).min(max_variants);
    let buf_start = buffer.as_ptr() as usize;
    let buf_end = buf_start + bytes;

    // SAFETY: `buffer` is `u64`-aligned (>= `EVT_VARIANT`) and holds at least `count` items within `bytes`.
    let values = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<EVT_VARIANT>(), count) };
    Some((values, buf_start, buf_end))
}

/// Renders the system properties of `event` into `buffer`. Extra properties are read only when `want_more` is
/// true.
pub(crate) fn render_system(
    context: EVT_HANDLE,
    event: &Event,
    buffer: &mut Vec<u64>,
    want_more: bool,
) -> Option<RawLine> {
    let (values, buf_start, buf_end) = render_values(context, event, buffer)?;
    let get = |id: EVT_SYSTEM_PROPERTY_ID| values.get(id.0 as usize);

    let source = read_string(get(EvtSystemProviderName)?, buf_start, buf_end)?;
    let id = read_event_id(get(EvtSystemEventID)?)?;
    let level = read_level(get(EvtSystemLevel)?)?;
    let keywords = read_keywords(get(EvtSystemKeywords)?)?;
    let number = read_u64(get(EvtSystemEventRecordId)?)?;
    let file_time = read_file_time(get(EvtSystemTimeCreated)?)?;

    let more = want_more.then(|| {
        Box::new(RawMore {
            version: get(EvtSystemVersion).and_then(|v| read_opt_u32(v, buf_start, buf_end)),
            task: get(EvtSystemTask).and_then(|v| read_opt_u32(v, buf_start, buf_end)),
            opcode: get(EvtSystemOpcode).and_then(|v| read_opt_u32(v, buf_start, buf_end)),
            channel: get(EvtSystemChannel).and_then(|v| read_opt_string(v, buf_start, buf_end)),
            computer: get(EvtSystemComputer).and_then(|v| read_opt_string(v, buf_start, buf_end)),
            user_sid: get(EvtSystemUserID).and_then(|v| read_opt_sid(v, buf_start, buf_end)),
            process_id: get(EvtSystemProcessID).and_then(|v| read_opt_u32(v, buf_start, buf_end)),
            thread_id: get(EvtSystemThreadID).and_then(|v| read_opt_u32(v, buf_start, buf_end)),
            activity_id: get(EvtSystemActivityID).and_then(|v| read_opt_guid(v, buf_start, buf_end)),
            related_activity_id: get(EvtSystemRelatedActivityID)
                .and_then(|v| read_opt_guid(v, buf_start, buf_end)),
            ..RawMore::default()
        })
    });

    Some(RawLine { number, file_time, level, keywords, source, id, more })
}

/// Renders the extra `EvtRenderContextValues` attributes into `more`.
fn render_extra(context: EVT_HANDLE, event: &Event, buffer: &mut Vec<u64>, more: &mut RawMore) {
    let Some((values, buf_start, buf_end)) = render_values(context, event, buffer) else {
        return;
    };
    more.processor_id = values.first().and_then(|v| read_opt_u32(v, buf_start, buf_end));
    more.session_id = values.get(1).and_then(|v| read_opt_u32(v, buf_start, buf_end));
    more.kernel_time = values.get(2).and_then(|v| read_opt_u64(v, buf_start, buf_end));
    more.user_time = values.get(3).and_then(|v| read_opt_u64(v, buf_start, buf_end));
    more.processor_time = values.get(4).and_then(|v| read_opt_u64(v, buf_start, buf_end));
    more.event_source_name = values.get(5).and_then(|v| read_opt_string(v, buf_start, buf_end));
}

fn read_opt_string(variant: &EVT_VARIANT, buf_start: usize, buf_end: usize) -> Option<String> {
    if variant.Type == EvtVarTypeNull.0 as u32 {
        return None;
    }
    read_string(variant, buf_start, buf_end).filter(|s| !s.is_empty())
}

fn read_opt_u32(variant: &EVT_VARIANT, buf_start: usize, buf_end: usize) -> Option<u32> {
    if variant.Type == EvtVarTypeNull.0 as u32 {
        None
    } else if variant.Type == EvtVarTypeByte.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeByte` (non-array).
        Some(u32::from(unsafe { variant.Anonymous.ByteVal }))
    } else if variant.Type == EvtVarTypeUInt16.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt16` (non-array).
        Some(u32::from(unsafe { variant.Anonymous.UInt16Val }))
    } else if variant.Type == EvtVarTypeUInt32.0 as u32 || variant.Type == EvtVarTypeHexInt32.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt32` or `EvtVarTypeHexInt32` (non-array).
        Some(unsafe { variant.Anonymous.UInt32Val })
    } else if variant.Type == EvtVarTypeInt32.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeInt32` (non-array).
        u32::try_from(unsafe { variant.Anonymous.Int32Val }).ok()
    } else if variant.Type == EvtVarTypeUInt64.0 as u32 || variant.Type == EvtVarTypeHexInt64.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt64` or `EvtVarTypeHexInt64` (non-array).
        u32::try_from(unsafe { variant.Anonymous.UInt64Val }).ok()
    } else if variant.Type == EvtVarTypeString.0 as u32 {
        let text = read_string(variant, buf_start, buf_end)?;
        parse_u32_str(&text)
    } else {
        None
    }
}

fn read_opt_u64(variant: &EVT_VARIANT, buf_start: usize, buf_end: usize) -> Option<u64> {
    if variant.Type == EvtVarTypeNull.0 as u32 {
        None
    } else if variant.Type == EvtVarTypeByte.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeByte` (non-array).
        Some(u64::from(unsafe { variant.Anonymous.ByteVal }))
    } else if variant.Type == EvtVarTypeUInt16.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt16` (non-array).
        Some(u64::from(unsafe { variant.Anonymous.UInt16Val }))
    } else if variant.Type == EvtVarTypeUInt32.0 as u32 || variant.Type == EvtVarTypeHexInt32.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt32` or `EvtVarTypeHexInt32` (non-array).
        Some(u64::from(unsafe { variant.Anonymous.UInt32Val }))
    } else if variant.Type == EvtVarTypeUInt64.0 as u32 || variant.Type == EvtVarTypeHexInt64.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt64` or `EvtVarTypeHexInt64` (non-array).
        Some(unsafe { variant.Anonymous.UInt64Val })
    } else if variant.Type == EvtVarTypeInt32.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeInt32` (non-array).
        u64::try_from(unsafe { variant.Anonymous.Int32Val }).ok()
    } else if variant.Type == EvtVarTypeInt64.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeInt64` (non-array).
        u64::try_from(unsafe { variant.Anonymous.Int64Val }).ok()
    } else if variant.Type == EvtVarTypeString.0 as u32 {
        let text = read_string(variant, buf_start, buf_end)?;
        parse_u64_str(&text)
    } else {
        None
    }
}

fn parse_u32_str(raw: &str) -> Option<u32> {
    let raw = raw.trim();
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        raw.parse().ok()
    }
}

fn parse_u64_str(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        raw.parse().ok()
    }
}

fn read_opt_sid(variant: &EVT_VARIANT, buf_start: usize, buf_end: usize) -> Option<String> {
    if variant.Type != EvtVarTypeSid.0 as u32 {
        return None;
    }
    // SAFETY: `Type` was checked to be `EvtVarTypeSid` (non-array).
    let sid = unsafe { variant.Anonymous.SidVal };
    if sid.0.is_null() {
        return None;
    }
    let addr = sid.0 as usize;
    // A SID header is at least 8 bytes and lies inside the render buffer.
    if addr < buf_start || addr.checked_add(8).is_none_or(|end| end > buf_end) {
        return None;
    }
    // SAFETY: `sid` was written by Windows inside `[buf_start, buf_end)` for this event.
    unsafe { account::identifier(sid) }.ok()
}

fn read_opt_guid(variant: &EVT_VARIANT, buf_start: usize, buf_end: usize) -> Option<u128> {
    if variant.Type != EvtVarTypeGuid.0 as u32 {
        return None;
    }
    // SAFETY: `Type` was checked to be `EvtVarTypeGuid` (non-array).
    let ptr = unsafe { variant.Anonymous.GuidVal };
    if ptr.is_null() {
        return None;
    }
    let addr = ptr as usize;
    if addr < buf_start || addr.checked_add(size_of::<GUID>()).is_none_or(|end| end > buf_end) {
        return None;
    }
    // SAFETY: `ptr` is non-null and points to `size_of::<GUID>()` bytes inside `[buf_start, buf_end)`.
    let guid = unsafe { ptr.read_unaligned() };
    Some(
        (u128::from(guid.data1) << 96)
            | (u128::from(guid.data2) << 80)
            | (u128::from(guid.data3) << 64)
            | u128::from(u64::from_be_bytes(guid.data4)),
    )
}

fn read_string(variant: &EVT_VARIANT, buf_start: usize, buf_end: usize) -> Option<String> {
    if variant.Type == EvtVarTypeNull.0 as u32 {
        return Some(String::new());
    }
    if variant.Type != EvtVarTypeString.0 as u32 {
        return None;
    }
    // SAFETY: `Type` was checked to be `EvtVarTypeString` (non-array).
    let ptr = unsafe { variant.Anonymous.StringVal }.0;
    if ptr.is_null() {
        return Some(String::new());
    }
    let addr = ptr as usize;
    if addr < buf_start || addr >= buf_end || !addr.is_multiple_of(align_of::<u16>()) {
        return None;
    }
    let max_units = (buf_end - addr) / size_of::<u16>();
    // SAFETY: `ptr` is aligned and `max_units` UTF-16 units lie strictly inside `[buf_start, buf_end)`.
    let units = unsafe { std::slice::from_raw_parts(ptr, max_units) };
    let end = units.iter().position(|&unit| unit == 0)?;
    Some(String::from_utf16_lossy(&units[..end]))
}

fn read_event_id(variant: &EVT_VARIANT) -> Option<u32> {
    if variant.Type == EvtVarTypeUInt16.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt16`.
        Some(u32::from(unsafe { variant.Anonymous.UInt16Val }))
    } else if variant.Type == EvtVarTypeUInt32.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt32`.
        Some(unsafe { variant.Anonymous.UInt32Val })
    } else {
        None
    }
}

fn read_level(variant: &EVT_VARIANT) -> Option<u8> {
    if variant.Type == EvtVarTypeNull.0 as u32 {
        Some(0)
    } else if variant.Type == EvtVarTypeByte.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeByte`.
        Some(unsafe { variant.Anonymous.ByteVal })
    } else {
        None
    }
}

fn read_keywords(variant: &EVT_VARIANT) -> Option<u64> {
    if variant.Type == EvtVarTypeNull.0 as u32 {
        Some(0)
    } else if variant.Type == EvtVarTypeUInt64.0 as u32 || variant.Type == EvtVarTypeHexInt64.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt64` or `EvtVarTypeHexInt64`.
        Some(unsafe { variant.Anonymous.UInt64Val })
    } else if variant.Type == EvtVarTypeInt64.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeInt64`.
        Some(unsafe { variant.Anonymous.Int64Val } as u64)
    } else {
        None
    }
}

fn read_u64(variant: &EVT_VARIANT) -> Option<u64> {
    if variant.Type == EvtVarTypeUInt64.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt64`.
        Some(unsafe { variant.Anonymous.UInt64Val })
    } else {
        None
    }
}

fn read_file_time(variant: &EVT_VARIANT) -> Option<u64> {
    if variant.Type == EvtVarTypeFileTime.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeFileTime`.
        Some(unsafe { variant.Anonymous.FileTimeVal })
    } else {
        None
    }
}

fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\'' => out.push_str("&apos;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

/// The queries that find these record numbers. Close numbers go together: the lines on screen are one after another,
/// but not when they are sorted by something else.
fn record_queries(numbers: &[u64]) -> Vec<String> {
    /// How many numbers that were not asked may be between two that were.
    const GAP: u64 = 16;
    /// Windows refuses a query with too many conditions.
    const RUNS: usize = 8;
    // Windows refuses a query with a larger number, and no event has one.
    let mut sorted: Vec<u64> = numbers.iter().copied().filter(|number| *number <= i64::MAX as u64).collect();
    sorted.sort_unstable();
    let mut runs: Vec<(u64, u64)> = Vec::new();
    for number in sorted {
        match runs.last_mut() {
            Some((_, last)) if number - *last <= GAP => *last = number,
            _ => runs.push((number, number)),
        }
    }
    runs.chunks(RUNS)
        .map(|runs| {
            let runs: Vec<String> = runs
                .iter()
                .map(|(first, last)| format!("(EventRecordID>={first} and EventRecordID<={last})"))
                .collect();
            format!("*[System[{}]]", runs.join(" or "))
        })
        .collect()
}

fn bookmark_xml(channel: &str, record: u64) -> String {
    let escaped = escape_xml(channel);
    format!(
        "<BookmarkList><Bookmark Channel='{escaped}' RecordId='{record}' IsCurrent='true'/></BookmarkList>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmark_escapes_channel_name() {
        let xml = bookmark_xml("A&B'C<D>\"E", 42);
        let expected = "<BookmarkList><Bookmark Channel='A&amp;B&apos;C&lt;D&gt;&quot;E' \
            RecordId='42' IsCurrent='true'/></BookmarkList>";
        assert_eq!(xml, expected);
    }

    #[test]
    fn close_record_numbers_are_asked_together() {
        assert_eq!(
            record_queries(&[7, 5, 6, 6, 100]),
            [
                "*[System[(EventRecordID>=5 and EventRecordID<=7) or (EventRecordID>=100 and EventRecordID<=100)]]"
            ]
        );
        let far: Vec<u64> = (0..20).map(|ix| ix * 1_000).collect();
        assert_eq!(record_queries(&far).len(), 3);
        assert!(record_queries(&[u64::MAX]).is_empty());
    }

    /// The way of the analytic logs, on a log that every PC has.
    #[test]
    fn events_found_by_query_are_those_found_by_seeking() {
        let mut channel = Channel::open("System", LogKind::Admin, false, None).unwrap();
        let mut numbers: Vec<u64> =
            channel.next(60).unwrap().lines.iter().step_by(7).map(|line| line.number).collect();
        numbers.push(u64::MAX);
        let sought = channel.events(&numbers).unwrap();
        let sentences = channel.sentences(&numbers).unwrap();
        channel.is_direct = true;
        assert_eq!(channel.events(&numbers).unwrap(), sought);
        assert_eq!(channel.sentences(&numbers).unwrap(), sentences);
    }

    #[test]
    fn a_refused_seek_is_not_a_missing_event() {
        assert!(is_gone_code(1168));
        assert!(!is_gone_code(50), "not supported");
    }

    #[test]
    fn long_sentences_are_cut_on_char_boundary() {
        assert_eq!(cut_chars("abc".into(), 5), "abc");
        assert_eq!(cut_chars("àèìòù".into(), 3), "àèì");
    }

    #[test]
    fn reads_channels_system_lines_and_sentences() {
        let names = channel_names().unwrap();
        assert!(names.iter().any(|name| name == "System"));
        let info = channel_info("System").unwrap();
        assert_eq!(info.kind, LogKind::Admin);
        assert!(info.is_on);
        assert!(matches!(info.events, Loadable::Ready(count) if count > 0));

        let mut channel = Channel::open("System", LogKind::Admin, false, None).unwrap();
        let block = channel.next(10).unwrap();
        assert!(!block.lines.is_empty());
        assert!(block.lines.iter().all(|line| line.more.is_none()));
        assert!(block.lines.is_sorted_by_key(|line| std::cmp::Reverse(line.number)));

        let numbers: Vec<u64> = block.lines.iter().take(3).map(|line| line.number).collect();
        let mut asked = numbers.clone();
        asked.push(u64::MAX);
        let sentences = channel.sentences(&asked).unwrap();
        assert_eq!(sentences.len(), asked.len());
        assert_eq!(sentences.last(), Some(&(u64::MAX, RawSentence::Gone)));

        let events = channel.events(&asked).unwrap();
        assert_eq!(events.len(), asked.len());
        assert_eq!(events.last(), Some(&(u64::MAX, RawEventRead::Gone)));
        for (line, (number, read)) in block.lines.iter().take(3).zip(&events) {
            assert_eq!(*number, line.number);
            let RawEventRead::Ready(raw) = read else { panic!("expected Ready, got {read:?}") };
            assert!(raw.xml.contains(&format!(">{}</EventID>", line.id)), "{}", raw.xml);
        }
    }

    #[test]
    fn multi_zero_keywords_are_all_split() {
        let mut units: Vec<u16> = "Classic".encode_utf16().collect();
        units.push(0);
        units.extend("Audit Success".encode_utf16());
        units.push(0);
        units.push(0);
        units.extend("Ignored".encode_utf16());
        assert_eq!(split_multi_utf16(&units), ["Classic", "Audit Success"]);

        assert!(split_multi_utf16(&[]).is_empty());
        assert!(split_multi_utf16(&[0, 0]).is_empty());
        let single: Vec<u16> = "Only".encode_utf16().chain([0]).collect();
        assert_eq!(split_multi_utf16(&single), ["Only"]);
    }
}
