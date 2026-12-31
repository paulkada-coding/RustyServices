//! What the list shows for one entry, whether it is a service, a scheduled task or a startup app.

use crate::{
    logs::LogName,
    model::{
        Dependency, LastResult, Loadable, Origin, Processes, Provenance, Service, ServiceConfig, ServiceName,
        ServiceState, Snapshot, StartType, Task, TaskPath, TaskState, TaskStatus,
    },
    startup::{StartupEntry, StartupId, StartupState},
    text::fold,
    time::LocalTime,
    words,
};
use std::{collections::HashMap, sync::Arc};

/// Identifies an entry, whatever its position in the list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EntryId {
    Service(ServiceName),
    Task(TaskPath),
    Startup(StartupId),
    /// Never in the list: the logs have a tab of their own.
    Log(LogName),
}

impl EntryId {
    /// `None`: it is not in a list.
    pub fn kind(&self) -> Option<EntryKind> {
        match self {
            Self::Service(_) => Some(EntryKind::Service),
            Self::Task(_) => Some(EntryKind::Task),
            Self::Startup(_) => Some(EntryKind::Startup),
            Self::Log(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EntryKind {
    #[default]
    Service,
    Task,
    /// Starts when the user signs in.
    Startup,
}

impl EntryKind {
    pub const ALL: [Self; 3] = [Self::Service, Self::Task, Self::Startup];
    /// For what is kept once for each kind, in the order of [`Self::ALL`].
    pub const COUNT: usize = Self::ALL.len();

    /// After the last one comes the first.
    pub fn following(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::COUNT]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Service => "Service",
            Self::Task => "Task",
            Self::Startup => "Startup app",
        }
    }
}

/// Declared in the order used when the list is sorted by state: what needs attention comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryState {
    Failed,
    Running,
    Starting,
    Stopping,
    Paused,
    Queued,
    Ready,
    /// Of a startup app: Windows starts it. Whether it is running now is not known.
    On,
    Stopped,
    Disabled,
    Off,
    OffByPolicy,
    Unknown,
}

impl EntryState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Failed => "Failed",
            Self::Running => "Running",
            Self::Starting => "Starting",
            Self::Stopping => "Stopping",
            Self::Paused => "Paused",
            Self::Queued => "Queued",
            Self::Ready => "Ready",
            Self::On => "On",
            Self::Stopped => "Stopped",
            Self::Disabled => "Disabled",
            Self::Off => "Off",
            Self::OffByPolicy => "Off, by policy",
            Self::Unknown => "Unknown",
        }
    }

    /// Goes next to the label, so that the state never depends on color alone. Characters that Windows draws as
    /// color emoji, such as the warning sign, do not follow the theme and are avoided.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Failed => "✕",
            Self::Running => "●",
            Self::Starting | Self::Stopping | Self::Paused | Self::Queued => "◐",
            Self::Ready => "◷",
            Self::On => "✓",
            Self::Stopped => "○",
            Self::Disabled | Self::Off | Self::OffByPolicy => "⊘",
            Self::Unknown => "?",
        }
    }
}

/// Answers used by the filters. `None` means "not known", which is different from "no".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub running: Option<bool>,
    pub automatic: Option<bool>,
    pub failed: Option<bool>,
    pub disabled: Option<bool>,
    /// The program does not exist any more. Known only for startup apps.
    pub missing: Option<bool>,
}

/// What the process of a service uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub memory: u64,
    pub cpu: Option<f32>,
    /// How many other services live in the same process: the numbers belong to all of them.
    pub shared_with: u32,
}

#[derive(Clone, Debug)]
pub struct Row {
    /// Identifies the row for as long as the app runs; quicker to compare than `id`.
    pub key: u64,
    pub id: EntryId,
    pub name: Arc<str>,
    pub state: Loadable<EntryState>,
    /// When it starts, in words: "Automatic", "At sign-in".
    pub starts: Loadable<Arc<str>>,
    pub facts: Facts,
    /// `Ready(None)` when it does not apply: it has no process, or it is a task.
    pub load: Loadable<Option<Load>>,
    /// Only for tasks. `Ready(None)`: never.
    pub last_run: Loadable<Option<LocalTime>>,
    pub next_run: Loadable<Option<LocalTime>>,
    /// Only for startup apps: for whom it starts.
    pub who: Option<&'static str>,
    pub made_by: Loadable<Arc<str>>,
    /// Certainly part of Windows. While the origin is not known, this is false.
    pub is_windows: bool,
    pid: Option<u32>,
    /// The services it depends on, in lower case. Empty also when they are not known.
    pub(crate) needs: Vec<String>,
    /// Something about this entry could not be read.
    pub unreadable: bool,
    pub(crate) folded_name: String,
    pub(crate) searchable: String,
}

