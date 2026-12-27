//! Reads the list of Windows event logs, their settings, blocks of event lines (without XML) and sentences by
//! bookmark. It only reads: no function here writes, clears, enables or exports a log.

use crate::{
    error::source_error,
    event_log::{self, Event, LONGEST_SENTENCE, LONGEST_XML, PATIENCE},
};
use rsvc_core::{
    logs::{LogInfo, LogKind},
    model::Loadable,
    source::{Problem, SourceError},
};
use std::collections::{HashMap, VecDeque};
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS},
        System::EventLog::{
            EVT_HANDLE, EVT_SYSTEM_PROPERTY_ID, EVT_VARIANT, EvtChannelConfigEnabled, EvtChannelConfigType,
            EvtChannelTypeAdmin, EvtChannelTypeAnalytic, EvtChannelTypeDebug, EvtChannelTypeOperational,
            EvtCreateBookmark, EvtCreateRenderContext, EvtFormatMessage, EvtFormatMessageEvent,
            EvtGetChannelConfigProperty, EvtGetLogInfo, EvtLogNumberOfLogRecords, EvtNext,
            EvtNextChannelPath, EvtOpenChannelConfig, EvtOpenChannelEnum, EvtOpenChannelPath, EvtOpenLog,
            EvtOpenPublisherMetadata, EvtQuery, EvtQueryChannelPath, EvtQueryForwardDirection,
            EvtQueryReverseDirection, EvtRender, EvtRenderContextSystem, EvtRenderEventValues, EvtSeek,
            EvtSeekRelativeToBookmark, EvtSeekStrict, EvtSystemEventID, EvtSystemEventRecordId,
            EvtSystemKeywords, EvtSystemLevel, EvtSystemProviderName, EvtSystemTimeCreated,
            EvtVarTypeBoolean, EvtVarTypeByte, EvtVarTypeFileTime, EvtVarTypeHexInt64, EvtVarTypeInt64,
            EvtVarTypeNull, EvtVarTypeString, EvtVarTypeUInt16, EvtVarTypeUInt32, EvtVarTypeUInt64,
        },
    },
    core::{HSTRING, Owned, PCWSTR},
};

/// How many event handles are taken from Windows in one call.
const TOGETHER: usize = 64;
/// Maximum buffer size for `EvtRender(EvtRenderEventValues)`, in bytes.
const MAX_VALUES_BYTES: usize = 1024 * 1024;
/// Maximum length of a channel name in UTF-16 units.
const MAX_CHANNEL_NAME: usize = 4096;
/// Maximum number of publisher metadata handles (and failures) cached while a log is open.
const MAX_PUBLISHERS: usize = 200;

/// Raw system properties of one event, before local-time conversion and string interning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawLine {
    pub number: u64,
    pub file_time: u64,
    pub level: u8,
    pub keywords: u64,
    pub source: String,
    pub id: u32,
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

/// An open event log result set, with a second result set and publisher cache for formatting sentences.
pub struct Channel {
    name: String,
    flags: u32,
    results: Owned<EVT_HANDLE>,
    context: Owned<EVT_HANDLE>,
    seeker: Option<Owned<EVT_HANDLE>>,
    buffer: Vec<u64>,
    publishers: HashMap<String, Result<Owned<EVT_HANDLE>, Problem>>,
    pending_error: Option<SourceError>,
}

