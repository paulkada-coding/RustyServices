//! On an invented PC: the same one answers as Windows and as the program with administrator rights.

use super::*;
use rsvc_core::{
    change::{self, Change},
    log_change::{Contents, LogSettings, LogState, PathFlaw, default_path},
    log_properties::WhenFull,
    logs::{LogKind, LogName},
    model::{
        Action, LastResult, Loadable, Progress, Snapshot, Task, TaskDefinition, TaskPath, TaskState,
        TaskStatus,
    },
    row::EntryId,
    source::{Safety, SourceError, TaskSource, UnreadableFolder},
    startup::{StartupEntry, StartupId, StartupPlace, StartupState},
    task_draft::{Flaw, Program, RunAs, TaskDraft, TaskOptions},
    task_event::{EventQuestion, WatchedLog},
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

#[derive(Default)]
struct World {
    tasks: BTreeMap<TaskPath, TaskDefinition>,
    /// Why nothing can be changed without administrator rights.
    fails: Option<SourceError>,
    /// Nothing can be read.
    is_down: bool,
    replaceable: bool,
    declines: bool,
    startup: Vec<StartupEntry>,
    /// Every attempt to change something, and the requests to the helper.
    done: Vec<String>,
}

#[derive(Clone, Default)]
struct Pc(Rc<RefCell<World>>);

fn path(text: &str) -> TaskPath {
    TaskPath(text.into())
}

fn draft(run_as: RunAs) -> TaskDraft {
    TaskDraft {
        description: String::new(),
        enabled: true,
        run_as,
        starts: Vec::new(),
        program: Program { command: r"C:\Tools\tool.exe".into(), ..Default::default() },
        options: TaskOptions::default(),
    }
}

fn definition(draft: &TaskDraft) -> TaskDefinition {
    TaskDefinition {
        description: draft.description.clone(),
        author: String::new(),
        hidden: false,
        account: "Ann".into(),
        elevated: draft.run_as.has_full_rights(),
        triggers: Vec::new(),
        actions: vec![Action::Program {
            command: draft.program.command.clone(),
            arguments: draft.program.arguments.clone(),
        }],
        draft: Ok(draft.clone()),
        kept: Vec::new(),
        is_ordinary: !draft.run_as.has_full_rights(),
        xml: format!("<Task>{draft:?}</Task>").into(),
    }
}

impl Pc {
    /// With one task.
    fn with(name: &str, run_as: RunAs) -> Self {
        let pc = Self::default();
        pc.0.borrow_mut().tasks.insert(path(name), definition(&draft(run_as)));
        pc
    }

    /// The commands that the preview of the app would show.
    fn plan(&self, name: &str, change: Change) -> Vec<Command> {
        let tasks = self.0.borrow().tasks.clone();
        let mut pc = self.clone();
        let tasks = tasks.into_iter().map(|(path, definition)| {
            let status = Loadable::from(pc.status(&path));
            let definition = Loadable::Ready(definition);
            Arc::new(Task { path, status, definition, provenance: Loadable::Pending })
        });
        let tasks_progress = Progress { listed: true, ..Default::default() };
        let snapshot = Snapshot { tasks: tasks.collect(), tasks_progress, ..Default::default() };
        change::plan(&snapshot, &EntryId::Task(path(name)), &[change]).unwrap().commands
    }

    fn execute(&self, commands: &[Command]) -> Result<Answer, ChangeError> {
        self.0.borrow_mut().done.clear();
        Router::new(self.clone(), self.clone(), self.clone(), self.clone()).execute(commands)
    }

    fn done(&self) -> Vec<String> {
        self.0.borrow().done.clone()
    }

    fn act(&self, what: &str, path: &TaskPath) -> Result<(), SourceError> {
        let mut world = self.0.borrow_mut();
        world.done.push(format!("{what} {path}"));
        world.fails.clone().map_or(Ok(()), Err)
    }

    fn put(&self, path: &TaskPath, definition: TaskDefinition) {
        self.0.borrow_mut().tasks.insert(path.clone(), definition);
    }
}

impl TaskSource for Pc {
    fn paths(&mut self, _: &mut dyn FnMut(TaskPath)) -> Result<Vec<UnreadableFolder>, SourceError> {
        panic!("reading every task takes seconds")
    }

    fn running(&mut self) -> Result<Vec<TaskPath>, SourceError> {
        panic!("not needed")
    }

    fn status(&mut self, path: &TaskPath) -> Result<TaskStatus, SourceError> {
        let is_enabled = self.definition(path)?.draft.is_ok_and(|draft| draft.enabled);
        let state = if is_enabled { TaskState::Ready } else { TaskState::Disabled };
        Ok(TaskStatus { state, last_run: None, last_result: LastResult::NeverRun, next_run: None })
    }

    fn definition(&mut self, path: &TaskPath) -> Result<TaskDefinition, SourceError> {
        let world = self.0.borrow();
        if world.is_down {
            return Err(SourceError::Failed(Problem { code: 1722, message: "Invented.".into() }));
        }
        world.tasks.get(path).cloned().ok_or(SourceError::NotFound)
    }
}

impl TaskControl for Pc {
    fn set_enabled(&mut self, _: &TaskPath, _: bool) -> Result<(), SourceError> {
        panic!("only the helper does it")
    }

    fn run(&mut self, _: &TaskPath) -> Result<(), SourceError> {
        panic!("only the helper does it")
    }

    fn stop(&mut self, _: &TaskPath) -> Result<(), SourceError> {
        panic!("only the helper does it")
    }

    fn create(&mut self, path: &TaskPath, draft: &TaskDraft) -> Result<(), SourceError> {
        self.act("create", path)?;
        self.put(path, definition(draft));
        Ok(())
    }

    fn edit(&mut self, path: &TaskPath, to: &TaskDraft) -> Result<(), SourceError> {
        self.act("edit", path)?;
        self.put(path, definition(to));
        Ok(())
    }

    fn delete(&mut self, path: &TaskPath) -> Result<(), SourceError> {
        self.act("delete", path)?;
        self.0.borrow_mut().tasks.remove(path);
        Ok(())
    }

    fn restore(&mut self, path: &TaskPath, xml: &str) -> Result<(), SourceError> {
        self.act("restore", path)?;
        self.put(path, TaskDefinition { xml: xml.into(), ..definition(&draft(RunAs::Me)) });
        Ok(())
    }

    fn safety(&mut self, program: &Program) -> Result<Safety, SourceError> {
        if self.0.borrow().replaceable {
            Ok(Safety::Replaceable(program.command.as_str().into()))
        } else {
            Ok(Safety::Safe)
        }
    }

    fn logs(&mut self, _: &EventQuestion) -> Result<Vec<WatchedLog>, SourceError> {
        Ok(Vec::new())
    }

    fn confirm(&mut self, question: &str) -> bool {
        panic!("only the helper asks: {question}")
    }

    fn user_name(&mut self) -> String {
        "Ann".into()
    }
}

impl StartupControl for Pc {
    fn entry(&mut self, id: &StartupId) -> Result<StartupEntry, SourceError> {
        let world = self.0.borrow();
        world.startup.iter().find(|entry| entry.id == *id).cloned().ok_or(SourceError::NotFound)
    }

    fn set(&mut self, id: &StartupId, on: bool) -> Result<(), SourceError> {
        let mut world = self.0.borrow_mut();
        world.done.push(format!("startup {id} {on}"));
        if let Some(error) = world.fails.clone() {
            return Err(error);
        }
        let entry = world.startup.iter_mut().find(|entry| entry.id == *id).unwrap();
        entry.state = Loadable::Ready(if on { StartupState::On } else { StartupState::Off { since: None } });
        Ok(())
    }
}

#[test]
fn only_the_startup_apps_of_everyone_need_a_permission() {
    let pc = Pc::default();
    let turn_off = |place: StartupPlace| {
        let entry = StartupEntry {
            id: StartupId { place, name: "Chat".into() },
            title: "Chat".into(),
            runs: Loadable::Ready("chat.exe".into()),
            state: Loadable::Ready(StartupState::On),
            provenance: Loadable::Pending,
        };
        pc.0.borrow_mut().startup = vec![entry.clone()];
        Command::SetStartup { id: entry.id, runs: Some("chat.exe".into()), from: true, to: false }
    };
    for place in StartupPlace::ALL.into_iter().filter(|place| place.has_switch()) {
        let command = turn_off(place);
        assert_eq!(pc.execute(&[command]), Ok(Answer::Done));
        let expected = if place.is_for_everyone() { "helper 1" } else { "startup Chat false" };
        assert_eq!(pc.done(), [expected], "{place:?}");
    }

    // What would be refused asks for nothing.
    let everyone = turn_off(StartupPlace::PcRun);
    assert_eq!(pc.execute(&[everyone.clone(), everyone.clone()]), Ok(Answer::Refused(Refusal::Invalid)));
    pc.0.borrow_mut().startup.clear();
    assert_eq!(pc.execute(&[everyone]), Ok(Answer::Refused(Refusal::Gone)));
    assert!(pc.done().is_empty());

    // The helper could be running as another user.
    let user = turn_off(StartupPlace::UserRun);
    pc.0.borrow_mut().fails = Some(SourceError::Denied);
    let answer = pc.execute(&[user]);
    assert!(matches!(&answer, Ok(Answer::Failed { done: 0, problem }) if problem.code == 5), "{answer:?}");
    assert_eq!(pc.done(), ["startup Chat false"]);
}

/// Two logs, both on.
impl LogStates for Pc {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        self.0
            .borrow()
            .fails
            .clone()
            .map_or(Ok(["Chat", "System"].map(|name| LogName(name.into())).into()), Err)
    }

    fn state(&mut self, log: &LogName) -> Result<LogState, SourceError> {
        Ok(LogState {
            kind: LogKind::Operational,
            settings: LogSettings {
                is_on: true,
                max_bytes: 1 << 20,
                when_full: WhenFull::Overwrite,
                path: default_path(log).into(),
            },
            by_policy: Default::default(),
            contents: Loadable::Ready(Contents { events: 3, newest: Some(9), since: None }),
            file_bytes: None,
        })
    }

    fn place(&mut self, _: &str) -> Result<Result<(), PathFlaw>, SourceError> {
        Ok(Err(PathFlaw::Replaceable))
    }
}

