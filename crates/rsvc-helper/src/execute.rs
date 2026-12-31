use rsvc_core::{
    account,
    change::{self, Command, Refusal},
    log_change,
    model::{Loadable, Service, ServiceName, ServiceState, Snapshot, StartType, Task, TaskPath, TaskState},
    protocol::Answer,
    row::EntryId,
    source::{LogControl, Problem, ServiceControl, SourceError, StartupControl, TaskControl},
    startup_change,
    task_change::{self, Side},
};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

pub struct Executor<S, T, A, L> {
    pub services: S,
    pub tasks: T,
    pub startup: A,
    pub logs: L,
    /// How long a service can take to start or stop before we stop waiting. Windows goes on anyway.
    pub patience: Duration,
    /// How often its state is read while waiting.
    pub interval: Duration,
}

/// Why a command stopped half-way.
enum Halt {
    Problem(Problem),
    /// Still starting or stopping when we gave up waiting.
    Slow,
    /// The user did not confirm.
    Declined,
}

impl From<SourceError> for Halt {
    fn from(error: SourceError) -> Self {
        Self::Problem(error.into())
    }
}

/// Our own explanation, not an error of Windows.
fn explain(message: &str) -> Halt {
    Halt::Problem(Problem { code: 0, message: message.into() })
}

impl<S: ServiceControl, T: TaskControl, A: StartupControl, L: LogControl> Executor<S, T, A, L> {
    pub fn execute(&mut self, commands: &[Command]) -> Answer {
        if commands.iter().any(startup_change::is_startup) {
            return startup_change::make(&mut self.startup, Side::Helper, commands);
        }
        if commands.iter().any(log_change::is_log) {
            return log_change::make(&mut self.logs, commands);
        }
        // These have their own rules, and ask the user about what is written and what cannot be undone. One at a time, and
        // alone: the question is about all that is going to happen.
        if commands.iter().any(task_change::is_definition) {
            return match commands {
                // A whole definition can hold anything, and nobody could be shown what it does.
                [Command::RestoreTask { .. }] => Answer::Refused(Refusal::Invalid),
                [_] => task_change::make(&mut self.tasks, Side::Helper, commands),
                _ => Answer::Refused(Refusal::Invalid),
            };
        }
        match self.check(commands) {
            Ok(Ok(())) => {}
            Ok(Err(refusal)) => return Answer::Refused(refusal),
            Err(error) => return Answer::Failed { done: 0, problem: error.into() },
        }
        for (done, command) in commands.iter().enumerate() {
            match self.run(command) {
                Ok(()) => {}
                Err(Halt::Slow) => return Answer::Unfinished,
                Err(Halt::Declined) if done == 0 => return Answer::Refused(Refusal::Declined),
                Err(Halt::Declined) => {
                    let problem = Problem { code: 0, message: Refusal::Declined.to_string().into() };
                    return Answer::Failed { done, problem };
                }
                Err(Halt::Problem(problem)) => return Answer::Failed { done, problem },
            }
        }
        Answer::Done
    }

    /// Reads the PC again and applies all the rules. Nothing was changed yet.
    fn check(&mut self, commands: &[Command]) -> Result<Result<(), Refusal>, SourceError> {
        let Some(first) = commands.first() else { return Ok(Err(Refusal::Invalid)) };
        let snapshot = match first.entry() {
            EntryId::Service(_) => self.read_services()?,
            EntryId::Task(path) => self.read_task(path),
            EntryId::Startup(_) | EntryId::Log(_) => return Ok(Err(Refusal::Invalid)),
        };
        if let Err(refusal) = change::verify(&snapshot, commands) {
            return Ok(Err(refusal));
        }
        // Windows also knows the drivers, which the app does not list, and would refuse half-way.
        for command in commands {
            if let (Some(dependents), EntryId::Service(name)) = (command.dependents(), command.entry()) {
                let known = |other: &String| {
                    dependents.iter().any(|name| name.0.to_lowercase() == other.to_lowercase())
                };
                let running = self.services.running_dependents(&name)?;
                if let Some(unseen) = running.iter().find(|other| !known(other)) {
                    return Ok(Err(Refusal::AlsoAffects(unseen.as_str().into())));
                }
            }
        }
        Ok(Ok(()))
    }

    fn read_services(&mut self) -> Result<Snapshot, SourceError> {
        let mut services = Vec::new();
        for status in self.services.list()? {
            let config = Loadable::from(self.services.config(&status.name));
            services.push(Arc::new(Service { status, config, provenance: Loadable::Pending }));
        }
        Ok(Snapshot { services, ..Default::default() })
    }