impl Channel {
    pub fn open(name: &str, kind: LogKind) -> Result<Self, SourceError> {
        let direction = if kind.is_direct() { EvtQueryForwardDirection } else { EvtQueryReverseDirection };
        let flags = EvtQueryChannelPath.0 | direction.0;
        let path = HSTRING::from(name);
        let query = HSTRING::from("*");
        // SAFETY: both strings live until the end of the call.
        let results = unsafe { Owned::new(EvtQuery(None, &path, &query, flags).map_err(source_error)?) };
        // SAFETY: `None` with `EvtRenderContextSystem` requests all system properties.
        let context = unsafe {
            let context = EvtCreateRenderContext(None, EvtRenderContextSystem.0).map_err(source_error)?;
            Owned::new(context)
        };
        Ok(Self {
            name: name.into(),
            flags,
            results,
            context,
            seeker: None,
            buffer: vec![0u64; 1024],
            publishers: HashMap::new(),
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
            for event in &events {
                match render_system(*self.context, event, &mut self.buffer) {
                    Some(line) => lines.push(line),
                    None => unreadable += 1,
                }
            }
        }
        Ok(RawBlock { lines, unreadable, is_end })
    }

    /// Formats sentences for the given event record numbers, in the order asked. Never fails as a whole for one
    /// event.
    pub fn sentences(&mut self, numbers: &[u64]) -> Result<Vec<(u64, RawSentence)>, SourceError> {
        if numbers.is_empty() {
            return Ok(Vec::new());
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
                        results.push((wanted, RawSentence::Gone));
                        continue;
                    }
                };
                let flags = EvtSeekRelativeToBookmark.0 | EvtSeekStrict.0;
                // SAFETY: `seeker` and `bookmark` are live handles.
                if unsafe { EvtSeek(seeker, 0, Some(*bookmark), None, flags) }.is_err() {
                    results.push((wanted, RawSentence::Gone));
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
                    results.push((wanted, RawSentence::Gone));
                    continue;
                }
                for event in events {
                    if let Some(line) = render_system(*self.context, &event, &mut self.buffer) {
                        queued.push_back((event, line.number, line.source));
                    }
                }
            }

            if let Some((event, _, source)) = queued.pop_front().filter(|(_, number, _)| *number == wanted) {
                let sentence = self.format_sentence(&event, &source);
                results.push((wanted, sentence));
            } else {
                results.push((wanted, RawSentence::Gone));
            }
        }
        Ok(results)
    }

    fn format_sentence(&mut self, event: &Event, source: &str) -> RawSentence {
        if source.is_empty() {
            return RawSentence::Missing(Problem { code: 0, message: "No source.".into() });
        }
        if !self.publishers.contains_key(source) {
            let opened = open_publisher(source);
            if self.publishers.len() < MAX_PUBLISHERS {
                self.publishers.insert(source.to_owned(), opened);
            } else {
                return match opened {
                    Ok(publisher) => format_with(*publisher, event),
                    Err(problem) => RawSentence::Missing(problem),
                };
            }
        }
        match self.publishers.get(source) {
            Some(Ok(publisher)) => format_with(**publisher, event),
            Some(Err(problem)) => RawSentence::Missing(problem.clone()),
            None => RawSentence::Missing(Problem { code: 0, message: "No source.".into() }),
        }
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
        Ok(text) => RawSentence::Text(cut_chars(text, LONGEST_SENTENCE)),
        Err(error) => RawSentence::Missing(error.into()),
    }
}

fn cut_chars(text: String, longest: usize) -> String {
    match text.char_indices().nth(longest) {
        Some((byte_ix, _)) => text[..byte_ix].to_owned(),
        None => text,
    }
}

/// Renders the system properties of `event` into `buffer`, growing it up to 1 MB if needed.
fn render_system(context: EVT_HANDLE, event: &Event, buffer: &mut Vec<u64>) -> Option<RawLine> {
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
    let get = |id: EVT_SYSTEM_PROPERTY_ID| values.get(id.0 as usize);

    let source = read_string(get(EvtSystemProviderName)?, buf_start, buf_end)?;
    let id = read_event_id(get(EvtSystemEventID)?)?;
    let level = read_level(get(EvtSystemLevel)?)?;
    let keywords = read_keywords(get(EvtSystemKeywords)?)?;
    let number = read_u64(get(EvtSystemEventRecordId)?)?;
    let file_time = read_file_time(get(EvtSystemTimeCreated)?)?;

    Some(RawLine { number, file_time, level, keywords, source, id })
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

        let mut channel = Channel::open("System", LogKind::Admin).unwrap();
        let block = channel.next(10).unwrap();
        assert!(!block.lines.is_empty());
        assert!(block.lines.is_sorted_by_key(|line| std::cmp::Reverse(line.number)));

        let numbers: Vec<u64> = block.lines.iter().take(3).map(|line| line.number).collect();
        let mut asked = numbers.clone();
        asked.push(u64::MAX);
        let sentences = channel.sentences(&asked).unwrap();
        assert_eq!(sentences.len(), asked.len());
        assert_eq!(sentences.last(), Some(&(u64::MAX, RawSentence::Gone)));
    }
}