#[test]
fn logs_are_changed_only_by_the_helper_and_what_would_be_refused_asks_for_nothing() {
    let pc = Pc::default();
    let set = |name: &str, change: fn(&mut LogSettings)| {
        let log = LogName(name.into());
        let from = pc.clone().state(&log).unwrap().settings;
        let mut to = from.clone();
        change(&mut to);
        Command::SetLog { log, from, to }
    };
    let clear = |name: &str| Command::ClearLog { log: LogName(name.into()), last: Some(9) };
    for good in [set("Chat", |to| to.is_on = false), clear("Chat"), clear("System")] {
        assert_eq!(pc.execute(&[good]), Ok(Answer::Done));
        assert_eq!(pc.done(), ["helper 1"]);
    }
    for (bad, refusal) in [
        (set("System", |to| to.is_on = false), Refusal::AlwaysOn),
        (set("Chat", |to| to.path = r"D:\Logs\Chat.evtx".into()), Refusal::LogPath(PathFlaw::Replaceable)),
        (clear("Nothing"), Refusal::Gone),
    ] {
        assert_eq!(pc.execute(&[bad]), Ok(Answer::Refused(refusal)));
        assert!(pc.done().is_empty());
    }
    assert_eq!(pc.execute(&[clear("Chat"), clear("System")]), Ok(Answer::Refused(Refusal::Invalid)));

    // The helper may know more.
    pc.0.borrow_mut().fails = Some(SourceError::Denied);
    assert_eq!(pc.execute(&[clear("Chat")]), Ok(Answer::Done));
}

