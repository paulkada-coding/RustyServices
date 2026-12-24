//! How the rest of the app sees Windows. The real sources are in `rsvc-services` and `rsvc-tasks`; the tests use
//! invented ones.

use crate::model::{
    Action, Processes, Provenance, ServiceConfig, ServiceName, ServiceStatus, TaskDefinition, TaskPath,
    TaskStatus,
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
