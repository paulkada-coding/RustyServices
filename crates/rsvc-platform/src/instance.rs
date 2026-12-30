//! One window for each user: who opens the app again gets the window that is already there.
//!
//! The copies of the app talk through events of Windows, which say only that something happened: there is nothing to read
//! from another program, and so nothing to trust. If the first copy does not answer, the new one opens its own window.

use crate::approval::let_others_come_forward;
use std::{
    ffi::OsStr,
    io,
    os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    path::Path,
    sync::Arc,
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject},
    },
    core::HSTRING,
};

/// A first copy that has just been started may still be opening its window.
const PATIENCE: Duration = Duration::from_secs(5);

/// What who starts the app wants to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// The window as it is.
    Window,
    Services,
    Tasks,
    EventLogs,
}

impl Show {
    const ALL: [Self; 4] = [Self::Window, Self::Services, Self::Tasks, Self::EventLogs];

    /// `None`: nothing to add.
    pub fn argument(self) -> Option<&'static str> {
        match self {
            Self::Window => None,
            Self::Services => Some("--services"),
            Self::Tasks => Some("--tasks"),
            Self::EventLogs => Some("--event-logs"),
        }
    }

    pub fn from_argument(argument: Option<&OsStr>) -> Self {
        let is_it = |show: &Self| show.argument().is_some_and(|text| argument == Some(text.as_ref()));
        Self::ALL.into_iter().find(is_it).unwrap_or(Self::Window)
    }
}

/// The copy that has the window.
pub struct Instance(Arc<Events>);

struct Events {
    /// In the order of `Show::ALL`.
    requests: [OwnedHandle; 4],
    shown: OwnedHandle,
}

/// `None`: the window of another copy has come forward, and there is nothing else to do. An error means that the copies cannot
/// talk to each other, for example because one runs as administrator: then each has its window.
pub fn start(show: Show) -> io::Result<Option<Instance>> {
    start_as(&name_of(&std::env::current_exe()?), show, PATIENCE)
}

/// Each copy of the program on the disk is on its own, so that a version being developed does not open the installed one.
/// The part before the first `\` means: only for this session of this user.
fn name_of(program: &Path) -> String {
    let program = program.to_string_lossy().to_lowercase().replace('\\', "/");
    format!(r"Local\RustyWinAdmin:{program}")
}

fn start_as(name: &str, show: Show, patience: Duration) -> io::Result<Option<Instance>> {
    let (window, is_first) = event(name, "window")?;
    let requests =
        [window, event(name, "services")?.0, event(name, "tasks")?.0, event(name, "event-logs")?.0];
    let events = Events { requests, shown: event(name, "shown")?.0 };
    if !is_first {
        let_others_come_forward();
        // SAFETY: the events are open.
        let is_shown = unsafe {
            SetEvent(handle(&events.requests[show as usize]))?;
            WaitForSingleObject(handle(&events.shown), patience.as_millis() as u32) == WAIT_OBJECT_0
        };
        if is_shown {
            return Ok(None);
        }
    }
    Ok(Some(Instance(Arc::new(events))))
}

impl Instance {
    /// Calls `request` in a thread of its own, whenever the app is opened again. It has to say when it is done, with `shown`.
    pub fn listen(&self, request: impl Fn(Show) + Send + 'static) {
        let events = self.0.clone();
        thread::spawn(move || {
            loop {
                let handles = events.requests.each_ref().map(handle);
                // SAFETY: the events stay open as long as this thread.
                let which = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                match Show::ALL.get(which.0.wrapping_sub(WAIT_OBJECT_0.0) as usize) {
                    Some(show) => request(*show),
                    None => break,
                }
            }
        });
    }

    /// The window is in front: the other copy can end.
    pub fn shown(&self) {
        // SAFETY: the event is open. If it did not work, the other copy opens its own window.
        let _ = unsafe { SetEvent(handle(&self.0.shown)) };
    }
}

fn handle(event: &OwnedHandle) -> HANDLE {
    HANDLE(event.as_raw_handle())
}

/// Opens it, or makes it: the second value says so. It goes back to rest when somebody has noticed it.
fn event(name: &str, which: &str) -> io::Result<(OwnedHandle, bool)> {
    let name = HSTRING::from(format!("{name}:{which}"));
    // SAFETY: the name lives until the end of the call, and the handle is ours.
    unsafe {
        let event = CreateEventW(None, false, false, &name)?;
        let is_new = GetLastError() != ERROR_ALREADY_EXISTS;
        Ok((OwnedHandle::from_raw_handle(event.0), is_new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Instant};

    fn name(test: &str) -> String {
        name_of(Path::new(&format!(r"C:\rsvc-test\{test}\{}", std::process::id())))
    }

    #[test]
    fn what_to_show() {
        for show in Show::ALL {
            assert_eq!(Show::from_argument(show.argument().map(OsStr::new)), show);
        }
        assert_eq!(Show::from_argument(Some("--bench".as_ref())), Show::Window);
    }

    #[test]
    fn the_name_is_valid_and_each_copy_has_its_own() {
        let name = name_of(Path::new(r"C:\Program Files\RustyWinAdmin\rsvc-app.exe"));
        assert_eq!(name, r"Local\RustyWinAdmin:c:/program files/rustywinadmin/rsvc-app.exe");
    }

    #[test]
    fn a_second_copy_asks_the_first() {
        let name = name("second");
        let first = Arc::new(start_as(&name, Show::Services, PATIENCE).unwrap().expect("it is alone"));
        let (sender, received) = mpsc::channel();
        let answering = first.clone();
        first.listen(move |show| {
            sender.send(show).unwrap();
            answering.shown();
        });
        for show in [Show::Tasks, Show::Window, Show::EventLogs, Show::Services, Show::Services] {
            assert!(start_as(&name, show, PATIENCE).unwrap().is_none());
            assert_eq!(received.recv_timeout(PATIENCE).unwrap(), show);
        }
        assert!(received.try_recv().is_err(), "each request arrives once");
    }

    #[test]
    fn if_the_first_does_not_answer_the_second_opens() {
        let name = name("stuck");
        let _first = start_as(&name, Show::Window, PATIENCE).unwrap().unwrap();
        let begin = Instant::now();
        assert!(start_as(&name, Show::Tasks, Duration::from_millis(200)).unwrap().is_some());
        assert!(begin.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn after_the_first_has_ended_the_next_is_the_first() {
        let name = name("ended");
        drop(start_as(&name, Show::Window, PATIENCE).unwrap().unwrap());
        let begin = Instant::now();
        assert!(start_as(&name, Show::Window, PATIENCE).unwrap().is_some());
        assert!(begin.elapsed() < Duration::from_secs(1), "without waiting");
    }
}