impl ChangeSource for Pc {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        let mut world = self.0.borrow_mut();
        world.done.push(format!("helper {}", commands.len()));
        if world.declines { Err(ChangeError::Declined) } else { Ok(Answer::Done) }
    }

    fn unlock(&mut self) -> Result<(), ChangeError> {
        self.0.borrow_mut().done.push("unlock".into());
        Ok(())
    }

    fn lock(&mut self) -> bool {
        self.0.borrow_mut().done.push("lock".into());
        true
    }
}

#[test]
fn an_unlock_is_about_the_helper_and_changes_nothing_else() {
    let pc = Pc::with(r"\T", RunAs::Me);
    let mut router = Router::new(pc.clone(), pc.clone(), pc.clone(), pc.clone());
    assert_eq!(router.unlock(), Ok(()));
    // The ordinary tasks still do not need it.
    let commands = pc.plan(r"\T", Change::DeleteTask);
    assert_eq!(router.execute(&commands), Ok(Answer::Done));
    assert!(router.lock());
    assert_eq!(pc.done(), ["unlock", r"delete \T", "lock"]);
}

#[test]
fn ordinary_tasks_do_not_need_a_permission() {
    let pc = Pc::default();
    let first = draft(RunAs::Me);
    let commands = pc.plan(r"\T", Change::CreateTask(first.clone()));
    assert_eq!(pc.execute(&commands), Ok(Answer::Done));
    assert_eq!(pc.done(), [r"create \T"]);
    let second = TaskDraft { description: "New".into(), ..first };
    let commands = pc.plan(r"\T", Change::EditTask(second.clone()));
    assert_eq!(pc.execute(&commands), Ok(Answer::Done));
    assert_eq!(pc.done(), [r"edit \T"]);
    let xml = definition(&second).xml;
    let commands = pc.plan(r"\T", Change::DeleteTask);
    assert_eq!(pc.execute(&commands), Ok(Answer::Done));
    assert_eq!(pc.done(), [r"delete \T"]);
    assert_eq!(pc.execute(&[Command::RestoreTask { path: path(r"\T"), xml }]), Ok(Answer::Done));
    assert_eq!(pc.done(), [r"restore \T"]);
}

