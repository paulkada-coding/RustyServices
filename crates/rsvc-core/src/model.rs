//! What is known about each service and task. They stay two separate types: their data differ too much.

use crate::{
    english::English,
    events::Records,
    history::History,
    log_change::{LogEntry, ReadCopy},
    row::EntryId,
    source::{Problem, SourceError, UnreadableFolder},
    startup::{StartupEntry, UnreadablePlace},
    task_draft::{TaskDraft, Uneditable},
    time::LocalTime,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt, sync::Arc};

/// The internal name, such as `wuauserv`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ServiceName(pub Arc<str>);

/// The full path, such as `\Microsoft\Windows\Defrag\ScheduledDefrag`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TaskPath(pub Arc<str>);

impl TaskPath {
    pub fn name(&self) -> &str {
        self.0.rsplit('\\').next().unwrap_or(&self.0)
    }

    pub fn is_inside(&self, folder: &TaskPath) -> bool {
        let folder = folder.0.trim_end_matches('\\');
        self.0.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'))
    }
}

impl fmt::Display for ServiceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for TaskPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Used for every value that arrives after the name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Loadable<T> {
    #[default]
    Pending,
    Ready(T),
    /// Access denied: say so, do not guess.
    Denied,
    Failed(Problem),
}

impl<T> Loadable<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Pending)
    }

    /// Windows was asked, and did not answer.
    pub fn is_unreadable(&self) -> bool {
        matches!(self, Self::Denied | Self::Failed(_))
    }

    pub fn map<U>(&self, change: impl FnOnce(&T) -> U) -> Loadable<U> {
        match self {
            Self::Pending => Loadable::Pending,
            Self::Ready(value) => Loadable::Ready(change(value)),
            Self::Denied => Loadable::Denied,
            Self::Failed(problem) => Loadable::Failed(problem.clone()),
        }
    }
}

