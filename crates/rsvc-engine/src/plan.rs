//! What is known, what still has to be read, and in what order. No threads and no waiting here: the current time is
//! always passed from outside.

use crate::{Request, Timing};
use rsvc_core::{
    model::{
        Loadable, Progress, Service, ServiceConfig, ServiceName, ServiceStatus, Snapshot, Task,
        TaskDefinition, TaskPath, TaskState, TaskStatus,
    },
    row::EntryId,
    source::{SourceError, UnreadableFolder},
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Instant,
};

type Read<T> = Result<T, SourceError>;

pub enum ServiceJob {
    List,
    Config(ServiceName),
}

pub enum ServiceReply {
    List(Read<Vec<ServiceStatus>>),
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
    Definition(TaskPath, Read<TaskDefinition>),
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
}

struct TaskSlot {
    entry: Arc<Task>,
    status: Due,
    definition: Due,
    /// The last walk that found it.
    walk: u64,
}

/// A job given to a worker that has not answered yet.
struct InFlight {
    since: Instant,
    with_all: bool,
}

pub struct Plan {
    timing: Timing,
    services: BTreeMap<ServiceName, ServiceSlot>,
    tasks: BTreeMap<TaskPath, TaskSlot>,

    selected: Option<EntryId>,
    shown: Vec<EntryId>,
    visible: bool,
    inactive_since: Option<Instant>,

    list_at: Instant,
    running_at: Instant,
    selected_at: Instant,
    walk_due: bool,
    walking: bool,
    walk: u64,

    service_job: Option<InFlight>,
    task_jobs: Vec<Option<InFlight>>,

    services_progress: Progress,
    tasks_progress: Progress,
    last_progress: Option<(Progress, Progress)>,
    changed: bool,
    published: Option<Instant>,
    revision: u64,
}

impl Plan {
    pub fn new(timing: Timing, task_workers: usize, now: Instant) -> Self {
        let reading = Progress { reading: true, ..Default::default() };
        Self {
            timing,
            services: BTreeMap::new(),
            tasks: BTreeMap::new(),
            selected: None,
            shown: Vec::new(),
            visible: true,
            inactive_since: None,
            list_at: now,
            running_at: now + timing.running,
            selected_at: now,
            walk_due: true,
            walking: false,
            walk: 0,
            service_job: None,
            task_jobs: (0..task_workers).map(|_| None).collect(),
            services_progress: reading.clone(),
            tasks_progress: reading,
            last_progress: None,
            changed: false,
            published: None,
            revision: 0,
        }
    }

    // What the user does.

