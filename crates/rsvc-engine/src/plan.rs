//! What is known, what still has to be read, and in what order. No threads and no waiting here: the current time is
//! always passed from outside.

use crate::{
    ChangeRequest, Request, Timing,
    records::{EventJob, EventReply, Recording},
};
use rsvc_core::{
    change::Command,
    events::ServiceInLogs,
    history::{History, Outcome, Record},
    log_change::{LogCopy, LogEntry, LogState, ReadCopy, ToRead},
    logs::LogName,
    model::{
        Action, Changes, Loadable, Own, Processes, Progress, Provenance, Service, ServiceConfig, ServiceName,
        ServiceStatus, Snapshot, Switch, SwitchProblem, Task, TaskDefinition, TaskPath, TaskState,
        TaskStatus, Usage,
    },
    row::EntryId,
    source::{ChangeError, HelperEvent, Problem, SourceError, UnreadableFolder},
    startup::{StartupEntry, StartupId, StartupList, StartupPlace, UnreadablePlace},
};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    sync::Arc,
    time::Instant,
};

type Read<T> = Result<T, SourceError>;

pub enum ServiceJob {
    List,
    Config(ServiceName),
}

pub enum ServiceReply {
    List(Read<Vec<ServiceStatus>>, Read<Processes>),
    Config(ServiceName, Read<ServiceConfig>),
}

pub enum TaskJob {
    Walk,
    Running,
    Status(TaskPath),
    Definition(TaskPath),
}

pub enum TaskReply {
    Walk(Read<Vec<UnreadableFolder>>),
    Running(Read<Vec<TaskPath>>),
    Status(TaskPath, Read<TaskStatus>),
    /// Much larger than the others.
    Definition(TaskPath, Read<Box<TaskDefinition>>),
}

/// The two parts of the startup apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupJob {
    /// The registry and the folders.
    Places,
    /// Slower.
    Packages,
}

impl StartupJob {
    const ALL: [Self; 2] = [Self::Places, Self::Packages];

    fn has(self, place: StartupPlace) -> bool {
        (self == Self::Packages) == (place == StartupPlace::Package)
    }
}

pub struct StartupReply(pub StartupJob, pub StartupList);

/// Who made an entry. It needs what was read before: the command, or the actions.
pub enum OriginJob {
    Service(ServiceName, String),
    Task(TaskPath, Vec<Action>),
    Startup(StartupId, Arc<str>),
}

pub struct OriginReply(pub EntryId, pub Read<Provenance>);

pub struct LogReply(pub LogName, pub Read<LogState>);

pub enum ChangeJob {
    Read,
    Make(ChangeRequest),
    /// With the copy that the new one replaces.
    ReadLog(ToRead, Option<LogCopy>),
    /// The result of a change that a crash had left without an answer.
    Save(Record),
    Unlock,
    Lock,
}

pub enum ChangeReply {
    History(Result<History, Problem>),
    /// Written in the history, and now being made.
    Started(Record),
    Ended(Record),
    /// The history could not be written, so nothing was changed.
    NotStarted(Problem),
    Saved(Record, Result<(), Problem>),
    LogRead(ReadCopy),
    Unlocked(Result<(), ChangeError>),
    /// Whether the program with administrator rights has ended.
    Locked(bool),
}

/// Whether a value has to be read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Due {
    No,
    /// To keep one entry up to date: the user is not told.
    Quietly,
    /// As part of a read of everything.
    WithAll,
}

struct ServiceSlot {
    entry: Arc<Service>,
    config: Due,
    origin: Due,
}

struct TaskSlot {
    entry: Arc<Task>,
    status: Due,
    definition: Due,
    origin: Due,
    /// It was edited: its origin is checked again after the next definition, even if it does the same things.
    edited: bool,
    /// The last walk that found it.
    walk: u64,
}

struct StartupSlot {
    entry: Arc<StartupEntry>,
    origin: Due,
}

/// A job given to a worker that has not answered yet.
struct InFlight {
    since: Instant,
    with_all: bool,
    /// A task was changed in the meantime.
    outdated: bool,
}

impl InFlight {
    fn new(since: Instant, with_all: bool) -> Self {
        Self { since, with_all, outdated: false }
    }
}

pub struct Plan {
    timing: Timing,
    services: BTreeMap<ServiceName, ServiceSlot>,
    tasks: BTreeMap<TaskPath, TaskSlot>,
    startup: BTreeMap<StartupId, StartupSlot>,
    processes: Loadable<Arc<Processes>>,
    /// The number of this process.
    own_process: u32,
    own: Own,

    selected: Option<EntryId>,
    shown: Vec<EntryId>,
    visible: bool,
    inactive_since: Option<Instant>,

    list_at: Instant,
    list_again: bool,
    running_at: Instant,
    selected_at: Instant,
    walk_due: bool,
    walking: bool,
    walk: u64,
    /// The last task that was changed from here, read before the others.
    touched: Option<TaskPath>,
    /// Deleted during the walk in progress, which can still find them.
    deleted: HashSet<TaskPath>,

