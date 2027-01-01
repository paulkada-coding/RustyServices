//! What a change would do, worked out before making it. Nothing here changes anything: the result is shown to the
//! user, and its commands will be executed by a separate program, which checks them again.

use crate::{
    account::{self, AccountKind},
    log_change::{self, LogSettings, PathFlaw},
    logs::LogName,
    model::{
        Dependency, Loadable, OnFailure, Origin, RecoveryAction, Service, ServiceConfig, ServiceName,
        ServiceState, Snapshot, StartType, Task, TaskPath, TaskState,
    },
    policy::{self, Class},
    row::{EntryId, start_text},
    startup::StartupId,
    startup_change, task_change,
    task_draft::{Flaw, TaskDraft, Uneditable},
    task_plan, words,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    sync::Arc,
};

/// What the user asks for one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Start,
    Stop,
    Restart,
    SetStartType(StartType),
    SetOnFailure(OnFailure),
    SetAccount(String),
    EnableTask,
    DisableTask,
    RunTask,
    StopTask,
    /// A startup app, from the next sign-in.
    TurnOn,
    TurnOff,
    /// The entry is the path that it will have.
    CreateTask(TaskDraft),
    EditTask(TaskDraft),
    DeleteTask,
    /// Undo only: puts back a deleted ordinary task from its whole definition.
    RestoreTask(Arc<str>),
    /// All the settings that the log will have.
    SetLog(LogSettings),
    ClearLog,
}

/// What will be executed: a closed list. The lists of names and the `from` values record what the user saw. If the
/// reality is different when the command arrives, nothing is changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// `needs` start before it, `then` after it.
    StartService {
        name: ServiceName,
        needs: Vec<ServiceName>,
        then: Vec<ServiceName>,
    },
    /// `dependents` stop before it, in this order.
    StopService {
        name: ServiceName,
        dependents: Vec<ServiceName>,
    },
    /// `dependents` stop before it in this order, and start after it in the opposite one.
    RestartService {
        name: ServiceName,
        dependents: Vec<ServiceName>,
    },
    SetStartType {
        name: ServiceName,
        from: StartType,
        to: StartType,
    },
    SetOnFailure {
        name: ServiceName,
        from: OnFailure,
        to: OnFailure,
    },
    /// There is no password here: if it is needed, the program with administrator rights asks for it.
    SetAccount {
        name: ServiceName,
        from: String,
        to: String,
    },
    SetTaskEnabled {
        path: TaskPath,
        from: bool,
        to: bool,
    },
    RunTask {
        path: TaskPath,
    },
    StopTask {
        path: TaskPath,
    },
    CreateTask {
        path: TaskPath,
        draft: TaskDraft,
    },
    /// Only what differs is written: the rest of the definition stays as it is. `run_as` cannot differ.
    EditTask {
        path: TaskPath,
        from: TaskDraft,
        to: TaskDraft,
    },
    /// `xml` is the whole definition: what the user saw, and the copy that stays in the history.
    DeleteTask {
        path: TaskPath,
        /// If it says everything about the task, which can then be made again from it.
        was: Option<TaskDraft>,
        xml: Arc<str>,
    },
    /// Never accepted by the program with administrator rights: only the app does it, for the ordinary tasks of its user.
    RestoreTask {
        path: TaskPath,
        xml: Arc<str>,
    },
    /// The program with administrator rights accepts it only for the entries of everyone.
    SetStartup {
        id: StartupId,
        /// What the entry runs. `None` if it could not be read.
        runs: Option<Arc<str>>,
        from: bool,
        to: bool,
    },
    SetLog {
        log: LogName,
        from: LogSettings,
        to: LogSettings,
    },
    /// The program with administrator rights always makes a copy first, where it wants and not where it is told.
    ClearLog {
        log: LogName,
        /// The number of the last event when the user saw the preview. `None`: the user cannot read this log.
        last: Option<u64>,
    },
}

/// Why a change is not possible. The text is a complete sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// The entry does not exist any more.
    Gone,
    StillReading,
    /// Its configuration or its state could not be read, so the effects are not known.
    NotKnown,
    Protected,
    Essential,
    /// The change would also reach this other service, which must not be touched.
    Reaches {
        name: Arc<str>,
        essential: bool,
    },
    /// The service itself says so.
    CannotBeStopped(Arc<str>),
    /// It is starting or stopping.
    Busy(Arc<str>),
    /// It cannot start because this service is disabled: itself, or one that it needs.
    Disabled(Arc<str>),
    UserCopy,
    /// The account only: services in the same process must have the same.
    SharesProcess,
    /// The user did not confirm it, or did not give the password.
    Declined,
    /// It is already as asked, or the question makes no sense in this state.
    NothingToDo,
    /// Undo only: somebody changed it again after us.
    ChangedSince,
    /// The PC is no longer as the user saw it in the preview.
    Different,
    /// This service depends on it too, and the preview did not say it.
    AlsoAffects(Arc<str>),
    /// There is already a task with this name.
    Exists,
    /// It is in the folder of Windows: its tasks are not created, edited or deleted from here.
    TaskOfWindows,
    Uneditable(Uneditable),
    Flaw(Flaw),
    /// With full rights: a program without administrator rights could replace this file after the user said yes.
    Replaceable(Arc<str>),
    /// Undo only: the app does not know everything that the deleted task had.
    CannotRestore,
    /// A startup app that an administrator turned on or off for good.
    ByPolicy,
    /// A startup app for which Windows has no switch.
    OnlyOnce,
    /// A log that Windows does not let anybody turn off.
    AlwaysOn,
    /// Windows changes and clears an analytic or debug log only while it is off.
    TurnOffFirst,
    LogSize,
    LogPath(PathFlaw),
    /// Not a request that this app can make.
    Invalid,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => write!(f, "It does not exist any more."),
            Self::StillReading => {
                write!(f, "Its effects are not known yet: the PC is still being read.")
            }
            Self::NotKnown => {
                write!(f, "It could not be read completely, so the effects of a change are not known.")
            }
            Self::Protected => {
                write!(f, "Windows protects this service: not even an administrator can change it.")
            }
            Self::Essential => write!(f, "Windows does not work without this service."),
            Self::Reaches { name, essential: true } => {
                write!(f, "It would also affect “{name}”, and Windows does not work without it.")
            }
            Self::Reaches { name, essential: false } => {
                write!(f, "It would also affect “{name}”, which is protected by Windows.")
            }
            Self::CannotBeStopped(name) => write!(f, "“{name}” does not accept to be stopped."),
            Self::Busy(name) => write!(f, "“{name}” is starting or stopping: try again in a moment."),
            Self::Disabled(name) => write!(f, "“{name}” is disabled, so it cannot start."),
            Self::UserCopy => write!(
                f,
                "Windows makes this service again at each sign-in, so its properties cannot be changed here."
            ),
            Self::SharesProcess => {
                write!(
                    f,
                    "It can run in the same process as other services, which all have the same account."
                )
            }
            Self::Declined => write!(f, "It was not confirmed."),
            Self::NothingToDo => write!(f, "It is already so."),
            Self::ChangedSince => write!(f, "It was changed again in the meantime."),
            Self::Different => {
                write!(f, "The PC has changed since the preview. Try again.")
            }
            Self::AlsoAffects(name) => {
                write!(f, "“{name}” depends on it too, and the preview did not say so.")
            }
            Self::Exists => write!(f, "There is already a task with this name."),
            Self::TaskOfWindows => {
                write!(f, "It is a task of Windows: it cannot be edited or deleted from here.")
            }
            Self::Uneditable(reason) => write!(f, "Its settings cannot be edited from here. {reason}"),
            Self::Flaw(flaw) => write!(f, "{flaw}"),
            Self::Replaceable(file) => write!(
                f,
                "Any program can replace “{file}”, which would run with the rights of this account. Move it to a folder that only administrators can change, such as Program Files."
            ),
            Self::CannotRestore => write!(
                f,
                "This app does not know everything that the task had, so it cannot put it back. A copy of its definition was kept in a file, which Windows can import."
            ),
            Self::ByPolicy => {
                write!(f, "An administrator decided it with a policy: it cannot be changed from here.")
            }
            Self::OnlyOnce => {
                write!(f, "It starts only once, then Windows forgets it: there is no way to turn it off.")
            }
            Self::AlwaysOn => write!(f, "Windows does not allow this log to be turned off."),
            Self::TurnOffFirst => {
                write!(f, "Windows allows it only while this log is off: turn it off first.")
            }
            Self::LogSize => write!(f, "The largest size of a log has to be from 1 MB to 16 TB."),
            Self::LogPath(flaw) => write!(f, "{flaw}"),
            Self::Invalid => write!(f, "The request is not valid."),
        }
    }
}