impl Row {
    fn new(key: u64, entry: &Entry) -> Self {
        match entry {
            Entry::Service(service) => Self::service(key, service),
            Entry::Task(task) => Self::task(key, task),
            Entry::Startup(startup) => Self::startup(key, startup),
        }
    }

    fn service(key: u64, service: &Service) -> Self {
        let status = &service.status;
        let state = service_state(service);
        let config = service.config.ready();
        let description = config.and_then(|config| config.description.ready());
        Self {
            key,
            id: EntryId::Service(status.name.clone()),
            name: status.display_name.clone(),
            state: Loadable::Ready(state),
            starts: service.config.map(|config| start_text(config.start_type, config.trigger_start()).into()),
            facts: Facts {
                running: known_state(status.state).map(|state| state == ServiceState::Running),
                automatic: config.and_then(|config| config.starts_by_itself()),
                failed: known_state(status.state).map(|_| state == EntryState::Failed),
                disabled: config.and_then(|config| match config.start_type {
                    StartType::Unknown => None,
                    start_type => Some(start_type == StartType::Disabled),
                }),
                missing: None,
            },
            load: Loadable::Pending,
            last_run: Loadable::Ready(None),
            next_run: Loadable::Ready(None),
            who: None,
            made_by: made_by(&service.provenance),
            is_windows: is_windows(&service.provenance),
            pid: status.pid,
            needs: config.map_or_else(Vec::new, needs),
            unreadable: service.config.is_unreadable(),
            folded_name: fold(&status.display_name),
            searchable: searchable([
                &status.display_name,
                &status.name.0,
                service.other_name().as_deref().unwrap_or_default(),
                description.map_or("", String::as_str),
            ]),
        }
    }

    fn task(key: u64, task: &Task) -> Self {
        let status = task.status.ready().filter(|status| status.state != TaskState::Unknown);
        let disabled = status.map(|status| status.state == TaskState::Disabled);
        let triggered =
            task.definition.ready().map(|definition| definition.triggers.iter().any(|t| t.enabled));
        let description = task.definition.ready().map_or("", |definition| definition.description.as_str());
        Self {
            key,
            id: EntryId::Task(task.path.clone()),
            name: task.path.name().into(),
            state: task.status.map(task_state),
            starts: task.definition.map(|definition| words::starts(definition).into()),
            facts: Facts {
                running: status.map(|status| status.state == TaskState::Running),
                automatic: match (disabled, triggered) {
                    (Some(true), _) | (_, Some(false)) => Some(false),
                    (Some(false), Some(true)) => Some(true),
                    _ => None,
                },
                failed: status.map(|status| matches!(status.last_result, LastResult::Failed(_))),
                disabled,
                missing: None,
            },
            load: Loadable::Ready(None),
            last_run: task.status.map(|status| status.last_run),
            next_run: task.status.map(|status| status.next_run),
            who: None,
            made_by: made_by(&task.provenance),
            is_windows: is_windows(&task.provenance),
            pid: None,
            needs: Vec::new(),
            unreadable: task.status.is_unreadable() || task.definition.is_unreadable(),
            folded_name: fold(task.path.name()),
            searchable: searchable([&task.path.0, description, ""]),
        }
    }

    fn startup(key: u64, startup: &StartupEntry) -> Self {
        let place = startup.id.place;
        let is_on = startup.state.ready().and_then(|state| state.is_on());
        Self {
            key,
            id: EntryId::Startup(startup.id.clone()),
            name: startup.title.clone(),
            state: startup.state.map(startup_state),
            starts: Loadable::Ready(if place.is_once() { "Only once" } else { "At sign-in" }.into()),
            facts: Facts {
                // Windows does not say which program came from here.
                running: None,
                automatic: is_on,
                failed: None,
                disabled: is_on.map(|is_on| !is_on),
                missing: startup.is_missing(),
            },
            load: Loadable::Ready(None),
            last_run: Loadable::Ready(None),
            next_run: Loadable::Ready(None),
            who: Some(if place.is_for_everyone() { "Everyone" } else { "You" }),
            made_by: made_by(&startup.provenance),
            is_windows: is_windows(&startup.provenance),
            pid: None,
            needs: Vec::new(),
            unreadable: startup.runs.is_unreadable() || startup.state.is_unreadable(),
            folded_name: fold(&startup.title),
            searchable: searchable([
                &startup.title,
                &startup.id.name,
                startup.runs.ready().map_or("", |runs| runs),
            ]),
        }
    }
}

