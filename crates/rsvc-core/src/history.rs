//! What was changed, when, and how it went. One JSON record per line, only ever added at the end: a change is written
//! before it is made and once more when it is over, so not even a crash in between loses it.

use crate::{
    change::{Command, Refusal},
    log_change::{self, LogCopy},
    model::Snapshot,
    source::Problem,
    time::LocalTime,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Asked, with no answer yet.
    Pending,
    /// Confirmed by reading the state back.
    Done,
    /// The same, with a copy of what was deleted.
    Copied(LogCopy),
    /// The first `done` commands were executed, the next one was not.
    Failed { done: usize, problem: Problem },
    /// Nothing was changed, for this reason.
    Refused(Refusal),
    /// The service was still stopping or starting when we gave up waiting. Not an error.
    Unfinished,
    /// Nothing was changed: the user refused the permission, or the app closed too early.
    NotDone,
    /// The app, or the program that makes the changes, closed before the answer, and there is no way to find out.
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: u64,
    #[serde(serialize_with = "write_time", deserialize_with = "read_time")]
    pub time: LocalTime,
    /// The name shown at that moment: the entry may not exist any more.
    pub name: Arc<str>,
    pub commands: Vec<Command>,
    pub outcome: Outcome,
    /// The change that this one undoes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<u64>,
}

impl Record {
    /// What was really executed, as far as we know, and can therefore be undone.
    pub fn executed(&self) -> &[Command] {
        match &self.outcome {
            Outcome::Pending | Outcome::NotDone | Outcome::Refused(_) => &[],
            Outcome::Failed { done, .. } => &self.commands[..(*done).min(self.commands.len())],
            // If it did not happen after all, the undo finds nothing to do and says so.
            Outcome::Done | Outcome::Copied(_) | Outcome::Unfinished | Outcome::Interrupted => &self.commands,
        }
    }

