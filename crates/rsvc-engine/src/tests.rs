//! The engine with invented sources: slow, failing, and with entries that come and go.

use super::*;
use rsvc_core::{
    events::{Records, ServiceInLogs},
    history::{History, Outcome},
    log_change::{Contents, LogCopy, LogSettings, LogState, PathFlaw, default_path},
    log_properties::WhenFull,
    logs::LogKind,
    model::*,
    protocol::Answer,
    source::{ChangeError, Problem, SourceError, UnreadableFolder},
    startup::{StartupEntry, StartupId, StartupList, StartupPlace, StartupState, UnreadablePlace},
    task_draft::{Program, RunAs, TaskDraft, TaskOptions, Uneditable},
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Condvar, Mutex, MutexGuard, mpsc},
};

const PATIENCE: Duration = Duration::from_secs(10);
/// The process of the program with administrator rights.
const HELPER: u32 = 5;

/// An invented PC, shared between the test and the sources.
#[derive(Default)]
struct World {
    state: Mutex<State>,
    opened: Condvar,
}

#[derive(Default)]
struct State {
    services: BTreeMap<&'static str, ServiceState>,
    service_errors: HashMap<&'static str, SourceError>,
    tasks: BTreeMap<&'static str, TaskState>,
    task_errors: HashMap<&'static str, SourceError>,
    unreadable_folder: Option<&'static str>,
    /// With what they run.
    startup: BTreeMap<(StartupPlace, &'static str), &'static str>,
    unreadable_place: Option<StartupPlace>,
    scheduler_down: bool,
    /// Every call to the tasks waits while this is set.
    tasks_blocked: bool,
    calls: Vec<String>,
    /// The process of every service.
    usage: Option<Usage>,
    origins_blocked: bool,
    history: History,
    history_fails: bool,
    /// The definitions of the deleted tasks: number, name and text.
    copies: Vec<(u64, String, String)>,
    copies_fail: bool,
    answer: Option<Result<Answer, ChangeError>>,
    announce: Option<Announce>,
    /// How the user answers when they are asked for administrator rights.
    declines: bool,
}

impl World {
    fn new(services: &[&'static str], tasks: &[&'static str]) -> Arc<Self> {
        let world = Self::default();
        {
            let mut state = world.lock();
            state.services = services.iter().map(|name| (*name, ServiceState::Running)).collect();
            state.tasks = tasks.iter().map(|path| (*path, TaskState::Ready)).collect();
        }
        Arc::new(world)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn unblock(&self) {
        self.lock().tasks_blocked = false;
        self.lock().origins_blocked = false;
        self.opened.notify_all();
    }

    fn task_call(&self, call: String) -> Result<MutexGuard<'_, State>, SourceError> {
        let mut state = self.lock();
        state.calls.push(call);
        let state = self.opened.wait_while(state, |state| state.tasks_blocked).unwrap();
        if state.scheduler_down { Err(failure(1722)) } else { Ok(state) }
    }
}

fn failure(code: u32) -> SourceError {
    SourceError::Failed(Problem { code, message: "Invented.".into() })
}

struct Fake(Arc<World>);

impl ServiceSource for Fake {
    fn list(&mut self) -> Result<Vec<ServiceStatus>, SourceError> {
        let mut state = self.0.lock();
        state.calls.push("list".into());
        let status = |(name, state): (&&str, &ServiceState)| ServiceStatus {
            name: ServiceName((*name).into()),
            display_name: (*name).into(),
            state: *state,
            pid: Some(4),
            failure: None,
            accepts_stop: true,
            is_user_copy: false,
        };
        Ok(state.services.iter().map(status).collect())
    }

    fn config(&mut self, name: &ServiceName) -> Result<ServiceConfig, SourceError> {
        let mut state = self.0.lock();
        state.calls.push(format!("config {name}"));
        match state.service_errors.get(&*name.0) {
            Some(error) => Err(error.clone()),
            None => Ok(ServiceConfig {
                english: Default::default(),
                start_type: StartType::Manual,
                triggers: Vec::new(),
                depends_on: Vec::new(),
                recovery: Loadable::Ready(Recovery::default()),
                protected: Loadable::Ready(false),
                shares_process: false,
                account: String::new(),
                command: format!("{name}.exe"),
                description: Loadable::Ready(String::new()),
            }),
        }
    }
}

impl Fake {
    fn startup_list(&self, call: &str, is_here: fn(StartupPlace) -> bool) -> StartupList {
        let mut state = self.0.lock();
        state.calls.push(call.into());
        let broken = state.unreadable_place.filter(|place| is_here(*place));
        let here = state.startup.iter().filter(|((place, _), _)| is_here(*place) && Some(*place) != broken);
        let entry = |((place, name), runs): (&(StartupPlace, &'static str), &&'static str)| StartupEntry {
            id: StartupId { place: *place, name: (*name).into() },
            title: (*name).into(),
            runs: Loadable::Ready((*runs).into()),
            state: Loadable::Ready(StartupState::On),
            provenance: Loadable::Pending,
        };
        StartupList {
            entries: here.map(entry).collect(),
            unreadable: Vec::from_iter(broken.map(|place| UnreadablePlace {
                place,
                name: "".into(),
                error: SourceError::Denied,
            })),
        }
    }
}

impl StartupSource for Fake {
    fn places(&mut self) -> StartupList {
        self.startup_list("places", |place| place != StartupPlace::Package)
    }

