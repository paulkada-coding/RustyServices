//! Nothing here touches the real PC: the services and the tasks are invented.

use crate::*;
use rsvc_core::{
    change::{self, Change, Command, Refusal},
    log_change::*,
    log_properties::WhenFull,
    logs::{LogKind, LogName},
    model::*,
    protocol::{self, Answer, Order},
    row::EntryId,
    source::*,
    startup::{StartupEntry, StartupId, StartupPlace, StartupState},
    task_draft::{Flaw, Program, RunAs, TaskDraft, TaskOptions},
    task_event::{EventQuestion, WatchedLog},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    io::{self, Read, Write},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

#[derive(Default)]
struct World {
    /// Name, running, start type, needs. In the order of the list of Windows.
    services: Vec<(&'static str, ServiceState, StartType, &'static [&'static str])>,
    task: Option<TaskState>,
    /// Those whose definition can be read.
    tasks: HashMap<TaskPath, TaskDefinition>,
    /// A program that others can replace.
    replaceable: Option<&'static str>,
    /// What the user was asked, in the window of the helper.
    questions: Vec<String>,
    /// Drivers that need a service.
    drivers: HashMap<&'static str, &'static str>,
    on_failure: HashMap<String, OnFailure>,
    accounts: HashMap<String, String>,
    declines: bool,
    fails: HashSet<String>,
    never_ends: HashSet<&'static str>,
    ignores_changes: bool,
    done: Vec<String>,
}

#[derive(Clone, Default)]
struct Pc(Rc<RefCell<World>>);

fn denied() -> SourceError {
    SourceError::Failed(Problem { code: 1053, message: "Invented.".into() })
}

impl Pc {
    fn act(&self, what: &str, name: &str) -> Result<(), SourceError> {
        let mut world = self.0.borrow_mut();
        let call = format!("{what} {name}");
        let result = if world.fails.contains(&call) { Err(denied()) } else { Ok(()) };
        world.done.push(call);
        result
    }

    fn put(&self, name: &str, state: ServiceState) {
        let mut world = self.0.borrow_mut();
        let slow = world.never_ends.contains(name);
        let service = world.services.iter_mut().find(|service| service.0 == name).unwrap();
        service.1 = match state {
            ServiceState::Stopped if slow => ServiceState::Stopping,
            ServiceState::Running if slow => ServiceState::Starting,
            state => state,
        };
    }

    fn snapshot(&self) -> Snapshot {
        let mut pc = self.clone();
        let services = ServiceSource::list(&mut pc).unwrap().into_iter().map(|status| {
            let config = Loadable::from(pc.config(&status.name));
            Arc::new(Service { status, config, provenance: Loadable::Pending })
        });
        Snapshot { services: services.collect(), ..Default::default() }
    }

    fn plan(&self, name: &str, changes: &[Change]) -> Vec<Command> {
        let entry = EntryId::Service(ServiceName(name.into()));
        change::plan(&self.snapshot(), &entry, changes).unwrap().commands
    }

    /// The commands that the preview of the app would show.
    fn plan_task(&self, path: &str, change: Change) -> Vec<Command> {
        let tasks = self.0.borrow().tasks.clone();
        let mut pc = self.clone();
        let tasks = tasks.into_iter().map(|(path, definition)| {
            let status = Loadable::from(pc.status(&path));
            let definition = Loadable::Ready(definition);
            Arc::new(Task { path, status, definition, provenance: Loadable::Pending })
        });
        let tasks_progress = Progress { listed: true, ..Default::default() };
        let snapshot = Snapshot { tasks: tasks.collect(), tasks_progress, ..Default::default() };
        change::plan(&snapshot, &EntryId::Task(TaskPath(path.into())), &[change]).unwrap().commands
    }

    fn executor(&self) -> Executor<Pc, Pc, Pc, Pc> {
        Executor {
            services: self.clone(),
            tasks: self.clone(),
            startup: self.clone(),
            logs: self.clone(),
            patience: Duration::from_millis(20),
            interval: Duration::from_millis(1),
        }
    }

    fn execute(&self, commands: &[Command]) -> Answer {
        let mut world = self.0.borrow_mut();
        world.done.clear();
        world.questions.clear();
        drop(world);
        self.executor().execute(commands)
    }

    fn done(&self) -> Vec<String> {
        self.0.borrow().done.clone()
    }
}

/// Whatever is asked is there, and is on until it is changed.
impl StartupControl for Pc {
    fn entry(&mut self, id: &StartupId) -> Result<StartupEntry, SourceError> {
        let is_off = self.0.borrow().done.iter().any(|done| done.starts_with("startup"));
        let state = if is_off { StartupState::Off { since: None } } else { StartupState::On };
        Ok(StartupEntry {
            id: id.clone(),
            title: id.name.clone(),
            runs: Loadable::Ready("chat.exe".into()),
            state: Loadable::Ready(state),
            provenance: Loadable::Pending,
        })
    }

    fn set(&mut self, id: &StartupId, on: bool) -> Result<(), SourceError> {
        self.act("startup", &format!("{id} {on}"))
    }
}

/// Two logs, both on and with one event.
impl LogStates for Pc {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        Ok(["Chat", "Security"].map(|name| LogName(name.into())).into())
    }

    fn state(&mut self, log: &LogName) -> Result<LogState, SourceError> {
        let settings = LogSettings {
            is_on: !self.0.borrow().done.iter().any(|done| done.starts_with("log set")),
            max_bytes: 1 << 20,
            when_full: WhenFull::Overwrite,
            path: default_path(log).into(),
        };
        let contents = Loadable::Ready(Contents { events: 1, newest: Some(7), since: None });
        Ok(LogState {
            kind: LogKind::Operational,
            settings,
            by_policy: Default::default(),
            contents,
            file_bytes: None,
        })
    }

    fn place(&mut self, _: &str) -> Result<Result<(), PathFlaw>, SourceError> {
        Ok(Ok(()))
    }
}

impl LogControl for Pc {
    fn set(&mut self, log: &LogName, _: &LogSettings, to: &LogSettings) -> Result<(), SourceError> {
        self.act("log set", &format!("{log} {}", to.is_on))
    }

    fn new_copy(&mut self, log: &LogName) -> Result<Arc<str>, SourceError> {
        Ok(format!("copy of {log}").into())
    }

    fn clear(&mut self, log: &LogName, copy: Option<&str>) -> Result<(), SourceError> {
        self.act("log clear", &format!("{log} {copy:?}"))
    }

    fn export(&mut self, _: &LogName, _: &str) -> Result<(), SourceError> {
        unreachable!("only for analytic and debug logs")
    }

    fn finish_copy(&mut self, _: &LogName, _: &str) -> Result<u64, SourceError> {
        Ok(1)
    }

    fn discard_copy(&mut self, _: &str) {}

    fn cleared(&mut self) -> Result<Vec<Arc<str>>, SourceError> {
        Ok(Vec::new())
    }

    fn copy_to_read(&mut self, what: &ToRead) -> Result<LogCopy, SourceError> {
        self.act("log read", &format!("{what:?}"))?;
        Ok(LogCopy { file: "copy to read".into(), events: 1 })
    }

    fn confirm(&mut self, question: &str) -> bool {
        TaskControl::confirm(self, question)
    }
}

#[test]
fn logs_are_changed_and_read_by_themselves() {
    let pc = pc();
    let clear = |log: &str| Command::ClearLog { log: LogName(log.into()), last: None };
    let copy = LogCopy { file: "copy of Chat".into(), events: 1 };
    assert_eq!(pc.execute(&[clear("Chat")]), Answer::Copied(copy));
    assert_eq!(pc.done(), [r#"log clear Chat Some("copy of Chat")"#]);
    assert!(pc.0.borrow().questions[0].contains("Chat"));
    let run = Command::RunTask { path: TaskPath(r"\T".into()) };
    for bad in [vec![clear("Chat"), run.clone()], vec![run, clear("Chat")], vec![clear("chat")]] {
        assert!(matches!(pc.execute(&bad), Answer::Refused(_)), "{bad:?}");
        assert!(pc.done().is_empty());
    }

    let read = |log: &str| Order::Read(ToRead::Log(LogName(log.into())));
    let orders = [&read("Security"), &read(r"C:\Windows\System32\config\SAM"), &read("security")];
    let (_, answers) = talk(&pc, protocol::VERSION, &orders, &[]);
    let copy = LogCopy { file: "copy to read".into(), events: 1 };
    let gone = Answer::Refused(Refusal::Gone);
    assert_eq!(answers, [Answer::Copied(copy), gone.clone(), gone]);
    assert_eq!(pc.done().len(), 1);
}

#[test]
fn only_the_startup_apps_of_everyone_are_changed() {
    let pc = pc();
    let turn_off = |place| Command::SetStartup {
        id: StartupId { place, name: "Chat".into() },
        runs: Some("chat.exe".into()),
        from: true,
        to: false,
    };
    for place in StartupPlace::ALL {
        let answer = pc.execute(&[turn_off(place)]);
        if place.is_for_everyone() && place.has_switch() {
            assert_eq!(answer, Answer::Done, "{place:?}");
            assert_eq!(pc.done(), ["startup Chat false"]);
        } else {
            assert!(matches!(answer, Answer::Refused(_)), "{place:?}: {answer:?}");
            assert!(pc.done().is_empty());
        }
    }
    let run = Command::RunTask { path: TaskPath(r"\T".into()) };
    let mixed = [turn_off(StartupPlace::PcRun), run];
    assert_eq!(pc.execute(&mixed), Answer::Refused(Refusal::Invalid));
    assert!(pc.done().is_empty());
}

impl ServiceSource for Pc {
    fn list(&mut self) -> Result<Vec<ServiceStatus>, SourceError> {
        let status = |(name, state, ..): &(&str, ServiceState, StartType, &[&str])| ServiceStatus {
            name: ServiceName((*name).into()),
            display_name: (*name).into(),
            state: *state,
            pid: None,
            failure: None,
            accepts_stop: *state == ServiceState::Running,
            is_user_copy: false,
        };
        Ok(self.0.borrow().services.iter().map(status).collect())
    }

    fn config(&mut self, name: &ServiceName) -> Result<ServiceConfig, SourceError> {
        let world = self.0.borrow();
        let found = world.services.iter().find(|service| service.0 == &*name.0);
        let (_, _, start_type, needs) = found.ok_or(SourceError::NotFound)?;
        Ok(ServiceConfig {
            english: Default::default(),
            start_type: *start_type,
            triggers: Vec::new(),
            account: world.accounts.get(&*name.0).cloned().unwrap_or_default(),
            command: String::new(),
            depends_on: needs.iter().map(|n| Dependency::Service(ServiceName((*n).into()))).collect(),
            recovery: Loadable::Ready(Recovery {
                on_failure: world.on_failure.get(&*name.0).cloned().unwrap_or_default(),
                command: String::new(),
            }),
            protected: Loadable::Ready(false),
            shares_process: false,
            description: Loadable::Pending,
        })
    }
}

impl ServiceControl for Pc {
    fn running_dependents(&mut self, name: &ServiceName) -> Result<Vec<String>, SourceError> {
        Ok(self.0.borrow().drivers.get(&*name.0).map(|driver| driver.to_string()).into_iter().collect())
    }

    fn start(&mut self, name: &ServiceName) -> Result<(), SourceError> {
        self.act("start", &name.0)?;
        self.put(&name.0, ServiceState::Running);
        Ok(())
    }

    fn stop(&mut self, name: &ServiceName) -> Result<(), SourceError> {
        self.act("stop", &name.0)?;
        self.put(&name.0, ServiceState::Stopped);
        Ok(())
    }

    fn set_start_type(&mut self, name: &ServiceName, to: StartType) -> Result<(), SourceError> {
        self.act("set", &name.0)?;
        let mut world = self.0.borrow_mut();
        if !world.ignores_changes {
            world.services.iter_mut().find(|service| service.0 == &*name.0).unwrap().2 = to;
        }
        Ok(())
    }

    fn set_account(&mut self, name: &ServiceName, to: &str) -> Result<bool, SourceError> {
        self.act("account", &name.0)?;
        let mut world = self.0.borrow_mut();
        if !world.declines && !world.ignores_changes {
            world.accounts.insert(name.0.to_string(), to.into());
        }
        Ok(!world.declines)
    }

    fn set_on_failure(&mut self, name: &ServiceName, to: &OnFailure) -> Result<(), SourceError> {
        self.act("recovery", &name.0)?;
        let mut world = self.0.borrow_mut();
        if !world.ignores_changes {
            world.on_failure.insert(name.0.to_string(), to.clone());
        }
        Ok(())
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
        let world = self.0.borrow();
        let known = world.tasks.get(path).map(|definition| match &definition.draft {
            Ok(draft) if !draft.enabled => TaskState::Disabled,
            _ => TaskState::Ready,
        });
        let state = known.or(world.task).ok_or(SourceError::NotFound)?;
        Ok(TaskStatus { state, last_run: None, last_result: LastResult::NeverRun, next_run: None })
    }

    fn definition(&mut self, path: &TaskPath) -> Result<TaskDefinition, SourceError> {
        let world = self.0.borrow();
        let missing = if world.task.is_some() { SourceError::Denied } else { SourceError::NotFound };
        world.tasks.get(path).cloned().ok_or(missing)
    }
}

impl TaskControl for Pc {
    fn set_enabled(&mut self, path: &TaskPath, enabled: bool) -> Result<(), SourceError> {
        self.act(if enabled { "enable" } else { "disable" }, &path.0)?;
        self.0.borrow_mut().task = Some(if enabled { TaskState::Ready } else { TaskState::Disabled });
        Ok(())
    }

    fn run(&mut self, path: &TaskPath) -> Result<(), SourceError> {
        self.act("run", &path.0)
    }

    fn stop(&mut self, path: &TaskPath) -> Result<(), SourceError> {
        self.act("end", &path.0)
    }

    fn create(&mut self, path: &TaskPath, draft: &TaskDraft) -> Result<(), SourceError> {
        self.act("create", &path.0)?;
        self.0.borrow_mut().tasks.insert(path.clone(), definition(draft));
        Ok(())
    }

    fn edit(&mut self, path: &TaskPath, to: &TaskDraft) -> Result<(), SourceError> {
        self.act("edit", &path.0)?;
        self.0.borrow_mut().tasks.insert(path.clone(), definition(to));
        Ok(())
    }

    fn delete(&mut self, path: &TaskPath) -> Result<(), SourceError> {
        self.act("delete", &path.0)?;
        self.0.borrow_mut().tasks.remove(path);
        Ok(())
    }

    fn restore(&mut self, path: &TaskPath, _: &str) -> Result<(), SourceError> {
        panic!("never from here: {path}")
    }

    fn safety(&mut self, program: &Program) -> Result<Safety, SourceError> {
        let replaceable = self.0.borrow().replaceable;
        Ok(match replaceable.filter(|file| program.command.eq_ignore_ascii_case(file)) {
            Some(file) => Safety::Replaceable(file.into()),
            None => Safety::Safe,
        })
    }

    fn logs(&mut self, _: &EventQuestion) -> Result<Vec<WatchedLog>, SourceError> {
        Ok(Vec::new())
    }

    fn confirm(&mut self, question: &str) -> bool {
        let mut world = self.0.borrow_mut();
        world.questions.push(question.into());
        !world.declines
    }

    fn user_name(&mut self) -> String {
        r"PC\Ann".into()
    }
}

fn draft(run_as: RunAs) -> TaskDraft {
    TaskDraft {
        description: String::new(),
        enabled: true,
        run_as,
        starts: Vec::new(),
        program: Program {
            command: r"C:\Tools\tool.exe".into(),
            arguments: "--all".into(),
            folder: String::new(),
        },
        options: TaskOptions::default(),
    }
}

/// A task that has nothing more than its draft.
fn definition(draft: &TaskDraft) -> TaskDefinition {
    TaskDefinition {
        description: draft.description.clone(),
        author: String::new(),
        hidden: false,
        account: "SYSTEM".into(),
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

/// "User" needs "Base".
fn pc() -> Pc {
    let pc = Pc::default();
    pc.0.borrow_mut().services = vec![
        ("Base", ServiceState::Running, StartType::Automatic, &[]),
        ("User", ServiceState::Running, StartType::Manual, &["Base"]),
        ("RpcSs", ServiceState::Running, StartType::Automatic, &[]),
    ];
    pc
}

#[test]
fn a_change_and_its_undo() {
    let pc = pc();
    let commands = pc.plan("Base", &[Change::Stop, Change::SetStartType(StartType::Manual)]);
    assert_eq!(pc.execute(&commands), Answer::Done);
    assert_eq!(pc.done(), ["stop User", "stop Base", "set Base"]);
    let undo = change::undo(&pc.snapshot(), &commands).unwrap().unwrap();
    assert_eq!(pc.execute(&undo.commands), Answer::Done);
    assert_eq!(pc.done(), ["set Base", "start Base", "start User"]);
    assert_eq!(pc.execute(&pc.plan("Base", &[Change::Restart])), Answer::Done);
    assert_eq!(pc.done(), ["stop User", "stop Base", "start Base", "start User"]);
}

#[test]
fn refused_requests_change_nothing() {
    let pc = pc();
    let name = |name: &str| ServiceName(name.into());
    let refused = |commands: &[Command], refusal| {
        assert_eq!(pc.execute(commands), Answer::Refused(refusal));
        assert!(pc.done().is_empty());
    };
    refused(&[], Refusal::Invalid);
    let stop = |target: &str| Command::StopService { name: name(target), dependents: Vec::new() };
    refused(&[stop("RpcSs")], Refusal::Essential);
    refused(&[stop("Nobody")], Refusal::Gone);
    refused(&[stop("Base")], Refusal::AlsoAffects("User".into()));
    let from = StartType::Manual;
    refused(
        &[Command::SetStartType { name: name("Base"), from, to: StartType::Disabled }],
        Refusal::Different,
    );
    let commands = pc.plan("User", &[Change::Stop]);
    pc.0.borrow_mut().drivers.insert("User", "a_driver");
    refused(&commands, Refusal::AlsoAffects("a_driver".into()));
}

#[test]
fn if_one_does_not_stop_the_others_start_again() {
    let pc = pc();
    pc.0.borrow_mut().fails.insert("stop Base".into());
    let commands = pc.plan("Base", &[Change::Stop, Change::SetStartType(StartType::Disabled)]);
    assert!(matches!(pc.execute(&commands), Answer::Failed { done: 0, problem } if problem.code == 1053));
    assert_eq!(pc.done(), ["stop User", "stop Base", "start User"]);
}

#[test]
fn a_failure_after_the_first_command() {
    let pc = pc();
    pc.0.borrow_mut().ignores_changes = true;
    let commands = pc.plan("User", &[Change::Stop, Change::SetStartType(StartType::Disabled)]);
    let Answer::Failed { done: 1, problem } = pc.execute(&commands) else { panic!() };
    assert_eq!(problem.to_string(), "Windows did not keep the change.");
}

#[test]
fn a_slow_service_is_not_a_failure() {
    let pc = pc();
    pc.0.borrow_mut().never_ends.insert("User");
    let commands = pc.plan("Base", &[Change::Stop]);
    assert_eq!(pc.execute(&commands), Answer::Unfinished);
    assert_eq!(pc.done(), ["stop User"], "what it needs is not stopped under it");
}

#[test]
fn tasks() {
    let pc = pc();
    let path = TaskPath(r"\T".into());
    let disable = Command::SetTaskEnabled { path: path.clone(), from: true, to: false };
    assert_eq!(pc.execute(std::slice::from_ref(&disable)), Answer::Refused(Refusal::NotKnown));
    pc.0.borrow_mut().task = Some(TaskState::Ready);
    assert_eq!(pc.execute(&[Command::RunTask { path: path.clone() }]), Answer::Done);
    assert_eq!(pc.execute(&[disable]), Answer::Done);
    assert_eq!(pc.execute(&[Command::RunTask { path }]), Answer::Refused(Refusal::NothingToDo));
}

#[test]
fn a_task_with_full_rights_changes_only_if_the_user_confirms() {
    let pc = pc();
    let first = draft(RunAs::System);
    let second = TaskDraft { description: "New".into(), ..first.clone() };
    for (change, done) in [
        (Change::CreateTask(first), r"create \T"),
        (Change::EditTask(second), r"edit \T"),
        (Change::DeleteTask, r"delete \T"),
    ] {
        if change == Change::DeleteTask {
            // A deletion that can be undone asks nothing.
            let mut world = pc.0.borrow_mut();
            world.tasks.values_mut().for_each(|task| task.kept = vec!["Priority".into()]);
        }
        let commands = pc.plan_task(r"\T", change);
        pc.0.borrow_mut().declines = true;
        assert_eq!(pc.execute(&commands), Answer::Refused(Refusal::Declined));
        assert!(pc.done().is_empty(), "{done}");
        pc.0.borrow_mut().declines = false;
        assert_eq!(pc.execute(&commands), Answer::Done);
        assert_eq!(pc.done(), [done]);
        let questions = pc.0.borrow().questions.clone();
        assert_eq!(questions.len(), 1, "{done}");
        assert!(questions[0].contains(r"C:\Tools\tool.exe"), "{}", questions[0]);
    }
}

/// Requests that the app would never make: what matters is that nothing happens, not even a question.
#[test]
fn hostile_requests_about_tasks_are_refused() {
    let pc = pc();
    let old = draft(RunAs::System);
    let path = |text: &str| TaskPath(text.into());
    let of_windows = path(r"\Microsoft\Windows\T");
    {
        let mut world = pc.0.borrow_mut();
        world.tasks.insert(path(r"\T"), definition(&old));
        world.tasks.insert(of_windows.clone(), definition(&old));
        world.replaceable = Some(r"C:\Users\Ann\a.exe");
    }
    let refused = |commands: &[Command]| {
        let Answer::Refused(refusal) = pc.execute(commands) else { panic!("{commands:?}") };
        assert!(pc.done().is_empty() && pc.0.borrow().questions.is_empty(), "{commands:?}");
        refusal
    };
    let create = |name: &str, draft: TaskDraft| Command::CreateTask { path: path(name), draft };
    let runs = |command: &str, arguments: &str| {
        let program = Program { command: command.into(), arguments: arguments.into(), folder: String::new() };
        refused(&[create(r"\New", TaskDraft { program, ..old.clone() })])
    };
    assert_eq!(runs(r"%windir%\a.exe", ""), Refusal::Flaw(Flaw::Variable));
    assert_eq!(runs(r"C:\a.exe", "%TEMP%"), Refusal::Flaw(Flaw::Variable));
    assert_eq!(runs("a.exe", ""), Refusal::Flaw(Flaw::IncompletePath));
    assert_eq!(runs(r"\\server\share\a.exe", ""), Refusal::Flaw(Flaw::IncompletePath));
    assert_eq!(runs(r"C:\a.exe", "\u{202E}txt"), Refusal::Flaw(Flaw::HiddenCharacter));
    assert_eq!(runs(r"C:\a.exe", &"a".repeat(40_000)), Refusal::Flaw(Flaw::TooLong));
    assert!(matches!(runs(r"C:\Users\Ann\a.exe", ""), Refusal::Replaceable(_)));

    assert_eq!(refused(&[create(r"\T", old.clone())]), Refusal::Exists);
    refused(&[create(r"\Microsoft\Windows\New", old.clone())]);
    refused(&[create("New", old.clone())]);
    refused(&[create(r"\..\New", old.clone())]);

    let xml = definition(&old).xml;
    let delete =
        |path: TaskPath, xml: &str| Command::DeleteTask { path, was: Some(old.clone()), xml: xml.into() };
    assert_eq!(refused(&[delete(of_windows, &xml)]), Refusal::TaskOfWindows);
    assert_eq!(refused(&[delete(path(r"\Gone"), &xml)]), Refusal::Gone);
    assert_eq!(refused(&[delete(path(r"\T"), "another one")]), Refusal::Different);
    // Neither can a request say that a task had something different, nor give it another account.
    let described = |text: &str| TaskDraft { description: text.into(), ..old.clone() };
    let edit = |from, to| Command::EditTask { path: path(r"\T"), from, to };
    assert_eq!(refused(&[edit(described("Invented"), described("New"))]), Refusal::Different);
    refused(&[edit(old.clone(), TaskDraft { run_as: RunAs::MeWithFullRights, ..described("New") })]);
}

#[test]
fn a_whole_definition_and_mixed_requests_are_not_valid() {
    let pc = pc();
    pc.0.borrow_mut().tasks.insert(TaskPath(r"\T".into()), definition(&draft(RunAs::Me)));
    let restore =
        Command::RestoreTask { path: TaskPath(r"\Old".into()), xml: definition(&draft(RunAs::Me)).xml };
    let create = pc.plan_task(r"\New", Change::CreateTask(draft(RunAs::System))).remove(0);
    let run = Command::RunTask { path: TaskPath(r"\New".into()) };
    let stop = pc.plan("User", &[Change::Stop]).remove(0);
    for commands in [
        vec![restore.clone()],
        vec![restore, create.clone()],
        vec![create.clone(), create.clone()],
        vec![create.clone(), run.clone()],
        vec![run, create.clone()],
        vec![stop, create],
    ] {
        assert_eq!(pc.execute(&commands), Answer::Refused(Refusal::Invalid), "{commands:?}");
        assert!(pc.done().is_empty() && pc.0.borrow().questions.is_empty());
    }
}

/// What the app says, and what it hears.
struct Stream(io::Cursor<Vec<u8>>, Vec<u8>);

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.1.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn talk(pc: &Pc, version: u32, orders: &[&Order], end: &[u8]) -> (io::ErrorKind, Vec<Answer>) {
    let mut said = Vec::new();
    protocol::send(&mut said, &protocol::Hello { version }).unwrap();
    orders.iter().for_each(|order| protocol::send(&mut said, order).unwrap());
    said.extend(end);
    let mut stream = Stream(io::Cursor::new(said), Vec::new());
    let activity = Activity::default();
    let error = serve(&mut stream, &mut pc.executor(), &activity).unwrap_err().kind();
    let mut is_idle = false;
    activity.if_idle_for(Duration::ZERO, || is_idle = true);
    assert!(is_idle);
    let mut heard = &stream.1[..];
    protocol::receive::<protocol::Hello>(&mut heard).unwrap();
    (error, std::iter::from_fn(|| protocol::receive(&mut heard).ok()).collect())
}

#[test]
fn a_conversation() {
    let pc = pc();
    let stop = Order::Change { commands: pc.plan("User", &[Change::Stop]) };
    let (end, answers) = talk(&pc, protocol::VERSION, &[&stop, &stop], &[]);
    assert_eq!(end, io::ErrorKind::UnexpectedEof, "the app closed");
    assert_eq!(answers, [Answer::Done, Answer::Refused(Refusal::NothingToDo)]);
}

/// The two ends as in the real programs, but in this process and with the invented PC.
#[test]
fn a_conversation_over_a_real_pipe() {
    use rsvc_platform::pipe::{Listener, connect};
    let listener = Listener::new().unwrap();
    let name = listener.name.clone();
    let helper = std::thread::spawn(move || {
        let mut pipe = connect(&name, |_| true).unwrap();
        serve(&mut pipe, &mut pc().executor(), &Activity::default()).unwrap_err().kind()
    });
    let mut app = listener.accept(std::process::id(), Duration::from_secs(5), || true).unwrap();
    protocol::greet(&mut app).unwrap();
    let stop = Order::Change { commands: pc().plan("Base", &[Change::Stop]) };
    for expected in [Answer::Done, Answer::Refused(Refusal::NothingToDo)] {
        protocol::send(&mut app, &stop).unwrap();
        assert_eq!(protocol::receive::<Answer>(&mut app).unwrap(), expected);
    }
    let create = pc().plan_task(r"\T", Change::CreateTask(draft(RunAs::System)));
    let restore = Command::RestoreTask { path: TaskPath(r"\Old".into()), xml: "<Task/>".into() };
    // Many times longer than what the pipe holds at once.
    let long = Command::RestoreTask { path: TaskPath(r"\Old".into()), xml: "x".repeat(60_000).into() };
    for (commands, expected) in [
        (create.clone(), Answer::Done),
        (create, Answer::Refused(Refusal::Exists)),
        (vec![restore], Answer::Refused(Refusal::Invalid)),
        (vec![long], Answer::Refused(Refusal::Invalid)),
    ] {
        protocol::send(&mut app, &Order::Change { commands }).unwrap();
        assert_eq!(protocol::receive::<Answer>(&mut app).unwrap(), expected);
    }
    drop(app);
    let end = helper.join().unwrap();
    assert!(matches!(end, io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe), "{end:?}");
}

#[test]
fn after_a_message_that_makes_no_sense_nothing_else_is_heard() {
    let pc = pc();
    let stop = Order::Change { commands: pc.plan("User", &[Change::Stop]) };
    let (end, answers) = talk(&pc, protocol::VERSION + 1, &[&stop], &[]);
    assert_eq!((end, answers.len()), (io::ErrorKind::InvalidData, 0), "another version");
    let (end, answers) = talk(&pc, protocol::VERSION, &[], &[2, 0, 0, 0, b'h', b'i', 0, 0]);
    assert_eq!((end, answers.len()), (io::ErrorKind::InvalidData, 0));
    assert!(pc.done().is_empty());
}

#[test]
fn what_happens_if_a_service_fails() {
    let pc = pc();
    let actions = vec![(RecoveryAction::Restart, 60_000)];
    let to = OnFailure { actions, forget_after: Some(0), on_errors: true };
    let commands = pc.plan("User", &[Change::SetOnFailure(to.clone())]);
    pc.0.borrow_mut().ignores_changes = true;
    assert!(matches!(pc.execute(&commands), Answer::Failed { done: 0, .. }), "it is read again");
    pc.0.borrow_mut().ignores_changes = false;
    assert_eq!(pc.execute(&commands), Answer::Done);
    assert_eq!(pc.done(), ["recovery User"]);
    assert_eq!(pc.0.borrow().on_failure["User"], to);
    assert_eq!(pc.execute(&commands), Answer::Refused(Refusal::NothingToDo));

    let undo = change::undo(&pc.snapshot(), &commands).unwrap().unwrap();
    assert_eq!(pc.execute(&undo.commands), Answer::Done);
    assert_eq!(pc.0.borrow().on_failure["User"], OnFailure::default());

    let (name, from) = (ServiceName("RpcSs".into()), OnFailure::default());
    let essential = Command::SetOnFailure { name, from, to };
    assert_eq!(pc.execute(&[essential]), Answer::Refused(Refusal::Essential));
    assert!(pc.done().is_empty());
}

#[test]
fn an_account_changes_only_if_the_user_confirms() {
    let pc = pc();
    let account = Change::SetAccount(r".\Ann".into());
    let commands = pc.plan("User", &[Change::SetStartType(StartType::Disabled), account.clone()]);
    pc.0.borrow_mut().declines = true;
    assert_eq!(pc.execute(&commands), Answer::Refused(Refusal::Declined));
    assert_eq!(pc.done(), ["account User"], "nothing else was done");
    let stop_first = pc.plan("User", &[Change::Stop, account]);
    assert!(matches!(pc.execute(&stop_first), Answer::Failed { done: 1, .. }));
    pc.0.borrow_mut().declines = false;
    let commands = pc.plan("User", &[Change::SetAccount(r".\Ann".into())]);
    pc.0.borrow_mut().ignores_changes = true;
    assert!(matches!(pc.execute(&commands), Answer::Failed { done: 0, .. }));
    pc.0.borrow_mut().ignores_changes = false;
    assert_eq!(pc.execute(&commands), Answer::Done);
    assert_eq!(pc.0.borrow().accounts["User"], r".\Ann");
}