    /// For a change left without an answer by a crash: what the state of the PC says about it. `None`: it is not known
    /// yet, because the entry is still being read.
    pub fn reconcile(&self, snapshot: &Snapshot) -> Option<Outcome> {
        if self.outcome != Outcome::Pending {
            return Some(self.outcome.clone());
        }
        let still_reading = |command: &Command| match command.entry() {
            crate::row::EntryId::Log(log) => log_change::is_pending(snapshot, &log),
            crate::row::EntryId::Startup(id) => {
                let entry = snapshot.startup.iter().find(|entry| entry.id == id);
                entry.map_or(!snapshot.startup_progress.listed, |entry| entry.state.is_pending())
            }
            crate::row::EntryId::Service(name) => {
                let service = snapshot.services.iter().find(|service| service.status.name == name);
                service.map_or(!snapshot.services_progress.listed, |service| service.config.is_pending())
            }
            crate::row::EntryId::Task(path) => {
                let task = snapshot.tasks.iter().find(|task| task.path == path);
                let progress = &snapshot.tasks_progress;
                // After a failed list, what is not there could be new: the list is tried again.
                let is_incomplete = !progress.listed || progress.problem.is_some();
                task.map_or(is_incomplete, |task| match command {
                    Command::CreateTask { .. } | Command::EditTask { .. } => task.definition.is_pending(),
                    // It is enough to know that it is there.
                    Command::DeleteTask { .. } | Command::RestoreTask { .. } => false,
                    _ => task.status.is_pending(),
                })
            }
        };
        if self.commands.iter().any(still_reading) {
            return None;
        }
        let in_place: Vec<Option<bool>> =
            self.commands.iter().map(|command| crate::change::is_in_place(snapshot, command)).collect();
        Some(if in_place.iter().all(|found| *found == Some(true)) {
            Outcome::Done
        } else if in_place.iter().all(|found| *found == Some(false)) {
            Outcome::NotDone
        } else {
            Outcome::Interrupted
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// From the oldest.
    pub records: Vec<Record>,
    /// Lines that could not be understood: cut by a crash, or written by a newer version.
    pub unreadable: usize,
}

impl History {
    pub fn parse(text: &str) -> Self {
        let mut history = Self::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match serde_json::from_str::<Record>(line) {
                Ok(record) => history.put(record),
                Err(_) => history.unreadable += 1,
            }
        }
        history
    }

    /// Adds a record, or replaces the one with the same number.
    pub fn put(&mut self, record: Record) {
        match self.records.iter_mut().rev().find(|known| known.id == record.id) {
            Some(known) => *known = record,
            None => self.records.push(record),
        }
    }

    pub fn next_id(&self) -> u64 {
        self.records.iter().map(|record| record.id).max().unwrap_or(0).saturating_add(1)
    }

    /// Whether a later change already put this one back.
    pub fn is_undone(&self, id: u64) -> bool {
        self.records.iter().any(|record| record.undoes == Some(id) && record.outcome == Outcome::Done)
    }
}

/// One line, with its end.
pub fn line(record: &Record) -> String {
    let mut line = serde_json::to_string(record).expect("a record holds only texts and numbers");
    line.push('\n');
    line
}

fn write_time<S: Serializer>(time: &LocalTime, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(&time.to_string().replace(' ', "T"))
}

fn read_time<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LocalTime, D::Error> {
    let text = String::deserialize(deserializer)?;
    LocalTime::parse(&text).map(|(time, _)| time).ok_or_else(|| D::Error::custom("not a date"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        demo::Demo,
        model::{Loadable, ServiceName, StartType, TaskPath},
        row::EntryId,
        source::{SourceError, UnreadableFolder},
        task_draft::{Program, RunAs, TaskDraft, TaskOptions},
    };

    fn record(id: u64, outcome: Outcome) -> Record {
        let name = ServiceName("DemoSvc1".into());
        Record {
            id,
            time: LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 },
            name: "Società \"Example\"\nUpdater".into(),
            commands: vec![
                Command::StopService { name: name.clone(), dependents: vec![ServiceName("Other".into())] },
                Command::SetStartType { name, from: StartType::Automatic, to: StartType::Manual },
            ],
            outcome,
            undoes: None,
        }
    }

    #[test]
    fn the_file_keeps_everything() {
        let mut first = record(1, Outcome::Pending);
        let mut text = line(&first);
        assert_eq!(text.lines().count(), 1, "a name cannot break the line");
        assert!(text.contains("\"2026-12-24T09:05\""), "{text}");
        first.outcome =
            Outcome::Failed { done: 1, problem: Problem { code: 5, message: "Access denied.".into() } };
        let second = Record { undoes: Some(1), ..record(2, Outcome::Done) };
        text += &(line(&first) + &line(&second));
        let history = History::parse(&text);
        assert_eq!(history, History { records: vec![first, second], unreadable: 0 });
        assert_eq!(history.next_id(), 3);
        assert!(history.is_undone(1) && !history.is_undone(2));
    }

    /// As they were written before tasks could be created, edited and deleted.
    #[test]
    fn old_lines_are_still_understood() {
        let line = |command: &str| {
            format!(
                r#"{{"id":7,"time":"2026-12-20T10:00","name":"Report","commands":[{command}],"outcome":"done"}}"#
            )
        };
        let path = || TaskPath(r"\Report".into());
        for (text, command) in [
            (
                r#"{"SetTaskEnabled":{"path":"\\Report","from":true,"to":false}}"#,
                Command::SetTaskEnabled { path: path(), from: true, to: false },
            ),
            (r#"{"RunTask":{"path":"\\Report"}}"#, Command::RunTask { path: path() }),
            (
                r#"{"SetStartType":{"name":"A","from":"Automatic","to":"Manual"}}"#,
                Command::SetStartType {
                    name: ServiceName("A".into()),
                    from: StartType::Automatic,
                    to: StartType::Manual,
                },
            ),
        ] {
            let history = History::parse(&line(text));
            assert_eq!(history.unreadable, 0, "{text}");
            assert_eq!(history.records[0].commands, [command]);
        }
    }

    fn draft(description: &str) -> TaskDraft {
        TaskDraft {
            description: description.into(),
            enabled: true,
            run_as: RunAs::Me,
            starts: Vec::new(),
            program: Program { command: r"C:\a.exe".into(), ..Default::default() },
            options: TaskOptions::default(),
        }
    }

    fn pending(command: Command) -> Record {
        Record { commands: vec![command], ..record(1, Outcome::Pending) }
    }

    #[test]
    fn the_new_commands_are_kept_too() {
        let path = || TaskPath(r"\Società".into());
        let xml: Arc<str> = "<Task>\r\n  \"quoted\"\n</Task>".into();
        let commands = [
            Command::CreateTask { path: path(), draft: draft("a") },
            Command::EditTask { path: path(), from: draft("a"), to: draft("b") },
            Command::DeleteTask { path: path(), was: Some(draft("b")), xml: xml.clone() },
            Command::DeleteTask { path: path(), was: None, xml: xml.clone() },
            Command::RestoreTask { path: path(), xml },
        ];
        for command in commands {
            let mut record = pending(command);
            record.outcome = Outcome::Refused(Refusal::Replaceable(r"C:\a.exe".into()));
            let text = line(&record);
            assert_eq!(text.lines().count(), 1);
            assert_eq!(History::parse(&text), History { records: vec![record], unreadable: 0 });
        }
    }

    #[test]
    fn after_a_crash_the_task_says_what_happened() {
        let mut snapshot = Demo::new(0, 1, 1).snapshot();
        let path = snapshot.tasks[0].path.clone();
        let define = |snapshot: &mut Snapshot, draft: TaskDraft| {
            let Loadable::Ready(definition) = &mut Arc::make_mut(&mut snapshot.tasks[0]).definition else {
                panic!("invented tasks have a definition")
            };
            definition.draft = Ok(draft);
        };
        let create = pending(Command::CreateTask { path: path.clone(), draft: draft("a") });
        let edit = pending(Command::EditTask { path: path.clone(), from: draft("a"), to: draft("b") });
        let delete = pending(Command::DeleteTask { path: path.clone(), was: None, xml: "".into() });
        let restore = pending(Command::RestoreTask { path: path.clone(), xml: "".into() });
        assert_eq!(create.commands[0].entry(), EntryId::Task(path));

        define(&mut snapshot, draft("a"));
        assert_eq!(create.reconcile(&snapshot), Some(Outcome::Done));
        assert_eq!(edit.reconcile(&snapshot), Some(Outcome::NotDone));
        assert_eq!(delete.reconcile(&snapshot), Some(Outcome::NotDone));
        assert_eq!(restore.reconcile(&snapshot), Some(Outcome::Done));
        define(&mut snapshot, draft("b"));
        assert_eq!(create.reconcile(&snapshot), Some(Outcome::Interrupted), "it could be of somebody else");
        assert_eq!(edit.reconcile(&snapshot), Some(Outcome::Done));
        define(&mut snapshot, draft("c"));
        assert_eq!(edit.reconcile(&snapshot), Some(Outcome::Interrupted));

        Arc::make_mut(&mut snapshot.tasks[0]).definition = Loadable::Pending;
        assert_eq!(create.reconcile(&snapshot), None, "still reading");
        assert_eq!(edit.reconcile(&snapshot), None);
        assert_eq!(delete.reconcile(&snapshot), Some(Outcome::NotDone), "it is listed: that is enough");
        Arc::make_mut(&mut snapshot.tasks[0]).definition = Loadable::Denied;
        assert_eq!(edit.reconcile(&snapshot), Some(Outcome::Interrupted));

        snapshot.tasks.clear();
        assert_eq!(create.reconcile(&snapshot), Some(Outcome::NotDone));
        assert_eq!(edit.reconcile(&snapshot), Some(Outcome::Interrupted));
        assert_eq!(delete.reconcile(&snapshot), Some(Outcome::Done));
        assert_eq!(restore.reconcile(&snapshot), Some(Outcome::NotDone));

        // Absent, but nobody knows whether it is there.
        let folder = TaskPath(r"\".into());
        let unreadable = UnreadableFolder { path: folder, error: SourceError::Denied };
        snapshot.tasks_progress.unreadable_folders = vec![unreadable];
        for record in [&create, &edit, &delete, &restore] {
            assert_eq!(record.reconcile(&snapshot), Some(Outcome::Interrupted));
        }
        snapshot.tasks_progress.unreadable_folders.clear();
        snapshot.tasks_progress.problem = Some(SourceError::Denied);
        for record in [&create, &edit, &delete, &restore] {
            assert_eq!(record.reconcile(&snapshot), None, "it will be listed again");
        }
        snapshot.tasks_progress.problem = None;
        snapshot.tasks_progress.listed = false;
        for record in [create, edit, delete, restore] {
            assert_eq!(record.reconcile(&snapshot), None, "not listed yet");
        }
    }

    #[test]
    fn a_damaged_line_does_not_lose_the_others() {
        let whole = line(&record(1, Outcome::Done));
        let cut = &whole[..whole.len() / 2];
        let unknown = whole.replace("StopService", "FormatDisk");
        let history = History::parse(&format!("{cut}\n{unknown}\n{whole}\n[]\n"));
        assert_eq!((history.records.len(), history.unreadable), (1, 3));
        assert_eq!(History::parse("").next_id(), 1);
    }

    #[test]
    fn only_what_was_executed_can_be_undone() {
        let problem = Problem { code: 1, message: "".into() };
        let executed = |outcome| record(1, outcome).executed().len();
        assert_eq!(executed(Outcome::Done), 2);
        assert_eq!(executed(Outcome::Failed { done: 1, problem: problem.clone() }), 1);
        assert_eq!(executed(Outcome::Failed { done: 99, problem }), 2, "the file can hold anything");
        assert_eq!(executed(Outcome::NotDone), 0);
    }

    #[test]
    fn after_a_crash_the_state_of_the_pc_decides() {
        let mut snapshot = Demo::new(1, 0, 1).snapshot();
        let mut set = |config: &dyn Fn(StartType) -> Option<StartType>, to| {
            let service = Arc::make_mut(&mut snapshot.services[0]);
            match (config(to), &mut service.config) {
                (Some(to), Loadable::Ready(config)) => config.start_type = to,
                (_, config) => *config = Loadable::Pending,
            }
            snapshot.clone()
        };
        let mut pending = record(1, Outcome::Pending);
        let manual = set(&Some, StartType::Manual);
        assert_eq!(pending.reconcile(&manual), Some(Outcome::Interrupted), "a stop leaves no proof");
        pending.commands.remove(0);
        assert_eq!(pending.reconcile(&manual), Some(Outcome::Done));
        assert_eq!(pending.reconcile(&set(&Some, StartType::Automatic)), Some(Outcome::NotDone));
        assert_eq!(pending.reconcile(&set(&|_| None, StartType::Manual)), None, "still reading");
        assert_eq!(pending.reconcile(&Snapshot::default()), None, "not listed yet");
        let mut gone = Snapshot::default();
        gone.services_progress.listed = true;
        assert_eq!(pending.reconcile(&gone), Some(Outcome::Interrupted));
        assert_eq!(record(1, Outcome::Done).reconcile(&gone), Some(Outcome::Done));
    }
}