#[test]
fn full_rights_and_all_the_other_changes_go_to_the_helper() {
    for run_as in RunAs::ALL.into_iter().filter(|run_as| run_as.has_full_rights()) {
        let pc = Pc::with(r"\T", run_as);
        let edited = TaskDraft { description: "New".into(), ..draft(run_as) };
        for (name, change) in [
            (r"\New", Change::CreateTask(draft(run_as))),
            (r"\T", Change::EditTask(edited)),
            (r"\T", Change::DeleteTask),
        ] {
            assert_eq!(pc.execute(&pc.plan(name, change)), Ok(Answer::Done));
            assert_eq!(pc.done(), ["helper 1"], "{run_as:?}");
        }
    }
    let pc = Pc::with(r"\T", RunAs::Me);
    pc.0.borrow_mut().is_down = true;
    assert_eq!(pc.execute(&[Command::RunTask { path: path(r"\T") }]), Ok(Answer::Done));
    assert_eq!(pc.done(), ["helper 1"], "without reading the task");
}

#[test]
fn what_windows_denies_to_the_app_goes_to_the_helper() {
    let wrapped = SourceError::Failed(Problem { code: 0x8007_0005, message: "Invented.".into() });
    for error in [SourceError::Denied, wrapped] {
        let pc = Pc::with(r"\T", RunAs::Me);
        let commands = pc.plan(r"\T", Change::DeleteTask);
        pc.0.borrow_mut().fails = Some(error);
        assert_eq!(pc.execute(&commands), Ok(Answer::Done));
        assert_eq!(pc.done(), [r"delete \T", "helper 1"]);
        pc.0.borrow_mut().declines = true;
        assert_eq!(pc.execute(&commands), Err(ChangeError::Declined));
    }
    // Any other problem would be the same with more rights.
    let pc = Pc::with(r"\T", RunAs::Me);
    let commands = pc.plan(r"\T", Change::DeleteTask);
    let busy = Problem { code: 32, message: "Invented.".into() };
    pc.0.borrow_mut().fails = Some(SourceError::Failed(busy.clone()));
    assert_eq!(pc.execute(&commands), Ok(Answer::Failed { done: 0, problem: busy }));
    assert_eq!(pc.done(), [r"delete \T"]);
}

#[test]
fn a_whole_definition_never_goes_to_the_helper() {
    let pc = Pc::default();
    pc.0.borrow_mut().fails = Some(SourceError::Denied);
    let restore = Command::RestoreTask { path: path(r"\T"), xml: definition(&draft(RunAs::Me)).xml };
    let answer = pc.execute(&[restore]);
    assert!(matches!(&answer, Ok(Answer::Failed { done: 0, problem }) if problem.code == 5), "{answer:?}");
    assert_eq!(pc.done(), [r"restore \T"]);
}

#[test]
fn what_would_be_refused_does_not_ask_for_a_permission() {
    let pc = Pc::with(r"\T", RunAs::System);
    let refused = |commands: &[Command], refusal| {
        assert_eq!(pc.execute(commands), Ok(Answer::Refused(refusal)));
        assert!(pc.done().is_empty());
    };
    let create = |name: &str, command: &str| {
        let program = Program { command: command.into(), ..Default::default() };
        Command::CreateTask { path: path(name), draft: TaskDraft { program, ..draft(RunAs::System) } }
    };
    refused(&[create(r"\T", r"C:\Tools\tool.exe")], Refusal::Exists);
    refused(&[create(r"\New", r"%windir%\notepad.exe")], Refusal::Flaw(Flaw::Variable));
    let good = create(r"\New", r"C:\Tools\tool.exe");
    refused(&[good.clone(), Command::RunTask { path: path(r"\New") }], Refusal::Invalid);
    refused(&[good.clone(), good.clone()], Refusal::Invalid);
    let delete = pc.plan(r"\T", Change::DeleteTask);
    pc.0.borrow_mut().replaceable = true;
    refused(&[good], Refusal::Replaceable(r"C:\Tools\tool.exe".into()));
    pc.0.borrow_mut().tasks.clear();
    refused(&delete, Refusal::Gone);
}

#[test]
fn a_scheduler_that_does_not_answer_does_not_ask_for_a_permission() {
    let pc = Pc::with(r"\T", RunAs::System);
    let commands = pc.plan(r"\T", Change::DeleteTask);
    pc.0.borrow_mut().is_down = true;
    let answer = pc.execute(&commands);
    assert!(matches!(answer, Ok(Answer::Failed { done: 0, .. } | Answer::Refused(_))), "{answer:?}");
    assert!(pc.done().is_empty());
}
