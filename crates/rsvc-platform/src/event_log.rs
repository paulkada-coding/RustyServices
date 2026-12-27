//! Reads the logs of Windows. It cannot change them: turning one on, clearing it or writing in it is not here.

use crate::error::source_error;
use rsvc_core::source::SourceError;
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS},
        System::EventLog::{
            EVT_HANDLE, EVT_VARIANT, EvtChannelConfigEnabled, EvtFormatMessage, EvtFormatMessageEvent,
            EvtGetChannelConfigProperty, EvtNext, EvtOpenChannelConfig, EvtOpenPublisherMetadata, EvtQuery,
            EvtQueryChannelPath, EvtQueryForwardDirection, EvtQueryReverseDirection, EvtRender,
            EvtRenderEventXml,
        },
    },
    core::{Error, HSTRING, Owned, PCWSTR},
};

/// The only logs that this app reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Log {
    System,
    /// Every program can write here.
    Application,
    /// The history of the Task Scheduler. Every program can write here, and Windows can keep it turned off.
    Tasks,
}

impl Log {
    fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Application => "Application",
            Self::Tasks => "Microsoft-Windows-TaskScheduler/Operational",
        }
    }
}

/// Who writes the events that this app shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writer {
    ServiceManager,
    TaskScheduler,
}

impl Writer {
    pub fn name(self) -> &'static str {
        match self {
            Self::ServiceManager => "Service Control Manager",
            Self::TaskScheduler => "Microsoft-Windows-TaskScheduler",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    OldestFirst,
    NewestFirst,
}

/// How many events are taken from Windows at a time.
const TOGETHER: usize = 64;
/// A search in a large log answers only when it finds something, or at the end.
pub(crate) const PATIENCE: u32 = 60_000;
/// In UTF-16 units. Windows does not accept larger events, but the text also has names and marks.
pub(crate) const LONGEST_XML: usize = 512 * 1024;
pub(crate) const LONGEST_SENTENCE: usize = 32 * 1024;

/// An event that is being read.
pub struct Event {
    pub(crate) event: Owned<EVT_HANDLE>,
}

/// Whether Windows writes in the log now.
pub fn is_on(log: Log) -> Result<bool, SourceError> {
    let mut value = EVT_VARIANT::default();
    let mut used = 0;
    // SAFETY: the name and the value live until the end of the calls, and the size is that of the value. The property is a yes or
    // no, so it is written inside the value itself.
    unsafe {
        let config = EvtOpenChannelConfig(None, &HSTRING::from(log.name()), 0).map_err(source_error)?;
        let config = Owned::new(config);
        let size = size_of::<EVT_VARIANT>() as u32;
        EvtGetChannelConfigProperty(*config, EvtChannelConfigEnabled, 0, size, Some(&mut value), &mut used)
            .map_err(source_error)?;
        Ok(value.Anonymous.BooleanVal.as_bool())
    }
}

/// Calls `found` for each event that satisfies `query`, at most `limit` times. `Ok(true)`: there were others.
///
/// After an error, those already found are still good.
pub fn read(
    log: Log,
    query: &str,
    order: Order,
    limit: usize,
    found: &mut dyn FnMut(&Event),
) -> Result<bool, SourceError> {
    let direction = match order {
        Order::OldestFirst => EvtQueryForwardDirection,
        Order::NewestFirst => EvtQueryReverseDirection,
    };
    let flags = EvtQueryChannelPath.0 | direction.0;
    // SAFETY: both texts live until the end of the call.
    let results = unsafe {
        let results = EvtQuery(None, &HSTRING::from(log.name()), &HSTRING::from(query), flags);
        Owned::new(results.map_err(source_error)?)
    };
    let mut left = limit;
    loop {
        // One more than what is needed says whether there are others.
        let mut handles = [0isize; TOGETHER];
        let wanted = (left + 1).min(TOGETHER);
        let mut count = 0;
        // SAFETY: the array lives until the end of the call, and its length is passed with it.
        let next = unsafe { EvtNext(*results, &mut handles[..wanted], PATIENCE, 0, &mut count) };
        // SAFETY: Windows gave these, and each is closed once.
        let events: Vec<Event> = handles[..(count as usize).min(wanted)]
            .iter()
            .map(|handle| Event { event: unsafe { Owned::new(EVT_HANDLE(*handle)) } })
            .collect();
        match next {
            Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => return Ok(false),
            Err(error) => return Err(source_error(error)),
            // It should not happen, and would never end.
            Ok(()) if events.is_empty() => return Ok(false),
            Ok(()) => {}
        }
        for event in &events {
            if left == 0 {
                return Ok(true);
            }
            left -= 1;
            found(event);
        }
    }
}

impl Event {
    /// All that it holds, as XML.
    pub fn xml(&self) -> Result<String, SourceError> {
        let mut properties = 0;
        text(LONGEST_XML, |buffer, used| {
            let size = size_of_val(buffer) as u32;
            // SAFETY: the buffer lives until the end of the call, and its size is passed with it, in bytes as it is wanted here.
            let result = unsafe {
                EvtRender(
                    None,
                    *self.event,
                    EvtRenderEventXml.0,
                    size,
                    Some(buffer.as_mut_ptr().cast()),
                    used,
                    &mut properties,
                )
            };
            *used /= 2;
            result
        })
    }

