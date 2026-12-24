//! How the rest of the app sees Windows. The real sources are in `rsvc-services` and `rsvc-tasks`; the tests use
//! invented ones.

use crate::{
    change::Command,
    history::Record,
    model::{
        Action, OnFailure, Processes, Provenance, ServiceConfig, ServiceName, ServiceStatus, StartType,
        TaskDefinition, TaskPath, TaskStatus,
    },
    protocol::Answer,
};
use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc};

/// An error of Windows: its number, which can be searched online, and its own words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub code: u32,
    pub message: Arc<str>,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.code == 0 {
            // Our own explanation, not an error of Windows.
            return f.write_str(&self.message);
        }
        if !self.message.is_empty() {
            write!(f, "{} ", self.message)?;
        }
        if self.code <= 0xFFFF {
            write!(f, "(error {})", self.code)
        } else {
            write!(f, "(0x{:08X})", self.code)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceError {
    Denied,
    /// The entry disappeared between the list and the read.
    NotFound,
    Failed(Problem),
}

impl From<SourceError> for Problem {
    fn from(error: SourceError) -> Self {
        match error {
            SourceError::Denied => Self { code: 5, message: "Access denied.".into() },
            SourceError::NotFound => Self { code: 2, message: "Not found.".into() },
            SourceError::Failed(problem) => problem,
        }
    }
}

/// A folder of tasks whose content could not be listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableFolder {
    pub path: TaskPath,
    pub error: SourceError,
}

/// Used by one worker thread. It connects by itself at the first call, and again if the connection breaks.
pub trait ServiceSource {
    fn list(&mut self) -> Result<Vec<ServiceStatus>, SourceError>;
    fn config(&mut self, name: &ServiceName) -> Result<ServiceConfig, SourceError>;
}

/// Used by one worker thread; several can work at the same time, each with its own source.
pub trait TaskSource {
    /// Calls `found` for each task as soon as it is known, because the whole walk can take long.
    fn paths(&mut self, found: &mut dyn FnMut(TaskPath)) -> Result<Vec<UnreadableFolder>, SourceError>;
    /// The tasks running now, or waiting to run.
    fn running(&mut self) -> Result<Vec<TaskPath>, SourceError>;
    fn status(&mut self, path: &TaskPath) -> Result<TaskStatus, SourceError>;
    fn definition(&mut self, path: &TaskPath) -> Result<TaskDefinition, SourceError>;
}

/// Used by the worker of the services, right after each list.
pub trait ProcessSource {
    /// Every process of the PC.
    fn processes(&mut self) -> Result<Processes, SourceError>;
}

/// Decides who made an entry. Slower than the other reads: it checks the signature of whole files.
pub trait OriginSource {
    fn service(&mut self, name: &ServiceName, command: &str) -> Result<Provenance, SourceError>;
    fn task(&mut self, path: &TaskPath, actions: &[Action]) -> Result<Provenance, SourceError>;
}

#[cfg(test)]
mod tests {
    use super::Problem;

    #[test]
    fn problems_show_the_number() {
        let text = |code, message: &str| Problem { code, message: message.into() }.to_string();
        assert_eq!(text(2, "File not found."), "File not found. (error 2)");
        assert_eq!(text(0x8004_1326, ""), "(0x80041326)");
    }
}

/// Changes the services. Only `rsvc-helper` uses it. Each call returns as soon as Windows accepted the request.
pub trait ServiceControl: ServiceSource {
    /// Everything that is running and depends on it, according to Windows: drivers too.
    fn running_dependents(&mut self, name: &ServiceName) -> Result<Vec<String>, SourceError>;
    fn start(&mut self, name: &ServiceName) -> Result<(), SourceError>;
    fn stop(&mut self, name: &ServiceName) -> Result<(), SourceError>;
    fn set_start_type(&mut self, name: &ServiceName, to: StartType) -> Result<(), SourceError>;
    /// It asks the user to confirm, or for the password, in a window that other programs cannot touch. `false`: the user
    /// did not, and nothing was changed.
    fn set_account(&mut self, name: &ServiceName, to: &str) -> Result<bool, SourceError>;
    fn set_on_failure(&mut self, name: &ServiceName, to: &OnFailure) -> Result<(), SourceError>;
}

/// Changes the tasks. Only `rsvc-helper` uses it.
pub trait TaskControl: TaskSource {
    fn set_enabled(&mut self, path: &TaskPath, enabled: bool) -> Result<(), SourceError>;
    fn run(&mut self, path: &TaskPath) -> Result<(), SourceError>;
    fn stop(&mut self, path: &TaskPath) -> Result<(), SourceError>;
}

/// Why there is no answer to a request for a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeError {
    /// The user refused to give administrator rights.
    Declined,
    /// The request was not sent, so nothing was changed.
    NotSent(Problem),
    /// The connection was lost after sending it: nobody knows how it went.
    Lost,
}

/// Has the changes made by the program with administrator rights, and waits for the answer.
pub trait ChangeSource {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError>;
}

/// Where the history of the changes is kept.
pub trait HistoryStore {
    fn read(&mut self) -> Result<crate::history::History, Problem>;
    fn add(&mut self, record: &Record) -> Result<(), Problem>;
}