/// Other entries reached by a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effect {
    /// "These will stop too, because they depend on it".
    pub text: &'static str,
    pub names: Vec<Arc<str>>,
}

/// Everything to show before a change. All the texts are complete sentences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub entry: EntryId,
    pub name: Arc<str>,
    pub changes: Vec<Change>,
    /// In the order of execution.
    pub commands: Vec<Command>,
    pub effects: Vec<Effect>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    /// Often wanted together with this change, and possible.
    pub also: Option<Change>,
}

/// The changes that make sense for an entry as it is now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    pub possible: Vec<Change>,
    /// What happens if it fails can be changed too: there are too many ways to list them.
    pub on_failure: bool,
    /// What a task does and when can be edited, for the same reason.
    pub edit: bool,
    /// Why others are not, each reason once.
    pub refused: Vec<Refusal>,
}

/// All the properties of a service together. A stop or a restart is suggested only next to a single change.
const MAX_COMMANDS: usize = 3;

/// Much more than any service has.
const MAX_ACTIONS: usize = 32;

/// Those of services, from the most available to the least. The others are for drivers.
pub const START_TYPES: [StartType; 4] =
    [StartType::Automatic, StartType::AutomaticDelayed, StartType::Manual, StartType::Disabled];

pub fn offers(snapshot: &Snapshot, entry: &EntryId) -> Offers {
    if let EntryId::Startup(id) = entry {
        return startup_change::offers(snapshot, id);
    }
    if let EntryId::Log(_) = entry {
        // Its tab offers them by itself.
        return Offers::default();
    }
    let mut offers = Offers::default();
    let planner = match Planner::new(snapshot, entry) {
        Ok(planner) => planner,
        Err(refusal) => {
            offers.refused.push(refusal);
            return offers;
        }
    };
    offers.on_failure = planner.on_failure().is_ok();
    for change in planner.candidates() {
        match planner.clone().plan(std::slice::from_ref(&change)) {
            Ok(_) => offers.possible.push(change),
            Err(Refusal::NothingToDo) => {}
            Err(refusal) if offers.refused.contains(&refusal) => {}
            Err(refusal) => offers.refused.push(refusal),
        }
    }
    if let EntryId::Task(path) = entry {
        let refusals = [
            task_plan::editable(snapshot, path).map(|_| offers.edit = true),
            task_plan::plan(snapshot, entry, &[Change::DeleteTask])
                .map(|_| offers.possible.push(Change::DeleteTask)),
        ];
        for refusal in refusals.into_iter().filter_map(Result::err) {
            if !offers.refused.contains(&refusal) {
                offers.refused.push(refusal);
            }
        }
    }
    offers
}

/// Why the account of a service cannot be changed.
pub fn can_set_account(snapshot: &Snapshot, entry: &EntryId) -> Result<(), Refusal> {
    Planner::new(snapshot, entry)?.account().map(|_| ())
}

/// `changes` are for the same entry, and are put in an order that works.
pub fn plan(snapshot: &Snapshot, entry: &EntryId, changes: &[Change]) -> Result<Plan, Refusal> {
    if changes.iter().any(task_plan::is_definition) {
        return task_plan::plan(snapshot, entry, changes);
    }
    if let EntryId::Startup(id) = entry {
        return startup_change::plan(snapshot, id, changes);
    }
    if let EntryId::Log(log) = entry {
        return log_change::plan(snapshot, log, changes);
    }
    Planner::new(snapshot, entry)?.plan(changes)
}

/// The others leave things as they were, or cannot be taken back.
pub fn is_undoable(command: &Command) -> bool {
    if task_change::is_definition(command) {
        return task_plan::is_undoable(command);
    }
    !matches!(
        command,
        Command::RestartService { .. }
            | Command::RunTask { .. }
            | Command::StopTask { .. }
            | Command::ClearLog { .. }
    )
}

