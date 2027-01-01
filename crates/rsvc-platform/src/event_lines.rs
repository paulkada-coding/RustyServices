//! Reads the list of Windows event logs, their settings, blocks of event lines (without XML) and sentences by
//! bookmark; and the same of saved logs, and of several logs together. It only reads: no function here writes, clears, enables or
//! exports a log.

use crate::{
    account,
    error::{problem, source_error},
    event_log::{self, Event, LONGEST_SENTENCE, LONGEST_XML, PATIENCE},
};
use rsvc_core::{
    event_filter::{MAX_PUBLISHER_ITEMS, MAX_PUBLISHERS as MAX_SOURCE_LIST},
    log_event::clean_inline,
    logs::{LogInfo, LogKind, LogName, Place},
    model::Loadable,
    source::{Problem, SourceError},
};
use std::collections::{BTreeMap, HashMap, VecDeque};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, ERROR_NOT_SUPPORTED,
            WIN32_ERROR,
        },
        System::EventLog::{
            EVT_CHANNEL_CONFIG_PROPERTY_ID, EVT_FORMAT_MESSAGE_FLAGS, EVT_HANDLE,
            EVT_PUBLISHER_METADATA_PROPERTY_ID, EVT_QUERY_PROPERTY_ID, EVT_SYSTEM_PROPERTY_ID, EVT_VARIANT,
            EVT_VARIANT_TYPE_ARRAY, EvtChannelConfigClassicEventlog, EvtChannelConfigEnabled,
            EvtChannelConfigOwningPublisher, EvtChannelConfigType, EvtChannelLoggingConfigAutoBackup,
            EvtChannelLoggingConfigLogFilePath, EvtChannelLoggingConfigMaxSize,
            EvtChannelLoggingConfigRetention, EvtChannelTypeAdmin, EvtChannelTypeAnalytic,
            EvtChannelTypeDebug, EvtChannelTypeOperational, EvtCreateBookmark, EvtCreateRenderContext,
            EvtEventPath, EvtFormatMessage, EvtFormatMessageEvent, EvtFormatMessageId,
            EvtFormatMessageKeyword, EvtFormatMessageLevel, EvtFormatMessageOpcode, EvtFormatMessageTask,
            EvtGetChannelConfigProperty, EvtGetEventInfo, EvtGetExtendedStatus, EvtGetLogInfo,
            EvtGetObjectArrayProperty, EvtGetObjectArraySize, EvtGetPublisherMetadataProperty,
            EvtGetQueryInfo, EvtLogCreationTime, EvtLogFileSize, EvtLogFull, EvtLogLastAccessTime,
            EvtLogLastWriteTime, EvtLogNumberOfLogRecords, EvtNext, EvtNextChannelPath, EvtNextPublisherId,
            EvtOpenChannelConfig, EvtOpenChannelEnum, EvtOpenChannelPath, EvtOpenFilePath, EvtOpenLog,
            EvtOpenPublisherEnum, EvtOpenPublisherMetadata, EvtPublisherMetadataKeywordMessageID,
            EvtPublisherMetadataKeywordName, EvtPublisherMetadataKeywordValue, EvtPublisherMetadataKeywords,
            EvtPublisherMetadataTaskMessageID, EvtPublisherMetadataTaskName, EvtPublisherMetadataTaskValue,
            EvtPublisherMetadataTasks, EvtQuery, EvtQueryChannelPath, EvtQueryFilePath,
            EvtQueryForwardDirection, EvtQueryNames, EvtQueryReverseDirection, EvtQueryStatuses,
            EvtQueryTolerateQueryErrors, EvtRender, EvtRenderContextSystem, EvtRenderContextValues,
            EvtRenderEventValues, EvtSeek, EvtSeekRelativeToBookmark, EvtSeekRelativeToFirst, EvtSeekStrict,
            EvtSystemActivityID, EvtSystemChannel, EvtSystemComputer, EvtSystemEventID,
            EvtSystemEventRecordId, EvtSystemKeywords, EvtSystemLevel, EvtSystemOpcode, EvtSystemProcessID,
            EvtSystemProviderName, EvtSystemRelatedActivityID, EvtSystemTask, EvtSystemThreadID,
            EvtSystemTimeCreated, EvtSystemUserID, EvtSystemVersion, EvtVarTypeBoolean, EvtVarTypeByte,
            EvtVarTypeEvtHandle, EvtVarTypeFileTime, EvtVarTypeGuid, EvtVarTypeHexInt32, EvtVarTypeHexInt64,
            EvtVarTypeInt32, EvtVarTypeInt64, EvtVarTypeNull, EvtVarTypeSid, EvtVarTypeString,
            EvtVarTypeUInt16, EvtVarTypeUInt32, EvtVarTypeUInt64,
        },
    },
    core::{Error, GUID, HSTRING, Owned, PCWSTR, w},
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
/// Maximum buffer size for the names of the logs of a view, in bytes: this PC has 1,197 logs.
const MAX_QUERY_INFO_BYTES: usize = 4 * 1024 * 1024;
/// How many bits of a number are the one that Windows gave to the event. Those above say which log it is of, and which time
/// the same number was seen.
const RECORD_BITS: u32 = 48;
const RECORD_MASK: u64 = (1 << RECORD_BITS) - 1;
/// The next one could give [`crate::event_watch::UNKNOWN_NUMBER`].
const MAX_HIGH: usize = 0xFFFE;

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