    service_job: Option<InFlight>,
    task_jobs: Vec<Option<InFlight>>,
    /// Still to be read. There is no timer: these entries change rarely.
    startup_due: VecDeque<StartupJob>,
    startup_job: Option<InFlight>,
    /// An entry was changed while it was being read: the answer can say how it was before.
    startup_outdated: bool,
    origin_job: Option<InFlight>,
    /// The logs of Windows about the selected entry.
    recording: Recording,
    /// Only those that a change is about: whether they have to be read, and what is known.
    logs: BTreeMap<LogName, (bool, Arc<LogEntry>)>,
    read_logs: Vec<ReadCopy>,

    changes: Changes,
    change_jobs: VecDeque<ChangeJob>,
    /// A change was asked and has not ended.
    changing: bool,
    reconciled: HashSet<u64>,

    origins_progress: Progress,
    services_progress: Progress,
    tasks_progress: Progress,
    startup_progress: Progress,
    last_progress: Option<[Progress; 4]>,
    changed: bool,
    published: Option<Instant>,
    revision: u64,
}

impl Plan {
    pub fn new(timing: Timing, task_workers: usize, own_process: u32, now: Instant) -> Self {
        let reading = Progress { reading: true, ..Default::default() };
        Self {
            timing,
            services: BTreeMap::new(),
            tasks: BTreeMap::new(),
            startup: BTreeMap::new(),
            processes: Loadable::Pending,
            own_process,
            own: Own::default(),
            selected: None,
            shown: Vec::new(),
            visible: true,
            inactive_since: None,
            list_at: now,
            list_again: false,
            running_at: now + timing.running,
            selected_at: now,
            walk_due: true,
            walking: false,
            walk: 0,
            touched: None,
            deleted: HashSet::new(),
            service_job: None,
            task_jobs: (0..task_workers).map(|_| None).collect(),
            startup_due: StartupJob::ALL.into(),
            startup_job: None,
            startup_outdated: false,
            origin_job: None,
            recording: Recording::default(),
            logs: BTreeMap::new(),
            read_logs: Vec::new(),
            changes: Changes::default(),
            change_jobs: [ChangeJob::Read].into(),
            changing: false,
            reconciled: HashSet::new(),
            origins_progress: reading.clone(),
            services_progress: reading.clone(),
            tasks_progress: reading.clone(),
            startup_progress: reading,
            last_progress: None,
            changed: false,
            published: None,
            revision: 0,
        }
    }

    // What the user does.

    pub fn request(&mut self, request: Request, now: Instant) {
        match request {
            Request::Refresh => {
                // It was read. The other ones are still so.
                self.changed |=
                    self.own.problem.take_if(|problem| *problem != SwitchProblem::NotLocked).is_some();
                self.read_all(now);
            }
            Request::Select(entry) => {
                self.changed |= self.recording.select(entry.as_ref(), now);
                self.selected = entry;
                self.read_selected(now);
            }
            Request::Show(entries) => self.shown = entries,
            Request::Visible(visible) => {
                if visible && !self.visible {
                    self.list_at = now;
                    self.running_at = now;
                    self.read_selected(now);
                }
                self.visible = visible;
            }
            Request::Change(request) => {
                if !self.changing {
                    self.changing = true;
                    // The problem of the change before is not one of this one.
                    self.changed |= self.changes.not_started.take().is_some();
                    self.change_jobs.push_back(ChangeJob::Make(request));
                }
            }
            Request::Log(log) => self.read_log(log),
            Request::ReadLog(what) => {
                let old = self.read_logs.iter_mut().find(|read| read.what == what);
                let copy = old.as_ref().and_then(|read| read.copy.ready().cloned());
                match old {
                    // Already asked.
                    Some(read) if read.copy.is_pending() => return,
                    Some(read) => read.copy = Loadable::Pending,
                    None => {
                        let copy = Loadable::Pending;
                        self.read_logs.push(ReadCopy { what: what.clone(), copy, time: None });
                    }
                }
                self.change_jobs.push_back(ChangeJob::ReadLog(what, copy));
                self.changed = true;
            }
            // While a change is being made, the prompt can already be open for it.
            Request::Unlock => {
                if self.own.helper.is_none() && self.own.switch.is_none() && !self.changing {
                    self.switch(Switch::Unlock, ChangeJob::Unlock);
                }
            }
            Request::Lock => {
                if self.own.helper.is_some() && self.own.switch.is_none() {
                    self.switch(Switch::Lock, ChangeJob::Lock);
                }
            }
            Request::Active(false) => self.inactive_since = self.inactive_since.or(Some(now)),
            Request::Active(true) => {
                if self.inactive_since.take().is_some_and(|since| now - since >= self.timing.away) {
                    self.read_all(now);
                }
            }
        }
    }

    /// The worker makes one thing at a time, so a lock comes after the change in progress.
    fn switch(&mut self, switch: Switch, job: ChangeJob) {
        self.own.switch = Some(switch);
        self.own.problem = None;
        self.change_jobs.push_back(job);
        self.changed = true;
    }

    fn read_all(&mut self, now: Instant) {
        self.logs.values_mut().for_each(|(is_due, _)| *is_due = true);
        self.recording.read_now(now);
        self.list_at = now;
        for slot in self.services.values_mut() {
            slot.config = Due::WithAll;
        }
        // The tasks are read again as the walk finds them.
        self.walk_due = true;
        self.startup_due = StartupJob::ALL.into();
    }