/// Puts things back as they were before `commands`, which were executed in this order. `Ok(None)`: they leave nothing
/// that can be undone. The result is a normal change, with the same checks.
pub fn undo(snapshot: &Snapshot, commands: &[Command]) -> Result<Option<Plan>, Refusal> {
    if let Some(command) = commands.iter().find(|command| task_change::is_definition(command)) {
        return task_plan::undo(snapshot, command);
    }
    if let Some(command) = commands.iter().find(|command| startup_change::is_startup(command)) {
        return startup_change::undo(snapshot, command);
    }
    if let Some(command) = commands.iter().find(|command| log_change::is_log(command)) {
        return log_change::undo(snapshot, command);
    }
    // All the commands of a change are for one entry.
    let Some(entry) = commands.iter().find(|command| is_undoable(command)).map(Command::entry) else {
        return Ok(None);
    };
    let mut changes = Vec::new();
    let mut restart = Vec::new();
    for command in commands.iter().filter(|command| command.entry() == entry) {
        let change = match command {
            Command::StartService { .. } => Change::Stop,
            Command::StopService { dependents, .. } => {
                restart = dependents.iter().rev().cloned().collect();
                Change::Start
            }
            Command::SetStartType { name, from, to } => {
                let now = start_type(snapshot, name)?;
                if now == *from {
                    continue;
                } else if now != *to {
                    return Err(Refusal::ChangedSince);
                }
                Change::SetStartType(*from)
            }
            Command::SetOnFailure { name, from, to } => {
                let now = Planner::new(snapshot, &EntryId::Service(name.clone()))?.on_failure()?.0;
                if now == *from {
                    continue;
                } else if now != *to {
                    return Err(Refusal::ChangedSince);
                }
                Change::SetOnFailure(from.clone())
            }
            Command::SetAccount { name, from, to } => {
                let now = Planner::new(snapshot, &EntryId::Service(name.clone()))?.account()?;
                if account::is_same(&now, from, name) {
                    continue;
                } else if !account::is_same(&now, to, name) {
                    return Err(Refusal::ChangedSince);
                }
                Change::SetAccount(from.clone())
            }
            Command::SetTaskEnabled { from: true, .. } => Change::EnableTask,
            Command::SetTaskEnabled { from: false, .. } => Change::DisableTask,
            Command::RestartService { .. } | Command::RunTask { .. } | Command::StopTask { .. } => continue,
            // They have their own undo.
            Command::CreateTask { .. }
            | Command::EditTask { .. }
            | Command::DeleteTask { .. }
            | Command::RestoreTask { .. }
            | Command::SetStartup { .. }
            | Command::SetLog { .. }
            | Command::ClearLog { .. } => continue,
        };
        changes.push(change);
    }
    let mut planner = Planner::new(snapshot, &entry)?;
    planner.then = restart;
    // Someone may have already put back a part of it.
    let mut left = Vec::new();
    for change in &changes {
        match planner.clone().plan(std::slice::from_ref(change)) {
            Err(Refusal::NothingToDo) => {}
            // It can become possible with the other change: a disabled service that has to start.
            _ => left.push(change.clone()),
        }
    }
    if left.is_empty() {
        return Err(Refusal::NothingToDo);
    }
    let plan = planner.plan(&left)?;
    Ok(Some(Plan { also: None, ..plan }))
}

/// Checks a request that comes from outside: its commands must be exactly those that this same logic gives for the PC as
/// it is now. In this way the policy, the current state and the lists of names are all checked at once.
pub fn verify(snapshot: &Snapshot, commands: &[Command]) -> Result<(), Refusal> {
    let Some(first) = commands.first() else { return Err(Refusal::Invalid) };
    let entry = first.entry();
    if commands.len() > MAX_COMMANDS || commands.iter().any(|command| command.entry() != entry) {
        return Err(Refusal::Invalid);
    }
    if log_change::is_log(first) {
        return log_change::verify(snapshot, commands);
    }
    let changes: Vec<Change> = commands.iter().map(Command::change).collect();
    let expected = if commands.iter().any(task_change::is_definition) {
        task_plan::plan(snapshot, &entry, &changes)?.commands
    } else if let EntryId::Startup(id) = &entry {
        startup_change::plan(snapshot, id, &changes)?.commands
    } else {
        let mut planner = Planner::new(snapshot, &entry)?;
        for command in commands {
            if let Command::StartService { then, .. } = command {
                planner.then = then.clone();
            }
        }
        planner.plan(&changes)?.commands
    };
    for (expected, given) in expected.iter().zip(commands) {
        if let (Some(expected), Some(given)) = (expected.dependents(), given.dependents())
            && let Some(unseen) = expected.iter().find(|name| !given.contains(name))
        {
            return Err(Refusal::AlsoAffects(unseen.0.clone()));
        }
    }
    if expected == commands { Ok(()) } else { Err(Refusal::Different) }
}

fn start_type(snapshot: &Snapshot, name: &ServiceName) -> Result<StartType, Refusal> {
    let service = snapshot.services.iter().find(|service| service.status.name == *name);
    match &service.ok_or(Refusal::Gone)?.config {
        Loadable::Ready(config) => Ok(config.start_type),
        Loadable::Pending => Err(Refusal::StillReading),
        Loadable::Denied | Loadable::Failed(_) => Err(Refusal::NotKnown),
    }
}

/// All the services that need this one, directly or not, whatever their state: each one before those it needs.
pub fn dependents(snapshot: &Snapshot, name: &ServiceName) -> Vec<ServiceName> {
    names(&Graph::new(snapshot).dependents(name, &|_| true))
}

/// Whether what the command sets is there now. `None`: not known, or the command leaves nothing to look at. A service
/// that runs proves nothing, because Windows and other programs start and stop services too.
pub fn is_in_place(snapshot: &Snapshot, command: &Command) -> Option<bool> {
    match command {
        Command::SetStartType { name, to, .. } => {
            let service = snapshot.services.iter().find(|service| service.status.name == *name)?;
            Some(service.config.ready()?.start_type == *to)
        }
        Command::SetAccount { name, to, .. } => {
            let service = snapshot.services.iter().find(|service| service.status.name == *name)?;
            Some(account::is_same(&service.config.ready()?.account, to, name))
        }
        Command::SetOnFailure { name, to, .. } => {
            let service = snapshot.services.iter().find(|service| service.status.name == *name)?;
            Some(service.config.ready()?.recovery.ready()?.on_failure == *to)
        }
        Command::SetTaskEnabled { path, to, .. } => {
            let task = snapshot.tasks.iter().find(|task| task.path == *path)?;
            is_enabled(task).map(|enabled| enabled == *to)
        }
        Command::SetStartup { .. } => startup_change::is_in_place(snapshot, command),
        Command::SetLog { .. } => log_change::is_in_place(snapshot, command),
        command if task_change::is_definition(command) => task_plan::is_in_place(snapshot, command),
        _ => None,
    }
}

fn is_enabled(task: &Task) -> Option<bool> {
    match task.status.ready()?.state {
        TaskState::Unknown => None,
        state => Some(state != TaskState::Disabled),
    }
}

/// Windows does not distinguish upper and lower case in the names.
fn key(name: &ServiceName) -> String {
    name.0.to_lowercase()
}

/// Who needs whom. Groups of services are left out: Windows does not stop the services that need a group.
#[derive(Default)]
struct Graph<'a> {
    services: HashMap<String, &'a Service>,
    needed_by: HashMap<String, Vec<&'a Service>>,
    /// Services whose needs are not known.
    pending: usize,
    unreadable: usize,
}

