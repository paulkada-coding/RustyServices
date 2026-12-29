//! Lets Windows say that a log has new events, without asking it again and again. It only reads.

use crate::{
    error::{file_error, source_error},
    event_lines::{Numbering, Origin, origin_of, query_answers, refused_logs, render_system},
    event_log::{Event, PATIENCE},
};
use rsvc_core::source::SourceError;
use std::{sync::Arc, thread::JoinHandle};
use windows::{
    Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, HANDLE, WAIT_FAILED, WAIT_OBJECT_0},
        System::{
            EventLog::{
                EVT_HANDLE, EvtCreateRenderContext, EvtNext, EvtRenderContextSystem, EvtSubscribe,
                EvtSubscribeToFutureEvents, EvtSubscribeTolerateQueryErrors,
            },
            Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject},
        },
    },
    core::{Error, HSTRING, Owned, PCWSTR},
};

const TOGETHER: usize = 64;
/// In place of the number of an event that could not be read: it is new all the same.
pub const UNKNOWN_NUMBER: u64 = u64::MAX;

/// A signal between threads. Waiting for it turns it off.
struct Signal(Owned<HANDLE>);

// SAFETY: Windows lets any thread use and close a handle, also more than one at the same time.
unsafe impl Send for Signal {}
// SAFETY: as above.
unsafe impl Sync for Signal {}

impl Signal {
    fn new(is_on: bool) -> Result<Self, SourceError> {
        // SAFETY: no pointer is passed, and the handle is closed once.
        unsafe {
            Ok(Self(Owned::new(CreateEventW(None, false, is_on, PCWSTR::null()).map_err(source_error)?)))
        }
    }
}

/// The new events of a log, until it is dropped.
pub struct Watch {
    stop: Arc<Signal>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    /// `arrived` is called, from another thread, with the numbers of the events written from now on, and once
    /// with an error if Windows stops saying it. It must not block.
    ///
    /// `query` as in [`crate::event_lines::Channel::open`]. Analytic and debug logs cannot be watched.
    pub fn start(
        name: &str,
        query: Option<&str>,
        arrived: impl FnMut(Result<Vec<u64>, SourceError>) + Send + 'static,
    ) -> Result<Self, SourceError> {
        // The XML of a filter already names the log.
        let path = query.is_none().then_some(name);
        Self::subscribe(path, query.unwrap_or("*"), None, arrived)
    }

    /// The same for several logs, with `names` and `query` as in [`crate::event_lines::Channel::open_view`], and the same numbers.
    /// A log that refuses, or a saved one, where nothing new can arrive, does not stop the others. An error if all refuse.
    pub fn start_view(
        names: &[String],
        query: &str,
        arrived: impl FnMut(Result<Vec<u64>, SourceError>) + Send + 'static,
    ) -> Result<Self, SourceError> {
        let origins: Vec<Origin> = names.iter().map(|name| Origin::new(name)).collect();
        Self::subscribe(None, query, Some(origins), arrived)
    }

