//! Decides what to read from Windows and when, and publishes the result as snapshots.
//!
//! ```text
//!  requests ──► engine thread ──► snapshots
//!                 │      ▲
//!            one job    replies
//!                 ▼      │
//!               workers (some for the tasks, 1 each for services, startup apps, origins, logs and changes)
//! ```
//!
//! A worker receives one job at a time, so what matters to the user (the selected entry, then the visible ones) can
//! always overtake the rest. The engine thread never calls Windows: a source that does not answer blocks only its
//! own worker.

mod changes;
pub mod history;
pub mod logs;
pub mod logs_work;
mod plan;
mod records;
pub mod registry;
pub mod registry_long;
pub mod registry_remembered;
mod router;
#[cfg(test)]
mod tests;
pub mod updates;

pub use logs::{Finding, LogReader, LogRequest, LogUpdate, Reading};
pub use logs_work::{LogAnswer, LogJob, LogWorker};
pub use router::Router;

use plan::{
    ChangeJob, ChangeReply, LogReply, OriginJob, OriginReply, Plan, ServiceJob, ServiceReply, StartupJob,
    StartupReply, TaskJob, TaskReply,
};
use records::{EventJob, EventReply};
use rsvc_core::{
    change::Command,
    history::Record,
    log_change::ToRead,
    logs::LogName,
    model::{Snapshot, TaskPath},
    row::EntryId,
    source::{
        Announce, ChangeSource, EventSource, HelperEvent, HistoryStore, LogStates, OriginSource,
        ProcessSource, ServiceSource, StartupSource, TaskSource,
    },
    time::LocalTime,
};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// Each source is created in the thread that uses it: those of Windows cannot move between threads.
pub struct Sources {
    pub services: Box<dyn FnOnce() -> Box<dyn ServiceSource> + Send>,
    /// Used by the same thread as the services.
    pub processes: Box<dyn FnOnce() -> Box<dyn ProcessSource> + Send>,
    pub startup: Box<dyn FnOnce() -> Box<dyn StartupSource> + Send>,
    pub origins: Box<dyn FnOnce() -> Box<dyn OriginSource> + Send>,
    pub events: Box<dyn FnOnce() -> Box<dyn EventSource> + Send>,
    /// Of the logs that a change is about.
    pub logs: Box<dyn FnOnce() -> Box<dyn LogStates> + Send>,
    pub changes: Box<dyn FnOnce(Announce) -> Box<dyn ChangeSource> + Send>,
    /// Used by the same thread as the changes.
    pub history: Box<dyn FnOnce() -> Box<dyn HistoryStore> + Send>,
    /// The local time, written in the history.
    pub clock: fn() -> LocalTime,
    pub tasks: Arc<dyn Fn() -> Box<dyn TaskSource> + Send + Sync>,
    /// How many tasks can be read at the same time.
    pub task_workers: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Shortest time between two snapshots.
    pub publish: Duration,
    /// How often the list of services is read.
    pub services: Duration,
    /// How often Windows is asked which tasks are running.
    pub running: Duration,
    /// How often the selected entry is read.
    pub selected: Duration,
    /// After this time without an answer, the user is told.
    pub stalled: Duration,
    /// Everything is read again when the user comes back after at least this time.
    pub away: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            publish: Duration::from_millis(50),
            services: Duration::from_secs(2),
            running: Duration::from_secs(10),
            selected: Duration::from_secs(5),
            stalled: Duration::from_secs(10),
            away: Duration::from_secs(60),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Reads everything again.
    Refresh,
    Select(Option<EntryId>),
    /// The entries on screen, which are read before the others.
    Show(Vec<EntryId>),
    /// The window can be seen. While it cannot, nothing is read.
    Visible(bool),
    /// The window has the focus.
    Active(bool),
    /// Makes a change that the user has confirmed. Ignored while another one is being made.
    Change(ChangeRequest),
    /// Reads again the settings of a log, which the user could change.
    Log(LogName),
    /// Has the program with administrator rights make a copy that the user can read.
    ReadLog(ToRead),
    /// Asks for administrator rights now, and keeps them for the changes to come.
    Unlock,
    /// Gives them back, as soon as the change in progress ends.
    Lock,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeRequest {
    /// Of the entry, as the user sees it.
    pub name: Arc<str>,
    pub commands: Vec<Command>,
    /// The number of the change that this one undoes.
    pub undoes: Option<u64>,
}

enum Event {
    Request(Request),
    Service(ServiceReply),
    /// A name found by a walk that is still in progress.
    TaskFound(TaskPath),
    Task(usize, TaskReply),
    Startup(StartupReply),
    Origin(OriginReply),
    Records(EventReply),
    Log(LogReply),
    Change(ChangeReply),
    Helper(HelperEvent),
    Stop,
}

/// Works until it is dropped.
pub struct Engine {
    events: Sender<Event>,
}

impl Engine {
    /// `publish` is called from the engine thread and must not block.
    pub fn start(sources: Sources, timing: Timing, publish: impl FnMut(Snapshot) + Send + 'static) -> Self {
        let (events, inbox) = channel();
        let to_engine = events.clone();
        spawn("engine", move || run(sources, timing, publish, to_engine, inbox));
        Self { events }
    }