impl<'a> Graph<'a> {
    fn new(snapshot: &'a Snapshot) -> Self {
        let mut graph = Self::default();
        for service in &snapshot.services {
            graph.services.insert(key(&service.status.name), service);
            match &service.config {
                Loadable::Pending => graph.pending += 1,
                Loadable::Denied | Loadable::Failed(_) => graph.unreadable += 1,
                Loadable::Ready(config) => {
                    for needed in needs(config) {
                        graph.needed_by.entry(key(needed)).or_default().push(service);
                    }
                }
            }
        }
        graph
    }

    /// The services that need `name`, directly or not, and that `include` accepts: each one before those it needs.
    fn dependents(&self, name: &ServiceName, include: &dyn Fn(&Service) -> bool) -> Vec<&'a Service> {
        let mut found = Vec::new();
        let next = |name: &str| self.needed_by.get(name).cloned().unwrap_or_default();
        visit(key(name), &next, include, &mut HashSet::new(), &mut found);
        found
    }

    /// The services that `name` needs, directly or not, and that `include` accepts: each one after those it needs.
    fn needs(&self, name: &ServiceName, include: &dyn Fn(&Service) -> bool) -> Vec<&'a Service> {
        let mut found = Vec::new();
        let next = |name: &str| {
            let config = self.services.get(name).and_then(|service| service.config.ready());
            let names = config.into_iter().flat_map(needs);
            // What is not a service is a driver, which Windows starts by itself.
            names.filter_map(|name| self.services.get(&key(name)).copied()).collect()
        };
        visit(key(name), &next, include, &mut HashSet::new(), &mut found);
        found
    }
}

fn needs(config: &ServiceConfig) -> impl Iterator<Item = &ServiceName> {
    config.depends_on.iter().filter_map(|dependency| match dependency {
        Dependency::Service(name) => Some(name),
        Dependency::Group(_) => None,
    })
}

/// Goes as far as possible first, so that the furthest services come first. Services that need each other in a circle
/// do not trap it.
fn visit<'a>(
    name: String,
    next: &dyn Fn(&str) -> Vec<&'a Service>,
    include: &dyn Fn(&Service) -> bool,
    seen: &mut HashSet<String>,
    found: &mut Vec<&'a Service>,
) {
    if !seen.insert(name.clone()) {
        return;
    }
    for service in next(&name) {
        let name = key(&service.status.name);
        if include(service) && !seen.contains(&name) {
            visit(name, next, include, seen, found);
            found.push(service);
        }
    }
}

#[derive(Clone)]
enum Target<'a> {
    Service {
        service: &'a Service,
        config: &'a ServiceConfig,
        graph: Arc<Graph<'a>>,
        /// These two follow the changes already planned.
        state: ServiceState,
        start_type: StartType,
    },
    Task {
        task: &'a Task,
        state: TaskState,
    },
}

#[derive(Clone)]
struct Planner<'a> {
    target: Target<'a>,
    /// Undo only: services to start again after the main one.
    then: Vec<ServiceName>,
    /// What the start type is going to be, if one of the changes sets it.
    new_start_type: Option<StartType>,
    /// What happens if it fails, after the changes already planned.
    new_on_failure: Option<OnFailure>,
    new_account: Option<String>,
    plan: Plan,
}

impl<'a> Planner<'a> {
    fn new(snapshot: &'a Snapshot, entry: &EntryId) -> Result<Self, Refusal> {
        let (name, target) = match entry {
            EntryId::Service(name) => {
                let service = snapshot.services.iter().find(|service| service.status.name == *name);
                let service: &Service = service.ok_or(Refusal::Gone)?;
                let config = match &service.config {
                    Loadable::Ready(config) => config,
                    Loadable::Pending => return Err(Refusal::StillReading),
                    Loadable::Denied | Loadable::Failed(_) => return Err(Refusal::NotKnown),
                };
                if config.protected.ready() == Some(&true) {
                    return Err(Refusal::Protected);
                }
                let target = Target::Service {
                    service,
                    config,
                    graph: Arc::new(Graph::new(snapshot)),
                    state: service.status.state,
                    start_type: config.start_type,
                };
                (service.status.display_name.clone(), target)
            }
            EntryId::Task(path) => {
                let task = snapshot.tasks.iter().find(|task| task.path == *path).ok_or(Refusal::Gone)?;
                let state = match &task.status {
                    Loadable::Ready(status) if status.state != TaskState::Unknown => status.state,
                    Loadable::Pending => return Err(Refusal::StillReading),
                    _ => return Err(Refusal::NotKnown),
                };
                (task.path.name().into(), Target::Task { task, state })
            }
            // They have their own plan.
            EntryId::Startup(_) | EntryId::Log(_) => return Err(Refusal::Invalid),
        };
        let plan = Plan {
            entry: entry.clone(),
            name,
            changes: Vec::new(),
            commands: Vec::new(),
            effects: Vec::new(),
            warnings: Vec::new(),
            notes: Vec::new(),
            also: None,
        };
        Ok(Self {
            target,
            then: Vec::new(),
            new_start_type: None,
            new_on_failure: None,
            new_account: None,
            plan,
        })
    }

    /// What to offer: the changes that would not change anything are left out.
    fn candidates(&self) -> Vec<Change> {
        match &self.target {
            Target::Service { state, .. } => {
                let mut changes = match state {
                    ServiceState::Stopped => vec![Change::Start],
                    _ => vec![Change::Stop, Change::Restart],
                };
                changes.extend(START_TYPES.map(Change::SetStartType));
                changes
            }
            Target::Task { .. } => {
                vec![Change::RunTask, Change::StopTask, Change::EnableTask, Change::DisableTask]
            }
        }
    }

    fn plan(self, changes: &[Change]) -> Result<Plan, Refusal> {
        let alone = self.clone();
        let mut planner = self;
        // Stopping comes before the other changes and starting after them: a service that is disabled cannot start,
        // and one that Windows starts by itself could come back in between.
        let mut changes = changes.to_vec();
        changes.sort_by_key(|change| match change {
            Change::Stop => 0,
            // The only one that the user can still refuse: before the others, so that nothing is left half done.
            Change::SetAccount(_) => 1,
            Change::Start | Change::Restart => 3,
            _ => 2,
        });
        planner.new_start_type = changes.iter().find_map(|change| match change {
            Change::SetStartType(to) => Some(*to),
            _ => None,
        });
        for change in &changes {
            planner.add(change)?;
        }
        let mut plan = planner.plan;
        plan.also = plan
            .also
            .filter(|also| changes.len() == 1 && alone.plan(&[changes[0].clone(), also.clone()]).is_ok());
        plan.changes = changes;
        Ok(plan)
    }