    fn packages(&mut self) -> StartupList {
        self.startup_list("packages", |place| place == StartupPlace::Package)
    }
}

impl TaskSource for Fake {
    fn paths(&mut self, found: &mut dyn FnMut(TaskPath)) -> Result<Vec<UnreadableFolder>, SourceError> {
        let state = self.0.task_call("walk".into())?;
        let folder = state.unreadable_folder.map(|path| TaskPath(path.into()));
        for path in state.tasks.keys().map(|path| TaskPath((*path).into())) {
            if !folder.as_ref().is_some_and(|folder| path.is_inside(folder)) {
                found(path);
            }
        }
        Ok(folder.into_iter().map(|path| UnreadableFolder { path, error: SourceError::Denied }).collect())
    }

    fn running(&mut self) -> Result<Vec<TaskPath>, SourceError> {
        let state = self.0.task_call("running".into())?;
        let running = state.tasks.iter().filter(|(_, state)| **state == TaskState::Running);
        Ok(running.map(|(path, _)| TaskPath((*path).into())).collect())
    }

    fn status(&mut self, path: &TaskPath) -> Result<TaskStatus, SourceError> {
        let state = self.0.task_call(format!("status {path}"))?;
        if let Some(error) = state.task_errors.get(&*path.0) {
            return Err(error.clone());
        }
        let state = *state.tasks.get(&*path.0).ok_or(SourceError::NotFound)?;
        Ok(TaskStatus { state, last_run: None, last_result: LastResult::Success, next_run: None })
    }

    fn definition(&mut self, path: &TaskPath) -> Result<TaskDefinition, SourceError> {
        if !self.0.task_call(format!("definition {path}"))?.tasks.contains_key(&*path.0) {
            return Err(SourceError::NotFound);
        }
        Ok(TaskDefinition {
            description: String::new(),
            author: String::new(),
            hidden: false,
            account: String::new(),
            elevated: false,
            triggers: Vec::new(),
            actions: vec![Action::Retired(path.name().into())],
            draft: Err(Uneditable::OtherAction),
            kept: Vec::new(),
            is_ordinary: false,
            xml: "<Task/>".into(),
        })
    }
}

impl ProcessSource for Fake {
    fn processes(&mut self) -> Result<Processes, SourceError> {
        let usage = self.0.lock().usage.ok_or(SourceError::Denied)?;
        Ok([(4, usage), (HELPER, usage), (std::process::id(), usage)].into())
    }
}

/// The file of the answer is what the engine passed.
impl OriginSource for Fake {
    fn service(&mut self, name: &ServiceName, command: &str) -> Result<Provenance, SourceError> {
        self.origin_call(format!("origin {name}"));
        Ok(Provenance { origin: Origin::Windows, file: command.into() })
    }

    fn task(&mut self, path: &TaskPath, actions: &[Action]) -> Result<Provenance, SourceError> {
        self.origin_call(format!("origin {path}"));
        let [Action::Retired(file)] = actions else { panic!("{actions:?}") };
        Ok(Provenance { origin: Origin::Unsigned, file: file.as_str().into() })
    }

    fn startup(&mut self, _: StartupPlace, command: &str) -> Result<Provenance, SourceError> {
        self.origin_call(format!("origin {command}"));
        Ok(Provenance { origin: Origin::Unsigned, file: command.into() })
    }
}

impl EventSource for Fake {
    fn service(&mut self, service: &ServiceInLogs) -> Result<Records, SourceError> {
        let display = service.display_name.as_deref().unwrap_or("?");
        let command = service.command.as_deref().unwrap_or("?");
        self.0.lock().calls.push(format!("records {} {display} {command}", service.name));
        Ok(Records::default())
    }

    fn task(&mut self, path: &TaskPath) -> Result<Records, SourceError> {
        self.0.lock().calls.push(format!("records {path}"));
        Err(SourceError::Denied)
    }
}

impl ChangeSource for Fake {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        let mut state = self.0.lock();
        let pending = state.history.records.last().is_some_and(|last| last.outcome == Outcome::Pending);
        assert!(pending, "it has to be in the history before anything happens");
        state.calls.push(format!("change {}", commands.len()));
        for command in commands {
            match command {
                Command::CreateTask { path, .. } => {
                    state.tasks.insert(path.0.to_string().leak(), TaskState::Ready);
                }
                Command::DeleteTask { path, .. } => {
                    assert!(state.copies.iter().any(|copy| copy.1 == path.name()), "a copy comes first");
                    state.tasks.remove(&*path.0);
                }
                _ => {
                    state.services.insert("A", ServiceState::Stopped);
                }
            }
        }
        state.answer.clone().unwrap_or(Ok(Answer::Done))
    }

    fn read_log(&mut self, what: &ToRead) -> Result<Answer, ChangeError> {
        let mut state = self.0.lock();
        state.calls.push(format!("read {what:?}"));
        let file = format!("copy {}", state.calls.len());
        let copy = LogCopy { file: file.into(), events: 3 };
        if state.declines { Err(ChangeError::Declined) } else { Ok(Answer::Copied(copy)) }
    }

    fn forget_log(&mut self, copy: &LogCopy) {
        self.0.lock().calls.push(format!("forget {}", copy.file));
    }

    fn unlock(&mut self) -> Result<(), ChangeError> {
        let mut state = self.0.lock();
        state.calls.push("unlock".into());
        if state.declines {
            return Err(ChangeError::Declined);
        }
        let announce = state.announce.clone().unwrap();
        announce(HelperEvent::Started(Helper { process: HELPER, until_locked: true }));
        Ok(())
    }