    /// The sentence that Windows shows for it, in the language of the user. It is in a library named by who wrote the event: this
    /// is why only parts of Windows can be asked.
    pub fn sentence(&self, writer: Writer) -> Result<String, SourceError> {
        // SAFETY: the name lives until the end of the call. No file: the present description of the writer is used.
        let writer = unsafe {
            let writer = EvtOpenPublisherMetadata(None, &HSTRING::from(writer.name()), PCWSTR::null(), 0, 0);
            Owned::new(writer.map_err(source_error)?)
        };
        text(LONGEST_SENTENCE, |buffer, used| {
            // SAFETY: the buffer lives until the end of the call, and its length is passed with it.
            unsafe {
                EvtFormatMessage(
                    Some(*writer),
                    Some(*self.event),
                    0,
                    None,
                    EvtFormatMessageEvent.0,
                    Some(buffer),
                    used,
                )
            }
        })
    }
}

/// `write` fills the buffer and says how long the text is, with its final zero. If the buffer is too short it is asked again.
pub(crate) fn text(
    longest: usize,
    write: impl FnMut(&mut [u16], &mut u32) -> windows::core::Result<()>,
) -> Result<String, SourceError> {
    let units = units(longest, write)?;
    let end = units.iter().position(|letter| *letter == 0).unwrap_or(units.len());
    Ok(String::from_utf16_lossy(&units[..end]))
}

/// Same as [`text`], returning the raw UTF-16 units so callers can split multi-zero strings (such as keywords).
pub(crate) fn units(
    longest: usize,
    mut write: impl FnMut(&mut [u16], &mut u32) -> windows::core::Result<()>,
) -> Result<Vec<u16>, SourceError> {
    let mut buffer = vec![0u16; 4096];
    let mut used = 0;
    if let Err(error) = write(&mut buffer, &mut used) {
        let is_short = error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult();
        if !is_short || used as usize > longest {
            return Err(source_error(error));
        }
        buffer = vec![0u16; used as usize + 1];
        write(&mut buffer, &mut used).map_err(source_error)?;
    }
    let slice = buffer.get(..used as usize).ok_or_else(|| source_error(Error::empty()))?;
    Ok(slice.to_vec())
}

/// They only read, and work on any PC.
#[cfg(test)]
mod tests {
    use super::*;

    fn count(query: &str, limit: usize) -> (usize, Result<bool, SourceError>) {
        let mut count = 0;
        let result = read(Log::System, query, Order::NewestFirst, limit, &mut |_| count += 1);
        (count, result)
    }

    #[test]
    fn the_system_log_is_always_on() {
        assert_eq!(is_on(Log::System), Ok(true));
        assert_eq!(is_on(Log::Application), Ok(true));
        assert!(is_on(Log::Tasks).is_ok(), "on some PCs it is on, on others off");
    }

    #[test]
    fn it_stops_at_the_limit_and_says_that_there_was_more() {
        // Every Windows that has started once has more than this.
        for limit in [0, 1, 63, 64, 65] {
            assert_eq!(count("*", limit), (limit, Ok(true)));
        }
        assert_eq!(count("*[System[EventID=1 and EventID=2]]", 10), (0, Ok(false)));
    }

    #[test]
    fn what_makes_no_sense_is_an_error_and_not_an_empty_answer() {
        assert!(
            matches!(count("*[System[", 10), (0, Err(SourceError::Failed(problem))) if problem.code != 0)
        );
    }

    #[test]
    fn an_event_in_xml_and_in_words() {
        let mut texts = Vec::new();
        let query = format!("*[System[Provider[@Name='{}']]]", Writer::ServiceManager.name());
        read(Log::System, &query, Order::OldestFirst, 3, &mut |event| {
            texts.push((event.xml(), event.sentence(Writer::ServiceManager)));
        })
        .unwrap();
        for (xml, sentence) in texts {
            let xml = xml.unwrap();
            assert!(xml.starts_with("<Event ") && xml.ends_with("</Event>"), "{xml}");
            assert!(!sentence.unwrap().is_empty());
        }
    }

    #[test]
    fn a_text_longer_than_the_buffer() {
        let long: Vec<u16> = vec![u16::from(b'x'); 9000];
        let write = |buffer: &mut [u16], used: &mut u32| {
            *used = long.len() as u32 + 1;
            let Some(buffer) = buffer.get_mut(..=long.len()) else {
                return Err(ERROR_INSUFFICIENT_BUFFER.to_hresult().into());
            };
            buffer[..long.len()].copy_from_slice(&long);
            Ok(())
        };
        assert_eq!(text(10_000, write).unwrap().len(), 9000);
        assert!(text(5000, write).is_err());
    }
}