    fn add(&mut self, change: &Change) -> Result<(), Refusal> {
        match (self.target.clone(), change) {
            (Target::Service { .. }, Change::Start) => self.start(),
            (Target::Service { .. }, Change::Stop) => self.stop(false),
            (Target::Service { .. }, Change::Restart) => self.stop(true),
            (Target::Service { .. }, Change::SetStartType(to)) => self.set_start_type(*to),
            (Target::Service { .. }, Change::SetOnFailure(to)) => self.set_on_failure(to),
            (Target::Service { .. }, Change::SetAccount(to)) => self.set_account(to),
            (Target::Task { task, state }, change) => self.change_task(task, state, change),
            (Target::Service { .. }, _) => Err(Refusal::NothingToDo),
        }
    }

    fn note_unreadable(&mut self, count: usize) {
        match count {
            0 => {}
            1 => self
                .plan
                .notes
                .push("1 service could not be read: whether it needs this one is not known.".into()),
            _ => self.plan.notes.push(format!(
                "{count} services could not be read: whether they need this one is not known."
            )),
        }
    }

    fn warn(&mut self, text: String) {
        if !self.plan.warnings.contains(&text) {
            self.plan.warnings.push(text);
        }
    }

    fn warn_about(&mut self, services: &[&Service]) {
        for service in services {
            if let Class::Sensitive(consequence) = policy::service(&service.status.name) {
                self.warn(format!("Without “{}”, {consequence}.", service.status.display_name));
            }
        }
    }

    /// Whether a change may reach these services. The first one is the one that the user chose.
    fn check(services: &[&Service]) -> Result<(), Refusal> {
        let Some((service, others)) = services.split_first() else { return Ok(()) };
        if policy::service(&service.status.name) == Class::Essential {
            return Err(Refusal::Essential);
        }
        for other in others {
            let name = other.status.display_name.clone();
            let protected = other.config.ready().and_then(|config| config.protected.ready());
            if policy::service(&other.status.name) == Class::Essential {
                return Err(Refusal::Reaches { name, essential: true });
            } else if protected == Some(&true) {
                return Err(Refusal::Reaches { name, essential: false });
            }
        }
        Ok(())
    }

    fn effect(&mut self, text: &'static str, services: &[&Service]) {
        if !services.is_empty() {
            let names = services.iter().map(|service| service.status.display_name.clone()).collect();
            self.plan.effects.push(Effect { text, names });
        }
    }

    fn start(&mut self) -> Result<(), Refusal> {
        let Target::Service { service, graph, state, start_type, .. } = &mut self.target else {
            return Err(Refusal::NothingToDo);
        };
        let (service, graph) = (*service, graph.clone());
        match state {
            ServiceState::Stopped => {}
            ServiceState::Running | ServiceState::Paused => return Err(Refusal::NothingToDo),
            ServiceState::Starting | ServiceState::Stopping => {
                return Err(Refusal::Busy(service.status.display_name.clone()));
            }
            ServiceState::Unknown => return Err(Refusal::NotKnown),
        }
        if *start_type == StartType::Disabled {
            return Err(Refusal::Disabled(service.status.display_name.clone()));
        }
        *state = ServiceState::Running;
        let needs = graph.needs(&service.status.name, &|other| other.status.state == ServiceState::Stopped);
        if let Some(disabled) = needs.iter().find(|other| is_disabled(other)) {
            return Err(Refusal::Disabled(disabled.status.display_name.clone()));
        }
        self.effect("These will start first, because it needs them:", &needs);
        // Those that were removed, disabled or started in the meantime are left as they are.
        let then: Vec<&Service> = std::mem::take(&mut self.then)
            .iter()
            .filter_map(|name| graph.services.get(&key(name)).copied())
            .filter(|other| other.status.state == ServiceState::Stopped && !is_disabled(other))
            .filter(|other| {
                let is_new = |needed: &Service| {
                    needed.status.state == ServiceState::Stopped && needed.status.name != service.status.name
                };
                !graph.needs(&other.status.name, &is_new).into_iter().any(is_disabled)
            })
            .collect();
        self.effect("These will start again after it:", &then);
        self.plan.commands.push(Command::StartService {
            name: service.status.name.clone(),
            needs: names(&needs),
            then: names(&then),
        });
        Ok(())
    }

    fn stop(&mut self, restart: bool) -> Result<(), Refusal> {
        let Target::Service { service, config, graph, state, start_type } = &mut self.target else {
            return Err(Refusal::NothingToDo);
        };
        let (service, config, graph) = (*service, *config, graph.clone());
        let name = &service.status.display_name;
        match state {
            ServiceState::Running | ServiceState::Paused => {}
            ServiceState::Stopped => return Err(Refusal::NothingToDo),
            ServiceState::Starting | ServiceState::Stopping => return Err(Refusal::Busy(name.clone())),
            ServiceState::Unknown => return Err(Refusal::NotKnown),
        }
        if restart && *start_type == StartType::Disabled {
            return Err(Refusal::Disabled(name.clone()));
        }
        if graph.pending > 0 {
            return Err(Refusal::StillReading);
        }
        let start_type = self.new_start_type.unwrap_or(*start_type);
        *state = if restart { ServiceState::Running } else { ServiceState::Stopped };
        let dependents =
            graph.dependents(&service.status.name, &|other| other.status.state != ServiceState::Stopped);
        let reached: Vec<&Service> = std::iter::once(service).chain(dependents.iter().copied()).collect();
        Self::check(&reached)?;
        for reached in &reached {
            let name = &reached.status.display_name;
            if matches!(reached.status.state, ServiceState::Starting | ServiceState::Stopping) {
                return Err(Refusal::Busy(name.clone()));
            } else if reached.status.state == ServiceState::Unknown {
                return Err(Refusal::NotKnown);
            } else if !reached.status.accepts_stop {
                return Err(Refusal::CannotBeStopped(name.clone()));
            } else if restart && is_disabled(reached) {
                return Err(Refusal::Disabled(name.clone()));
            }
        }
        self.note_unreadable(graph.unreadable);
        let main = service.status.name.clone();
        if restart {
            self.effect("These will restart too, because they depend on it:", &dependents);
            self.plan.commands.push(Command::RestartService { name: main, dependents: names(&dependents) });
            self.plan.notes.push("What it is doing now is interrupted.".into());
            return Ok(());
        }
        self.warn_about(&reached);
        self.effect("These will stop too, because they depend on it:", &dependents);
        self.plan.commands.push(Command::StopService { name: main, dependents: names(&dependents) });
        if matches!(start_type, StartType::Automatic | StartType::AutomaticDelayed) {
            self.plan
                .notes
                .push("It starts automatically, so it will be back after a restart of the PC.".into());
            self.plan.also = Some(Change::SetStartType(StartType::Manual));
        }
        if self.new_start_type.is_none() && start_type != StartType::Disabled && config.trigger_start() {
            self.plan.notes.push(format!("Windows starts it again {}.", starting_triggers(config)));
        }
        Ok(())
    }