    fn lock(&mut self) -> bool {
        let mut state = self.0.lock();
        state.calls.push("lock".into());
        state.announce.clone().unwrap()(HelperEvent::Ended(HELPER));
        true
    }
}

/// Any log, on until something is changed.
impl LogStates for Fake {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        unreachable!("only who checks a change needs them")
    }

    fn state(&mut self, log: &LogName) -> Result<LogState, SourceError> {
        let mut state = self.0.lock();
        state.calls.push(format!("log {log}"));
        if &*log.0 == "Gone" {
            return Err(SourceError::NotFound);
        }
        let is_on = !state.calls.iter().any(|call| call.starts_with("change"));
        Ok(LogState {
            kind: LogKind::Operational,
            settings: LogSettings {
                is_on,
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
        unreachable!()
    }
}

impl HistoryStore for Fake {
    fn read(&mut self) -> Result<History, Problem> {
        Ok(self.0.lock().history.clone())
    }

    fn add(&mut self, record: &Record) -> Result<(), Problem> {
        let mut state = self.0.lock();
        if state.history_fails {
            return Err(Problem { code: 0, message: "The disk is full.".into() });
        }
        state.history.put(record.clone());
        Ok(())
    }

    fn keep_definition(&mut self, id: u64, name: &str, xml: &str) -> Result<(), Problem> {
        let mut state = self.0.lock();
        if state.copies_fail {
            return Err(Problem { code: 0, message: "The disk is full.".into() });
        }
        state.copies.push((id, name.into(), xml.into()));
        Ok(())
    }
}

impl Fake {
    fn origin_call(&self, call: String) {
        let mut state = self.0.lock();
        state.calls.push(call);
        drop(self.0.opened.wait_while(state, |state| state.origins_blocked).unwrap());
    }
}

/// An engine at work on a [`World`].
struct Test {
    engine: Engine,
    snapshots: mpsc::Receiver<(Instant, Snapshot)>,
}

/// Nothing repeats by itself, so each test decides what does.
fn quiet() -> Timing {
    let never = Duration::from_secs(3600);
    Timing {
        publish: Duration::from_millis(1),
        services: never,
        running: never,
        selected: never,
        stalled: never,
        away: never,
    }
}

fn start(world: &Arc<World>, timing: Timing, task_workers: usize) -> Test {
    let (sender, snapshots) = channel();
    let [a, b, c, d, e, f, g, h, i] = std::array::from_fn(|_| world.clone());
    let sources = Sources {
        services: Box::new(move || Box::new(Fake(a))),
        processes: Box::new(move || Box::new(Fake(c))),
        startup: Box::new(move || Box::new(Fake(g))),
        origins: Box::new(move || Box::new(Fake(d))),
        events: Box::new(move || Box::new(Fake(h))),
        changes: Box::new(move |announce| {
            e.lock().announce = Some(announce);
            Box::new(Fake(e))
        }),
        logs: Box::new(move || Box::new(Fake(i))),
        history: Box::new(move || Box::new(Fake(f))),
        clock: || LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 },
        tasks: Arc::new(move || Box::new(Fake(b.clone()))),
        task_workers,
    };
    let engine = Engine::start(sources, timing, move |snapshot| {
        let _ = sender.send((Instant::now(), snapshot));
    });
    Test { engine, snapshots }
}

impl Test {
    /// Waits for a snapshot that satisfies the condition.
    fn wait(&self, what: &str, condition: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let end = Instant::now() + PATIENCE;
        loop {
            match self.snapshots.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok((_, snapshot)) if condition(&snapshot) => return snapshot,
                Ok(_) => {}
                Err(_) => panic!("it never happened: {what}"),
            }
        }
    }

    fn wait_loaded(&self) -> Snapshot {
        self.wait("everything is read", |snapshot| {
            [&snapshot.services_progress, &snapshot.tasks_progress, &snapshot.startup_progress]
                .iter()
                .all(|p| p.listed && !p.reading)
                && !snapshot.origins_progress.reading
        })
    }
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !condition() {
        assert!(Instant::now() < end, "it never happened: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

fn task<'a>(snapshot: &'a Snapshot, path: &str) -> Option<&'a Task> {
    snapshot.tasks.iter().find(|task| &*task.path.0 == path).map(|task| &**task)
}

fn task_state(snapshot: &Snapshot, path: &str) -> Option<TaskState> {
    task(snapshot, path)?.status.ready().map(|status| status.state)
}

#[test]
fn names_arrive_first_and_everything_is_read_in_the_end() {
    let world = World::new(&["A", "B"], &[r"\T1", r"\F\T2"]);
    let test = start(&world, quiet(), 3);
    let first = test.snapshots.recv_timeout(PATIENCE).unwrap().1;
    assert_eq!(first.revision, 1);
    assert!(first.services.len() == 2 || !first.tasks.is_empty());
    let done = test.wait_loaded();
    assert!(done.services.iter().all(|service| service.config.ready().is_some()));
    assert_eq!(done.tasks.len(), 2);
    assert!(done.tasks.iter().all(|task| task.status.ready().is_some() && task.definition.ready().is_some()));
}

#[test]
fn a_scheduler_that_does_not_answer_does_not_stop_the_services() {
    let world = World::new(&["A"], &[r"\T"]);
    world.lock().tasks_blocked = true;
    let timing = Timing { services: Duration::from_millis(5), stalled: Duration::from_millis(50), ..quiet() };
    let test = start(&world, timing, 2);
    test.wait("the user is told", |snapshot| snapshot.tasks_progress.stalled);
    world.lock().services.insert("B", ServiceState::Stopped);
    let snapshot = test.wait("services go on", |snapshot| snapshot.services.len() == 2);
    assert!(snapshot.tasks_progress.reading && !snapshot.services_progress.stalled);
    world.unblock();
    let done = test.wait_loaded();
    assert_eq!(done.tasks.len(), 1);
    assert!(!done.tasks_progress.stalled);
}

#[test]
fn entries_that_cannot_be_read_stay_in_the_list_with_the_reason() {
    let world = World::new(&["A", "B"], &[r"\T1", r"\T2"]);
    world.lock().service_errors.insert("B", SourceError::Denied);
    world.lock().task_errors.insert(r"\T1", failure(5000));
    let done = start(&world, quiet(), 2).wait_loaded();
    assert_eq!(done.services[1].config, Loadable::Denied);
    assert!(done.services[0].config.ready().is_some());
    assert!(
        matches!(&task(&done, r"\T1").unwrap().status, Loadable::Failed(problem) if problem.code == 5000)
    );
    assert_eq!(task_state(&done, r"\T2"), Some(TaskState::Ready));
}

#[test]
fn origins_are_asked_with_what_was_read_before() {
    let world = World::new(&["A", "B"], &[r"\F\T"]);
    world.lock().service_errors.insert("B", SourceError::Denied);
    let test = start(&world, quiet(), 2);
    let done = test.wait_loaded();
    let origin = |origin, file: &str| Loadable::Ready(Provenance { origin, file: file.into() });
    assert_eq!(done.services[0].provenance, origin(Origin::Windows, "A.exe"));
    assert_eq!(done.services[1].provenance, Loadable::Denied, "without a command nothing can be said");
    assert_eq!(done.tasks[0].provenance, origin(Origin::Unsigned, "T"));
    let asked = || world.lock().calls.iter().filter(|call| call.starts_with("origin")).count();
    assert_eq!(asked(), 2);
    test.engine.send(Request::Refresh);
    wait_until("they are asked again", || asked() == 4);
}

#[test]
fn startup_apps_are_read_in_two_parts_and_then_checked() {
    let world = World::new(&["A"], &[]);
    let place = StartupPlace::UserRun;
    world.lock().startup =
        [((place, "Chat"), "chat.exe"), ((StartupPlace::Package, r"App\Start"), "app.exe")].into();
    let test = start(&world, quiet(), 1);
    let done = test.wait_loaded();
    assert_eq!(done.startup.len(), 2);
    assert!(done.startup.iter().all(|entry| entry.provenance.ready().is_some()));
    let calls = world.lock().calls.clone();
    let position = |call: &str| calls.iter().position(|other| other == call).unwrap();
    assert!(position("list") < position("places") && position("places") < position("packages"));
    // One is gone, and one is not known: it stays.
    world.lock().startup.clear();
    world.lock().unreadable_place = Some(StartupPlace::Package);
    test.engine.send(Request::Refresh);
    let left = test.wait("the first one is gone", |snapshot| {
        snapshot.startup.len() == 1 && !snapshot.startup_progress.reading
    });
    assert_eq!(left.startup[0].id.place, StartupPlace::Package);
    assert_eq!(left.startup_progress.unreadable_places.len(), 1);
}

#[test]
fn reading_the_same_entry_again_does_not_check_its_files_again() {
    let world = World::new(&["A"], &[]);
    let test = start(&world, Timing { selected: Duration::from_millis(5), ..quiet() }, 1);
    test.wait_loaded();
    test.engine.send(Request::Select(Some(EntryId::Service(ServiceName("A".into())))));
    let count = |text: &str| world.lock().calls.iter().filter(|call| *call == text).count();
    wait_until("A is read repeatedly", || count("config A") >= 4);
    assert_eq!(count("origin A"), 1);
}

#[test]
fn slow_checks_do_not_stop_the_rest() {
    let world = World::new(&["A"], &[r"\T"]);
    world.lock().origins_blocked = true;
    let test = start(&world, Timing { stalled: Duration::from_millis(50), ..quiet() }, 1);
    let snapshot = test.wait("everything else is read", |snapshot| {
        [&snapshot.services_progress, &snapshot.tasks_progress].iter().all(|p| p.listed && !p.reading)
    });
    assert!(snapshot.origins_progress.reading);
    test.wait("the user is told", |snapshot| snapshot.origins_progress.stalled);
    world.unblock();
    assert!(!test.wait_loaded().origins_progress.stalled);
}

#[test]
fn processes_are_published_only_when_the_difference_can_be_seen() {
    let world = World::new(&["A"], &[]);
    let megabytes = |count: u64| Some(Usage { memory: count << 20, cpu: Some(1.) });
    world.lock().usage = megabytes(50);
    let test = start(&world, Timing { services: Duration::from_millis(5), ..quiet() }, 1);
    let done = test.wait_loaded();
    let processes = done.processes.ready().unwrap();
    assert_eq!(processes.keys().collect::<Vec<_>>(), [&4], "only those of the services");
    let lists = || world.lock().calls.iter().filter(|call| *call == "list").count();
    let before = lists();
    world.lock().usage = megabytes(50).map(|usage| Usage { memory: usage.memory + 10, cpu: Some(1.01) });
    wait_until("it was read again", || lists() > before + 3);
    assert!(test.snapshots.try_recv().is_err(), "nothing visible changed");
    world.lock().usage = megabytes(60);
    test.wait("the new number", |snapshot| {
        snapshot.processes.ready().is_some_and(|processes| processes[&4].memory == 60 << 20)
    });
    world.lock().usage = None;
    test.wait("the failure", |snapshot| snapshot.processes == Loadable::Denied);
}

#[test]
fn the_list_follows_services_that_come_and_go() {
    let world = World::new(&["A", "B"], &[]);
    let test = start(&world, Timing { services: Duration::from_millis(5), ..quiet() }, 1);
    test.wait_loaded();
    {
        let mut state = world.lock();
        state.services.remove("A");
        state.services.insert("B", ServiceState::Stopped);
        state.services.insert("C", ServiceState::Running);
    }
    let snapshot = test.wait("C is complete", |snapshot| {
        snapshot.services.len() == 2 && snapshot.services[1].config.ready().is_some()
    });
    assert_eq!(&*snapshot.services[0].status.name.0, "B");
    assert_eq!(snapshot.services[0].status.state, ServiceState::Stopped);
}

#[test]
fn a_refresh_finds_new_tasks_and_forgets_the_deleted_ones() {
    let world = World::new(&[], &[r"\F\Kept", r"\Old"]);
    let test = start(&world, quiet(), 2);
    test.wait_loaded();
    {
        let mut state = world.lock();
        state.tasks.remove(r"\Old");
        state.tasks.insert(r"\New", TaskState::Disabled);
        // What is inside is not known this time, which does not mean that it was deleted.
        state.unreadable_folder = Some(r"\F");
    }
    test.engine.send(Request::Refresh);
    let snapshot = test.wait("the new list", |snapshot| {
        task_state(snapshot, r"\New").is_some() && task(snapshot, r"\Old").is_none()
    });
    assert!(task(&snapshot, r"\F\Kept").is_some());
    assert_eq!(snapshot.tasks_progress.unreadable_folders.len(), 1);
}

#[test]
fn known_tasks_survive_a_scheduler_that_goes_down_and_comes_back() {
    let world = World::new(&[], &[r"\T"]);
    let test = start(&world, Timing { running: Duration::from_millis(20), ..quiet() }, 2);
    test.wait_loaded();
    world.lock().scheduler_down = true;
    let snapshot = test.wait("the problem is reported", |snapshot| snapshot.tasks_progress.problem.is_some());
    assert_eq!(snapshot.tasks.len(), 1);
    world.lock().scheduler_down = false;
    let snapshot = test.wait("it is back", |snapshot| snapshot.tasks_progress.problem.is_none());
    assert_eq!(snapshot.tasks.len(), 1);
}

#[test]
fn a_task_that_starts_or_ends_is_noticed() {
    let world = World::new(&[], &[r"\T1", r"\T2"]);
    let test = start(&world, Timing { running: Duration::from_millis(10), ..quiet() }, 2);
    test.wait_loaded();
    world.lock().tasks.insert(r"\T2", TaskState::Running);
    test.wait("it runs", |snapshot| task_state(snapshot, r"\T2") == Some(TaskState::Running));
    world.lock().tasks.insert(r"\T2", TaskState::Ready);
    let snapshot = test.wait("it ended", |snapshot| task_state(snapshot, r"\T2") == Some(TaskState::Ready));
    assert!(!snapshot.tasks_progress.reading, "keeping one task up to date is not a full read");
    assert_eq!(world.lock().calls.iter().filter(|call| *call == r"status \T1").count(), 1);
}

#[test]
fn the_selected_entry_and_the_visible_ones_go_first() {
    let paths = [r"\A", r"\B", r"\C", r"\D", r"\E"];
    let world = World::new(&[], &paths);
    world.lock().tasks_blocked = true;
    let test = start(&world, quiet(), 1);
    let id = |path: &str| EntryId::Task(TaskPath(path.into()));
    test.engine.send(Request::Show(vec![id(r"\D"), id(r"\C")]));
    test.engine.send(Request::Select(Some(id(r"\E"))));
    wait_until("the walk began", || world.lock().calls.iter().any(|call| call == "walk"));
    world.unblock();
    test.wait_loaded();
    let calls: Vec<String> = world
        .lock()
        .calls
        .iter()
        .filter(|call| call.contains('\\') && !call.starts_with("origin"))
        .cloned()
        .collect();
    // The first one can start before the walk is complete, when only some names are known.
    let position = |call: &str| calls.iter().position(|other| other == call).unwrap();
    assert!(position(r"status \E") < position(r"status \C"), "{calls:?}");
    assert!(position(r"definition \E") < position(r"status \C"), "{calls:?}");
    assert!(position(r"status \D") < position(r"status \C"), "{calls:?}");
    assert!(position(r"status \C") < position(r"status \B"), "{calls:?}");
    assert!(position(r"status \B") < position(r"definition \D"), "{calls:?}");
}

#[test]
fn the_selected_entry_is_read_again_and_again() {
    let world = World::new(&["A", "B"], &[]);
    let test = start(&world, Timing { selected: Duration::from_millis(5), ..quiet() }, 1);
    test.wait_loaded();
    test.engine.send(Request::Select(Some(EntryId::Service(ServiceName("B".into())))));
    let reads =
        |name: &str| world.lock().calls.iter().filter(|call| **call == format!("config {name}")).count();
    wait_until("B is read repeatedly", || reads("B") >= 4);
    assert_eq!(reads("A"), 1);
}

#[test]
fn nothing_is_read_while_the_window_cannot_be_seen() {
    let world = World::new(&["A"], &[r"\T"]);
    let fast = Duration::from_millis(5);
    let timing = Timing { services: fast, running: fast, selected: fast, ..quiet() };
    let test = start(&world, timing, 2);
    test.wait_loaded();
    test.engine.send(Request::Visible(false));
    thread::sleep(Duration::from_millis(100)); // lets the reads in progress end
    let before = world.lock().calls.len();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(world.lock().calls.len(), before);
    test.engine.send(Request::Visible(true));
    wait_until("it starts again", || world.lock().calls.len() > before);
}

#[test]
fn everything_is_read_again_only_after_a_long_absence() {
    let walks = |away: Duration| {
        let world = World::new(&[], &[r"\T"]);
        let test = start(&world, Timing { away, ..quiet() }, 1);
        test.wait_loaded();
        test.engine.send(Request::Active(false));
        thread::sleep(Duration::from_millis(30));
        test.engine.send(Request::Active(true));
        thread::sleep(Duration::from_millis(100));
        world.lock().calls.iter().filter(|call| *call == "walk").count()
    };
    assert_eq!(walks(Duration::from_millis(10)), 2);
    assert_eq!(walks(Duration::from_secs(60)), 1);
}

#[test]
fn snapshots_are_never_too_close() {
    let paths: Vec<&'static str> = (0..200).map(|ix| &*format!(r"\T{ix}").leak()).collect();
    let world = World::new(&[], &paths);
    let publish = Duration::from_millis(20);
    let test = start(&world, Timing { publish, ..quiet() }, 3);
    let mut times = Vec::new();
    loop {
        let (time, snapshot) = test.snapshots.recv_timeout(PATIENCE).unwrap();
        times.push(time);
        if snapshot.tasks_progress.listed && !snapshot.tasks_progress.reading {
            break;
        }
    }
    // The time is taken a little after the engine decided, so a small tolerance is needed.
    assert!(times.windows(2).all(|pair| pair[1] - pair[0] > publish / 2), "{times:?}");
}

fn stop_a() -> ChangeRequest {
    let commands = vec![Command::StopService { name: ServiceName("A".into()), dependents: Vec::new() }];
    ChangeRequest { name: "A".into(), commands, undoes: None }
}

fn outcome(snapshot: &Snapshot) -> Option<Outcome> {
    snapshot.changes.history.records.last().map(|record| record.outcome.clone())
}

#[test]
fn a_change_is_in_the_history_and_the_list_shows_the_result_at_once() {
    let world = World::new(&["A"], &[]);
    let test = start(&world, quiet(), 1);
    test.wait_loaded();
    test.engine.send(Request::Change(stop_a()));
    let done = test.wait("the change ends", |snapshot| {
        snapshot.changes.last == Some(1) && snapshot.services[0].status.state == ServiceState::Stopped
    });
    assert_eq!((done.changes.running, outcome(&done)), (None, Some(Outcome::Done)));
    assert_eq!(world.lock().history, *done.changes.history);
}

#[test]
fn a_startup_app_that_was_changed_is_read_again_without_the_others() {
    let world = World::new(&["A"], &[]);
    let place = StartupPlace::Package;
    world.lock().startup = [((place, r"App\Start"), "app.exe")].into();
    let test = start(&world, quiet(), 1);
    test.wait_loaded();
    let id = StartupId { place, name: r"App\Start".into() };
    let command = Command::SetStartup { id, runs: Some("app.exe".into()), from: true, to: false };
    let request = ChangeRequest { name: "App".into(), commands: vec![command], undoes: None };
    test.engine.send(Request::Change(request));
    test.wait("the change ends", |snapshot| {
        snapshot.changes.last == Some(1) && !snapshot.startup_progress.reading
    });
    let count = |text: &str| world.lock().calls.iter().filter(|call| *call == text).count();
    wait_until("it is read again", || count("packages") == 2);
    assert_eq!(count("places"), 1);
}

#[test]
fn unlocked_until_the_user_locks() {
    let world = World::new(&["A"], &[]);
    let usage = Usage { memory: 48 << 20, cpu: Some(1.) };
    world.lock().usage = Some(usage);
    let test = start(&world, Timing { services: Duration::from_millis(5), ..quiet() }, 1);
    let first = test.wait("the app knows what it uses", |snapshot| snapshot.own.usage != Loadable::Pending);
    assert_eq!((&first.own.usage, first.own.access()), (&Loadable::Ready(usage), Access::Standard));

    world.lock().declines = true;
    test.engine.send(Request::Unlock);
    let refused = test.wait("the user says no", |snapshot| {
        assert!(matches!(snapshot.own.access(), Access::Standard | Access::Unlocking));
        snapshot.own.switch.is_none() && world.lock().calls.iter().any(|call| call == "unlock")
    });
    assert_eq!((refused.own.access(), refused.own.problem), (Access::Standard, None));

    world.lock().declines = false;
    test.engine.send(Request::Unlock);
    let unlocked = Access::Administrator { until_locked: true };
    test.wait("its use is read too", |snapshot| {
        snapshot.own.access() == unlocked && snapshot.own.helper_usage == Loadable::Ready(usage)
    });
    test.engine.send(Request::Change(stop_a()));
    let done = test.wait("the change ends", |snapshot| snapshot.changes.last == Some(1));
    assert_eq!(done.own.access(), unlocked);
    test.engine.send(Request::Lock);
    let locked = test.wait("it is locked", |snapshot| {
        snapshot.own.access() == Access::Standard && snapshot.own.switch.is_none()
    });
    assert_eq!((locked.own.helper_usage, locked.own.problem), (Loadable::Pending, None));
}

#[test]
fn how_a_change_can_end() {
    use rsvc_core::change::Refusal;
    let problem = Problem { code: 1, message: "Invented.".into() };
    for (answer, expected) in [
        (Err(ChangeError::Declined), Outcome::NotDone),
        (Err(ChangeError::Lost), Outcome::Interrupted),
        (Err(ChangeError::NotSent(problem.clone())), Outcome::Failed { done: 0, problem: problem.clone() }),
        (Ok(Answer::Refused(Refusal::Essential)), Outcome::Refused(Refusal::Essential)),
        (Ok(Answer::Unfinished), Outcome::Unfinished),
    ] {
        let world = World::new(&["A"], &[]);
        world.lock().answer = Some(answer);
        let test = start(&world, quiet(), 1);
        test.engine.send(Request::Change(stop_a()));
        let done = test.wait("the change ends", |snapshot| snapshot.changes.last == Some(1));
        assert_eq!(outcome(&done), Some(expected));
    }
}

#[test]
fn without_a_history_nothing_is_changed() {
    let world = World::new(&["A"], &[]);
    world.lock().history_fails = true;
    let test = start(&world, quiet(), 1);
    test.engine.send(Request::Change(stop_a()));
    let snapshot = test.wait("the user is told", |snapshot| snapshot.changes.not_started.is_some());
    assert_eq!((snapshot.changes.running, snapshot.changes.last), (None, None));
    assert!(!world.lock().calls.iter().any(|call| call.starts_with("change")));
}

/// About one task.
fn one(name: &str, command: Command) -> Request {
    Request::Change(ChangeRequest { name: name.into(), commands: vec![command], undoes: None })
}

fn delete(path: &str) -> Request {
    let path = TaskPath(path.into());
    one(path.name(), Command::DeleteTask { path: path.clone(), was: None, xml: "<Task/>".into() })
}

#[test]
fn tasks_that_are_created_and_deleted_do_not_need_a_new_read_of_the_list() {
    let world = World::new(&[], &[r"\F\Kept", r"\Old"]);
    let test = start(&world, quiet(), 2);
    test.wait_loaded();
    let draft = TaskDraft {
        description: String::new(),
        enabled: true,
        run_as: RunAs::Me,
        starts: Vec::new(),
        program: Program::default(),
        options: TaskOptions::default(),
    };
    test.engine.send(one("New", Command::CreateTask { path: TaskPath(r"\New".into()), draft }));
    test.wait("it is read", |snapshot| {
        let new = task(snapshot, r"\New");
        assert_eq!(new.is_some(), snapshot.changes.last == Some(1), "it appears together with the answer");
        new.is_some_and(|task| {
            task.status.ready().is_some()
                && task.definition.ready().is_some()
                && task.provenance.ready().is_some()
        })
    });
    test.engine.send(delete(r"\Old"));
    let snapshot = test.wait("the change ends", |snapshot| snapshot.changes.last == Some(2));
    let paths: Vec<&str> = snapshot.tasks.iter().map(|task| &*task.path.0).collect();
    assert_eq!(paths, [r"\F\Kept", r"\New"]);
    let state = world.lock();
    assert_eq!(state.copies, [(2, "Old".to_string(), "<Task/>".to_string())]);
    let count = |text: &str| state.calls.iter().filter(|call| *call == text).count();
    assert_eq!((count("walk"), count(r"status \F\Kept")), (1, 1));
}

#[test]
fn without_a_copy_a_task_is_not_deleted() {
    let world = World::new(&[], &[r"\T"]);
    world.lock().copies_fail = true;
    let test = start(&world, quiet(), 1);
    test.wait_loaded();
    test.engine.send(delete(r"\T"));
    let done = test.wait("the change ends", |snapshot| snapshot.changes.last == Some(1));
    let Some(Outcome::Failed { done: 0, problem }) = outcome(&done) else { panic!("{:?}", outcome(&done)) };
    let text = problem.to_string();
    assert!(text.contains("not deleted") && text.contains("The disk is full."), "{text}");
    assert!(task(&done, r"\T").is_some());
    assert!(!world.lock().calls.iter().any(|call| call.starts_with("change")));
}

#[test]
fn a_change_interrupted_by_a_crash_is_resolved_at_the_next_start() {
    let world = World::new(&["A"], &[]);
    let set = |to| Command::SetStartType { name: ServiceName("A".into()), from: StartType::Automatic, to };
    let time = LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 };
    for (id, to) in [(1, StartType::Manual), (2, StartType::Disabled)] {
        let commands = vec![set(to)];
        let record = Record { id, time, name: "A".into(), commands, outcome: Outcome::Pending, undoes: None };
        world.lock().history.put(record);
    }
    let test = start(&world, quiet(), 1);
    // The service is manual.
    test.wait("both are resolved", |snapshot| {
        let outcomes: Vec<&Outcome> =
            snapshot.changes.history.records.iter().map(|record| &record.outcome).collect();
        outcomes == [&Outcome::Done, &Outcome::NotDone]
    });
    assert!(world.lock().history.records.iter().all(|record| record.outcome != Outcome::Pending));
    assert!(!world.lock().calls.iter().any(|call| call.starts_with("change")), "nothing is repeated");
}

fn turn_off(log: &str) -> Command {
    let log = LogName(log.into());
    let from = LogSettings {
        is_on: true,
        max_bytes: 1 << 20,
        when_full: WhenFull::Overwrite,
        path: default_path(&log).into(),
    };
    let to = LogSettings { is_on: false, ..from.clone() };
    Command::SetLog { log, from, to }
}

fn is_log_on(snapshot: &Snapshot) -> Option<bool> {
    Some(snapshot.logs.first()?.state.ready()?.as_ref()?.settings.is_on)
}

#[test]
fn a_log_is_read_when_it_is_asked_and_after_a_change() {
    let world = World::new(&["A"], &[]);
    let test = start(&world, quiet(), 1);
    assert!(test.wait_loaded().logs.is_empty());
    test.engine.send(Request::Log(LogName("Gone".into())));
    test.wait("it is not there", |snapshot| {
        snapshot.logs.first().is_some_and(|log| log.state == Loadable::Ready(None))
    });
    test.engine.send(one("Chat", turn_off("Chat")));
    let is_off = |snapshot: &Snapshot| {
        snapshot
            .logs
            .iter()
            .any(|log| log.state.ready().and_then(Option::as_ref).is_some_and(|state| !state.settings.is_on))
    };
    let after = test.wait("it is read after the change", is_off);
    assert_eq!(outcome(&after), Some(Outcome::Done));
}

#[test]
fn a_change_of_a_log_interrupted_by_a_crash_reads_that_log() {
    let world = World::new(&["A"], &[]);
    let record = Record {
        id: 7,
        time: LocalTime { year: 2026, month: 12, day: 23, hour: 9, minute: 5 },
        name: "Chat".into(),
        commands: vec![turn_off("Chat")],
        outcome: Outcome::Pending,
        undoes: None,
    };
    world.lock().history.put(record);
    let test = start(&world, quiet(), 1);
    let snapshot = test.wait("it is resolved", |snapshot| {
        snapshot.changes.history.records.first().is_some_and(|record| record.outcome != Outcome::Pending)
    });
    assert_eq!(snapshot.changes.history.records[0].outcome, Outcome::NotDone);
    assert_eq!(is_log_on(&snapshot), Some(true));
}

#[test]
fn a_log_is_copied_to_be_read_and_the_copy_of_before_is_deleted() {
    let world = World::new(&["A"], &[]);
    let test = start(&world, quiet(), 1);
    let security = ToRead::Log(LogName("Security".into()));
    let ask = || test.engine.send(Request::ReadLog(security.clone()));
    let copy = |snapshot: &Snapshot| snapshot.read_logs.first().map(|read| read.copy.clone());
    world.lock().declines = true;
    ask();
    test.wait("the user said no", |snapshot| copy(snapshot) == Some(Loadable::Denied));
    world.lock().declines = false;
    ask();
    let first =
        test.wait("there is a copy", |snapshot| copy(snapshot).is_some_and(|copy| copy.ready().is_some()));
    let first = copy(&first).unwrap().ready().unwrap().clone();
    ask();
    let second = test.wait("there is another one", |snapshot| {
        copy(snapshot).is_some_and(|copy| copy.ready().is_some_and(|copy| *copy != first))
    });
    assert!(second.read_logs.len() == 1 && second.read_logs[0].time.is_some());
    assert!(second.changes.history.records.is_empty(), "nothing was changed");
    assert!(world.lock().calls.contains(&format!("forget {}", first.file)));
}

#[test]
fn the_logs_are_read_only_for_the_selected_entry() {
    let world = World::new(&["A", "B"], &[r"\T"]);
    let test = start(&world, quiet(), 1);
    let done = test.wait_loaded();
    assert!(done.recorded.is_none());
    let records = |world: &World| -> Vec<String> {
        world.lock().calls.iter().filter(|call| call.starts_with("records")).cloned().collect()
    };
    assert_eq!(records(&world), [] as [&str; 0]);
    let service = EntryId::Service(ServiceName("A".into()));
    test.engine.send(Request::Select(Some(service.clone())));
    let is_ready = |snapshot: &Snapshot| {
        snapshot.recorded.as_ref().is_some_and(|recorded| recorded.records.ready().is_some())
    };
    let snapshot = test.wait("the records arrive", is_ready);
    assert_eq!(snapshot.recorded.unwrap().entry, service);
    assert_eq!(records(&world), ["records A A A.exe"]);
    // What cannot be read is not an empty answer.
    test.engine.send(Request::Select(Some(EntryId::Task(TaskPath(r"\T".into())))));
    test.wait("the refusal arrives", |snapshot| {
        snapshot.recorded.as_ref().is_some_and(|recorded| recorded.records == Loadable::Denied)
    });
    assert_eq!(records(&world).len(), 2);
    test.engine.send(Request::Refresh);
    wait_until("F5 reads them again", || records(&world).len() == 3);
    test.engine.send(Request::Select(None));
    test.wait("nothing is selected", |snapshot| snapshot.recorded.is_none());
}