    /// `origins`: those of a view.
    fn subscribe(
        path: Option<&str>,
        query: &str,
        origins: Option<Vec<Origin>>,
        mut arrived: impl FnMut(Result<Vec<u64>, SourceError>) + Send + 'static,
    ) -> Result<Self, SourceError> {
        // On from the start: Windows turns it on again only after a read that found nothing more.
        let signal = Signal::new(true)?;
        let stop = Arc::new(Signal::new(false)?);
        let path = path.map(HSTRING::from);
        let text = HSTRING::from(query);
        let tolerate = if origins.is_some() { EvtSubscribeTolerateQueryErrors.0 } else { 0 };
        let name = path.as_ref().map_or(PCWSTR::null(), |path| PCWSTR(path.as_ptr()));
        // SAFETY: the texts live until the end of the calls, and the signal longer than the subscription: see
        // `Subscription`. Each handle is closed once.
        let news = unsafe {
            let flags = EvtSubscribeToFutureEvents.0 | tolerate;
            let news = EvtSubscribe(None, Some(*signal.0), name, &text, None, None, None, flags);
            Owned::new(news.map_err(source_error)?)
        };
        if let Some(origins) = &origins {
            refused_logs(&query_answers(*news)?, origins)?;
        }
        // SAFETY: `None` with `EvtRenderContextSystem` requests all system properties.
        let context = unsafe {
            Owned::new(EvtCreateRenderContext(None, EvtRenderContextSystem.0).map_err(source_error)?)
        };
        let numbering = origins.map(|origins| (Numbering::of_many(origins.len()), origins));
        let mut subscription = Subscription { news, context, signal, numbering };
        let until = stop.clone();
        let thread = std::thread::Builder::new()
            .name("event-watch".into())
            .spawn(move || {
                if let Err(error) = subscription.follow(&until, &mut arrived) {
                    arrived(Err(error));
                }
            })
            .map_err(|error| file_error(&error))?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the handle is live. If the thread has already ended, nobody waits for it.
        let _ = unsafe { SetEvent(*self.stop.0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The fields are closed in this order: the signal has to live longer than who turns it on.
struct Subscription {
    news: Owned<EVT_HANDLE>,
    context: Owned<EVT_HANDLE>,
    signal: Signal,
    /// For a view.
    numbering: Option<(Numbering, Vec<Origin>)>,
}

impl Subscription {
    /// Until `stop`. Between a signal and the next it does nothing.
    fn follow(
        &mut self,
        stop: &Signal,
        arrived: &mut impl FnMut(Result<Vec<u64>, SourceError>),
    ) -> Result<(), SourceError> {
        let mut buffer = vec![0u64; 1024];
        loop {
            // SAFETY: both handles are live. The first in the list has precedence.
            let woken = unsafe { WaitForMultipleObjects(&[*stop.0, *self.signal.0], false, INFINITE) };
            if woken == WAIT_OBJECT_0 {
                return Ok(());
            }
            if woken == WAIT_FAILED {
                return Err(source_error(Error::from_thread()));
            }
            loop {
                let numbers = self.next(&mut buffer)?;
                if numbers.is_empty() {
                    break;
                }
                arrived(Ok(numbers));
                // A log where a program writes without pause would never let it end.
                // SAFETY: the handle is live.
                if unsafe { WaitForSingleObject(*stop.0, 0) } == WAIT_OBJECT_0 {
                    return Ok(());
                }
            }
        }
    }

    /// The numbers of some new events. None: there are no more for now.
    fn next(&mut self, buffer: &mut Vec<u64>) -> Result<Vec<u64>, SourceError> {
        let mut handles = [0isize; TOGETHER];
        let mut returned = 0;
        // SAFETY: the subscription is live, and the length of the array is passed with it.
        let next = unsafe { EvtNext(*self.news, &mut handles, PATIENCE, 0, &mut returned) };
        // SAFETY: Windows returned `returned` valid event handles; each is wrapped so it is closed once.
        let events: Vec<Event> = handles[..(returned as usize).min(TOGETHER)]
            .iter()
            .map(|handle| Event { event: unsafe { Owned::new(EVT_HANDLE(*handle)) } })
            .collect();
        match next {
            Err(error) if error.code() != ERROR_NO_MORE_ITEMS.to_hresult() => Err(source_error(error)),
            _ => {
                Ok(events.iter().map(|event| self.number(event, buffer).unwrap_or(UNKNOWN_NUMBER)).collect())
            }
        }
    }

    fn number(&mut self, event: &Event, buffer: &mut Vec<u64>) -> Option<u64> {
        let record = render_system(*self.context, event, buffer, false)?.number;
        match &mut self.numbering {
            None => Some(record),
            Some((numbering, origins)) => numbering.number(origin_of(event, origins)?, false, record),
        }
    }
}

/// Read-only, on the PC where they run.
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Nobody writes on purpose, so what arrives is not checked: only that it starts, and ends at once.
    #[test]
    fn starts_and_ends_without_waiting_for_an_event() {
        let start = Instant::now();
        for query in [
            None,
            Some(
                "<QueryList><Query Id='0' Path='System'><Select Path='System'>*[System[Level=1]]</Select></Query></QueryList>",
            ),
        ] {
            let watch =
                Watch::start("System", query, |arrived| assert!(arrived.is_ok(), "{arrived:?}")).unwrap();
            drop(watch);
        }
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_view_is_watched_even_if_one_of_its_logs_refuses() {
        let query = |names: [&str; 2]| {
            let selects = names.map(|name| format!("<Select Path='{name}'>*</Select>")).concat();
            format!("<QueryList><Query Id='0' Path='{}'>{selects}</Query></QueryList>", names[0])
        };
        let start = |names: [&str; 2]| {
            Watch::start_view(&names.map(String::from), &query(names), |arrived| {
                assert!(arrived.is_ok(), "{arrived:?}")
            })
        };
        assert!(start(["System", "Application"]).is_ok());
        assert!(start(["System", "No-Such-Log-Of-RustyWinAdmin"]).is_ok());
        assert!(start(["No-Such-Log-Of-RustyWinAdmin", "Nor-This-One"]).is_err());
    }

    #[test]
    fn a_log_that_does_not_exist_is_refused() {
        assert!(Watch::start("No-Such-Log-Of-RustyWinAdmin", None, |_| {}).is_err());
        assert!(Watch::start("System", Some("not a query"), |_| {}).is_err());
    }
}