    fn set_start_type(&mut self, to: StartType) -> Result<(), Refusal> {
        let Target::Service { service, config, graph, state, start_type } = &mut self.target else {
            return Err(Refusal::NothingToDo);
        };
        let (service, config, graph, state) = (*service, *config, graph.clone(), *state);
        let from = *start_type;
        if from == to {
            return Err(Refusal::NothingToDo);
        }
        // The other types are for drivers, and an unknown one could not be put back.
        if !START_TYPES.contains(&from) || !START_TYPES.contains(&to) {
            return Err(Refusal::NotKnown);
        }
        if service.status.is_user_copy {
            return Err(Refusal::UserCopy);
        }
        *start_type = to;
        let mut dependents = Vec::new();
        if to == StartType::Disabled {
            if graph.pending > 0 {
                return Err(Refusal::StillReading);
            }
            dependents = graph.dependents(&service.status.name, &|other| !is_disabled(other));
        }
        let reached: Vec<&Service> = std::iter::once(service).chain(dependents.iter().copied()).collect();
        Self::check(&reached)?;
        // From the most available to the least.
        let position = |start_type| START_TYPES.iter().position(|other| *other == start_type);
        if matches!(to, StartType::Manual | StartType::Disabled) && position(to) > position(from) {
            self.warn_about(&reached);
        }
        match to {
            StartType::Disabled => {
                self.effect("These will not be able to start any more, because they need it:", &dependents);
                let is_windows = |found: &crate::model::Provenance| found.origin == Origin::Windows;
                if self.plan.warnings.is_empty() && service.provenance.ready().is_some_and(is_windows) {
                    self.warn("It is part of Windows: something may stop working without saying why.".into());
                }
                self.note_unreadable(graph.unreadable);
                if state != ServiceState::Stopped {
                    self.plan.notes.push("It keeps running until it is stopped or the PC restarts.".into());
                    self.plan.also = Some(Change::Stop);
                }
            }
            StartType::Manual if config.trigger_start() => {
                self.plan.notes.push(format!("Windows still starts it {}.", starting_triggers(config)));
            }
            StartType::Manual => {
                self.plan
                    .notes
                    .push("It will start only when a program or another service asks for it.".into());
            }
            _ => {
                let when = if to == StartType::AutomaticDelayed { ", a couple of minutes later" } else { "" };
                self.plan.notes.push(format!("It will start together with Windows{when}."));
                if state == ServiceState::Stopped {
                    self.plan.also = Some(Change::Start);
                }
            }
        }
        self.plan.commands.push(Command::SetStartType { name: service.status.name.clone(), from, to });
        Ok(())
    }

    /// What happens now if it fails, and whether it has a command to run. An error if it cannot be changed.
    fn on_failure(&self) -> Result<(OnFailure, bool), Refusal> {
        let Target::Service { service, config, .. } = &self.target else {
            return Err(Refusal::NothingToDo);
        };
        let recovery = match &config.recovery {
            Loadable::Ready(recovery) => recovery,
            Loadable::Pending => return Err(Refusal::StillReading),
            Loadable::Denied | Loadable::Failed(_) => return Err(Refusal::NotKnown),
        };
        if recovery.on_failure.actions.iter().any(|(action, _)| *action == RecoveryAction::Unknown) {
            return Err(Refusal::NotKnown);
        } else if service.status.is_user_copy {
            return Err(Refusal::UserCopy);
        }
        Self::check(&[service])?;
        let now = self.new_on_failure.as_ref().unwrap_or(&recovery.on_failure);
        Ok((now.clone(), !recovery.command.is_empty()))
    }

    fn set_on_failure(&mut self, to: &OnFailure) -> Result<(), Refusal> {
        let (from, has_command) = self.on_failure()?;
        let Target::Service { service, config, start_type, .. } = &self.target else {
            return Err(Refusal::NothingToDo);
        };
        let (service, start_type) = (*service, *start_type);
        let command = config.recovery.ready().map_or("", |recovery| recovery.command.as_str());
        if from == *to {
            return Err(Refusal::NothingToDo);
        }
        let has = |plan: &OnFailure, wanted| plan.actions.iter().any(|(action, _)| *action == wanted);
        // Windows keeps no time without actions, and writes "never" as the largest number.
        let is_strange = to.actions.len() > MAX_ACTIONS
            || to.forget_after == Some(u32::MAX)
            || (to.actions.is_empty() && to.forget_after.is_some());
        if is_strange
            || has(to, RecoveryAction::Unknown)
            || (has(to, RecoveryAction::RunCommand) && !has_command)
        {
            return Err(Refusal::Invalid);
        }
        let names = words::on_failure(to, command).into_iter().map(Into::into).collect();
        self.plan.effects.push(Effect { text: "This is what Windows will do if it fails:", names });
        if has(to, RecoveryAction::RestartPc) && !has(&from, RecoveryAction::RestartPc) {
            self.warn("If it fails, the PC restarts by itself: work not saved is lost.".into());
        }
        let restarts =
            |plan: &OnFailure| has(plan, RecoveryAction::Restart) || has(plan, RecoveryAction::OwnRestart);
        if restarts(&from) && !restarts(to) {
            self.warn_about(&[service]);
            self.plan.notes.push("If it fails, Windows will not start it again any more.".into());
        }
        if to.actions.iter().any(|(action, _)| *action != RecoveryAction::Nothing) {
            self.plan.notes.push(if to.on_errors {
                "Also when it stops by itself and reports an error.".into()
            } else {
                "Only when it ends without saying why: not when it stops by itself and reports an error."
                    .into()
            });
            if to.actions.iter().any(|action| *action != to.actions[0]) {
                self.plan.notes.push(match to.forget_after {
                    Some(0) => "Every failure counts as the first.".into(),
                    Some(time) => {
                        format!(
                            "After {} without failures, it starts from the first again.",
                            words::duration(time.into())
                        )
                    }
                    None => "Failures are counted until the PC restarts.".into(),
                });
            }
            if restarts(to) && start_type == StartType::Disabled {
                self.plan.notes.push("Windows cannot restart it while it is disabled.".into());
            }
        }
        self.new_on_failure = Some(to.clone());
        let name = service.status.name.clone();
        self.plan.commands.push(Command::SetOnFailure { name, from, to: to.clone() });
        Ok(())
    }

    /// The present account. An error if it cannot be changed, or if it could not be put back.
    fn account(&self) -> Result<String, Refusal> {
        let Target::Service { service, config, .. } = &self.target else {
            return Err(Refusal::NothingToDo);
        };
        if service.status.is_user_copy {
            return Err(Refusal::UserCopy);
        }
        Self::check(&[service])?;
        if config.shares_process {
            return Err(Refusal::SharesProcess);
        } else if AccountKind::of(&config.account, &service.status.name).is_none() {
            return Err(Refusal::NotKnown);
        }
        Ok(self.new_account.as_ref().unwrap_or(&config.account).clone())
    }