/// A number of the part of an event that Windows writes, which comes before the values.
fn number_in(xml: &str, name: &str) -> Option<u64> {
    let system = xml.split_once("</System>")?.0;
    let (_, rest) = system.split_once(&format!("<{name}"))?;
    let (attributes, rest) = rest.split_once('>')?;
    if attributes.ends_with('/') || !(attributes.is_empty() || attributes.starts_with(' ')) {
        return None;
    }
    let number = rest.split_once('<')?.0.trim();
    match number.strip_prefix("0x") {
        Some(number) => u64::from_str_radix(number, 16).ok(),
        None => number.parse().ok(),
    }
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
    let kind = kind_of(*config)?;

    let enabled_val = channel_property(*config, EvtChannelConfigEnabled)?;
    let is_on = if enabled_val.Type == EvtVarTypeBoolean.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeBoolean` (non-array).
        unsafe { enabled_val.Anonymous.BooleanVal.as_bool() }
    } else {
        return Err(SourceError::Failed(Problem { code: 0, message: "Unexpected log state.".into() }));
    };

    let events = Loadable::from(record_count(&channel, EvtOpenChannelPath.0));
    Ok(LogInfo { kind, is_on, events })
}

/// Only its kind, without opening the log.
pub fn channel_kind(name: &str) -> Result<LogKind, SourceError> {
    // SAFETY: the channel name lives until the end of the call.
    let config =
        unsafe { Owned::new(EvtOpenChannelConfig(None, &HSTRING::from(name), 0).map_err(source_error)?) };
    kind_of(*config)
}

fn kind_of(config: EVT_HANDLE) -> Result<LogKind, SourceError> {
    let kind_val = channel_property(config, EvtChannelConfigType)?;
    if kind_val.Type == EvtVarTypeUInt32.0 as u32 {
        // SAFETY: `Type` was checked to be `EvtVarTypeUInt32` (non-array).
        let raw = unsafe { kind_val.Anonymous.UInt32Val };
        if raw == EvtChannelTypeAdmin.0 as u32 {
            Ok(LogKind::Admin)
        } else if raw == EvtChannelTypeOperational.0 as u32 {
            Ok(LogKind::Operational)
        } else if raw == EvtChannelTypeAnalytic.0 as u32 {
            Ok(LogKind::Analytic)
        } else if raw == EvtChannelTypeDebug.0 as u32 {
            Ok(LogKind::Debug)
        } else {
            Err(SourceError::Failed(Problem { code: 0, message: "Unknown log type.".into() }))
        }
    } else {
        Err(SourceError::Failed(Problem { code: 0, message: "Unexpected log type.".into() }))
    }
}

/// How many events a log, or a file, has.
fn record_count(path: &HSTRING, flags: u32) -> Result<u64, SourceError> {
    // SAFETY: the path lives until the end of the call, and the handle is closed once on drop.
    let log = unsafe { Owned::new(EvtOpenLog(None, path, flags).map_err(source_error)?) };
    let mut value = EVT_VARIANT::default();
    let mut used = 0;
    let size = size_of::<EVT_VARIANT>() as u32;
    // SAFETY: `log` is live, `value` lives until the end of the call and its byte size is passed.
    unsafe {
        EvtGetLogInfo(*log, EvtLogNumberOfLogRecords, size, Some(&mut value), &mut used)
            .map_err(source_error)?;
    }
    read_u64(&value).ok_or_else(|| {
        let message = "Windows does not say how many events there are.".into();
        SourceError::Failed(Problem { code: 0, message })
    })
}

/// The same, by going through all of them: Windows does not say it for an analytic or debug log.
pub fn count_by_reading(name: &str) -> Result<u64, SourceError> {
    let channel = Channel::open(name, LogKind::Analytic, false, None)?;
    let mut count = 0;
    loop {
        match next_events(*channel.results, TOGETHER)?.len() {
            0 => return Ok(count),
            events => count += events as u64,
        }
    }
}

/// How many events a saved log has. Windows does not say it for `.etl`.
pub fn file_events(path: &str) -> Result<u64, SourceError> {
    record_count(&HSTRING::from(path), EvtOpenFilePath.0)
}

/// What there is to know of a saved log before opening it. [`LogKind::Analytic`]: it can only be read from the oldest event.
pub fn file_info(path: &str) -> Result<LogInfo, SourceError> {
    let channel = Channel::open_file(path, LogKind::Operational, false, None)?;
    let kind = if channel.is_forward { LogKind::Analytic } else { LogKind::Operational };
    Ok(LogInfo { kind, is_on: true, events: Loadable::from(file_events(path)) })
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

impl RawLogFile {
    /// Windows has not written in this log yet.
    pub fn is_missing(&self) -> bool {
        self.bytes.is_none() && self.created.is_none() && self.written.is_none()
    }
}

pub fn channel_properties(name: &str) -> Result<RawProperties, SourceError> {
    let channel = HSTRING::from(name);
    // SAFETY: the channel name lives until the end of the call.
    let config = unsafe { Owned::new(EvtOpenChannelConfig(None, &channel, 0).map_err(source_error)?) };
    let text = |property| text_property(*config, property);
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

/// One of the settings of a log that are a text.
pub(crate) fn channel_text(
    name: &str,
    property: EVT_CHANNEL_CONFIG_PROPERTY_ID,
) -> Result<Option<String>, SourceError> {
    // SAFETY: the channel name lives until the end of the call.
    let config =
        unsafe { Owned::new(EvtOpenChannelConfig(None, &HSTRING::from(name), 0).map_err(source_error)?) };
    text_property(*config, property)
}

fn text_property(
    config: EVT_HANDLE,
    property: EVT_CHANNEL_CONFIG_PROPERTY_ID,
) -> Result<Option<String>, SourceError> {
    let (values, bytes) = values(MAX_ARRAY_PROP_BYTES, |size, buffer, used| {
        // SAFETY: `config` is live, and `buffer` has room for `size` bytes.
        unsafe { EvtGetChannelConfigProperty(config, property, 0, size, buffer, used) }
    })?;
    let start = values.as_ptr() as usize;
    Ok(read_opt_string(&values[0], start, start + bytes))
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

pub(crate) fn unexpected() -> SourceError {
    SourceError::Failed(Problem { code: 0, message: "Unexpected answer of Windows.".into() })
}

/// The answer of Windows, with the texts that it points to after it, and how many bytes it is.
fn values(
    longest: usize,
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
                    && (used as usize) <= longest =>
            {
                buffer = vec![EVT_VARIANT::default(); (used as usize).div_ceil(size_of::<EVT_VARIANT>())];
            }
            Err(error) => return Err(source_error(error)),
        }
    }
}

fn channel_property(
    config: EVT_HANDLE,
    property: EVT_CHANNEL_CONFIG_PROPERTY_ID,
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

/// What decides the names of an event, besides its source. The same code of the same source can have a name in one event, and
/// none in another.
const NAMED_BY: [&str; 6] = ["EventID", "Version", "Level", "Task", "Opcode", "Keywords"];

/// By [`Channel::describer`], source and [`NAMED_BY`].
type NameKey = (usize, String, [Option<u64>; NAMED_BY.len()]);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Names {
    level: Option<String>,
    task: Option<String>,
    opcode: Option<String>,
    keywords: Vec<String>,
}

/// A log, or a saved one, where the events of what is open come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    /// As the question names it: `file://…` for a file.
    name: String,
    path: String,
    is_file: bool,
}

impl Origin {
    pub(crate) fn new(name: &str) -> Self {
        let (path, is_file) = match LogName(name.into()).place() {
            Place::File(path) => (path.to_owned(), true),
            Place::Log(_) | Place::View(_) => (name.to_owned(), false),
        };
        Self { name: name.to_owned(), path, is_file }
    }

    /// Windows accepts both `/` and `\` in the path of a file.
    fn is_called(&self, name: &str) -> bool {
        let is_same = |known: &str| {
            known.len() == name.len()
                && known.bytes().zip(name.bytes()).all(|(a, b)| {
                    a.eq_ignore_ascii_case(&b) || matches!((a, b), (b'/', b'\\') | (b'\\', b'/'))
                })
        };
        is_same(&self.path) || is_same(&self.name)
    }
}

/// Which of the logs of a view an event is of. Its own field "Channel" is not enough: in a file it is that of the log it was
/// saved from.
pub(crate) fn origin_of(event: &Event, origins: &[Origin]) -> Option<usize> {
    let path = event_path(event)?;
    origins.iter().position(|origin| origin.is_called(&path))
}

fn event_path(event: &Event) -> Option<String> {
    let (values, bytes) = values(MAX_ARRAY_PROP_BYTES, |size, buffer, used| {
        // SAFETY: the event is live, and `buffer` has room for `size` bytes.
        unsafe { EvtGetEventInfo(*event.event, EvtEventPath, size, buffer, used) }
    })
    .ok()?;
    let start = values.as_ptr() as usize;
    read_opt_string(&values[0], start, start + bytes)
}

/// `high` in the bits above those of the number of Windows. `None`: one of the two is too large, which no real log has.
fn numbered(high: usize, record: u64) -> Option<u64> {
    (high <= MAX_HIGH && record <= RECORD_MASK).then_some(((high as u64) << RECORD_BITS) | record)
}

/// For a number of an open file or view: which of its logs it is of, among `origins` of them, and the number of Windows.
pub fn origin_and_record(number: u64, origins: usize) -> (usize, u64) {
    ((number >> RECORD_BITS) as usize % origins.max(1), number & RECORD_MASK)
}

/// Gives the numbers of [`rsvc_core::logs::EventLine::number`], going through the events in order. Doing it again from the
/// start gives the same ones.
#[derive(Clone, Debug, Default)]
pub(crate) struct Numbering {
    /// One log: the number of Windows, as it is.
    is_log: bool,
    /// How many places the events can come from.
    origins: usize,
    /// Only the events of files, the only ones where a number can come back.
    places: Places,
}

impl Numbering {
    pub(crate) fn of_log() -> Self {
        Self { is_log: true, origins: 1, places: Places::default() }
    }

    /// A file is one origin.
    pub(crate) fn of_many(origins: usize) -> Self {
        Self { is_log: false, origins: origins.max(1), places: Places::default() }
    }

    /// The number of the next event. `None`: it has none that can be used.
    pub(crate) fn number(&mut self, origin: usize, is_file: bool, record: u64) -> Option<u64> {
        if self.is_log {
            return Some(record);
        }
        if !is_file {
            return numbered(origin, record);
        }
        let Some(base) = numbered(origin, record) else {
            self.places.skip();
            return None;
        };
        let times = self.places.add(base);
        numbered(times.checked_mul(self.origins)?.checked_add(origin)?, record)
    }