    fn read_selected(&mut self, now: Instant) {
        self.selected_at = now + self.timing.selected;
        match &self.selected {
            Some(EntryId::Service(name)) => {
                if let Some(slot) = self.services.get_mut(name) {
                    slot.config = slot.config.or_quietly();
                }
            }
            Some(EntryId::Task(path)) => {
                if let Some(slot) = self.tasks.get_mut(path) {
                    slot.status = slot.status.or_quietly();
                    slot.definition = slot.definition.or_quietly();
                }
            }
            Some(EntryId::Startup(_) | EntryId::Log(_)) | None => {}
        }
    }

    // What to read next.

    pub fn next_service_job(&mut self, now: Instant) -> Option<ServiceJob> {
        if !self.visible {
            return None;
        }
        // Even if every worker is busy: otherwise the engine would keep waking up for it.
        self.repeat_selected(now);
        if self.service_job.is_some() {
            return None;
        }
        let (job, with_all) = if self.list_at <= now {
            (ServiceJob::List, false)
        } else {
            let preferred = self.selected.iter().chain(&self.shown).filter_map(|entry| match entry {
                EntryId::Service(name) => Some(name),
                EntryId::Task(_) | EntryId::Startup(_) | EntryId::Log(_) => None,
            });
            let name = preferred
                .chain(self.services.keys())
                .find(|name| self.services.get(*name).is_some_and(|slot| slot.config != Due::No))?
                .clone();
            let due = std::mem::replace(&mut self.services.get_mut(&name)?.config, Due::No);
            (ServiceJob::Config(name), due == Due::WithAll)
        };
        self.service_job = Some(InFlight::new(now, with_all));
        Some(job)
    }

    pub fn next_task_job(&mut self, now: Instant) -> Option<(usize, TaskJob)> {
        if !self.visible {
            return None;
        }
        let worker = self.task_jobs.iter().position(Option::is_none)?;
        let (job, with_all) = self.choose_task_job(now)?;
        self.task_jobs[worker] = Some(InFlight::new(now, with_all));
        Some((worker, job))
    }

    pub fn next_startup_job(&mut self, now: Instant) -> Option<StartupJob> {
        // The names of the services come before everything else: they are the first thing to be seen.
        let has_names = self.services_progress.listed || self.services_progress.problem.is_some();
        if !self.visible || !has_names || self.startup_job.is_some() {
            return None;
        }
        let job = self.startup_due.pop_front()?;
        self.startup_job = Some(InFlight::new(now, true));
        Some(job)
    }

    pub fn next_origin_job(&mut self, now: Instant) -> Option<OriginJob> {
        if !self.visible || self.origin_job.is_some() {
            return None;
        }
        let (job, with_all) = self.choose_origin_job()?;
        self.origin_job = Some(InFlight::new(now, with_all));
        Some(job)
    }

    /// Of the selected entry, after what is needed to look for it.
    pub fn next_event_job(&mut self, now: Instant) -> Option<EventJob> {
        if !self.visible {
            return None;
        }
        let services = &self.services;
        self.recording.next(now, |entry| match entry {
            EntryId::Service(name) => {
                let service = &services.get(name)?.entry;
                let is_same = |other: &&ServiceSlot| {
                    other.entry.status.display_name.to_lowercase()
                        == service.status.display_name.to_lowercase()
                };
                let is_only = services.values().filter(is_same).count() == 1;
                let command = match &service.config {
                    // It arrives soon: the selected entry is read before the others.
                    Loadable::Pending => return None,
                    config => config.ready().map(|config| config.command.as_str().into()),
                };
                Some(EventJob::Service(ServiceInLogs {
                    name: name.clone(),
                    display_name: is_only.then(|| service.status.display_name.clone()),
                    command,
                    is_user_copy: service.status.is_user_copy,
                }))
            }
            EntryId::Task(path) => Some(EventJob::Task(path.clone())),
            EntryId::Startup(_) | EntryId::Log(_) => None,
        })
    }

    pub fn event_reply(&mut self, reply: EventReply) {
        self.changed |= self.recording.reply(reply);
    }

    /// These do not depend on the window: a change goes on even if it is minimized.
    pub fn next_change_job(&mut self) -> Option<ChangeJob> {
        self.change_jobs.pop_front()
    }

    fn choose_origin_job(&mut self) -> Option<(OriginJob, bool)> {
        for entry in self.selected.iter().chain(&self.shown) {
            let job = match entry {
                EntryId::Service(name) => self.services.get_mut(name).and_then(ServiceSlot::take_origin),
                EntryId::Task(path) => self.tasks.get_mut(path).and_then(TaskSlot::take_origin),
                EntryId::Startup(id) => self.startup.get_mut(id).and_then(StartupSlot::take_origin),
                EntryId::Log(_) => None,
            };
            if job.is_some() {
                return job;
            }
        }
        self.services
            .values_mut()
            .find_map(ServiceSlot::take_origin)
            .or_else(|| self.tasks.values_mut().find_map(TaskSlot::take_origin))
            .or_else(|| self.startup.values_mut().find_map(StartupSlot::take_origin))
    }