    fn set_account(&mut self, to: &str) -> Result<(), Refusal> {
        let from = self.account()?;
        let Target::Service { service, state, .. } = &self.target else {
            return Err(Refusal::NothingToDo);
        };
        let (service, state) = (*service, *state);
        let name = &service.status.name;
        let kind = AccountKind::of(to, name).ok_or(Refusal::Invalid)?;
        if account::is_same(&from, to, name) {
            return Err(Refusal::NothingToDo);
        }
        let (old, new) = (words::account(&from, name), words::account(to, name));
        self.plan.effects.push(Effect {
            text: "It will run with another account:",
            names: vec![format!("from {old} to {new}").into()],
        });
        if kind == AccountKind::System {
            self.warn(
                "Local System can do anything on this PC: choose it only for a program you trust.".into(),
            );
        }
        if service.provenance.ready().is_some_and(|found| found.origin == Origin::Windows) {
            self.warn(format!("It is part of Windows, which expects it to run as {old}."));
        }
        self.warn_about(&[service]);
        let notes = &mut self.plan.notes;
        notes
            .push("It may not start any more, if the new account cannot open the files that it uses.".into());
        if account::needs_password(to, name) {
            notes.push(format!(
                "Windows will ask for the password of {new}: not the PIN. It goes to Windows and is not kept by this app. The account will also be allowed to run services."
            ));
        } else {
            notes.push("You will be asked to confirm it again, in a separate window.".into());
        }
        if account::needs_password(&from, name) {
            notes.push(format!("To go back, the password of {old} will be needed."));
        }
        if state != ServiceState::Stopped {
            notes.push("It keeps the present account until it is restarted.".into());
            self.plan.also = Some(Change::Restart);
        }
        self.new_account = Some(to.into());
        self.plan.commands.push(Command::SetAccount { name: name.clone(), from, to: to.into() });
        Ok(())
    }

    fn change_task(&mut self, task: &Task, state: TaskState, change: &Change) -> Result<(), Refusal> {
        let is_active = matches!(state, TaskState::Running | TaskState::Queued);
        let path = task.path.clone();
        let command = match change {
            Change::EnableTask if state == TaskState::Disabled => {
                let definition = task.definition.ready();
                if let Some(definition) = definition.filter(|definition| !definition.triggers.is_empty()) {
                    let starts = words::starts(definition);
                    self.plan.notes.push(format!("It will start by itself again: {starts}."));
                }
                Command::SetTaskEnabled { path, from: false, to: true }
            }
            Change::DisableTask if state != TaskState::Disabled => {
                if task.provenance.ready().is_some_and(|found| found.origin == Origin::Windows) {
                    self.warn("It is part of Windows: something may stop working without saying why.".into());
                }
                self.plan.notes.push("It will not run any more until it is enabled again.".into());
                if is_active {
                    self.plan.notes.push("The run in progress goes on.".into());
                }
                Command::SetTaskEnabled { path, from: true, to: false }
            }
            Change::RunTask if state == TaskState::Ready => {
                match task.definition.ready() {
                    Some(definition) => {
                        let actions = definition.actions.iter().map(|action| words::action(action).into());
                        let effect = Effect { text: "It will do this now:", names: actions.collect() };
                        self.plan.effects.push(effect);
                        if definition.elevated {
                            self.plan.notes.push(format!(
                                "It runs as {}, with administrator rights if it has them.",
                                definition.account
                            ));
                        }
                    }
                    None => self.warn("What it does is not known, because it could not be read.".into()),
                }
                self.plan.notes.push("What it does cannot be undone from here.".into());
                Command::RunTask { path }
            }
            Change::StopTask if is_active => {
                self.warn("Its programs are closed at once: work in progress is lost.".into());
                self.plan.notes.push("This cannot be undone.".into());
                Command::StopTask { path }
            }
            _ => return Err(Refusal::NothingToDo),
        };
        self.plan.commands.push(command);
        Ok(())
    }
}

fn is_disabled(service: &Service) -> bool {
    service.config.ready().is_some_and(|config| config.start_type == StartType::Disabled)
}

fn names(services: &[&Service]) -> Vec<ServiceName> {
    services.iter().map(|service| service.status.name.clone()).collect()
}

/// "when a device is connected, or when ...".
fn starting_triggers(config: &ServiceConfig) -> String {
    let mut when: Vec<String> = Vec::new();
    for trigger in config.triggers.iter().filter(|trigger| trigger.starts) {
        let text = format!("when {}", words::service_trigger(trigger.kind));
        if !when.contains(&text) {
            when.push(text);
        }
    }
    when.join(", or ")
}

impl Change {
    /// For a button.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Stop | Self::StopTask => "Stop",
            Self::Restart => "Restart",
            Self::SetStartType(StartType::Disabled) | Self::DisableTask => "Disable",
            Self::SetStartType(StartType::Automatic) => "Set to automatic",
            Self::SetStartType(StartType::AutomaticDelayed) => "Set to automatic (delayed)",
            Self::SetStartType(_) => "Set to manual",
            Self::SetOnFailure(_) => "Change recovery",
            Self::SetAccount(_) => "Change account",
            Self::EnableTask => "Enable",
            Self::RunTask => "Run now",
            Self::TurnOn => "Turn on",
            Self::TurnOff => "Turn off",
            Self::CreateTask(_) => "Create",
            Self::EditTask(_) => "Save changes",
            Self::DeleteTask => "Delete",
            Self::RestoreTask(_) => "Put back",
            Self::SetLog(_) => "Change",
            Self::ClearLog => "Clear",
        }
    }
}

impl Plan {
    /// "Stop “Example Updater” and set it to manual?"
    pub fn title(&self) -> String {
        if let [Command::SetLog { from, to, .. }] = &self.commands[..] {
            return format!(
                "{} “{}”?",
                log_change::verb(from, to).unwrap_or("Change the settings of"),
                self.name
            );
        }
        let phrase = |(ix, change): (usize, &Change)| {
            let what = if ix == 0 { format!("“{}”", self.name) } else { "it".into() };
            match change.label().strip_prefix("Set to ") {
                Some(start_type) => format!("Set {what} to {start_type}"),
                None if *change == Change::RunTask => format!("Run {what} now"),
                None if matches!(change, Change::SetAccount(_)) => format!("Change the account of {what}"),
                None if matches!(change, Change::EditTask(_)) => format!("Save the changes to {what}"),
                None if matches!(change, Change::SetOnFailure(_)) => {
                    format!("Change what happens if {what} fails")
                }
                None => format!("{} {what}", change.label()),
            }
        };
        format!("{}?", sentence(self.changes.iter().enumerate().map(phrase)))
    }