fn needs(config: &ServiceConfig) -> Vec<String> {
    let names = config.depends_on.iter().filter_map(|dependency| match dependency {
        Dependency::Service(name) => Some(name.0.to_lowercase()),
        Dependency::Group(_) => None,
    });
    names.collect()
}

fn is_windows(provenance: &Loadable<Provenance>) -> bool {
    provenance.ready().is_some_and(|provenance| provenance.origin == Origin::Windows)
}

fn made_by(provenance: &Loadable<Provenance>) -> Loadable<Arc<str>> {
    provenance.map(|provenance| words::origin(&provenance.origin).into())
}

/// A line break between the texts keeps a word from matching across two of them.
fn searchable<const N: usize>(texts: [&str; N]) -> String {
    fold(&texts.join("\n"))
}

fn known_state(state: ServiceState) -> Option<ServiceState> {
    (state != ServiceState::Unknown).then_some(state)
}

pub fn service_state(service: &Service) -> EntryState {
    match service.status.state {
        ServiceState::Running => EntryState::Running,
        ServiceState::Starting => EntryState::Starting,
        ServiceState::Stopping => EntryState::Stopping,
        ServiceState::Paused => EntryState::Paused,
        ServiceState::Stopped if service.status.failure.is_some() => EntryState::Failed,
        ServiceState::Stopped => EntryState::Stopped,
        ServiceState::Unknown => EntryState::Unknown,
    }
}

pub fn task_state(status: &TaskStatus) -> EntryState {
    match status.state {
        TaskState::Disabled => EntryState::Disabled,
        TaskState::Queued => EntryState::Queued,
        TaskState::Running => EntryState::Running,
        TaskState::Ready if matches!(status.last_result, LastResult::Failed(_)) => EntryState::Failed,
        TaskState::Ready => EntryState::Ready,
        TaskState::Unknown => EntryState::Unknown,
    }
}

pub fn startup_state(state: &StartupState) -> EntryState {
    match state {
        StartupState::On | StartupState::OnByPolicy => EntryState::On,
        StartupState::Off { .. } => EntryState::Off,
        StartupState::OffByPolicy => EntryState::OffByPolicy,
        StartupState::Unknown => EntryState::Unknown,
    }
}

/// The same words as the Windows console.
pub fn start_text(start_type: StartType, trigger_start: bool) -> &'static str {
    match (start_type, trigger_start) {
        (StartType::Boot, _) => "Boot",
        (StartType::System, _) => "System",
        (StartType::Automatic, false) => "Automatic",
        (StartType::Automatic, true) => "Automatic (trigger)",
        (StartType::AutomaticDelayed, false) => "Automatic (delayed)",
        (StartType::AutomaticDelayed, true) => "Automatic (delayed, trigger)",
        (StartType::Manual, false) => "Manual",
        (StartType::Manual, true) => "Manual (trigger)",
        (StartType::Disabled, _) => "Disabled",
        (StartType::Unknown, _) => "Unknown",
    }
}

#[derive(Clone)]
enum Entry {
    Service(Arc<Service>),
    Task(Arc<Task>),
    Startup(Arc<StartupEntry>),
}