    fn read_task(&mut self, path: TaskPath) -> Snapshot {
        let status = Loadable::from(self.tasks.status(&path));
        let definition = Loadable::from(self.tasks.definition(&path));
        let task = Task { path, status, definition, provenance: Loadable::Pending };
        Snapshot { tasks: vec![Arc::new(task)], ..Default::default() }
    }

    fn run(&mut self, command: &Command) -> Result<(), Halt> {
        match command {
            Command::StartService { name, needs, then } => {
                needs.iter().chain([name]).chain(then).try_for_each(|name| self.start(name))
            }
            Command::StopService { name, dependents } => self.stop_all(dependents, name),
            Command::RestartService { name, dependents } => {
                self.stop_all(dependents, name)?;
                [name].into_iter().chain(dependents.iter().rev()).try_for_each(|name| self.start(name))
            }
            Command::SetStartType { name, to, .. } => self.set_start_type(name, *to),
            Command::SetAccount { name, to, .. } => {
                if !self.services.set_account(name, to)? {
                    return Err(Halt::Declined);
                }
                let now = self.services.config(name)?.account;
                if account::is_same(&now, to, name) {
                    Ok(())
                } else {
                    Err(explain("Windows did not keep the change."))
                }
            }
            Command::SetOnFailure { name, to, .. } => {
                self.services.set_on_failure(name, to)?;
                let now = self.services.config(name)?.recovery;
                let is_kept = now.ready().is_some_and(|now| now.on_failure == *to);
                if is_kept { Ok(()) } else { Err(explain("Windows did not keep the change.")) }
            }
            Command::SetTaskEnabled { path, to, .. } => {
                self.tasks.set_enabled(path, *to)?;
                let is_enabled = self.tasks.status(path)?.state != TaskState::Disabled;
                if is_enabled == *to { Ok(()) } else { Err(explain("Windows did not keep the change.")) }
            }
            Command::RunTask { path } => Ok(self.tasks.run(path)?),
            Command::StopTask { path } => Ok(self.tasks.stop(path)?),
            // They never get here: see `execute`.
            Command::CreateTask { .. }
            | Command::EditTask { .. }
            | Command::DeleteTask { .. }
            | Command::RestoreTask { .. }
            | Command::SetStartup { .. }
            | Command::SetLog { .. }
            | Command::ClearLog { .. } => Err(explain(&Refusal::Invalid.to_string())),
        }
    }

    fn set_start_type(&mut self, name: &ServiceName, to: StartType) -> Result<(), Halt> {
        self.services.set_start_type(name, to)?;
        let now = self.services.config(name)?.start_type;
        if now == to { Ok(()) } else { Err(explain("Windows did not keep the change.")) }
    }

    /// If one of them does not stop, those already stopped are started again: the user asked for all or nothing.
    fn stop_all(&mut self, dependents: &[ServiceName], name: &ServiceName) -> Result<(), Halt> {
        let mut stopped = Vec::new();
        for name in dependents.iter().chain([name]) {
            match self.stop(name) {
                Ok(()) => stopped.push(name),
                Err(Halt::Slow) => return Err(Halt::Slow),
                Err(problem) => {
                    for name in stopped.into_iter().rev() {
                        // What matters to the user is the first problem.
                        let _ = self.start(name);
                    }
                    return Err(problem);
                }
            }
        }
        Ok(())
    }

    fn start(&mut self, name: &ServiceName) -> Result<(), Halt> {
        if self.state(name)?.0 != ServiceState::Stopped {
            // Windows, or another service, was quicker.
            return self.wait(name, ServiceState::Running);
        }
        self.services.start(name)?;
        self.wait(name, ServiceState::Running)
    }

    fn stop(&mut self, name: &ServiceName) -> Result<(), Halt> {
        if !matches!(self.state(name)?.0, ServiceState::Stopped | ServiceState::Stopping) {
            self.services.stop(name)?;
        }
        self.wait(name, ServiceState::Stopped)
    }

    fn state(&mut self, name: &ServiceName) -> Result<(ServiceState, Option<Problem>), Halt> {
        let list = self.services.list()?;
        let found = list.into_iter().find(|service| service.name == *name);
        found.map(|service| (service.state, service.failure)).ok_or(Halt::from(SourceError::NotFound))
    }

    fn wait(&mut self, name: &ServiceName, wanted: ServiceState) -> Result<(), Halt> {
        let end = Instant::now() + self.patience;
        loop {
            match self.state(name)? {
                (state, _) if state == wanted => return Ok(()),
                (ServiceState::Stopped, Some(failure)) => return Err(Halt::Problem(failure)),
                // Some services stop by themselves when they have nothing to do.
                (ServiceState::Stopped, None) => return Ok(()),
                _ if Instant::now() >= end => return Err(Halt::Slow),
                _ => thread::sleep(self.interval),
            }
        }
    }
}