    fn choose_task_job(&mut self, now: Instant) -> Option<(TaskJob, bool)> {
        let selected = match &self.selected {
            Some(EntryId::Task(path)) => Some(path),
            _ => None,
        };
        for path in self.touched.iter().chain(selected) {
            if let Some(slot) = self.tasks.get_mut(path)
                && let Some(job) = slot.take_status().or_else(|| slot.take_definition())
            {
                return Some(job);
            }
        }
        if self.walk_due && !self.walking {
            self.walk_due = false;
            self.walking = true;
            self.walk += 1;
            return Some((TaskJob::Walk, true));
        }
        if !self.walking && self.running_at <= now {
            self.running_at = now + self.timing.running;
            if self.tasks_progress.problem.is_some() {
                // The scheduler was not answering: see if it is back.
                self.walk_due = true;
                return self.choose_task_job(now);
            }
            return Some((TaskJob::Running, false));
        }
        // Every state comes before any definition: it fills more columns.
        for take in [TaskSlot::take_status, TaskSlot::take_definition] {
            for entry in &self.shown {
                if let EntryId::Task(path) = entry
                    && let Some(job) = self.tasks.get_mut(path).and_then(take)
                {
                    return Some(job);
                }
            }
            if let Some(job) = self.tasks.values_mut().find_map(take) {
                return Some(job);
            }
        }
        None
    }

    fn repeat_selected(&mut self, now: Instant) {
        if self.selected.is_some() && self.selected_at <= now {
            self.read_selected(now);
        }
    }

    // What Windows answered.

    pub fn service_reply(&mut self, reply: ServiceReply, now: Instant) {
        let with_all = self.service_job.take().is_some_and(|job| job.with_all);
        match reply {
            ServiceReply::List(result, processes) => {
                let again = std::mem::take(&mut self.list_again);
                self.list_at = if again { now } else { now + self.timing.services };
                match result {
                    Ok(list) => self.services_listed(list, now),
                    Err(error) => self.services_progress.problem = Some(error),
                }
                self.processes_read(processes);
            }
            ServiceReply::Config(name, result) => {
                if let Some(slot) = self.services.get_mut(&name) {
                    let config = Loadable::from(result);
                    let command =
                        |config: &Loadable<ServiceConfig>| config.map(|config| config.command.clone());
                    if with_all || command(&slot.entry.config) != command(&config) {
                        slot.origin = Due::WithAll;
                    }
                    if slot.entry.config != config {
                        Arc::make_mut(&mut slot.entry).config = config;
                        self.changed = true;
                    }
                    // Without the command there is nothing to check: the origin is unknown for the same reason.
                    if slot.entry.config.is_unreadable() {
                        slot.origin = Due::No;
                        let unknown = slot.entry.config.map(|_| unreachable!("it is unreadable"));
                        self.changed |= slot.set_provenance(unknown);
                    }
                }
            }
        }
    }

    /// The programs that are not services are left out, except ours, and so are the changes too small to be seen.
    fn processes_read(&mut self, processes: Read<Processes>) {
        let usage = |process| {
            Loadable::from(match &processes {
                Ok(all) => all.get(&process).copied().ok_or(SourceError::NotFound),
                Err(error) => Err(error.clone()),
            })
        };
        let own = usage(self.own_process);
        // The one that has just started was not there yet: it is not known, which is not an error.
        let helper = match &self.own.helper {
            Some(helper) if !matches!(&processes, Ok(all) if !all.contains_key(&helper.process)) => {
                usage(helper.process)
            }
            _ => Loadable::Pending,
        };
        for (before, now) in [(&mut self.own.usage, own), (&mut self.own.helper_usage, helper)] {
            let same = match (&*before, &now) {
                (Loadable::Ready(before), Loadable::Ready(now)) => looks_same(before, now),
                (before, now) => before == now,
            };
            if !same {
                *before = now;
                self.changed = true;
            }
        }
        let pids: HashSet<u32> = self.services.values().filter_map(|slot| slot.entry.status.pid).collect();
        let processes = Loadable::from(processes.map(|mut processes| {
            processes.retain(|pid, _| pids.contains(pid));
            Arc::new(processes)
        }));
        let same = match (&self.processes, &processes) {
            (Loadable::Ready(before), Loadable::Ready(now)) => {
                before.len() == now.len()
                    && now
                        .iter()
                        .all(|(pid, usage)| before.get(pid).is_some_and(|old| looks_same(old, usage)))
            }
            (before, now) => before == now,
        };
        if !same {
            self.processes = processes;
            self.changed = true;
        }
    }

    pub fn origin_reply(&mut self, reply: OriginReply) {
        self.origin_job = None;
        let provenance = Loadable::from(reply.1);
        match reply.0 {
            EntryId::Service(name) => {
                if let Some(slot) = self.services.get_mut(&name) {
                    self.changed |= slot.set_provenance(provenance);
                }
            }
            EntryId::Task(path) => self.update_task(&path, |task| &mut task.provenance, provenance),
            EntryId::Startup(id) => {
                if let Some(slot) = self.startup.get_mut(&id)
                    && slot.entry.provenance != provenance
                {
                    Arc::make_mut(&mut slot.entry).provenance = provenance;
                    self.changed = true;
                }
            }
            EntryId::Log(_) => {}
        }
    }

    fn read_log(&mut self, log: LogName) {
        let entry = LogEntry { name: log.clone(), state: Loadable::Pending };
        self.logs.entry(log).or_insert_with(|| (false, Arc::new(entry))).0 = true;
        self.changed = true;
    }