    /// The next event could not be read.
    fn skip(&mut self) {
        self.places.skip();
    }

    /// Origin, how many times its number had already been seen, and the number of Windows.
    fn split(&self, number: u64) -> (usize, usize, u64) {
        let (origin, record) = origin_and_record(number, self.origins);
        (origin, (number >> RECORD_BITS) as usize / self.origins, record)
    }

    /// Where an event of a file is, if it was already gone through.
    fn position(&self, number: u64) -> Option<u64> {
        let (origin, times, record) = self.split(number);
        self.places.position(times, numbered(origin, record)?)
    }
}

/// The numbers met while going through a file, and where. They are almost always one after another, so they are kept as runs: a
/// file of a million events takes a few bytes.
#[derive(Clone, Debug, Default)]
struct Places {
    /// In order of position.
    runs: Vec<Run>,
    /// For those already seen 0 times, once, twice…: the first number of each run, and which one it is. No number is in two runs
    /// of the same level, and one that is in a level is in all those before.
    levels: Vec<BTreeMap<u64, usize>>,
    /// How many events were gone through.
    len: u64,
}

#[derive(Clone, Copy, Debug)]
struct Run {
    position: u64,
    first: u64,
    count: u64,
    is_descending: bool,
    times: usize,
}

impl Run {
    fn at(&self, offset: u64) -> Option<u64> {
        if self.is_descending { self.first.checked_sub(offset) } else { self.first.checked_add(offset) }
    }

    fn offset(&self, number: u64) -> Option<u64> {
        let offset =
            if self.is_descending { self.first.checked_sub(number) } else { number.checked_sub(self.first) };
        offset.filter(|offset| *offset < self.count)
    }
}

impl Places {
    /// How many times the number had already been seen.
    fn add(&mut self, number: u64) -> usize {
        let times = self.levels.partition_point(|level| self.offset_in(level, number).is_some());
        let position = self.len;
        self.len += 1;
        if let Some(last) = self.runs.last_mut()
            && last.times == times
            && last.position + last.count == position
        {
            let is_next = last.at(last.count) == Some(number);
            // One alone can go either way.
            let turns = last.count == 1 && last.first.checked_sub(1) == Some(number);
            if is_next || turns {
                last.is_descending |= turns;
                last.count += 1;
                return times;
            }
        }
        if times == self.levels.len() {
            self.levels.push(BTreeMap::new());
        }
        self.levels[times].insert(number, self.runs.len());
        self.runs.push(Run { position, first: number, count: 1, is_descending: false, times });
        times
    }

    fn skip(&mut self) {
        self.len += 1;
    }

    /// The run with this number, and where in it. The runs do not overlap, so it can only be that of the nearest first number on
    /// one side or the other.
    fn offset_in(&self, level: &BTreeMap<u64, usize>, number: u64) -> Option<(Run, u64)> {
        let before = level.range(..=number).next_back();
        let after = level.range(number..).next();
        before.into_iter().chain(after).find_map(|(_, run)| {
            let run = self.runs[*run];
            run.offset(number).map(|offset| (run, offset))
        })
    }

    fn position(&self, times: usize, number: u64) -> Option<u64> {
        let (run, offset) = self.offset_in(self.levels.get(times)?, number)?;
        Some(run.position + offset)
    }
}

/// What Windows answers for a file that is not a log, or not a whole one. Its own words do not say it.
fn broken_file(code: u32) -> Option<Problem> {
    let message = match code {
        // ERROR_UNIDENTIFIED_ERROR
        1287 => "This file is empty, or is not a log.",
        // ERROR_INVALID_DATA, ERROR_HANDLE_EOF, ERROR_EVENTLOG_FILE_CORRUPT
        13 | 38 | 1500 => "This log is damaged, or a part of it is missing.",
        _ => return None,
    };
    Some(Problem { code, message: message.into() })
}

/// The small number of an error of Windows.
fn error_code(error: &Error) -> u32 {
    let code = error.code().0 as u32;
    if code >> 16 == 0x8007 { code & 0xFFFF } else { code }
}

/// The names of the logs of a question to several of them, and what Windows answered for each: 0 if it accepts it.
pub(crate) fn query_answers(results: EVT_HANDLE) -> Result<Vec<(String, u32)>, SourceError> {
    let ask = |property: EVT_QUERY_PROPERTY_ID| {
        values(MAX_QUERY_INFO_BYTES, |size, buffer, used| {
            // SAFETY: the result set is live, and `buffer` has room for `size` bytes.
            unsafe { EvtGetQueryInfo(results, property, size, buffer, used) }
        })
    };
    let (names, bytes) = ask(EvtQueryNames)?;
    let names = read_strings(&names[0], names.as_ptr() as usize, bytes).ok_or_else(unexpected)?;
    let (codes, bytes) = ask(EvtQueryStatuses)?;
    let codes = read_numbers(&codes[0], codes.as_ptr() as usize, bytes).ok_or_else(unexpected)?;
    if names.len() != codes.len() {
        return Err(unexpected());
    }
    Ok(names.into_iter().zip(codes).collect())
}

/// Whether an array of `count` items of `size` bytes is inside the buffer that starts at `start`.
fn is_inside(address: usize, count: usize, size: usize, start: usize, bytes: usize) -> bool {
    let end = count.checked_mul(size).and_then(|length| address.checked_add(length));
    address >= start && end.is_some_and(|end| end <= start + bytes) && address.is_multiple_of(size)
}

fn read_strings(value: &EVT_VARIANT, start: usize, bytes: usize) -> Option<Vec<String>> {
    if value.Type != EvtVarTypeString.0 as u32 | EVT_VARIANT_TYPE_ARRAY {
        return None;
    }
    let count = value.Count as usize;
    if count == 0 {
        return Some(Vec::new());
    }
    // SAFETY: `Type` was checked to be an array of strings.
    let list = unsafe { value.Anonymous.StringArr };
    if !is_inside(list as usize, count, size_of::<usize>(), start, bytes) {
        return None;
    }
    // SAFETY: `count` pointers lie inside the buffer, which outlives this call, and they are aligned.
    let list = unsafe { std::slice::from_raw_parts(list, count) };
    list.iter().map(|text| read_units(text.0, start, start + bytes)).collect()
}

fn read_numbers(value: &EVT_VARIANT, start: usize, bytes: usize) -> Option<Vec<u32>> {
    if value.Type != EvtVarTypeUInt32.0 as u32 | EVT_VARIANT_TYPE_ARRAY {
        return None;
    }
    let count = value.Count as usize;
    if count == 0 {
        return Some(Vec::new());
    }
    // SAFETY: `Type` was checked to be an array of `u32`.
    let list = unsafe { value.Anonymous.UInt32Arr };
    if !is_inside(list as usize, count, size_of::<u32>(), start, bytes) {
        return None;
    }
    // SAFETY: `count` numbers lie inside the buffer, which outlives this call, and they are aligned.
    Some(unsafe { std::slice::from_raw_parts(list, count) }.to_vec())
}

/// The logs that Windows refused, with their name in the question. An error if it refused all of them.
pub(crate) fn refused_logs(
    answers: &[(String, u32)],
    origins: &[Origin],
) -> Result<Vec<(String, Problem)>, SourceError> {
    let why = |code: u32| broken_file(code).unwrap_or_else(|| problem(code));
    let refused: Vec<&(String, u32)> = answers.iter().filter(|(_, code)| *code != 0).collect();
    if !refused.is_empty() && refused.len() == answers.len() {
        // "Denied" alone would promise that administrator rights are enough.
        let code = refused.iter().map(|(_, code)| *code).find(|code| *code != ERROR_ACCESS_DENIED.0);
        return Err(match code {
            None => SourceError::Denied,
            Some(code) if broken_file(code).is_some() => SourceError::Failed(why(code)),
            Some(code) if is_query_error_code(code) => {
                SourceError::InvalidQuery(why(code).to_string().into())
            }
            Some(code) => source_error(WIN32_ERROR(code).to_hresult().into()),
        });
    }
    let name = |name: &str| {
        origins.iter().find(|origin| origin.is_called(name)).map_or(name, |origin| &*origin.name).to_owned()
    };
    Ok(refused.into_iter().map(|(log, code)| (name(log), why(*code))).collect())
}