    /// The button says what will happen: "Stop 2 services".
    pub fn confirm(&self) -> String {
        if let [Command::SetLog { from, to, .. }] = &self.commands[..] {
            return log_change::verb(from, to).unwrap_or("Change").into();
        }
        let services = self.commands.iter().map(|command| match command {
            Command::StartService { needs, then, .. } => 1 + needs.len() + then.len(),
            Command::StopService { dependents, .. } | Command::RestartService { dependents, .. } => {
                1 + dependents.len()
            }
            _ => 0,
        });
        let services = services.max().unwrap_or(0);
        sentence(self.changes.iter().map(|change| match change {
            Change::Start | Change::Stop | Change::Restart if services > 1 => {
                format!("{} {services} services", change.label())
            }
            _ => change.label().into(),
        }))
    }
}

/// Joins the parts ("a, b and c"), with a capital letter only at the beginning.
fn sentence(parts: impl Iterator<Item = String>) -> String {
    let lower = |(ix, mut part): (usize, String)| {
        if ix > 0 {
            part[..1].make_ascii_lowercase();
        }
        part
    };
    let mut parts: Vec<String> = parts.enumerate().map(lower).collect();
    let last = parts.pop().unwrap_or_default();
    if parts.is_empty() { last } else { format!("{} and {last}", parts.join(", ")) }
}

impl Command {
    pub fn entry(&self) -> EntryId {
        match self {
            Self::StartService { name, .. }
            | Self::StopService { name, .. }
            | Self::RestartService { name, .. }
            | Self::SetStartType { name, .. }
            | Self::SetOnFailure { name, .. }
            | Self::SetAccount { name, .. } => EntryId::Service(name.clone()),
            Self::SetTaskEnabled { path, .. }
            | Self::RunTask { path }
            | Self::StopTask { path }
            | Self::CreateTask { path, .. }
            | Self::EditTask { path, .. }
            | Self::DeleteTask { path, .. }
            | Self::RestoreTask { path, .. } => EntryId::Task(path.clone()),
            Self::SetStartup { id, .. } => EntryId::Startup(id.clone()),
            Self::SetLog { log, .. } | Self::ClearLog { log, .. } => EntryId::Log(log.clone()),
        }
    }

    /// What the user asked to have it.
    fn change(&self) -> Change {
        match self {
            Self::StartService { .. } => Change::Start,
            Self::StopService { .. } => Change::Stop,
            Self::RestartService { .. } => Change::Restart,
            Self::SetStartType { to, .. } => Change::SetStartType(*to),
            Self::SetOnFailure { to, .. } => Change::SetOnFailure(to.clone()),
            Self::SetAccount { to, .. } => Change::SetAccount(to.clone()),
            Self::SetTaskEnabled { to: true, .. } => Change::EnableTask,
            Self::SetTaskEnabled { to: false, .. } => Change::DisableTask,
            Self::RunTask { .. } => Change::RunTask,
            Self::StopTask { .. } => Change::StopTask,
            Self::CreateTask { draft, .. } => Change::CreateTask(draft.clone()),
            Self::EditTask { to, .. } => Change::EditTask(to.clone()),
            Self::DeleteTask { .. } => Change::DeleteTask,
            Self::RestoreTask { xml, .. } => Change::RestoreTask(xml.clone()),
            Self::SetStartup { to: true, .. } => Change::TurnOn,
            Self::SetStartup { to: false, .. } => Change::TurnOff,
            Self::SetLog { to, .. } => Change::SetLog(to.clone()),
            Self::ClearLog { .. } => Change::ClearLog,
        }
    }

    /// Whether the program with administrator rights asks the user again, in a window of its own.
    pub fn asks_user(&self) -> bool {
        match self {
            Self::SetAccount { .. } => true,
            Self::CreateTask { draft, .. } => draft.run_as.has_full_rights(),
            Self::EditTask { to, .. } => to.run_as.has_full_rights(),
            Self::DeleteTask { .. } => !is_undoable(self),
            Self::SetLog { .. } | Self::ClearLog { .. } => log_change::may_ask(self),
            _ => false,
        }
    }

    /// The services that stop because of it, in order.
    pub fn dependents(&self) -> Option<&[ServiceName]> {
        match self {
            Self::StopService { dependents, .. } | Self::RestartService { dependents, .. } => {
                Some(dependents)
            }
            _ => None,
        }
    }

    /// "Start type from Automatic to Manual": what the history says.
    pub fn describe(&self) -> String {
        let with = |what: &str, others: usize| match others {
            0 => what.into(),
            1 => format!("{what}, with another service"),
            _ => format!("{what}, with {others} other services"),
        };
        match self {
            Self::StartService { needs, then, .. } => with("Started", needs.len() + then.len()),
            Self::StopService { dependents, .. } => with("Stopped", dependents.len()),
            Self::RestartService { dependents, .. } => with("Restarted", dependents.len()),
            Self::SetStartType { from, to, .. } => {
                format!("Start type from {} to {}", start_text(*from, false), start_text(*to, false))
            }
            Self::SetOnFailure { to, .. } => {
                format!(
                    "If it fails: {}",
                    words::on_failure(to, "").join(", ").to_lowercase().replace("pc", "PC")
                )
            }
            Self::SetAccount { name, from, to } => {
                format!("Account from {} to {}", words::account(from, name), words::account(to, name))
            }
            Self::SetTaskEnabled { to: true, .. } => "Enabled".into(),
            Self::SetTaskEnabled { to: false, .. } => "Disabled".into(),
            Self::RunTask { .. } => "Run".into(),
            Self::StopTask { .. } => "Stopped".into(),
            Self::CreateTask { draft, .. } => {
                let arguments = if draft.program.arguments.is_empty() { "" } else { " with arguments" };
                format!(
                    "Created, to run {}{arguments} as: {}",
                    draft.program.command,
                    words::run_as(draft.run_as)
                )
            }
            Self::EditTask { from, to, .. } => {
                let settings = words::draft(from).into_iter().zip(words::draft(to));
                let names = settings.filter(|(from, to)| from != to).map(|((name, _), _)| name);
                format!("Edited: {}", names.collect::<Vec<_>>().join(", "))
            }
            Self::DeleteTask { .. } => "Deleted".into(),
            Self::RestoreTask { .. } => "Put back".into(),
            Self::SetStartup { to: true, .. } => "Turned on".into(),
            Self::SetStartup { to: false, .. } => "Turned off".into(),
            Self::SetLog { from, to, .. } => log_change::describe(from, to),
            Self::ClearLog { .. } => "Cleared".into(),
        }
    }
}

#[cfg(test)]
#[path = "change_tests.rs"]
mod tests;