    /// Whether the window can be seen does not matter: it is asked only by the user, or by a change.
    pub fn next_log_job(&mut self) -> Option<LogName> {
        let (log, (is_due, _)) = self.logs.iter_mut().find(|(_, (is_due, _))| *is_due)?;
        *is_due = false;
        Some(log.clone())
    }

    pub fn log_reply(&mut self, LogReply(name, result): LogReply) {
        let state = match result {
            Err(SourceError::NotFound) => Loadable::Ready(None),
            result => Loadable::from(result.map(Some)),
        };
        if let Some((_, entry)) = self.logs.get_mut(&name)
            && entry.state != state
        {
            *entry = Arc::new(LogEntry { name, state });
            self.changed = true;
        }
    }

    pub fn startup_reply(&mut self, reply: StartupReply) {
        self.startup_job = None;
        let StartupReply(part, StartupList { entries, unreadable }) = reply;
        if std::mem::take(&mut self.startup_outdated) {
            return self.read_startup_first(part);
        }
        let found: HashSet<StartupId> = entries.iter().map(|entry| entry.id.clone()).collect();
        let before = self.startup.len();
        // What was not found is gone, unless this time its place could not be read.
        self.startup.retain(|id, _| {
            !part.has(id.place) || found.contains(id) || unreadable.iter().any(|place| place.covers(id))
        });
        self.changed |= self.startup.len() != before;
        for entry in entries {
            self.startup_found(entry);
        }
        let places: &mut Vec<UnreadablePlace> = &mut self.startup_progress.unreadable_places;
        places.retain(|place| !part.has(place.place));
        places.extend(unreadable);
        self.startup_progress.listed |= part == StartupJob::Packages;
    }

    fn read_startup_first(&mut self, part: StartupJob) {
        self.startup_due.retain(|due| *due != part);
        self.startup_due.push_front(part);
    }

    fn startup_found(&mut self, mut entry: StartupEntry) {
        let before = self.startup.get(&entry.id).map(|slot| slot.entry.clone());
        // Who made a packaged app is already known, and without the command there is nothing to check.
        let mut origin = Due::No;
        if entry.runs.is_unreadable() {
            entry.provenance = entry.runs.map(|_| unreachable!("it is unreadable"));
        } else if entry.provenance.is_pending() {
            origin = Due::WithAll;
            if let Some(before) = before.as_ref().filter(|before| before.runs == entry.runs) {
                entry.provenance = before.provenance.clone();
            }
        }
        let entry = match before {
            Some(before) if *before == entry => before,
            _ => {
                self.changed = true;
                Arc::new(entry)
            }
        };
        self.startup.insert(entry.id.clone(), StartupSlot { entry, origin });
    }

    pub fn change_reply(&mut self, reply: ChangeReply, now: Instant) {
        // The history arrives almost at once: the first thing to be shown is the names, not an empty list.
        let is_history = matches!(reply, ChangeReply::History(_));
        let has_names = self.services_progress.listed || self.services_progress.problem.is_some();
        self.changed |= has_names || !is_history;
        match reply {
            ChangeReply::History(Ok(history)) => {
                self.changes.history = Arc::new(history);
                self.changes.problem = None;
                self.read_interrupted();
            }
            ChangeReply::History(Err(problem)) | ChangeReply::Saved(_, Err(problem)) => {
                self.changes.problem = Some(problem);
            }
            ChangeReply::Started(record) => {
                self.changes.not_started = None;
                self.changes.running = Some(record.id);
                Arc::make_mut(&mut self.changes.history).put(record);
            }
            ChangeReply::Ended(record) => {
                self.changing = false;
                self.changes.running = None;
                self.changes.last = Some(record.id);
                self.read_touched(&record, now);
                Arc::make_mut(&mut self.changes.history).put(record);
            }
            ChangeReply::NotStarted(problem) => {
                self.changing = false;
                self.changes.not_started = Some(problem);
            }
            ChangeReply::Saved(record, Ok(())) => Arc::make_mut(&mut self.changes.history).put(record),
            ChangeReply::LogRead(read) => {
                self.read_logs.retain(|known| known.what != read.what);
                self.read_logs.push(read);
            }
            ChangeReply::Unlocked(result) => {
                self.own.switch = None;
                self.own.problem = match result {
                    Ok(()) | Err(ChangeError::Declined) => None,
                    Err(ChangeError::NotSent(problem)) => Some(SwitchProblem::NotUnlocked(problem)),
                    Err(ChangeError::Lost) => Some(SwitchProblem::Ended),
                };
            }
            ChangeReply::Locked(has_ended) => {
                self.own.switch = None;
                self.own.problem = (!has_ended).then_some(SwitchProblem::NotLocked);
            }
        }
    }

    /// The state that is shown comes only from here, never from what was asked.
    pub fn helper_event(&mut self, event: HelperEvent) {
        match event {
            HelperEvent::Started(helper) => {
                self.own.helper = Some(helper);
                self.own.problem = None;
            }
            // Of one that was already replaced there is nothing to say.
            HelperEvent::Ended(process) => {
                let Some(helper) = self.own.helper.take_if(|helper| helper.process == process) else {
                    return;
                };
                let was_asked = self.own.switch == Some(Switch::Lock)
                    || self.own.problem == Some(SwitchProblem::NotLocked);
                // The other kind ends by itself when nobody needs it.
                self.own.problem = (helper.until_locked && !was_asked).then_some(SwitchProblem::Ended);
            }
        }
        self.own.helper_usage = Loadable::Pending;
        self.changed = true;
    }