/// Whether the question already says in which logs to look: that in XML does, the condition alone does not.
pub(crate) fn names_its_logs(query: Option<&str>) -> bool {
    query.is_some_and(|query| query.trim_start().starts_with('<'))
}

/// What is asked to Windows, so that it can be asked again.
struct Question {
    /// `None`: the XML names the logs.
    path: Option<HSTRING>,
    text: HSTRING,
    flags: u32,
}

impl Question {
    fn run(&self) -> windows::core::Result<Owned<EVT_HANDLE>> {
        let path = self.path.as_ref().map_or(PCWSTR::null(), |path| PCWSTR(path.as_ptr()));
        // SAFETY: both strings live until the end of the call. Windows returned the handle, closed once on drop.
        unsafe { Ok(Owned::new(EvtQuery(None, path, &self.text, self.flags)?)) }
    }
}

/// The next events of a result set. None: there are no others.
fn next_events(results: EVT_HANDLE, count: usize) -> Result<Vec<Event>, SourceError> {
    let count = count.min(TOGETHER);
    let mut handles = [0isize; TOGETHER];
    let mut returned = 0;
    // SAFETY: the result set is live and the slice length is passed with it.
    let next = unsafe { EvtNext(results, &mut handles[..count], PATIENCE, 0, &mut returned) };
    // SAFETY: Windows returned `returned` valid event handles; each is wrapped so it is closed once.
    let events: Vec<Event> = handles[..(returned as usize).min(count)]
        .iter()
        .map(|handle| Event { event: unsafe { Owned::new(EVT_HANDLE(*handle)) } })
        .collect();
    match next {
        Err(error) if events.is_empty() && error.code() != ERROR_NO_MORE_ITEMS.to_hresult() => {
            Err(source_error(error))
        }
        _ => Ok(events),
    }
}

/// In words, why Windows does not open something.
fn why_refused(error: Error, is_file: bool, is_xml: bool) -> SourceError {
    // Asked at once: the next call of Windows would replace it.
    let detail = if is_xml { extended_status() } else { None };
    if is_file && let Some(problem) = broken_file(error_code(&error)) {
        return SourceError::Failed(problem);
    }
    let mapped = source_error(error);
    let is_refusal =
        detail.is_some() || matches!(&mapped, SourceError::Failed(p) if is_query_error_code(p.code));
    let is_missing = is_file && mapped == SourceError::NotFound;
    if is_xml && is_refusal && !is_missing && mapped != SourceError::Denied {
        let reason = detail.unwrap_or_else(|| Problem::from(mapped).to_string());
        return SourceError::InvalidQuery(reason.into());
    }
    mapped
}

fn seek_to(results: EVT_HANDLE, position: u64) -> Result<(), SourceError> {
    let position = i64::try_from(position).map_err(|_| unexpected())?;
    // SAFETY: the result set is live, and no bookmark is needed from its start.
    unsafe { EvtSeek(results, position, None, None, EvtSeekRelativeToFirst.0 | EvtSeekStrict.0) }
        .map_err(source_error)
}

fn is_gone(error: &SourceError) -> bool {
    matches!(error, SourceError::Failed(problem) if is_gone_code(problem.code))
}