impl<T> From<Result<T, SourceError>> for Loadable<T> {
    fn from(result: Result<T, SourceError>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(SourceError::Denied) => Self::Denied,
            Err(SourceError::NotFound) => Self::Failed(Problem { code: 2, message: "Not found.".into() }),
            Err(SourceError::InvalidQuery(reason)) => Self::Failed(Problem { code: 0, message: reason }),
            Err(SourceError::Failed(problem)) => Self::Failed(problem),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Running,
    Starting,
    Stopping,
    Paused,
    Stopped,
    Unknown,
}

/// What a list of all the services gives for each of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceStatus {
    pub name: ServiceName,
    pub display_name: Arc<str>,
    pub state: ServiceState,
    pub pid: Option<u32>,
    /// Why it stopped, when it was because of an error.
    pub failure: Option<Problem>,
    /// It is running and says that it can be stopped.
    pub accepts_stop: bool,
    /// Windows made it from a template for a user who is signed in, and will delete it when they sign out.
    pub is_user_copy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartType {
    Boot,
    System,
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
    Unknown,
}

/// Something that makes Windows start or stop a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceTrigger {
    pub kind: ServiceTriggerKind,
    /// `false`: it stops the service instead.
    pub starts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceTriggerKind {
    Device,
    Network,
    Domain,
    Firewall,
    GroupPolicy,
    /// A program contacts the service.
    Request,
    /// A signal internal to Windows.
    Signal,
    Event,
    Other,
}

/// What has to run before a service can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dependency {
    /// The name as it was written: upper and lower case can differ from the real one.
    Service(ServiceName),
    /// At least one service of a group.
    Group(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryAction {
    Nothing,
    Restart,
    /// A second way of restarting a service, which few of them use.
    OwnRestart,
    RestartPc,
    RunCommand,
    /// Added by a version of Windows newer than this app, which could not put it back.
    Unknown,
}

/// What Windows does when a service fails. All that this app can change: not the command, or it could be used to run any
/// program with full rights.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnFailure {
    /// For the first failure, the second, and so on; the last one is repeated. With the delay in milliseconds.
    pub actions: Vec<(RecoveryAction, u32)>,
    /// After how many seconds without failures the next one is again the first. `None`: never, or there are no actions.
    pub forget_after: Option<u32>,
    /// Also when the service stops by itself and reports an error, not only when its process disappears.
    pub on_errors: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovery {
    pub on_failure: OnFailure,
    /// For [`RecoveryAction::RunCommand`].
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceConfig {
    pub start_type: StartType,
    pub triggers: Vec<ServiceTrigger>,
    pub account: String,
    /// It can live in the same process as others, which then have the same account.
    pub shares_process: bool,
    pub command: String,
    pub depends_on: Vec<Dependency>,
    pub recovery: Loadable<Recovery>,
    /// Windows refuses to let anybody change it, administrators included.
    pub protected: Loadable<bool>,
    /// Read on its own: a few services point to a text that is missing.
    pub description: Loadable<String>,
    /// Apart, because it would be the largest part of what is read.
    pub english: Box<English>,
}

impl ServiceConfig {
    /// Windows starts it when something happens, whatever the start type says (unless it is disabled).
    pub fn trigger_start(&self) -> bool {
        self.triggers.iter().any(|trigger| trigger.starts)
    }

    pub fn starts_by_itself(&self) -> Option<bool> {
        match self.start_type {
            StartType::Boot | StartType::System | StartType::Automatic | StartType::AutomaticDelayed => {
                Some(true)
            }
            StartType::Manual => Some(self.trigger_start()),
            StartType::Disabled => Some(false),
            StartType::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub status: ServiceStatus,
    pub config: Loadable<ServiceConfig>,
    pub provenance: Loadable<Provenance>,
}

/// Who made an entry, according to the signature of the file that really runs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Not signed, or the signature is not valid.
    Unsigned,
    /// It runs something through this program, which says nothing about who made it.
    Through(Arc<str>),
    ThirdParty(Arc<str>),
    /// Made by Microsoft, but not part of Windows.
    Microsoft,
    Windows,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provenance {
    pub origin: Origin,
    /// The file the origin was decided on.
    pub file: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    Disabled,
    Queued,
    Ready,
    Running,
    Unknown,
}

/// What the last run left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LastResult {
    NeverRun,
    Success,
    /// Not finished, or reported by the scheduler for a reason that is not an error.
    Information(Problem),
    Failed(Problem),
}

impl LastResult {
    /// Codes from 0x41300 to 0x413FF are the scheduler's own and are not errors, although they are not 0 either.
    /// `message` is asked only for the codes of Windows: small numbers are chosen freely by each program, and
    /// Windows' explanation would mislead.
    pub fn from_code(code: u32, message: impl FnOnce(u32) -> Arc<str>) -> Self {
        const NEVER_RUN: u32 = 0x41303;
        match code {
            0 => Self::Success,
            NEVER_RUN => Self::NeverRun,
            0x41300..=0x413FF => Self::Information(Problem { code, message: message(code) }),
            _ if code <= 0xFFFF => Self::Failed(Problem { code, message: "The program reported".into() }),
            _ => Self::Failed(Problem { code, message: message(code) }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskStatus {
    pub state: TaskState,
    pub last_run: Option<LocalTime>,
    pub last_result: LastResult,
    pub next_run: Option<LocalTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerKind {
    Once,
    Daily,
    Weekly,
    Monthly,
    SignIn,
    Startup,
    Idle,
    Event,
    Session,
    Registration,
    /// During the automatic maintenance of Windows.
    Maintenance,
    /// Kinds that Windows uses for itself and does not document.
    Other,
}

/// On which days a trigger repeats.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Calendar {
    /// Every how many days or weeks.
    pub every: u32,
    /// 0 is Sunday.
    pub weekdays: Vec<u8>,
    /// Which weeks of the month, as written by Windows: "1" to "4", or "Last".
    pub weeks: Vec<String>,
    /// Days of the month, or "Last".
    pub days: Vec<String>,
    /// 1 is January. Empty means all.
    pub months: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    pub enabled: bool,
    pub calendar: Calendar,
    pub start: Option<LocalTime>,
    pub end: Option<LocalTime>,
    /// Seconds between the repetitions.
    pub repeat: Option<u64>,
    /// Seconds to wait after the event.
    pub delay: Option<u64>,
    /// Only for this user.
    pub user: Option<String>,
    /// What else is known, in words of Windows: the log of an event, the change of a session.
    pub detail: Option<String>,
}

impl Trigger {
    pub fn new(kind: TriggerKind) -> Self {
        Self {
            kind,
            enabled: true,
            calendar: Calendar::default(),
            start: None,
            end: None,
            repeat: None,
            delay: None,
            user: None,
            detail: None,
        }
    }
}

/// What a task does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Program {
        command: String,
        arguments: String,
    },
    /// Code that runs inside Windows, known only by its identifier.
    Component {
        class: String,
    },
    /// Mail and messages, which Windows does not execute any more.
    Retired(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskDefinition {
    pub description: String,
    pub author: String,
    pub hidden: bool,
    pub account: String,
    /// Runs with administrator rights, if the account has them.
    pub elevated: bool,
    pub triggers: Vec<Trigger>,
    pub actions: Vec<Action>,
    /// What can be edited, or why nothing can.
    pub draft: Result<TaskDraft, Uneditable>,
    /// Settings that are not in the draft and are not the usual ones, as Windows calls them. An edit leaves them as they are.
    pub kept: Vec<String>,
    /// It runs as the user of the app, only while signed in, with normal rights: the app can change it by itself.
    pub is_ordinary: bool,
    /// The whole definition, as Windows writes it.
    pub xml: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub path: TaskPath,
    pub status: Loadable<TaskStatus>,
    pub definition: Loadable<TaskDefinition>,
    pub provenance: Loadable<Provenance>,
}

/// What a process uses. Its number can be taken by another process after it ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    /// Memory that only this process uses: the same number as in Task Manager.
    pub memory: u64,
    /// Percentage of the whole PC. `None` until it has been observed for a while.
    pub cpu: Option<f32>,
}

pub type Processes = HashMap<u32, Usage>;

/// How far the reading of one kind of entry is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// The names are complete.
    pub listed: bool,
    /// A read of everything is in progress.
    pub reading: bool,
    /// Windows has not answered a request for a long time.
    pub stalled: bool,
    /// Why the last list of names failed. The entries shown are those known before.
    pub problem: Option<SourceError>,
    /// Folders of tasks whose content is unknown.
    pub unreadable_folders: Vec<UnreadableFolder>,
    /// The same for the startup apps.
    pub unreadable_places: Vec<UnreadablePlace>,
}

/// The changes made from this app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub history: Arc<History>,
    /// The number of the change being made now. There is only one at a time.
    pub running: Option<u64>,
    /// The last change that ended since the app started.
    pub last: Option<u64>,
    /// The history could not be read, or the result of a change could not be written.
    pub problem: Option<Problem>,
    /// The last change was not made, because it could not be written in the history.
    pub not_started: Option<Problem>,
}

/// The program with administrator rights, while it is running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Helper {
    pub process: u32,
    /// It stays until the user locks or the app closes. Otherwise it ends after some time without changes.
    pub until_locked: bool,
}

/// What the user asked about the administrator rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Unlock,
    Lock,
}

/// Something about the administrator rights that the user did not ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwitchProblem {
    /// Not because the user refused: that is an answer, not a problem.
    NotUnlocked(Problem),
    /// The program was told to end, and is still there.
    NotLocked,
    /// The program ended by itself, or somebody closed it.
    Ended,
}

/// Whether a change needs the permission prompt: as it is, not as it was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Standard,
    /// The user has not answered the prompt yet.
    Unlocking,
    Administrator {
        until_locked: bool,
    },
    /// The rights are still there: the change in progress has to end first.
    Locking,
}

/// About the app itself and the program with administrator rights, which is a separate one.
#[derive(Clone, Debug, Default)]
pub struct Own {
    pub usage: Loadable<Usage>,
    pub helper: Option<Helper>,
    /// Only if it is running.
    pub helper_usage: Loadable<Usage>,
    /// Asked, and not finished yet.
    pub switch: Option<Switch>,
    pub problem: Option<SwitchProblem>,
}

impl Own {
    pub fn access(&self) -> Access {
        match (&self.helper, self.switch) {
            (Some(_), Some(Switch::Lock)) => Access::Locking,
            (Some(helper), _) => Access::Administrator { until_locked: helper.until_locked },
            (None, Some(Switch::Unlock)) => Access::Unlocking,
            (None, _) => Access::Standard,
        }
    }
}

/// Everything known at one moment. Copying it is cheap: the entries are shared.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub revision: u64,
    pub services: Vec<Arc<Service>>,
    pub tasks: Vec<Arc<Task>>,
    pub startup: Vec<Arc<StartupEntry>>,
    /// The processes of the services.
    pub processes: Loadable<Arc<Processes>>,
    /// Only `reading` and `stalled` are used.
    pub origins_progress: Progress,
    pub changes: Changes,
    pub own: Own,
    /// Only while an entry is selected.
    pub recorded: Option<Recorded>,
    pub services_progress: Progress,
    pub tasks_progress: Progress,
    pub startup_progress: Progress,
    /// Only the logs that a change is about.
    pub logs: Vec<Arc<LogEntry>>,
    /// Those that only administrators can read.
    pub read_logs: Vec<ReadCopy>,
}