    pub fn request(&mut self, request: Request, now: Instant) {
        match request {
            Request::Refresh => self.read_all(now),
            Request::Select(entry) => {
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
            Request::Active(false) => self.inactive_since = self.inactive_since.or(Some(now)),
            Request::Active(true) => {
                if self.inactive_since.take().is_some_and(|since| now - since >= self.timing.away) {
                    self.read_all(now);
                }
            }
        }
    }

    fn read_all(&mut self, now: Instant) {
        self.list_at = now;
        for slot in self.services.values_mut() {
            slot.config = Due::WithAll;
        }
        // The tasks are read again as the walk finds them.
        self.walk_due = true;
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
            None => {}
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
                EntryId::Task(_) => None,
            });
            let name = preferred
                .chain(self.services.keys())
                .find(|name| self.services.get(*name).is_some_and(|slot| slot.config != Due::No))?
                .clone();
            let due = std::mem::replace(&mut self.services.get_mut(&name)?.config, Due::No);
            (ServiceJob::Config(name), due == Due::WithAll)
        };
        self.service_job = Some(InFlight { since: now, with_all });
        Some(job)
    }

    pub fn next_task_job(&mut self, now: Instant) -> Option<(usize, TaskJob)> {
        if !self.visible {
            return None;
        }
        let worker = self.task_jobs.iter().position(Option::is_none)?;
        let (job, with_all) = self.choose_task_job(now)?;
        self.task_jobs[worker] = Some(InFlight { since: now, with_all });
        Some((worker, job))
    }

    fn choose_task_job(&mut self, now: Instant) -> Option<(TaskJob, bool)> {
        if let Some(EntryId::Task(path)) = &self.selected
            && let Some(slot) = self.tasks.get_mut(path)
            && let Some(job) = slot.take_status().or_else(|| slot.take_definition())
        {
            return Some(job);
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
        self.service_job = None;
        match reply {
            ServiceReply::List(result) => {
                self.list_at = now + self.timing.services;
                match result {
                    Ok(list) => self.services_listed(list),
                    Err(error) => self.services_progress.problem = Some(error),
                }
            }
            ServiceReply::Config(name, result) => {
                if let Some(slot) = self.services.get_mut(&name) {
                    let config = Loadable::from(result);
                    if slot.entry.config != config {
                        Arc::make_mut(&mut slot.entry).config = config;
                        self.changed = true;
                    }
                }
            }
        }
    }

    fn services_listed(&mut self, list: Vec<ServiceStatus>) {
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
                    Arc::make_mut(&mut slot.entry).status = status;
                    self.changed = true;
                }
                None => {
                    let name = status.name.clone();
                    let entry = Arc::new(Service { status, config: Loadable::Pending });
                    self.services.insert(name, ServiceSlot { entry, config: Due::WithAll });
                    self.changed = true;
                }
            }
        }
    }

    pub fn task_found(&mut self, path: TaskPath) {
        let walk = self.walk;
        let slot = self.tasks.entry(path).or_insert_with_key(|path| {
            self.changed = true;
            let entry = Task { path: path.clone(), status: Loadable::Pending, definition: Loadable::Pending };
            TaskSlot { entry: Arc::new(entry), status: Due::No, definition: Due::No, walk }
        });
        slot.walk = walk;
        slot.status = Due::WithAll;
        slot.definition = Due::WithAll;
    }

    pub fn task_reply(&mut self, worker: usize, reply: TaskReply, now: Instant) {
        self.task_jobs[worker] = None;
        match reply {
            TaskReply::Walk(result) => {
                self.walking = false;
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
                self.update_task(&path, |task| &mut task.status, status);
            }
            TaskReply::Definition(path, result) => {
                let definition = Loadable::from(result);
                self.update_task(&path, |task| &mut task.definition, definition);
            }
        }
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
        Some(Snapshot {
            revision: self.revision,
            services: self.services.values().map(|slot| slot.entry.clone()).collect(),
            tasks: self.tasks.values().map(|slot| slot.entry.clone()).collect(),
            services_progress: self.services_progress.clone(),
            tasks_progress: self.tasks_progress.clone(),
        })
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
        (self.services_progress, self.tasks_progress) = (services.clone(), tasks.clone());
        // Before the first answer there is nothing to show.
        let progress = Some((services, tasks));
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
        let running_jobs = || self.task_jobs.iter().chain([&self.service_job]).flatten();
        let list = self.service_job.is_none().then_some(self.list_at);
        let free_worker = self.task_jobs.iter().any(Option::is_none);
        let running = (free_worker && !self.walking).then_some(self.running_at);
        let selected = self.selected.is_some().then_some(self.selected_at);
        let stalled =
            running_jobs().map(|job| job.since + self.timing.stalled).filter(|time| *time > now).min();
        [publication, list, running, selected, stalled].into_iter().flatten().min()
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

impl TaskSlot {
    fn take_status(&mut self) -> Option<(TaskJob, bool)> {
        self.status.take().map(|with_all| (TaskJob::Status(self.entry.path.clone()), with_all))
    }

    fn take_definition(&mut self) -> Option<(TaskJob, bool)> {
        self.definition.take().map(|with_all| (TaskJob::Definition(self.entry.path.clone()), with_all))
    }
}