impl Entry {
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Service(a), Self::Service(b)) => Arc::ptr_eq(a, b),
            (Self::Task(a), Self::Task(b)) => Arc::ptr_eq(a, b),
            (Self::Startup(a), Self::Startup(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// The rows of a snapshot. Only the entries that changed are worked out again.
#[derive(Default)]
pub struct Rows {
    list: Vec<Row>,
    known: HashMap<EntryId, (Entry, u64)>,
    last_key: u64,
}

impl Rows {
    pub fn list(&self) -> &[Row] {
        &self.list
    }

    pub fn update(&mut self, snapshot: &Snapshot) {
        let mut old: HashMap<u64, Row> = self.list.drain(..).map(|row| (row.key, row)).collect();
        let mut known =
            HashMap::with_capacity(snapshot.services.len() + snapshot.tasks.len() + snapshot.startup.len());
        let services = snapshot
            .services
            .iter()
            .map(|service| (EntryId::Service(service.status.name.clone()), Entry::Service(service.clone())));
        let tasks =
            snapshot.tasks.iter().map(|task| (EntryId::Task(task.path.clone()), Entry::Task(task.clone())));
        let startup = snapshot
            .startup
            .iter()
            .map(|entry| (EntryId::Startup(entry.id.clone()), Entry::Startup(entry.clone())));
        for (id, entry) in services.chain(tasks).chain(startup) {
            let before = self.known.get(&id);
            let key = before.map_or_else(
                || {
                    self.last_key += 1;
                    self.last_key
                },
                |(_, key)| *key,
            );
            let unchanged = before.is_some_and(|(before, _)| before.is_same(&entry));
            let row = old.remove(&key).filter(|_| unchanged).unwrap_or_else(|| Row::new(key, &entry));
            self.list.push(row);
            known.insert(id, (entry, key));
        }
        self.known = known;
        self.update_load(&snapshot.processes);
    }

    fn update_load(&mut self, processes: &Loadable<Arc<Processes>>) {
        let mut services: HashMap<u32, u32> = HashMap::new();
        for pid in self.list.iter().filter_map(|row| row.pid) {
            *services.entry(pid).or_default() += 1;
        }
        for row in &mut self.list {
            row.load = match (row.pid, processes) {
                (None, _) => Loadable::Ready(None),
                (Some(pid), Loadable::Ready(processes)) => match processes.get(&pid) {
                    Some(usage) => Loadable::Ready(Some(Load {
                        memory: usage.memory,
                        cpu: usage.cpu,
                        shared_with: services[&pid] - 1,
                    })),
                    // It started after the processes were read, or it is ending.
                    None => Loadable::Pending,
                },
                (Some(_), other) => other.map(|_| None),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        demo::Demo,
        model::{TaskDefinition, Trigger, TriggerKind, Usage},
        source::Problem,
        task_draft::Uneditable,
    };

    fn task(state: TaskState, last_result: LastResult, triggers: &[(TriggerKind, bool)]) -> Row {
        let triggers =
            triggers.iter().map(|&(kind, enabled)| Trigger { enabled, ..Trigger::new(kind) }).collect();
        Row::task(
            1,
            &Task {
                path: TaskPath(r"\Contoso\Nightly".into()),
                status: Loadable::Ready(TaskStatus { state, last_run: None, last_result, next_run: None }),
                definition: Loadable::Ready(TaskDefinition {
                    description: "Copies the files".into(),
                    author: String::new(),
                    hidden: false,
                    account: String::new(),
                    elevated: false,
                    triggers,
                    actions: Vec::new(),
                    draft: Err(Uneditable::SeveralActions),
                    kept: Vec::new(),
                    is_ordinary: false,
                    xml: "".into(),
                }),
                provenance: Loadable::Pending,
            },
        )
    }

    fn failure() -> LastResult {
        LastResult::Failed(Problem { code: 1, message: "".into() })
    }

    #[test]
    fn each_kind_is_at_its_own_place() {
        for (ix, kind) in EntryKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, ix);
            assert_eq!(kind.following() as usize, (ix + 1) % EntryKind::COUNT);
        }
    }

    #[test]
    fn a_failed_run_shows_unless_something_newer_is_known() {
        assert_eq!(task(TaskState::Ready, failure(), &[]).state, Loadable::Ready(EntryState::Failed));
        assert_eq!(task(TaskState::Running, failure(), &[]).state, Loadable::Ready(EntryState::Running));
        assert_eq!(task(TaskState::Disabled, failure(), &[]).state, Loadable::Ready(EntryState::Disabled));
        // The filter still finds them: their last run did fail.
        assert_eq!(task(TaskState::Disabled, failure(), &[]).facts.failed, Some(true));
    }

    #[test]
    fn a_task_is_automatic_if_an_enabled_trigger_can_start_it() {
        let automatic = |state, triggers: &[_]| task(state, LastResult::Success, triggers).facts.automatic;
        assert_eq!(automatic(TaskState::Ready, &[(TriggerKind::Daily, true)]), Some(true));
        assert_eq!(automatic(TaskState::Ready, &[(TriggerKind::Daily, false)]), Some(false));
        assert_eq!(automatic(TaskState::Ready, &[]), Some(false));
        assert_eq!(automatic(TaskState::Disabled, &[(TriggerKind::Daily, true)]), Some(false));
    }

    #[test]
    fn triggers_in_words() {
        let starts = |triggers: &[_]| task(TaskState::Ready, LastResult::Success, triggers).starts;
        let words = |text: &str| Loadable::Ready(text.into());
        assert_eq!(starts(&[]), words("On request"));
        assert_eq!(
            starts(&[
                (TriggerKind::SignIn, true),
                (TriggerKind::Daily, true),
                (TriggerKind::Daily, true),
                (TriggerKind::Idle, false),
            ]),
            words("At sign-in, Daily")
        );
    }

    #[test]
    fn what_was_not_read_is_unknown_and_not_false() {
        let pending = Task {
            path: TaskPath(r"\A".into()),
            status: Loadable::Pending,
            definition: Loadable::Denied,
            provenance: Loadable::Denied,
        };
        let row = Row::task(1, &pending);
        assert_eq!(
            row.facts,
            Facts { running: None, automatic: None, failed: None, disabled: None, missing: None }
        );
        assert!(row.unreadable && !row.is_windows);
        assert_eq!(row.starts, Loadable::Denied);
    }

    #[test]
    fn a_startup_app_says_only_what_is_known() {
        use crate::startup::StartupPlace;
        let row = |place, state, provenance| {
            Row::startup(
                1,
                &StartupEntry {
                    id: StartupId { place, name: "Example".into() },
                    title: "Example".into(),
                    runs: Loadable::Ready(r"C:\Example\chat.exe --hidden".into()),
                    state,
                    provenance,
                },
            )
        };
        let made =
            || Loadable::Ready(Provenance { origin: Origin::ThirdParty("Contoso".into()), file: "".into() });
        let on = row(StartupPlace::UserRun, Loadable::Ready(StartupState::On), made());
        assert_eq!(on.state, Loadable::Ready(EntryState::On));
        assert_eq!(
            (on.facts.automatic, on.facts.disabled, on.facts.missing),
            (Some(true), Some(false), Some(false))
        );
        assert_eq!((on.who, on.facts.running), (Some("You"), None));
        assert_eq!(on.made_by, Loadable::Ready("Contoso".into()));
        assert!(on.searchable.contains("chat.exe"));
        let gone = Loadable::Failed(Problem { code: crate::startup::FILE_NOT_FOUND, message: "".into() });
        let off = row(StartupPlace::PcOnce, Loadable::Ready(StartupState::OffByPolicy), gone);
        assert_eq!(
            (off.facts.disabled, off.facts.missing, off.who),
            (Some(true), Some(true), Some("Everyone"))
        );
        assert_eq!(off.starts, Loadable::Ready("Only once".into()));
        let unknown = row(StartupPlace::PcRun, Loadable::Ready(StartupState::Unknown), Loadable::Denied);
        assert_eq!((unknown.facts.automatic, unknown.facts.missing), (None, None));
        assert!(row(StartupPlace::PcRun, Loadable::Denied, Loadable::Pending).unreadable);
    }

    #[test]
    fn rows_keep_their_key_when_their_values_change() {
        let mut demo = Demo::new(30, 20, 7);
        let mut rows = Rows::default();
        rows.update(&demo.snapshot());
        let before = rows.list().to_vec();
        demo.tick();
        rows.update(&demo.snapshot());
        assert_eq!(rows.list().len(), 50);
        assert!(before.iter().zip(rows.list()).all(|(a, b)| a.key == b.key && a.id == b.id));
        assert!(before.iter().zip(rows.list()).any(|(a, b)| a.state != b.state));
        let keys: std::collections::HashSet<u64> = rows.list().iter().map(|row| row.key).collect();
        assert_eq!(keys.len(), 50);
    }

    #[test]
    fn processes_shared_by_several_services_are_marked() {
        let mut snapshot = Demo::new(4, 1, 7).snapshot();
        for (service, pid) in snapshot.services.iter_mut().zip([Some(10), Some(10), Some(20), None]) {
            Arc::make_mut(service).status.pid = pid;
        }
        let mut rows = Rows::default();
        rows.update(&snapshot);
        assert_eq!(rows.list()[0].load, Loadable::Pending);
        snapshot.processes = Loadable::Ready(Arc::new([(10, Usage { memory: 5, cpu: None })].into()));
        rows.update(&snapshot);
        let loads: Vec<_> = rows.list().iter().map(|row| row.load.clone()).collect();
        let shared = Loadable::Ready(Some(Load { memory: 5, cpu: None, shared_with: 1 }));
        assert_eq!(
            loads,
            [shared.clone(), shared, Loadable::Pending, Loadable::Ready(None), Loadable::Ready(None)]
        );
        snapshot.processes = Loadable::Denied;
        rows.update(&snapshot);
        assert_eq!(rows.list()[0].load, Loadable::Denied);
        assert_eq!(rows.list()[3].load, Loadable::Ready(None));
    }

    #[test]
    fn entries_that_disappear_leave_the_rows() {
        let mut snapshot = Demo::new(3, 3, 7).snapshot();
        let mut rows = Rows::default();
        rows.update(&snapshot);
        let gone = rows.list()[0].id.clone();
        snapshot.services.remove(0);
        rows.update(&snapshot);
        assert_eq!(rows.list().len(), 5);
        assert!(rows.list().iter().all(|row| row.id != gone));
    }
}