/// What Windows recorded about the selected entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub entry: EntryId,
    pub records: Loadable<Arc<Records>>,
}

impl Snapshot {
    /// The tasks that start when somebody signs in, among those whose definition is known.
    pub fn tasks_at_sign_in(&self) -> usize {
        let starts = |task: &&Arc<Task>| {
            let is_enabled = task.status.ready().is_none_or(|status| status.state != TaskState::Disabled);
            let is_it = |trigger: &Trigger| trigger.enabled && trigger.kind == TriggerKind::SignIn;
            is_enabled && task.definition.ready().is_some_and(|known| known.triggers.iter().any(is_it))
        };
        self.tasks.iter().filter(starts).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> TaskPath {
        TaskPath(text.into())
    }

    #[test]
    fn disabled_tasks_do_not_start_at_sign_in() {
        let mut snapshot = crate::demo::Demo::new(0, 40, 2026).snapshot();
        let count = snapshot.tasks_at_sign_in();
        assert!(count > 0 && count < 40);
        for task in &mut snapshot.tasks {
            if let Loadable::Ready(status) = &mut Arc::make_mut(task).status {
                status.state = TaskState::Disabled;
            }
        }
        assert_eq!(snapshot.tasks_at_sign_in(), 0);
    }

    #[test]
    fn the_access_is_the_real_one() {
        let helper = |until_locked| Some(Helper { process: 7, until_locked });
        let access = |helper, switch| Own { helper, switch, ..Default::default() }.access();
        assert_eq!(access(None, None), Access::Standard);
        assert_eq!(access(None, Some(Switch::Unlock)), Access::Unlocking, "asked is not given");
        assert_eq!(access(helper(true), Some(Switch::Unlock)), Access::Administrator { until_locked: true });
        assert_eq!(access(helper(false), None), Access::Administrator { until_locked: false });
        assert_eq!(access(helper(true), Some(Switch::Lock)), Access::Locking, "it still has the rights");
        assert_eq!(access(None, Some(Switch::Lock)), Access::Standard);
    }

    #[test]
    fn task_paths() {
        assert_eq!(path(r"\Microsoft\Windows\Defrag\ScheduledDefrag").name(), "ScheduledDefrag");
        assert_eq!(path(r"\Backup").name(), "Backup");
        assert!(path(r"\A\B\C").is_inside(&path(r"\A")));
        assert!(path(r"\A").is_inside(&path(r"\")));
        assert!(!path(r"\AB\C").is_inside(&path(r"\A")));
    }

    #[test]
    fn results_that_are_not_zero_are_not_always_failures() {
        let result = |code| LastResult::from_code(code, |_| "words of Windows".into());
        assert_eq!(result(0), LastResult::Success);
        assert_eq!(result(0x41303), LastResult::NeverRun);
        assert!(matches!(result(0x41301), LastResult::Information(_)));
        assert!(
            matches!(result(0x8007_0002), LastResult::Failed(problem) if &*problem.message == "words of Windows")
        );
        assert!(matches!(result(1), LastResult::Failed(problem) if &*problem.message != "words of Windows"));
    }
}