    /// Nobody reads the logs otherwise, and without it nothing could be said of the changes that a crash interrupted.
    fn read_interrupted(&mut self) {
        let history = self.changes.history.clone();
        for record in history.records.iter().filter(|record| record.outcome == Outcome::Pending) {
            for command in &record.commands {
                if let EntryId::Log(log) = command.entry() {
                    self.read_log(log);
                }
            }
        }
    }

    /// What the user sees after a change is what Windows says, not what was asked.
    fn read_touched(&mut self, record: &Record, now: Instant) {
        self.list_at = now;
        // A list being read now may be of before the change.
        self.list_again = self.service_job.is_some();
        for command in &record.commands {
            if self.recording.shown().is_some_and(|shown| shown.entry == command.entry()) {
                self.recording.read_now(now);
            }
            match command.entry() {
                EntryId::Service(name) => {
                    if let Some(slot) = self.services.get_mut(&name) {
                        slot.config = slot.config.or_quietly();
                    }
                }
                EntryId::Task(path) => self.task_touched(path, command, &record.outcome),
                EntryId::Startup(id) => {
                    self.startup_outdated = self.startup_job.is_some();
                    StartupJob::ALL
                        .into_iter()
                        .filter(|part| part.has(id.place))
                        .for_each(|part| self.read_startup_first(part));
                }
                EntryId::Log(log) => self.read_log(log),
            }
        }
    }

    /// The whole list is not read again for one task.
    fn task_touched(&mut self, path: TaskPath, command: &Command, outcome: &Outcome) {
        self.task_jobs.iter_mut().flatten().for_each(|job| job.outdated = true);
        self.touched = Some(path.clone());
        match command {
            Command::DeleteTask { .. } if *outcome == Outcome::Done => {
                self.tasks.remove(&path);
                if self.walking {
                    self.deleted.insert(path);
                }
                return;
            }
            // Also after a failure that leaves a doubt: if it is not there, the first read takes it away.
            Command::CreateTask { .. } | Command::RestoreTask { .. }
                if !matches!(outcome, Outcome::Refused(_) | Outcome::NotDone) =>
            {
                self.deleted.remove(&path);
                let walk = self.walk;
                let slot =
                    self.tasks.entry(path.clone()).or_insert_with_key(|path| TaskSlot::new(path, walk));
                // The walk in progress may have already passed there.
                slot.walk = walk;
            }
            _ => {}
        }
        if let Some(slot) = self.tasks.get_mut(&path) {
            slot.status = slot.status.or_quietly();
            slot.definition = slot.definition.or_quietly();
            slot.edited |= matches!(command, Command::EditTask { .. });
        }
    }

    /// Finds out how the changes interrupted by a crash went, as soon as their entries are read.
    fn reconcile(&mut self, snapshot: &Snapshot) {
        let history = &self.changes.history;
        let pending = history.records.iter().filter(|record| record.outcome == Outcome::Pending);
        // Only those of before: the one that was asked now will have its answer.
        for record in pending.filter(|record| self.changes.running != Some(record.id)) {
            if !self.reconciled.contains(&record.id)
                && let Some(outcome) = record.reconcile(snapshot)
            {
                self.reconciled.insert(record.id);
                self.change_jobs.push_back(ChangeJob::Save(Record { outcome, ..record.clone() }));
            }
        }
    }

    fn services_listed(&mut self, list: Vec<ServiceStatus>, now: Instant) {
        self.services_progress.problem = None;
        self.services_progress.listed = true;
        let names: HashSet<ServiceName> = list.iter().map(|status| status.name.clone()).collect();
        let before = self.services.len();
        self.services.retain(|name, _| names.contains(name));
        self.changed |= self.services.len() != before;
        for status in list {
            match self.services.get_mut(&status.name) {
                Some(slot) if slot.entry.status == status => {}
                Some(slot) => {
                    self.recording.entry_changed(&EntryId::Service(status.name.clone()), now);
                    Arc::make_mut(&mut slot.entry).status = status;
                    self.changed = true;
                }
                None => {
                    let name = status.name.clone();
                    let entry = Arc::new(Service {
                        status,
                        config: Loadable::Pending,
                        provenance: Loadable::Pending,
                    });
                    self.services.insert(name, ServiceSlot { entry, config: Due::WithAll, origin: Due::No });
                    self.changed = true;
                }
            }
        }
    }

    pub fn task_found(&mut self, path: TaskPath) {
        if self.deleted.contains(&path) {
            return;
        }
        let walk = self.walk;
        let slot = self.tasks.entry(path).or_insert_with_key(|path| {
            self.changed = true;
            TaskSlot::new(path, walk)
        });
        slot.walk = walk;
        slot.status = Due::WithAll;
        slot.definition = Due::WithAll;
    }

