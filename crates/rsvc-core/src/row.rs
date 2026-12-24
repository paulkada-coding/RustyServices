//! What the list shows for one entry, whether it is a service or a scheduled task.

use crate::{
    model::{
        LastResult, Loadable, Service, ServiceName, ServiceState, Snapshot, StartType, Task, TaskDefinition,
        TaskPath, TaskState, TaskStatus, TriggerKind,
    },
    text::fold,
};
use std::{collections::HashMap, sync::Arc};

/// Identifies an entry, whatever its position in the list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EntryId {
    Service(ServiceName),
    Task(TaskPath),
}

impl EntryId {
    pub fn kind(&self) -> EntryKind {
        match self {
            Self::Service(_) => EntryKind::Service,
            Self::Task(_) => EntryKind::Task,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    Service,
    Task,
}

impl EntryKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Service => "Service",
            Self::Task => "Task",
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
    Stopped,
    Disabled,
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
            Self::Stopped => "Stopped",
            Self::Disabled => "Disabled",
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
            Self::Stopped => "○",
            Self::Disabled => "⊘",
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
            starts: service.config.map(|config| start_text(config.start_type, config.trigger_start).into()),
            facts: Facts {
                running: known_state(status.state).map(|state| state == ServiceState::Running),
                automatic: config.and_then(|config| config.starts_by_itself()),
                failed: known_state(status.state).map(|_| state == EntryState::Failed),
                disabled: config.and_then(|config| match config.start_type {
                    StartType::Unknown => None,
                    start_type => Some(start_type == StartType::Disabled),
                }),
            },
            unreadable: service.config.is_unreadable(),
            folded_name: fold(&status.display_name),
            searchable: searchable([
                &status.display_name,
                &status.name.0,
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
            starts: task.definition.map(|definition| triggers_text(definition).into()),
            facts: Facts {
                running: status.map(|status| status.state == TaskState::Running),
                automatic: match (disabled, triggered) {
                    (Some(true), _) | (_, Some(false)) => Some(false),
                    (Some(false), Some(true)) => Some(true),
                    _ => None,
                },
                failed: status.map(|status| matches!(status.last_result, LastResult::Failed(_))),
                disabled,
            },
            unreadable: task.status.is_unreadable() || task.definition.is_unreadable(),
            folded_name: fold(task.path.name()),
            searchable: searchable([&task.path.0, description, ""]),
        }
    }
}

/// A line break between the texts keeps a word from matching across two of them.
fn searchable(texts: [&str; 3]) -> String {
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

pub fn trigger_text(kind: TriggerKind) -> &'static str {
    match kind {
        TriggerKind::Once => "At a set time",
        TriggerKind::Daily => "Daily",
        TriggerKind::Weekly => "Weekly",
        TriggerKind::Monthly => "Monthly",
        TriggerKind::SignIn => "At sign-in",
        TriggerKind::Startup => "At startup",
        TriggerKind::Idle => "When idle",
        TriggerKind::Event => "On an event",
        TriggerKind::Session => "On lock or unlock",
        TriggerKind::Registration => "When registered",
        TriggerKind::Maintenance => "During maintenance",
        TriggerKind::Other => "On a Windows signal",
    }
}

/// The kinds of trigger that are switched on, each one once.
pub fn triggers_text(definition: &TaskDefinition) -> String {
    let mut kinds: Vec<&str> = Vec::new();
    for trigger in definition.triggers.iter().filter(|trigger| trigger.enabled) {
        let kind = trigger_text(trigger.kind);
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    if kinds.is_empty() { "On request".into() } else { kinds.join(", ") }
}

#[derive(Clone)]
enum Entry {
    Service(Arc<Service>),
    Task(Arc<Task>),
}

impl Entry {
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Service(a), Self::Service(b)) => Arc::ptr_eq(a, b),
            (Self::Task(a), Self::Task(b)) => Arc::ptr_eq(a, b),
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
        let mut known = HashMap::with_capacity(snapshot.services.len() + snapshot.tasks.len());
        let services = snapshot
            .services
            .iter()
            .map(|service| (EntryId::Service(service.status.name.clone()), Entry::Service(service.clone())));
        let tasks =
            snapshot.tasks.iter().map(|task| (EntryId::Task(task.path.clone()), Entry::Task(task.clone())));
        for (id, entry) in services.chain(tasks) {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo::Demo, model::Trigger, source::Problem};

    fn task(state: TaskState, last_result: LastResult, triggers: &[(TriggerKind, bool)]) -> Row {
        let triggers = triggers.iter().map(|&(kind, enabled)| Trigger { kind, enabled }).collect();
        Row::task(
            1,
            &Task {
                path: TaskPath(r"\Contoso\Nightly".into()),
                status: Loadable::Ready(TaskStatus { state, last_run: None, last_result, next_run: None }),
                definition: Loadable::Ready(TaskDefinition {
                    description: "Copies the files".into(),
                    author: String::new(),
                    hidden: false,
                    triggers,
                }),
            },
        )
    }

    fn failure() -> LastResult {
        LastResult::Failed(Problem { code: 1, message: "".into() })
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
        let pending =
            Task { path: TaskPath(r"\A".into()), status: Loadable::Pending, definition: Loadable::Denied };
        let row = Row::task(1, &pending);
        assert_eq!(row.facts, Facts { running: None, automatic: None, failed: None, disabled: None });
        assert!(row.unreadable);
        assert_eq!(row.starts, Loadable::Denied);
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