    pub fn send(&self, request: Request) {
        // It fails only if the engine thread is gone, and then nobody can answer.
        let _ = self.events.send(Event::Request(request));
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    thread::Builder::new().name(name.into()).spawn(work).expect("Windows can create a thread");
}

fn run(
    sources: Sources,
    timing: Timing,
    mut publish: impl FnMut(Snapshot),
    events: Sender<Event>,
    inbox: Receiver<Event>,
) {
    let service_worker = start_service_worker(sources.services, sources.processes, events.clone());
    let startup_worker = start_startup_worker(sources.startup, events.clone());
    let origin_worker = start_origin_worker(sources.origins, events.clone());
    let event_worker = start_event_worker(sources.events, events.clone());
    let log_worker = start_log_worker(sources.logs, events.clone());
    let change_worker = start_change_worker(sources.changes, sources.history, sources.clock, events.clone());
    let task_workers: Vec<Sender<TaskJob>> = (0..sources.task_workers)
        .map(|ix| start_task_worker(ix, sources.tasks.clone(), events.clone()))
        .collect();
    let mut plan = Plan::new(timing, task_workers.len(), std::process::id(), Instant::now());
    loop {
        let now = Instant::now();
        while let Some(job) = plan.next_service_job(now) {
            let _ = service_worker.send(job);
        }
        while let Some((worker, job)) = plan.next_task_job(now) {
            let _ = task_workers[worker].send(job);
        }
        while let Some(job) = plan.next_startup_job(now) {
            let _ = startup_worker.send(job);
        }
        while let Some(job) = plan.next_origin_job(now) {
            let _ = origin_worker.send(job);
        }
        while let Some(job) = plan.next_event_job(now) {
            let _ = event_worker.send(job);
        }
        while let Some(log) = plan.next_log_job() {
            let _ = log_worker.send(log);
        }
        if let Some(snapshot) = plan.snapshot(now) {
            publish(snapshot);
        }
        // The snapshot can say how an old change went.
        while let Some(job) = plan.next_change_job() {
            let _ = change_worker.send(job);
        }
        let first = match plan.wake_up(now) {
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(time) => inbox.recv_timeout(time.saturating_duration_since(now)),
        };
        let mut next = match first {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let now = Instant::now();
        while let Some(event) = next {
            match event {
                Event::Request(request) => plan.request(request, now),
                Event::Service(reply) => plan.service_reply(reply, now),
                Event::TaskFound(path) => plan.task_found(path),
                Event::Task(worker, reply) => plan.task_reply(worker, reply, now),
                Event::Startup(reply) => plan.startup_reply(reply),
                Event::Origin(reply) => plan.origin_reply(reply),
                Event::Records(reply) => plan.event_reply(reply),
                Event::Log(reply) => plan.log_reply(reply),
                Event::Change(reply) => plan.change_reply(reply, now),
                Event::Helper(event) => plan.helper_event(event),
                Event::Stop => return,
            }
            next = inbox.try_recv().ok();
        }
    }
}

/// Workers end when the engine drops their channel.
fn start_service_worker(
    source: Box<dyn FnOnce() -> Box<dyn ServiceSource> + Send>,
    processes: Box<dyn FnOnce() -> Box<dyn ProcessSource> + Send>,
    events: Sender<Event>,
) -> Sender<ServiceJob> {
    let (jobs, inbox) = channel();
    spawn("services", move || {
        let mut source = source();
        let mut processes = processes();
        for job in inbox {
            let reply = match job {
                ServiceJob::List => {
                    let list = source.list();
                    ServiceReply::List(list, processes.processes())
                }
                ServiceJob::Config(name) => {
                    let result = source.config(&name);
                    ServiceReply::Config(name, result)
                }
            };
            if events.send(Event::Service(reply)).is_err() {
                return;
            }
        }
    });
    jobs
}

fn start_startup_worker(
    source: Box<dyn FnOnce() -> Box<dyn StartupSource> + Send>,
    events: Sender<Event>,
) -> Sender<StartupJob> {
    let (jobs, inbox) = channel();
    spawn("startup", move || {
        let mut source = source();
        for job in inbox {
            let list = match job {
                StartupJob::Places => source.places(),
                StartupJob::Packages => source.packages(),
            };
            if events.send(Event::Startup(StartupReply(job, list))).is_err() {
                return;
            }
        }
    });
    jobs
}

fn start_origin_worker(
    source: Box<dyn FnOnce() -> Box<dyn OriginSource> + Send>,
    events: Sender<Event>,
) -> Sender<OriginJob> {
    let (jobs, inbox) = channel();
    spawn("origins", move || {
        let mut source = source();
        for job in inbox {
            let reply = match job {
                OriginJob::Service(name, command) => {
                    let result = source.service(&name, &command);
                    OriginReply(EntryId::Service(name), result)
                }
                OriginJob::Task(path, actions) => {
                    let result = source.task(&path, &actions);
                    OriginReply(EntryId::Task(path), result)
                }
                OriginJob::Startup(id, command) => {
                    let result = source.startup(id.place, &command);
                    OriginReply(EntryId::Startup(id), result)
                }
            };
            if events.send(Event::Origin(reply)).is_err() {
                return;
            }
        }
    });
    jobs
}

fn start_event_worker(
    source: Box<dyn FnOnce() -> Box<dyn EventSource> + Send>,
    events: Sender<Event>,
) -> Sender<EventJob> {
    let (jobs, inbox) = channel();
    spawn("logs", move || {
        let mut source = source();
        for job in inbox {
            let reply = match job {
                EventJob::Service(service) => {
                    let result = source.service(&service);
                    EventReply(EntryId::Service(service.name), result)
                }
                EventJob::Task(path) => {
                    let result = source.task(&path);
                    EventReply(EntryId::Task(path), result)
                }
            };
            if events.send(Event::Records(reply)).is_err() {
                return;
            }
        }
    });
    jobs
}

fn start_log_worker(
    source: Box<dyn FnOnce() -> Box<dyn LogStates> + Send>,
    events: Sender<Event>,
) -> Sender<LogName> {
    let (jobs, inbox) = channel::<LogName>();
    spawn("log settings", move || {
        let mut source = source();
        for log in inbox {
            let state = source.state(&log);
            if events.send(Event::Log(LogReply(log, state))).is_err() {
                return;
            }
        }
    });
    jobs
}

fn start_change_worker(
    source: Box<dyn FnOnce(Announce) -> Box<dyn ChangeSource> + Send>,
    store: Box<dyn FnOnce() -> Box<dyn HistoryStore> + Send>,
    clock: fn() -> LocalTime,
    events: Sender<Event>,
) -> Sender<ChangeJob> {
    let (jobs, inbox) = channel();
    spawn("changes", move || {
        let announce: Announce = {
            let events = events.clone();
            Arc::new(move |event| {
                let _ = events.send(Event::Helper(event));
            })
        };
        let mut source = source(announce);
        let mut store = store();
        let send = |reply| events.send(Event::Change(reply)).is_ok();
        for job in inbox {
            let go_on = match job {
                ChangeJob::Read => send(ChangeReply::History(store.read())),
                ChangeJob::Save(record) => {
                    let result = store.add(&record);
                    send(ChangeReply::Saved(record, result))
                }
                ChangeJob::Unlock => send(ChangeReply::Unlocked(source.unlock())),
                ChangeJob::ReadLog(what, old) => {
                    send(ChangeReply::LogRead(changes::read_log(&mut *source, what, old, clock())))
                }
                ChangeJob::Lock => send(ChangeReply::Locked(source.lock())),
                ChangeJob::Make(request) => {
                    let pending = |record: &Record| {
                        let _ = events.send(Event::Change(ChangeReply::Started(record.clone())));
                    };
                    match changes::make(&mut *source, &mut *store, request, clock(), pending) {
                        Ok(record) => send(ChangeReply::Ended(record)),
                        Err(problem) => send(ChangeReply::NotStarted(problem)),
                    }
                }
            };
            if !go_on {
                return;
            }
        }
    });
    jobs
}

fn start_task_worker(
    ix: usize,
    source: Arc<dyn Fn() -> Box<dyn TaskSource> + Send + Sync>,
    events: Sender<Event>,
) -> Sender<TaskJob> {
    let (jobs, inbox) = channel();
    spawn("tasks", move || {
        let mut source = source();
        for job in inbox {
            let reply = match job {
                TaskJob::Walk => TaskReply::Walk(source.paths(&mut |path| {
                    let _ = events.send(Event::TaskFound(path));
                })),
                TaskJob::Running => TaskReply::Running(source.running()),
                TaskJob::Status(path) => {
                    let result = source.status(&path);
                    TaskReply::Status(path, result)
                }
                TaskJob::Definition(path) => {
                    let result = source.definition(&path).map(Box::new);
                    TaskReply::Definition(path, result)
                }
            };
            if events.send(Event::Task(ix, reply)).is_err() {
                return;
            }
        }
    });
    jobs
}
