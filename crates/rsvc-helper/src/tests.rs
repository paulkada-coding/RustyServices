//! Nothing here touches the real PC: the services and the tasks are invented.

use crate::*;
use rsvc_core::{
    change::{self, Change, Command, Refusal},
    model::*,
    protocol::{self, Answer, Order},
    row::EntryId,
    source::*,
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

    fn set(&self, name: &str, state: ServiceState) {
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

    fn executor(&self) -> Executor<Pc, Pc> {
        Executor {
            services: self.clone(),
            tasks: self.clone(),
            patience: Duration::from_millis(20),
            interval: Duration::from_millis(1),
        }
    }

    fn execute(&self, commands: &[Command]) -> Answer {
        self.0.borrow_mut().done.clear();
        self.executor().execute(commands)
    }

    fn done(&self) -> Vec<String> {
        self.0.borrow().done.clone()
    }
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
        self.set(&name.0, ServiceState::Running);
        Ok(())
    }

    fn stop(&mut self, name: &ServiceName) -> Result<(), SourceError> {
        self.act("stop", &name.0)?;
        self.set(&name.0, ServiceState::Stopped);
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

    fn status(&mut self, _: &TaskPath) -> Result<TaskStatus, SourceError> {
        let state = self.0.borrow().task.ok_or(SourceError::NotFound)?;
        Ok(TaskStatus { state, last_run: None, last_result: LastResult::NeverRun, next_run: None })
    }

    fn definition(&mut self, _: &TaskPath) -> Result<TaskDefinition, SourceError> {
        Err(SourceError::Denied)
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
    let stop = Order { commands: pc.plan("User", &[Change::Stop]) };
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
    let stop = Order { commands: pc().plan("Base", &[Change::Stop]) };
    for expected in [Answer::Done, Answer::Refused(Refusal::NothingToDo)] {
        protocol::send(&mut app, &stop).unwrap();
        assert_eq!(protocol::receive::<Answer>(&mut app).unwrap(), expected);
    }
    drop(app);
    let end = helper.join().unwrap();
    assert!(matches!(end, io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe), "{end:?}");
}

#[test]
fn after_a_message_that_makes_no_sense_nothing_else_is_heard() {
    let pc = pc();
    let stop = Order { commands: pc.plan("User", &[Change::Stop]) };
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
