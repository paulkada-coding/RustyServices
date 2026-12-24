//! What is known about each service and task. They stay two separate types: their data differ too much.

use crate::{
    source::{Problem, SourceError, UnreadableFolder},
    time::LocalTime,
};
use std::{fmt, sync::Arc};

/// The internal name, such as `wuauserv`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServiceName(pub Arc<str>);

/// The full path, such as `\Microsoft\Windows\Defrag\ScheduledDefrag`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loadable<T> {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartType {
    Boot,
    System,
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceConfig {
    pub start_type: StartType,
    /// Windows starts it when something happens, whatever the start type says (unless it is disabled).
    pub trigger_start: bool,
    pub account: String,
    pub command: String,
    /// Read on its own: a few services point to a text that is missing.
    pub description: Loadable<String>,
}

impl ServiceConfig {
    pub fn starts_by_itself(&self) -> Option<bool> {
        match self.start_type {
            StartType::Boot | StartType::System | StartType::Automatic | StartType::AutomaticDelayed => {
                Some(true)
            }
            StartType::Manual => Some(self.trigger_start),
            StartType::Disabled => Some(false),
            StartType::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub status: ServiceStatus,
    pub config: Loadable<ServiceConfig>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub kind: TriggerKind,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskDefinition {
    pub description: String,
    pub author: String,
    pub hidden: bool,
    pub triggers: Vec<Trigger>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub path: TaskPath,
    pub status: Loadable<TaskStatus>,
    pub definition: Loadable<TaskDefinition>,
}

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
}

/// Everything known at one moment. Copying it is cheap: the entries are shared.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub revision: u64,
    pub services: Vec<Arc<Service>>,
    pub tasks: Vec<Arc<Task>>,
    pub services_progress: Progress,
    pub tasks_progress: Progress,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> TaskPath {
        TaskPath(text.into())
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