fn is_not_supported(error: &SourceError) -> bool {
    matches!(error, SourceError::Failed(problem) if problem.code == ERROR_NOT_SUPPORTED.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opened {
    Log,
    File,
    View,
}

/// What is known of an event that was asked by number.
enum Found<'a> {
    Event {
        event: &'a Event,
        source: &'a str,
        origin: usize,
    },
    Gone,
    /// It could not be read. Perhaps it is still there.
    Unknown(&'a Problem),
}

/// Goes through what is open from the start, keeping its place for the next time. For the files where Windows cannot jump to
/// an event, and for those inside a view.
struct Scan {
    results: Owned<EVT_HANDLE>,
    queued: VecDeque<Event>,
    numbering: Numbering,
}

/// An open event log result set, or that of a file or of a view, with other result sets and a publisher cache for formatting
/// sentences.
pub struct Channel {
    opened: Opened,
    question: Question,
    /// Analytic and debug logs, where Windows refuses `EvtSeek`.
    is_direct: bool,
    /// The oldest event comes first.
    is_forward: bool,
    /// Only one, if it is not a view.
    origins: Vec<Origin>,
    refused: Result<Vec<(String, Problem)>, Problem>,
    numbering: Numbering,
    /// Of a file.
    can_seek: bool,
    /// Which event of the file its seeker would give next. To jump there costs more the further it is, so it is done only when
    /// it is needed: reading a long file in order would take hours.
    seeker_at: Option<u64>,
    results: Owned<EVT_HANDLE>,
    context: Owned<EVT_HANDLE>,
    extra_context: Option<Owned<EVT_HANDLE>>,
    /// To go to an event of a log, one for each origin that needed it. That of a file has the same question as `results`.
    seekers: HashMap<usize, Owned<EVT_HANDLE>>,
    scan: Option<Scan>,
    buffer: Vec<u64>,
    extra_buffer: Vec<u64>,
    /// By [`Self::describer`], then by source.
    publishers: HashMap<usize, HashMap<String, Result<Owned<EVT_HANDLE>, Problem>>>,
    names: HashMap<NameKey, Names>,
    pending_error: Option<SourceError>,
}

impl Channel {
    /// One log.
    pub fn open(name: &str, kind: LogKind, more: bool, query: Option<&str>) -> Result<Self, SourceError> {
        let path = (!names_its_logs(query)).then(|| HSTRING::from(name));
        let origins = vec![Origin { name: name.to_owned(), path: name.to_owned(), is_file: false }];
        Self::start(Opened::Log, origins, path, query, kind, more)
    }

    /// A saved log. `query` must not name any: Windows does not understand a path with `&` inside the XML, so it is given
    /// apart.
    pub fn open_file(
        path: &str,
        kind: LogKind,
        more: bool,
        query: Option<&str>,
    ) -> Result<Self, SourceError> {
        let origins = vec![Origin { name: format!("file://{path}"), path: path.to_owned(), is_file: true }];
        Self::start(Opened::File, origins, Some(HSTRING::from(path)), query, kind, more)
    }

    /// Several logs, also saved ones. `names`: all those that `query` names, without repetitions, always in the same order.
    pub fn open_view(names: &[String], kind: LogKind, more: bool, query: &str) -> Result<Self, SourceError> {
        let origins = names.iter().map(|name| Origin::new(name)).collect();
        Self::start(Opened::View, origins, None, Some(query), kind, more)
    }

    fn start(
        opened: Opened,
        origins: Vec<Origin>,
        path: Option<HSTRING>,
        query: Option<&str>,
        kind: LogKind,
        more: bool,
    ) -> Result<Self, SourceError> {
        // Tolerating errors is only for views, which say what was refused: a refused filter must report an error.
        let place = match opened {
            Opened::Log => EvtQueryChannelPath.0,
            Opened::File => EvtQueryFilePath.0,
            Opened::View => EvtQueryChannelPath.0 | EvtQueryTolerateQueryErrors.0,
        };
        let mut is_forward = kind.is_direct();
        let direction = if is_forward { EvtQueryForwardDirection } else { EvtQueryReverseDirection };
        let mut question =
            Question { path, text: HSTRING::from(query.unwrap_or("*")), flags: place | direction.0 };
        let mut results = question.run();
        // Some files, and a view with an analytic log, can only be read from the oldest event.
        if let Err(error) = &results
            && error.code() == ERROR_NOT_SUPPORTED.to_hresult()
            && opened != Opened::Log
            && !is_forward
        {
            is_forward = true;
            question.flags = place | EvtQueryForwardDirection.0;
            results = question.run();
        }
        let results = match results {
            Ok(results) => results,
            Err(error) => return Err(why_refused(error, opened == Opened::File, query.is_some())),
        };
        let refused = match opened {
            Opened::Log | Opened::File => Ok(Vec::new()),
            Opened::View => match query_answers(*results) {
                Ok(answers) => Ok(refused_logs(&answers, &origins)?),
                Err(error) => Err(error.into()),
            },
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
        let numbering = match opened {
            Opened::Log => Numbering::of_log(),
            Opened::File | Opened::View => Numbering::of_many(origins.len()),
        };
        Ok(Self {
            opened,
            question,
            is_direct: opened == Opened::Log && kind.is_direct(),
            is_forward,
            origins,
            refused,
            numbering,
            can_seek: true,
            seeker_at: None,
            results,
            context,
            extra_context,
            seekers: HashMap::new(),
            scan: None,
            buffer: vec![0u64; 1024],
            extra_buffer: if more { vec![0u64; 256] } else { Vec::new() },
            publishers: HashMap::new(),
            names: HashMap::new(),
            pending_error: None,
        })
    }

    /// The logs of a view that Windows refused, as the question names them, and why. `Err`: Windows does not say which.
    pub fn refused(&self) -> &Result<Vec<(String, Problem)>, Problem> {
        &self.refused
    }

    pub fn next(&mut self, count: usize) -> Result<RawBlock, SourceError> {
        if let Some(error) = self.pending_error.take() {
            return Err(error);
        }
        let mut lines = Vec::with_capacity(count.min(2048));
        let mut unreadable = 0;
        let mut is_end = false;

        while lines.len() + unreadable < count {
            let events = match next_events(*self.results, count - (lines.len() + unreadable)) {
                Ok(events) => events,
                Err(error) => {
                    if lines.is_empty() && unreadable == 0 {
                        return Err(error);
                    }
                    self.pending_error = Some(error);
                    break;
                }
            };
            if events.is_empty() {
                is_end = true;
                break;
            }
            let want_more = self.extra_context.is_some();
            for event in &events {
                let line = render_system(*self.context, event, &mut self.buffer, want_more);
                let Some((origin, mut line)) = self.with_number(event, line) else {
                    unreadable += 1;
                    continue;
                };
                if let (Some(extra_ctx), Some(more)) =
                    (self.extra_context.as_ref().map(|h| **h), line.more.as_deref_mut())
                {
                    render_extra(extra_ctx, event, &mut self.extra_buffer, more);
                    let numbers = [
                        Some(line.id.into()),
                        more.version.map(u64::from),
                        Some(line.level.into()),
                        more.task.map(u64::from),
                        more.opcode.map(u64::from),
                        Some(line.keywords),
                    ];
                    let names = self.names_of(event, &line.source, origin, numbers);
                    more.task_name = names.task;
                    more.opcode_name = names.opcode;
                    more.keyword_names = names.keywords;
                }
                lines.push(line);
            }
        }
        Ok(RawBlock { lines, unreadable, is_end })
    }

    /// Where the next event of `results` comes from, and its line with the number that it has here in place of that of Windows.
    fn with_number(&mut self, event: &Event, line: Option<RawLine>) -> Option<(usize, RawLine)> {
        let Some(mut line) = line else {
            self.numbering.skip();
            return None;
        };
        let origin = self.origin_of(event)?;
        line.number = self.numbering.number(origin, self.origins[origin].is_file, line.number)?;
        Some((origin, line))
    }

    fn origin_of(&self, event: &Event) -> Option<usize> {
        match self.opened {
            Opened::Log | Opened::File => Some(0),
            Opened::View => origin_of(event, &self.origins),
        }
    }

    /// Puts the numbers in the order in which they are read in one pass, instead of going through a log once for each.
    pub fn sort_for_reading(&self, numbers: &mut [u64]) {
        match self.opened {
            Opened::Log if self.is_direct => numbers.sort_unstable(),
            // In a view it is one log at a time, and each from its newest event.
            Opened::Log | Opened::View => numbers.sort_unstable_by(|a, b| b.cmp(a)),
            // In a merged file the numbers say nothing about the order.
            Opened::File => {
                numbers.sort_by_cached_key(|number| self.numbering.position(*number).unwrap_or(u64::MAX))
            }
        }
    }

    /// Formats sentences for the events with these numbers, in the order asked. Never fails as a whole for one event.
    pub fn sentences(&mut self, numbers: &[u64]) -> Result<Vec<(u64, RawSentence)>, SourceError> {
        self.visit_records(numbers, |this, found| match found {
            Found::Event { event, source, origin } => this.format_sentence(event, source, origin),
            Found::Gone => RawSentence::Gone,
            Found::Unknown(problem) => RawSentence::Missing(problem.clone()),
        })
    }

    /// Reads complete XML, sentence and formatted field names for the events with these numbers, in the order asked.
    /// Never fails as a whole for one event.
    pub fn events(&mut self, numbers: &[u64]) -> Result<Vec<(u64, RawEventRead)>, SourceError> {
        self.visit_records(numbers, |this, found| match found {
            Found::Event { event, source, origin } => this.read_raw_event(event, source, origin),
            Found::Gone => RawEventRead::Gone,
            Found::Unknown(problem) => RawEventRead::Failed(problem.clone()),
        })
    }

    /// Finds the event with each number and calls `read` with it.
    fn visit_records<T>(
        &mut self,
        numbers: &[u64],
        mut read: impl FnMut(&mut Self, Found<'_>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        if numbers.is_empty() {
            return Ok(Vec::new());
        }
        match self.opened {
            Opened::Log => self.visit_log(0, numbers, &mut read),
            Opened::File => self.visit_file(numbers, &mut read),
            Opened::View => self.visit_view(numbers, &mut read),
        }
    }

    /// One log at a time. A log that no longer answers does not take the others with it.
    fn visit_view<T>(
        &mut self,
        numbers: &[u64],
        read: &mut impl FnMut(&mut Self, Found<'_>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        let mut results: Vec<Option<T>> = numbers.iter().map(|_| None).collect();
        let mut in_files = Vec::new();
        let mut in_logs: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (ix, number) in numbers.iter().enumerate() {
            let (origin, times, _) = self.numbering.split(*number);
            match self.origins.get(origin) {
                Some(origin) if origin.is_file => in_files.push(ix),
                // Only in a file a number can come back.
                Some(_) if times == 0 => in_logs.entry(origin).or_default().push(ix),
                _ => results[ix] = Some(read(self, Found::Gone)),
            }
        }
        for (origin, asked) in in_logs {
            let records: Vec<u64> = asked.iter().map(|ix| numbers[*ix] & RECORD_MASK).collect();
            match self.visit_log(origin, &records, read) {
                Ok(found) => {
                    for (ix, (_, value)) in asked.into_iter().zip(found) {
                        results[ix] = Some(value);
                    }
                }
                Err(error) => {
                    let problem = Problem::from(error);
                    for ix in asked {
                        results[ix] = Some(read(self, Found::Unknown(&problem)));
                    }
                }
            }
        }
        if !in_files.is_empty() {
            let asked: Vec<u64> = in_files.iter().map(|ix| numbers[*ix]).collect();
            for (ix, (_, value)) in in_files.into_iter().zip(self.visit_by_scan(&asked, read)?) {
                results[ix] = Some(value);
            }
        }
        // Each has its value: the other case is only for the compiler.
        Ok(numbers
            .iter()
            .zip(results)
            .map(|(number, value)| (*number, value.unwrap_or_else(|| read(self, Found::Gone))))
            .collect())
    }

    /// Goes through everything that is open, from where it was left. It is asked again from the start only for what was already
    /// passed.
    fn visit_by_scan<T>(
        &mut self,
        numbers: &[u64],
        read: &mut impl FnMut(&mut Self, Found<'_>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        let mut wanted: HashMap<u64, Vec<usize>> = HashMap::with_capacity(numbers.len());
        for (ix, number) in numbers.iter().enumerate() {
            wanted.entry(*number).or_default().push(ix);
        }
        let has_passed =
            |scan: &Scan| numbers.iter().any(|number| scan.numbering.position(*number).is_some());
        let mut scan = match self.scan.take() {
            Some(scan) if !has_passed(&scan) => scan,
            _ => Scan {
                results: self.question.run().map_err(source_error)?,
                queued: VecDeque::new(),
                numbering: Numbering::of_many(self.origins.len()),
            },
        };
        let mut results: Vec<Option<T>> = numbers.iter().map(|_| None).collect();
        let mut failure = None;
        while !wanted.is_empty() {
            let Some(event) = scan.queued.pop_front() else {
                match next_events(*scan.results, TOGETHER) {
                    Ok(events) if events.is_empty() => break,
                    Ok(events) => scan.queued.extend(events),
                    Err(error) => {
                        failure = Some(Problem::from(error));
                        break;
                    }
                }
                continue;
            };
            let Some(line) = render_system(*self.context, &event, &mut self.buffer, false) else {
                scan.numbering.skip();
                continue;
            };
            let Some(origin) = self.origin_of(&event) else { continue };
            let is_file = self.origins[origin].is_file;
            let Some(number) = scan.numbering.number(origin, is_file, line.number) else { continue };
            for ix in wanted.remove(&number).unwrap_or_default() {
                results[ix] = Some(read(self, Found::Event { event: &event, source: &line.source, origin }));
            }
        }
        // After an error nobody knows where it is.
        if failure.is_none() {
            self.scan = Some(scan);
        }
        Ok(numbers
            .iter()
            .zip(results)
            .map(|(number, value)| {
                let missing = || failure.as_ref().map_or(Found::Gone, Found::Unknown);
                (*number, value.unwrap_or_else(|| read(self, missing())))
            })
            .collect())
    }

    /// The result set to jump inside the open file. `None`: Windows cannot do it with this one.
    fn file_seeker(&mut self) -> Result<Option<EVT_HANDLE>, SourceError> {
        if !self.can_seek {
            return Ok(None);
        }
        if let Some(seeker) = self.seekers.get(&0) {
            return Ok(Some(**seeker));
        }
        let seeker = self.question.run().map_err(source_error)?;
        if seek_to(*seeker, 0).is_err_and(|error| !is_gone(&error)) {
            self.can_seek = false;
            return Ok(None);
        }
        let handle = *seeker;
        self.seekers.insert(0, seeker);
        self.seeker_at = None;
        Ok(Some(handle))
    }

    /// By position, because the bookmarks of a file want a number that the events do not have. Where those not read yet are is
    /// not known, so they are looked for from the start: also many of them in one pass, if they are asked in order.
    fn visit_file<T>(
        &mut self,
        numbers: &[u64],
        read: &mut impl FnMut(&mut Self, Found<'_>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        let positions: Option<Vec<u64>> =
            numbers.iter().map(|number| self.numbering.position(*number)).collect();
        let Some(positions) = positions else {
            return self.visit_by_scan(numbers, read);
        };
        let Some(seeker) = self.file_seeker()? else {
            return self.visit_by_scan(numbers, read);
        };
        let mut results = Vec::with_capacity(numbers.len());
        let mut queued: VecDeque<(Event, u64, Option<RawLine>)> = VecDeque::new();
        for (ix, (&wanted, position)) in numbers.iter().zip(positions).enumerate() {
            if queued.iter().any(|(_, at, _)| *at == position) {
                while queued.front().is_some_and(|(_, at, _)| *at != position) {
                    queued.pop_front();
                }
            } else {
                queued.clear();
                let is_there = self.seeker_at.take() == Some(position);
                let ready = if is_there { Ok(()) } else { seek_to(seeker, position) };
                match ready.and_then(|()| next_events(seeker, numbers.len() - ix)) {
                    Ok(events) => {
                        self.seeker_at = Some(position + events.len() as u64);
                        for (at, event) in (position..).zip(events) {
                            let line = render_system(*self.context, &event, &mut self.buffer, false);
                            queued.push_back((event, at, line));
                        }
                    }
                    Err(error) if is_gone(&error) => {}
                    Err(error) => {
                        results.push((wanted, read(self, Found::Unknown(&error.into()))));
                        continue;
                    }
                }
            }
            let value = match queued.pop_front() {
                Some((event, _, Some(line))) if line.number == wanted & RECORD_MASK => {
                    read(self, Found::Event { event: &event, source: &line.source, origin: 0 })
                }
                // Another event in its place.
                Some(_) => {
                    let message = "The file has changed since it was opened.".into();
                    read(self, Found::Unknown(&Problem { code: 0, message }))
                }
                None => read(self, Found::Gone),
            };
            results.push((wanted, value));
        }
        Ok(results)
    }

    /// Asks for the requested record numbers with queries, in place of seeking to them, which analytic and debug logs
    /// do not allow.
    fn visit_by_query<T>(
        &mut self,
        origin: usize,
        numbers: &[u64],
        read: &mut impl FnMut(&mut Self, Found<'_>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        let mut wanted: HashMap<u64, Vec<usize>> = HashMap::with_capacity(numbers.len());
        for (ix, number) in numbers.iter().enumerate() {
            wanted.entry(*number).or_default().push(ix);
        }
        let mut values: Vec<Option<T>> = numbers.iter().map(|_| None).collect();
        for query in record_queries(numbers) {
            let question = Question {
                path: Some(HSTRING::from(self.origins[origin].path.as_str())),
                text: HSTRING::from(query),
                flags: EvtQueryChannelPath.0 | EvtQueryForwardDirection.0,
            };
            let results = question.run().map_err(source_error)?;
            loop {
                let events = next_events(*results, TOGETHER)?;
                if events.is_empty() {
                    break;
                }
                for event in &events {
                    let Some(line) = render_system(*self.context, event, &mut self.buffer, false) else {
                        continue;
                    };
                    for ix in wanted.remove(&line.number).unwrap_or_default() {
                        values[ix] = Some(read(self, Found::Event { event, source: &line.source, origin }));
                    }
                }
            }
        }
        Ok(numbers
            .iter()
            .zip(values)
            .map(|(number, value)| (*number, value.unwrap_or_else(|| read(self, Found::Gone))))
            .collect())
    }

    /// Seeks by bookmark to each requested record number of one log.
    fn visit_log<T>(
        &mut self,
        origin: usize,
        numbers: &[u64],
        read: &mut impl FnMut(&mut Self, Found<'_>) -> T,
    ) -> Result<Vec<(u64, T)>, SourceError> {
        if self.is_direct {
            return self.visit_by_query(origin, numbers, read);
        }
        let path = self.origins[origin].path.clone();
        let seeker = match self.seekers.get(&origin) {
            Some(seeker) => **seeker,
            None => {
                let question = Question {
                    path: Some(HSTRING::from(path.as_str())),
                    text: HSTRING::from("*"),
                    flags: EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
                };
                let seeker = match question.run().map_err(source_error) {
                    Ok(seeker) => seeker,
                    // An analytic log inside a view.
                    Err(error) if is_not_supported(&error) => {
                        return self.visit_by_query(origin, numbers, read);
                    }
                    Err(error) => return Err(error),
                };
                let handle = *seeker;
                self.seekers.insert(origin, seeker);
                handle
            }
        };

        let mut results = Vec::with_capacity(numbers.len());
        let mut queued: VecDeque<(Event, u64, String)> = VecDeque::new();

        for (ix, &wanted) in numbers.iter().enumerate() {
            let mut problem = None;
            if queued.iter().any(|(_, number, _)| *number == wanted) {
                while queued.front().is_some_and(|(_, number, _)| *number != wanted) {
                    queued.pop_front();
                }
            } else {
                queued.clear();
                let xml = bookmark_xml(&path, wanted);
                let xml = HSTRING::from(xml.as_str());
                // SAFETY: `xml` lives until the end of the call.
                let bookmark = match unsafe { EvtCreateBookmark(&xml) } {
                    // SAFETY: Windows returned this handle, and it is closed once on drop.
                    Ok(handle) => unsafe { Owned::new(handle) },
                    Err(_) => {
                        results.push((wanted, read(self, Found::Gone)));
                        continue;
                    }
                };
                let flags = EvtSeekRelativeToBookmark.0 | EvtSeekStrict.0;
                // SAFETY: `seeker` and `bookmark` are live handles.
                if let Err(error) = unsafe { EvtSeek(seeker, 0, Some(*bookmark), None, flags) } {
                    let error = source_error(error);
                    if !is_gone(&error) {
                        return Err(error);
                    }
                    results.push((wanted, read(self, Found::Gone)));
                    continue;
                }
                match next_events(seeker, numbers.len() - ix) {
                    Ok(events) => {
                        for (at, event) in events.into_iter().enumerate() {
                            match render_system(*self.context, &event, &mut self.buffer, false) {
                                Some(line) => queued.push_back((event, line.number, line.source)),
                                // The first is the one that was asked: it is there.
                                None if at == 0 => problem = Some(unexpected().into()),
                                None => {}
                            }
                        }
                    }
                    Err(error) => problem = Some(Problem::from(error)),
                }
            }

            let found = queued.pop_front().filter(|(_, number, _)| *number == wanted);
            let value = match (&found, &problem) {
                (Some((event, _, source)), _) => read(self, Found::Event { event, source, origin }),
                (None, Some(problem)) => read(self, Found::Unknown(problem)),
                (None, None) => read(self, Found::Gone),
            };
            results.push((wanted, value));
        }
        Ok(results)
    }

    /// Whose descriptions of the sources are to be used for the events of this origin: a saved log can have its own.
    fn describer(&self, origin: usize) -> usize {
        if self.origins.get(origin).is_some_and(|origin| origin.is_file) { origin } else { usize::MAX }
    }

    fn with_publisher<R>(
        &mut self,
        describer: usize,
        source: &str,
        use_handle: impl FnOnce(Result<EVT_HANDLE, &Problem>) -> R,
    ) -> R {
        if source.is_empty() {
            let problem = Problem { code: 0, message: "No source.".into() };
            return use_handle(Err(&problem));
        }
        let known = self.publishers.entry(describer).or_default();
        if !known.contains_key(source) {
            let opened = open_publisher(source, self.origins.get(describer).map(|origin| &*origin.path));
            if known.len() < MAX_PUBLISHERS {
                known.insert(source.to_owned(), opened);
            } else {
                return match &opened {
                    Ok(publisher) => use_handle(Ok(**publisher)),
                    Err(problem) => use_handle(Err(problem)),
                };
            }
        }
        match known.get(source) {
            Some(Ok(publisher)) => use_handle(Ok(**publisher)),
            Some(Err(problem)) => use_handle(Err(problem)),
            None => {
                let problem = Problem { code: 0, message: "No source.".into() };
                use_handle(Err(&problem))
            }
        }
    }

    fn format_sentence(&mut self, event: &Event, source: &str, origin: usize) -> RawSentence {
        self.with_publisher(self.describer(origin), source, |publisher| match publisher {
            Ok(publisher) => format_with(publisher, event),
            Err(problem) => RawSentence::Missing(problem.clone()),
        })
    }

    fn read_raw_event(&mut self, event: &Event, source: &str, origin: usize) -> RawEventRead {
        let xml = match event.xml() {
            Ok(xml) => xml,
            Err(error) => return RawEventRead::Failed(error.into()),
        };
        let sentence = self.format_sentence(event, source, origin);
        let numbers = NAMED_BY.map(|name| number_in(&xml, name));
        let Names { level, task, opcode, keywords } = self.names_of(event, source, origin, numbers);
        RawEventRead::Ready(Box::new(RawEvent {
            xml,
            sentence,
            level_name: level,
            task_name: task,
            opcode_name: opcode,
            keyword_names: keywords,
        }))
    }

    /// `numbers`: those of [`NAMED_BY`]. Windows repeats the first name of each kind that it gave with a handle also for the
    /// events that have another, so each group of numbers needs a new handle.
    fn names_of(
        &mut self,
        event: &Event,
        source: &str,
        origin: usize,
        numbers: [Option<u64>; NAMED_BY.len()],
    ) -> Names {
        let describer = self.describer(origin);
        let key = (describer, source.to_owned(), numbers);
        if let Some(names) = self.names.get(&key) {
            return names.clone();
        }
        let file = self.origins.get(describer).map(|origin| &*origin.path);
        let opened = if source.is_empty() { None } else { open_publisher(source, file).ok() };
        let names = opened.map(|publisher| Names {
            level: format_name(*publisher, event, EvtFormatMessageLevel),
            task: format_name(*publisher, event, EvtFormatMessageTask),
            opcode: format_name(*publisher, event, EvtFormatMessageOpcode),
            keywords: format_keywords(*publisher, event),
        });
        let names = names.unwrap_or_default();
        if self.names.len() < MAX_NAMES {
            self.names.insert(key, names.clone());
        }
        names
    }
}

/// `file`: a saved log. Windows looks first in the descriptions saved next to it, then in those of this PC.
fn open_publisher(source: &str, file: Option<&str>) -> Result<Owned<EVT_HANDLE>, Problem> {
    let name = HSTRING::from(source);
    let file = file.map(HSTRING::from);
    let path = file.as_ref().map_or(PCWSTR::null(), |file| PCWSTR(file.as_ptr()));
    // SAFETY: `name` and `file` live until the end of the call. Null path uses the registered publisher metadata.
    let handle = unsafe { EvtOpenPublisherMetadata(None, &name, path, 0, 0) }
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
    read_units(unsafe { variant.Anonymous.StringVal }.0, buf_start, buf_end)
}

/// The text at `ptr`, which Windows wrote inside `[buf_start, buf_end)` of a buffer that is still there. `None` if it is not
/// inside it.
fn read_units(ptr: *const u16, buf_start: usize, buf_end: usize) -> Option<String> {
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

    /// With one handle for all the events Windows repeats the first name. The list that the source declares is another way to
    /// know them.
    #[test]
    fn the_names_of_an_event_are_its_own() {
        let mut channel = Channel::open("System", LogKind::Admin, true, None).unwrap();
        let lines = channel.next(2_000).unwrap().lines;
        let mut declared: HashMap<String, Vec<RawTask>> = HashMap::new();
        for line in &lines {
            let more = line.more.as_deref().unwrap();
            let Some(task) = more.task else { continue };
            let tasks = declared.entry(line.source.clone()).or_insert_with(|| {
                publisher_details(&line.source).map(|details| details.tasks).unwrap_or_default()
            });
            let known = tasks.iter().find(|known| known.value == task);
            if let (Some(known), Some(name)) = (known, &more.task_name) {
                assert_eq!(*name, known.name, "{} {}", line.source, line.id);
            }
        }
        let numbers: Vec<u64> = lines.iter().take(300).map(|line| line.number).collect();
        for (number, read) in channel.events(&numbers).unwrap() {
            let RawEventRead::Ready(event) = read else { continue };
            let line = lines.iter().find(|line| line.number == number).unwrap();
            let more = line.more.as_deref().unwrap();
            let of_event = (&event.task_name, &event.opcode_name, &event.keyword_names);
            let of_line = (&more.task_name, &more.opcode_name, &more.keyword_names);
            assert_eq!(of_event, of_line, "{} {}", line.source, line.id);
        }
    }

    #[test]
    fn the_numbers_of_an_event_are_those_of_windows() {
        let xml = "<Event><System><EventID Qualifiers='16384'>7036</EventID><EventRecordID>9</EventRecordID><Task>3</Task>\
                   <Keywords>0x8080000000000000</Keywords></System><EventData><Data><Level>5</Level></Data></EventData></Event>";
        assert_eq!(number_in(xml, "EventID"), Some(7036));
        assert_eq!(number_in(xml, "Task"), Some(3));
        assert_eq!(number_in(xml, "Keywords"), Some(0x8080_0000_0000_0000));
        assert_eq!(number_in(xml, "Level"), None);
        assert_eq!(number_in("<Event><System><Task/></System></Event>", "Task"), None);
    }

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

    fn in_order(numbering: &mut Numbering, records: &[(usize, bool, u64)]) -> Vec<Option<u64>> {
        records.iter().map(|(origin, is_file, record)| numbering.number(*origin, *is_file, *record)).collect()
    }

    #[test]
    fn the_numbers_of_one_log_stay_those_of_windows() {
        let mut numbering = Numbering::of_log();
        assert_eq!(numbering.number(0, false, 7), Some(7));
        assert_eq!(numbering.number(0, false, u64::MAX), Some(u64::MAX));
    }

    #[test]
    fn the_events_of_a_view_have_different_numbers_always_the_same() {
        // Two logs and a file between them, where 5 is three times.
        let events = [
            (0, false, 5),
            (1, true, 5),
            (2, false, 5),
            (1, true, 5),
            (1, true, 9),
            (0, false, 4),
            (1, true, 5),
        ];
        let mut numbering = Numbering::of_many(3);
        let numbers = in_order(&mut numbering, &events);
        let high = |high: u64, record: u64| Some((high << 48) | record);
        assert_eq!(
            numbers,
            [high(0, 5), high(1, 5), high(2, 5), high(4, 5), high(1, 9), high(0, 4), high(7, 5)]
        );
        assert_eq!(in_order(&mut Numbering::of_many(3), &events), numbers);
        for (number, (origin, _, record)) in numbers.iter().zip(events) {
            let split = numbering.split(number.unwrap());
            assert_eq!((split.0, split.2), (origin, record));
        }
        // One more event in a log does not change the numbers of the others.
        let later: Vec<_> = [(0, false, 6)].into_iter().chain(events).collect();
        assert_eq!(in_order(&mut Numbering::of_many(3), &later)[1..], numbers);
    }

    #[test]
    fn numbers_that_come_back_in_a_file() {
        let mut numbering = Numbering::of_many(1);
        let records = [9, 8, 7, 9, 8, 20, 21, 7, 9, 6];
        let numbers: Vec<u64> =
            records.iter().map(|record| numbering.number(0, true, *record).unwrap()).collect();
        let times: Vec<u64> = numbers.iter().map(|number| number >> 48).collect();
        assert_eq!(times, [0, 0, 0, 1, 1, 0, 0, 1, 2, 0]);
        for (position, number) in numbers.iter().enumerate() {
            assert_eq!(numbering.position(*number), Some(position as u64));
        }
        assert_eq!(numbering.position((3 << 48) | 9), None);
    }

    #[test]
    fn a_long_file_takes_little_memory_and_what_cannot_be_read_keeps_its_place() {
        let mut places = Places::default();
        (1..=10_000).rev().for_each(|record| assert_eq!(places.add(record), 0));
        assert_eq!(places.runs.len(), 1);
        places.skip();
        assert_eq!(places.add(0), 0);
        assert_eq!((places.runs.len(), places.position(0, 0)), (2, Some(10_001)));
        assert_eq!(places.position(0, 10_000), Some(0));
        // A file made on purpose, with always the same number.
        let mut same = Places::default();
        (0..70_000).for_each(|times| assert_eq!(same.add(5), times));
        assert_eq!(numbered(65_535, 5), None);
        assert_eq!(numbered(0, 1 << 48), None);
    }

    #[test]
    fn a_view_says_who_refused_and_fails_only_if_all_did() {
        let origins = ["System", "Security", r"file://C:\a.evtx"].map(Origin::new);
        let answer = |name: &str, code| (name.to_owned(), code);
        let some = [answer("system", 0), answer("Security", 5), answer(r"C:\a.evtx", 1287)];
        let refused = refused_logs(&some, &origins).unwrap();
        let names: Vec<_> = refused.iter().map(|(name, problem)| (&**name, problem.code)).collect();
        assert_eq!(names, [("Security", 5), (r"file://C:\a.evtx", 1287)]);
        assert_eq!(refused_logs(&some[1..2], &origins), Err(SourceError::Denied));
        let Err(SourceError::Failed(why)) = refused_logs(&some[1..], &origins) else { panic!() };
        assert_eq!(why.code, 1287);
        let wrong = [answer("System", 15001)];
        assert!(matches!(refused_logs(&wrong, &origins), Err(SourceError::InvalidQuery(_))));
        assert_eq!(refused_logs(&[], &origins), Ok(Vec::new()));
    }

    #[test]
    fn a_file_is_recognized_however_its_path_is_written() {
        let origin = Origin::new("file://C:/Logs/a.evtx");
        assert!(origin.is_called(r"c:\logs\A.evtx"));
        assert!(origin.is_called(r"FILE://C:\Logs\a.evtx"));
        assert!(!origin.is_called(r"C:\Logs\b.evtx"));
        assert!(!origin.is_called(r"C:\Logs\a.evt"));
    }

    const TWO_LOGS: &str = "<QueryList><Query Id='0' Path='System'><Select Path='System'>*</Select>\
        <Select Path='Application'>*</Select></Query></QueryList>";

    #[test]
    fn a_view_gives_back_the_events_of_the_right_log() {
        let names = ["System".to_owned(), "Application".to_owned()];
        let mut view = Channel::open_view(&names, LogKind::Admin, true, TWO_LOGS).unwrap();
        assert_eq!(view.refused(), &Ok(Vec::new()));
        let lines = view.next(300).unwrap().lines;
        assert!(!lines.is_empty());
        let mut numbers: Vec<u64> = lines.iter().map(|line| line.number).collect();
        let asked: Vec<u64> = numbers.iter().copied().step_by(7).collect();
        for ((number, read), line) in view.events(&asked).unwrap().into_iter().zip(lines.iter().step_by(7)) {
            assert_eq!(number, line.number);
            // Windows can delete the oldest while they are read.
            let RawEventRead::Ready(raw) = read else { continue };
            let log = &names[(number >> 48) as usize];
            assert!(raw.xml.contains(&format!("<EventRecordID>{}<", number & RECORD_MASK)), "{}", raw.xml);
            assert_eq!(line.more.as_ref().unwrap().channel.as_ref(), Some(log));
        }
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers.len(), lines.len());
        // The third origin does not exist, nor does the same event twice.
        assert_eq!(view.events(&[(2 << 48) | 1]).unwrap()[0].1, RawEventRead::Gone);
    }

    #[test]
    fn a_view_of_logs_that_do_not_exist_is_an_error() {
        let query = "<QueryList><Query Id='0' Path='No-Such-Log'><Select Path='No-Such-Log'>*</Select></Query></QueryList>";
        let view = Channel::open_view(&["No-Such-Log".to_owned()], LogKind::Admin, false, query);
        assert!(view.is_err());
    }

    #[test]
    fn a_file_that_is_not_a_log_is_an_error_in_words() {
        for (name, bytes) in [
            ("text.evtx", &b"not a log"[..]),
            ("empty.evtx", &b""[..]),
            ("text.etl", &b"not a log"[..]),
            ("head.evt", &b"0\0\0\0LfLe"[..]),
        ] {
            let file = std::env::temp_dir().join(format!("rsvc-lines-{}-{name}", std::process::id()));
            std::fs::write(&file, bytes).unwrap();
            let path = file.to_string_lossy().into_owned();
            let opened = Channel::open_file(&path, LogKind::Operational, false, None).map(|_| ());
            let info = file_info(&path);
            std::fs::remove_file(&file).unwrap();
            assert!(
                matches!(&opened, Err(SourceError::Failed(why)) if !why.message.is_empty()),
                "{opened:?}"
            );
            assert!(info.is_err(), "{name}: {info:?}");
        }
        let missing = std::env::temp_dir().join("rsvc-no-such-log.evtx");
        assert_eq!(file_info(&missing.to_string_lossy()), Err(SourceError::NotFound));
    }
}
