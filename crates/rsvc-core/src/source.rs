//! How the rest of the app sees Windows. The real sources are in `rsvc-services` and `rsvc-tasks`; the tests use
//! invented ones.

use crate::{
    change::Command,
    events::{Records, ServiceInLogs},
    history::Record,
    log_change::{LogCopy, LogSettings, LogState, PathFlaw, ToRead},
    logs::LogName,
    model::{
        Action, Helper, OnFailure, Processes, Provenance, ServiceConfig, ServiceName, ServiceStatus,
        StartType, TaskDefinition, TaskPath, TaskStatus,
    },
    protocol::Answer,
    startup::{StartupEntry, StartupId, StartupList, StartupPlace},
    task_draft::{Program, TaskDraft},
    task_event::{EventQuestion, WatchedLog},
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
    /// Windows refused a filter query, with its reason.
    InvalidQuery(Arc<str>),
    Failed(Problem),
}

impl From<SourceError> for Problem {
    fn from(error: SourceError) -> Self {
        match error {
            SourceError::Denied => Self { code: 5, message: "Access denied.".into() },
            SourceError::NotFound => Self { code: 2, message: "Not found.".into() },
            SourceError::InvalidQuery(reason) => Self { code: 0, message: reason },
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

/// Used by one worker thread. Two calls, because the packages take much longer than the rest.
pub trait StartupSource {
    /// What is written in the registry and in the folders.
    fn places(&mut self) -> StartupList;
    /// What is declared by the packaged apps.
    fn packages(&mut self) -> StartupList;
}

/// Used by one worker thread, only for the selected entry.
pub trait EventSource {
    /// The problems that Windows recorded about it.
    fn service(&mut self, service: &ServiceInLogs) -> Result<Records, SourceError>;
    fn task(&mut self, path: &TaskPath) -> Result<Records, SourceError>;
}

/// Decides who made an entry. Slower than the other reads: it checks the signature of whole files.
pub trait OriginSource {
    fn service(&mut self, name: &ServiceName, command: &str) -> Result<Provenance, SourceError>;
    fn task(&mut self, path: &TaskPath, actions: &[Action]) -> Result<Provenance, SourceError>;
    /// If its program is not there, the error has the number [`FILE_NOT_FOUND`](crate::startup::FILE_NOT_FOUND).
    fn startup(&mut self, place: StartupPlace, command: &str) -> Result<Provenance, SourceError>;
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

/// Changes the tasks. `rsvc-helper` uses it, and the app for the ordinary tasks of its user.
pub trait TaskControl: TaskSource {
    fn set_enabled(&mut self, path: &TaskPath, enabled: bool) -> Result<(), SourceError>;
    fn run(&mut self, path: &TaskPath) -> Result<(), SourceError>;
    fn stop(&mut self, path: &TaskPath) -> Result<(), SourceError>;
    /// An error if there is already a task there.
    fn create(&mut self, path: &TaskPath, draft: &TaskDraft) -> Result<(), SourceError>;
    /// Writes in the present definition only what differs from `to`, then reads it again. If Windows lost something else, it
    /// puts the previous one back and gives an error.
    fn edit(&mut self, path: &TaskPath, to: &TaskDraft) -> Result<(), SourceError>;
    fn delete(&mut self, path: &TaskPath) -> Result<(), SourceError>;
    /// Only the app uses it. An error if there is already a task there.
    fn restore(&mut self, path: &TaskPath, xml: &str) -> Result<(), SourceError>;
    /// Whether other programs can replace what this one runs.
    fn safety(&mut self, program: &Program) -> Result<Safety, SourceError>;
    /// The logs named in a question about events, and who can write there. An error if Windows would not understand the question,
    /// or if one of the logs is not there.
    fn logs(&mut self, question: &EventQuestion) -> Result<Vec<WatchedLog>, SourceError>;
    /// Asks the user, in a window that other programs cannot touch. Only the program with administrator rights uses it.
    fn confirm(&mut self, question: &str) -> bool;
    /// The name of the user of the app, to be shown in that window.
    fn user_name(&mut self) -> String;
}

/// Turns the startup apps on and off. `rsvc-helper` uses it for those of everyone, and the app for those of its user.
pub trait StartupControl {
    /// `NotFound` if it is not there. Who made it is not needed.
    fn entry(&mut self, id: &StartupId) -> Result<StartupEntry, SourceError>;
    /// Writes only whether it is on: what it runs is not touched.
    fn set(&mut self, id: &StartupId, on: bool) -> Result<(), SourceError>;
}

/// What has to be known of the logs to change them. Used by the app too, which can only read.
pub trait LogStates {
    /// All those of this PC.
    fn names(&mut self) -> Result<Vec<LogName>, SourceError>;
    /// `NotFound` if it is not there. What the user cannot read is `Denied` inside it.
    fn state(&mut self, log: &LogName) -> Result<LogState, SourceError>;
    /// Whether the file of a log can go there. The text was already checked.
    fn place(&mut self, path: &str) -> Result<Result<(), PathFlaw>, SourceError>;
}

/// Changes the logs, and makes copies of them. Only `rsvc-helper` uses it. All the copies are in folders of its own, where
/// only administrators can write: if their permissions are not those, it gives an error.
pub trait LogControl: LogStates {
    /// Writes only what differs, then reads it again.
    fn set(&mut self, log: &LogName, from: &LogSettings, to: &LogSettings) -> Result<(), SourceError>;
    /// The path of a file that is not there yet, for the copy of a log that is going to be cleared.
    fn new_copy(&mut self, log: &LogName) -> Result<Arc<str>, SourceError>;
    /// Windows writes the copy and deletes the events in one call. If it cannot write it, it deletes nothing.
    fn clear(&mut self, log: &LogName, copy: Option<&str>) -> Result<(), SourceError>;
    /// Only the copy.
    fn export(&mut self, log: &LogName, copy: &str) -> Result<(), SourceError>;
    /// Lets read the copy those who can read the log, and nobody else. Then opens it and counts its events.
    fn finish_copy(&mut self, log: &LogName, copy: &str) -> Result<u64, SourceError>;
    fn discard_copy(&mut self, copy: &str);
    /// The names of the files with the copies of the cleared logs.
    fn cleared(&mut self) -> Result<Vec<Arc<str>>, SourceError>;
    /// A copy that only administrators and the user of the app can read.
    fn copy_to_read(&mut self, what: &ToRead) -> Result<LogCopy, SourceError>;
    /// Asks the user, in a window that other programs cannot touch.
    fn confirm(&mut self, question: &str) -> bool;
}

/// About the files that a program runs, for a task with full rights.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Safety {
    /// Only administrators can replace them.
    Safe,
    /// It runs commands, such as PowerShell: the files that are named are safe, but it could use others.
    Commands,
    /// This file can be replaced by any program.
    Replaceable(Arc<str>),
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
    /// Has a log copied to where the user can read it.
    fn read_log(&mut self, _what: &ToRead) -> Result<Answer, ChangeError> {
        let message = "Only the program with administrator rights can do it.".into();
        Err(ChangeError::NotSent(Problem { code: 0, message }))
    }
    /// Deletes a copy made by [`Self::read_log`], if nobody has it open.
    fn forget_log(&mut self, _copy: &LogCopy) {}
    /// Starts that program, which then stays until `lock`. It waits for the user to answer the permission prompt.
    fn unlock(&mut self) -> Result<(), ChangeError>;
    /// Has that program end, and waits for it. `false`: it is still there.
    fn lock(&mut self) -> bool;
}

/// What happens to the program with administrator rights, whoever caused it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelperEvent {
    /// It answered: from now on it can make changes.
    Started(Helper),
    /// The number of its process. It can be told more than once.
    Ended(u32),
}

/// Tells what happens to that program, from any thread.
pub type Announce = Arc<dyn Fn(HelperEvent) + Send + Sync>;

/// Where the history of the changes is kept.
pub trait HistoryStore {
    fn read(&mut self) -> Result<crate::history::History, Problem>;
    fn add(&mut self, record: &Record) -> Result<(), Problem>;
    /// Writes the definition of a task that is going to be deleted in a file of its own, which Windows can import.
    fn keep_definition(&mut self, id: u64, name: &str, xml: &str) -> Result<(), Problem>;
}
