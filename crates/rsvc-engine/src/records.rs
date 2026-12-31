//! When the logs of Windows are read: only for the selected entry, and never on a timer. As in [`plan`](crate::plan), no threads
//! and no waiting here.

use rsvc_core::{
    events::{Records, ServiceInLogs},
    model::{Loadable, Recorded, TaskPath},
    row::EntryId,
    source::SourceError,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Who moves through the list with the arrows does not stay this long on an entry.
const PAUSE: Duration = Duration::from_millis(300);
/// An entry that goes on changing is not read more often than this.
const REST: Duration = Duration::from_secs(10);
/// Two parts of Windows write about the same failure, and an event can take a moment to be in the log.
const SETTLE: Duration = Duration::from_secs(3);

pub enum EventJob {
    Service(ServiceInLogs),
    Task(TaskPath),
}

pub struct EventReply(pub EntryId, pub Result<Records, SourceError>);

/// The reading of the logs for one entry at a time.
#[derive(Default)]
pub struct Recording {
    shown: Option<Recorded>,
    /// When to read. `None`: there is no reason to.
    due: Option<Instant>,
    /// The last time that it was asked.
    asked: Option<Instant>,
    in_flight: bool,
}

impl Recording {
    pub fn shown(&self) -> Option<&Recorded> {
        self.shown.as_ref()
    }

    /// Whether what is shown changed.
    pub fn select(&mut self, entry: Option<&EntryId>, now: Instant) -> bool {
        // Windows records nothing about the startup apps, and the logs have a tab of their own.
        let entry = entry.filter(|entry| !matches!(entry, EntryId::Startup(_) | EntryId::Log(_)));
        if self.shown.as_ref().map(|shown| &shown.entry) == entry {
            return false;
        }
        self.due = entry.map(|_| now + PAUSE);
        self.asked = None;
        self.shown = entry.map(|entry| Recorded { entry: entry.clone(), records: Loadable::Pending });
        true
    }

    /// The user asked for it, or changed the entry.
    pub fn read_now(&mut self, now: Instant) {
        if self.shown.is_some() {
            self.due = Some(now);
        }
    }

    /// Something about this entry is not as before: there may be something new to read.
    pub fn entry_changed(&mut self, entry: &EntryId, now: Instant) {
        if self.shown.as_ref().is_some_and(|shown| shown.entry == *entry) {
            let rested = self.asked.map_or(now, |asked| (now + SETTLE).max(asked + REST));
            // If it is already going to be read, it is not put off.
            self.due = Some(self.due.map_or(rested, |due| due.min(rested)));
        }
    }

    /// The entry to read now. If `ready` says that something about it is still missing, it is asked again later.
    pub fn next(
        &mut self,
        now: Instant,
        ready: impl FnOnce(&EntryId) -> Option<EventJob>,
    ) -> Option<EventJob> {
        if self.in_flight || self.due.is_none_or(|due| due > now) {
            return None;
        }
        let job = ready(&self.shown.as_ref()?.entry)?;
        self.due = None;
        self.asked = Some(now);
        self.in_flight = true;
        Some(job)
    }

    /// Whether what is shown changed. The answer about an entry that is not selected any more is thrown away.
    pub fn reply(&mut self, EventReply(entry, result): EventReply) -> bool {
        self.in_flight = false;
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.entry == entry) else { return false };
        let records = Loadable::from(result.map(Arc::new));
        let changed = shown.records != records;
        shown.records = records;
        changed
    }

    /// In the past only if something is missing that will arrive as an answer: then there is no need to wake up for it.
    pub fn wake_up(&self, now: Instant) -> Option<Instant> {
        self.due.filter(|due| !self.in_flight && *due > now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{model::ServiceName, startup::StartupId, startup::StartupPlace};

    fn task(name: &str) -> EntryId {
        EntryId::Task(TaskPath(name.into()))
    }

    fn ready(entry: &EntryId) -> Option<EventJob> {
        let EntryId::Task(path) = entry else { panic!("only tasks here") };
        Some(EventJob::Task(path.clone()))
    }

    fn is_read(recording: &mut Recording, now: Instant) -> bool {
        recording.next(now, ready).is_some()
    }

    fn nothing_since(day: u32) -> Records {
        let time = rsvc_core::time::LocalTime { year: 2026, month: 1, day, hour: 0, minute: 0 };
        Records { since: Some(time), ..Default::default() }
    }

    #[test]
    fn only_an_entry_on_which_the_user_stays() {
        let start = Instant::now();
        let mut recording = Recording::default();
        assert!(!is_read(&mut recording, start), "nothing is selected");
        assert!(recording.select(Some(&task("a")), start));
        assert!(!is_read(&mut recording, start));
        assert_eq!(recording.wake_up(start), Some(start + PAUSE));
        // The user goes on, and the pause begins again.
        assert!(recording.select(Some(&task("b")), start + PAUSE / 2));
        assert!(!is_read(&mut recording, start + PAUSE));
        let now = start + PAUSE * 2;
        let Some(EventJob::Task(path)) = recording.next(now, ready) else { panic!() };
        assert_eq!(&*path.0, "b");
        assert!(recording.shown().unwrap().records.is_pending());
        assert!(recording.reply(EventReply(task("b"), Ok(nothing_since(1)))));
        assert!(recording.shown().unwrap().records.ready().is_some());
        // The same entry again is not another selection.
        assert!(!recording.select(Some(&task("b")), now));
        assert!(!is_read(&mut recording, now + REST * 100), "there is no timer");
        assert_eq!(recording.wake_up(now), None);
        assert!(recording.select(None, now));
        assert!(recording.shown().is_none());
    }

    #[test]
    fn a_startup_app_has_no_records() {
        let mut recording = Recording::default();
        let id = StartupId { place: StartupPlace::UserRun, name: "a".into() };
        assert!(!recording.select(Some(&EntryId::Startup(id)), Instant::now()));
        assert!(recording.shown().is_none());
    }

    #[test]
    fn a_late_answer_about_another_entry_is_thrown_away() {
        let now = Instant::now();
        let mut recording = Recording::default();
        recording.select(Some(&task("a")), now);
        assert!(is_read(&mut recording, now + PAUSE));
        recording.select(Some(&task("b")), now + PAUSE);
        assert!(!is_read(&mut recording, now + PAUSE * 2), "one at a time");
        assert_eq!(recording.wake_up(now + PAUSE), None);
        assert!(!recording.reply(EventReply(task("a"), Ok(nothing_since(1)))));
        assert!(recording.shown().unwrap().records.is_pending());
        assert!(is_read(&mut recording, now + PAUSE * 2));
        assert!(recording.reply(EventReply(task("b"), Err(SourceError::Denied))));
        assert_eq!(recording.shown().unwrap().records, Loadable::Denied);
    }

    #[test]
    fn an_entry_that_changes_is_read_again_but_not_all_the_time() {
        let start = Instant::now();
        let mut recording = Recording::default();
        recording.select(Some(&task("a")), start);
        let first = start + PAUSE;
        // A change during the pause does not put it off, nor before its time.
        recording.entry_changed(&task("a"), first);
        assert!(is_read(&mut recording, first));
        recording.reply(EventReply(task("a"), Ok(nothing_since(1))));
        recording.entry_changed(&task("b"), first);
        assert_eq!(recording.wake_up(first), None, "it is another one");
        recording.entry_changed(&task("a"), first);
        assert!(!is_read(&mut recording, first));
        assert_eq!(recording.wake_up(first), Some(first + REST));
        assert!(is_read(&mut recording, first + REST));
        assert!(!recording.reply(EventReply(task("a"), Ok(nothing_since(1)))), "it says the same");
        // After a long time, only what Windows needs to finish writing.
        let later = first + REST * 9;
        recording.entry_changed(&task("a"), later);
        assert_eq!(recording.wake_up(later), Some(later + SETTLE));
        // The user does not wait.
        recording.read_now(later);
        assert!(is_read(&mut recording, later));
    }

    #[test]
    fn it_waits_for_what_is_still_missing_without_waking_up() {
        let now = Instant::now();
        let mut recording = Recording::default();
        let service = EntryId::Service(ServiceName("a".into()));
        recording.select(Some(&service), now);
        let later = now + PAUSE;
        assert!(recording.next(later, |_| None).is_none());
        assert_eq!(recording.wake_up(later), None);
        assert!(recording.next(later, |_| Some(EventJob::Task(TaskPath("x".into())))).is_some());
    }
}