    pub fn task_reply(&mut self, worker: usize, reply: TaskReply, now: Instant) {
        let job = self.task_jobs[worker].take();
        let with_all = job.as_ref().is_some_and(|job| job.with_all);
        if job.is_some_and(|job| job.outdated) && self.ask_again(&reply, with_all) {
            return;
        }
        match reply {
            TaskReply::Walk(result) => {
                self.walking = false;
                self.deleted.clear();
                self.running_at = now + self.timing.running;
                match result {
                    Ok(unreadable) => self.walk_completed(unreadable),
                    Err(error) => self.tasks_progress.problem = Some(error),
                }
            }
            TaskReply::Running(Ok(running)) => self.tasks_running(running),
            TaskReply::Running(Err(error)) => self.tasks_progress.problem = Some(error),
            TaskReply::Status(path, Err(SourceError::NotFound))
            | TaskReply::Definition(path, Err(SourceError::NotFound)) => {
                self.changed |= self.tasks.remove(&path).is_some();
            }
            TaskReply::Status(path, result) => {
                let status = Loadable::from(result);
                if self.tasks.get(&path).is_some_and(|slot| slot.entry.status != status) {
                    self.recording.entry_changed(&EntryId::Task(path.clone()), now);
                }
                self.update_task(&path, |task| &mut task.status, status);
            }
            TaskReply::Definition(path, result) => {
                let result = result.map(|definition| *definition);
                let definition = Loadable::from(result);
                let actions =
                    |definition: &Loadable<TaskDefinition>| definition.map(|task| task.actions.clone());
                if let Some(slot) = self.tasks.get_mut(&path) {
                    let edited = std::mem::take(&mut slot.edited);
                    if with_all || edited || actions(&slot.entry.definition) != actions(&definition) {
                        slot.origin = if definition.is_unreadable() { Due::No } else { Due::WithAll };
                    }
                }
                if definition.is_unreadable() {
                    let unknown = definition.map(|_| unreachable!("it is unreadable"));
                    self.update_task(&path, |task| &mut task.provenance, unknown);
                }
                self.update_task(&path, |task| &mut task.definition, definition);
            }
        }
    }

    /// An answer that was asked before a change can say how the task was. Whether it is one that has to be asked again.
    fn ask_again(&mut self, reply: &TaskReply, with_all: bool) -> bool {
        let (path, is_status) = match reply {
            TaskReply::Status(path, _) => (path, true),
            TaskReply::Definition(path, _) => (path, false),
            TaskReply::Walk(_) | TaskReply::Running(_) => return false,
        };
        if let Some(slot) = self.tasks.get_mut(path) {
            let due = if is_status { &mut slot.status } else { &mut slot.definition };
            *due = if with_all { Due::WithAll } else { due.or_quietly() };
        }
        true
    }

    fn update_task<T: PartialEq>(&mut self, path: &TaskPath, field: fn(&mut Task) -> &mut T, value: T) {
        if let Some(slot) = self.tasks.get_mut(path) {
            let mut task = Task::clone(&slot.entry);
            if *field(&mut task) != value {
                *field(&mut task) = value;
                slot.entry = Arc::new(task);
                self.changed = true;
            }
        }
    }

    fn walk_completed(&mut self, unreadable: Vec<UnreadableFolder>) {
        let before = self.tasks.len();
        let walk = self.walk;
        // A task that was not found is gone, unless this time its folder could not be read.
        self.tasks.retain(|path, slot| {
            slot.walk == walk || unreadable.iter().any(|folder| path.is_inside(&folder.path))
        });
        self.changed |= self.tasks.len() != before;
        self.tasks_progress.problem = None;
        self.tasks_progress.listed = true;
        self.tasks_progress.unreadable_folders = unreadable;
    }

    /// Reads again the tasks that started or ended since the last time.
    fn tasks_running(&mut self, running: Vec<TaskPath>) {
        let running: HashSet<TaskPath> = running.into_iter().collect();
        for (path, slot) in &mut self.tasks {
            let was_running = slot
                .entry
                .status
                .ready()
                .is_some_and(|status| matches!(status.state, TaskState::Running | TaskState::Queued));
            if was_running != running.contains(path) {
                slot.status = slot.status.or_quietly();
            }
        }
    }

    // What the user sees.

    /// A new snapshot, if something changed and the last one is not too recent.
    pub fn snapshot(&mut self, now: Instant) -> Option<Snapshot> {
        self.update_progress(now);
        if !self.changed || self.next_publication().is_some_and(|time| time > now) {
            return None;
        }
        self.changed = false;
        self.published = Some(now);
        self.revision += 1;
        let snapshot = Snapshot {
            revision: self.revision,
            services: self.services.values().map(|slot| slot.entry.clone()).collect(),
            tasks: self.tasks.values().map(|slot| slot.entry.clone()).collect(),
            startup: self.startup.values().map(|slot| slot.entry.clone()).collect(),
            processes: self.processes.clone(),
            origins_progress: self.origins_progress.clone(),
            services_progress: self.services_progress.clone(),
            tasks_progress: self.tasks_progress.clone(),
            startup_progress: self.startup_progress.clone(),
            changes: self.changes.clone(),
            own: self.own.clone(),
            recorded: self.recording.shown().cloned(),
            logs: self.logs.values().map(|(_, entry)| entry.clone()).collect(),
            read_logs: self.read_logs.clone(),
        };
        self.reconcile(&snapshot);
        Some(snapshot)
    }

    fn update_progress(&mut self, now: Instant) {
        let is_stalled = |job: &InFlight| now - job.since >= self.timing.stalled;
        let services = Progress {
            reading: !self.services_progress.listed && self.services_progress.problem.is_none()
                || self.service_job.as_ref().is_some_and(|job| job.with_all)
                || self.services.values().any(|slot| slot.config == Due::WithAll),
            stalled: self.service_job.as_ref().is_some_and(is_stalled),
            ..self.services_progress.clone()
        };
        let tasks = Progress {
            reading: self.walk_due
                || self.task_jobs.iter().flatten().any(|job| job.with_all)
                || self
                    .tasks
                    .values()
                    .any(|slot| slot.status == Due::WithAll || slot.definition == Due::WithAll),
            stalled: self.task_jobs.iter().flatten().any(is_stalled),
            ..self.tasks_progress.clone()
        };
        let startup = Progress {
            reading: !self.startup_due.is_empty() || self.startup_job.is_some(),
            stalled: self.startup_job.as_ref().is_some_and(is_stalled),
            ..self.startup_progress.clone()
        };
        let origins = Progress {
            // An origin can be asked only after the rest of its entry.
            reading: services.reading
                || tasks.reading
                || startup.reading
                || self.origin_job.as_ref().is_some_and(|job| job.with_all)
                || self.services.values().any(|slot| slot.origin == Due::WithAll)
                || self.tasks.values().any(|slot| slot.origin == Due::WithAll)
                || self.startup.values().any(|slot| slot.origin == Due::WithAll),
            stalled: self.origin_job.as_ref().is_some_and(is_stalled),
            ..Default::default()
        };
        self.services_progress = services.clone();
        self.tasks_progress = tasks.clone();
        self.startup_progress = startup.clone();
        self.origins_progress = origins.clone();
        // Before the first answer there is nothing to show.
        let progress = Some([services, tasks, startup, origins]);
        if self.last_progress != progress {
            self.changed |= self.last_progress.is_some();
            self.last_progress = progress;
        }
    }

    fn next_publication(&self) -> Option<Instant> {
        self.published.map(|time| time + self.timing.publish)
    }

    /// When there will be something to do even if nothing arrives. `None`: never.
    pub fn wake_up(&self, now: Instant) -> Option<Instant> {
        let publication = self.changed.then(|| self.next_publication()).flatten();
        if !self.visible {
            return publication;
        }
        let records = self.recording.wake_up(now);
        let others = [&self.service_job, &self.startup_job, &self.origin_job];
        let running_jobs = || self.task_jobs.iter().chain(others).flatten();
        let list = self.service_job.is_none().then_some(self.list_at);
        let free_worker = self.task_jobs.iter().any(Option::is_none);
        let running = (free_worker && !self.walking).then_some(self.running_at);
        let selected = self.selected.is_some().then_some(self.selected_at);
        let stalled =
            running_jobs().map(|job| job.since + self.timing.stalled).filter(|time| *time > now).min();
        [publication, list, running, selected, stalled, records].into_iter().flatten().min()
    }
}

impl Due {
    fn or_quietly(self) -> Self {
        if self == Self::No { Self::Quietly } else { self }
    }

    /// `Some(with_all)` if it was due.
    fn take(&mut self) -> Option<bool> {
        match std::mem::replace(self, Self::No) {
            Self::No => None,
            due => Some(due == Self::WithAll),
        }
    }
}

/// Compared as the user reads them: tenths of a megabyte, and tenths of a point.
fn looks_same(a: &Usage, b: &Usage) -> bool {
    let shown = |usage: &Usage| (usage.memory / 104_858, usage.cpu.map(|cpu| (cpu * 10.).round() as u32));
    shown(a) == shown(b)
}

impl ServiceSlot {
    /// Whether it changed.
    fn set_provenance(&mut self, provenance: Loadable<Provenance>) -> bool {
        let changed = self.entry.provenance != provenance;
        if changed {
            Arc::make_mut(&mut self.entry).provenance = provenance;
        }
        changed
    }

    fn take_origin(&mut self) -> Option<(OriginJob, bool)> {
        let config = self.entry.config.ready()?;
        let with_all = self.origin.take()?;
        Some((OriginJob::Service(self.entry.status.name.clone(), config.command.clone()), with_all))
    }
}

impl StartupSlot {
    fn take_origin(&mut self) -> Option<(OriginJob, bool)> {
        let runs = self.entry.runs.ready()?;
        let with_all = self.origin.take()?;
        Some((OriginJob::Startup(self.entry.id.clone(), runs.clone()), with_all))
    }
}

impl TaskSlot {
    /// Of which only the name is known.
    fn new(path: &TaskPath, walk: u64) -> Self {
        let entry = Arc::new(Task {
            path: path.clone(),
            status: Loadable::Pending,
            definition: Loadable::Pending,
            provenance: Loadable::Pending,
        });
        Self { entry, status: Due::No, definition: Due::No, origin: Due::No, edited: false, walk }
    }

    fn take_origin(&mut self) -> Option<(OriginJob, bool)> {
        let definition = self.entry.definition.ready()?;
        let with_all = self.origin.take()?;
        Some((OriginJob::Task(self.entry.path.clone(), definition.actions.clone()), with_all))
    }

    fn take_status(&mut self) -> Option<(TaskJob, bool)> {
        self.status.take().map(|with_all| (TaskJob::Status(self.entry.path.clone()), with_all))
    }

    fn take_definition(&mut self) -> Option<(TaskJob, bool)> {
        self.definition.take().map(|with_all| (TaskJob::Definition(self.entry.path.clone()), with_all))
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
