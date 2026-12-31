//! Creates, edits and deletes tasks as the app does: the ordinary ones by itself, the others through the real `rsvc-helper`.
//! What Windows then says is asked to its own objects ([`Scheduler`]). **It changes the PC, so it refuses to run outside a
//! virtual machine.** Started by `tools/vm/run.ps1`; see `docs/vm-tests.md`.
//!
//! No task made here ever starts by itself: the dates are far away. Their names begin with `rsvc-test-`, so that the script
//! can remove them also after a failure.

pub mod events;

use crate::{
    scheduler::Scheduler,
    vm::{LAST_QUESTION, QUESTIONS, SAYS_YES, answer_questions, is_virtual_machine, report},
};
use rsvc_core::{
    change::{self, Change, Command, Refusal},
    model::{Loadable, Snapshot, Task, TaskPath, TaskState},
    protocol::Answer,
    row::EntryId,
    source::{ChangeError, ChangeSource, SourceError, TaskControl, TaskSource},
    task_draft::{
        Flaw, IfRunning, Moment, Program, Repeat, RunAs, Schedule, Start, TaskDraft, TaskOptions, Uneditable,
        new_path,
    },
};
use rsvc_engine::Router;
use rsvc_events::change::WindowsLogStates;
use rsvc_platform::{account::current_user, helper::Helper};
use rsvc_startup::WindowsStartup;
use rsvc_tasks::WindowsTasks;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Made by `run.ps1` with settings that the app does not know, as another program would do.
const OTHER_MINE: &str = r"\rsvc-test\other-mine";
const OTHER_SYSTEM: &str = r"\rsvc-test\other-system";
/// It starts when the PC is idle, which the app does not offer.
const OTHER_IDLE: &str = r"\rsvc-test\other-idle";
/// The settings of the first two that the app must leave alone.
const UNKNOWN: [&str; 11] = [
    "Author",
    "Version",
    "Source",
    "Documentation",
    "SecurityDescriptor",
    "Priority",
    "RestartOnFailure",
    "IdleSettings",
    "RunOnlyIfNetworkAvailable",
    "WakeToRun",
    "Hidden",
];

/// With full rights, for another user: see [`make_for`].
const FULL_RIGHTS: [(&str, RunAs); 2] =
    [(r"\rsvc-test-full", RunAs::MeWithFullRights), (r"\rsvc-test-system", RunAs::System)];

/// In the place of the helper where it must not be needed.
struct Nobody;

static ASKED_NOBODY: AtomicUsize = AtomicUsize::new(0);

impl ChangeSource for Nobody {
    fn execute(&mut self, _: &[Command]) -> Result<Answer, ChangeError> {
        ASKED_NOBODY.fetch_add(1, Ordering::SeqCst);
        Err(ChangeError::Declined)
    }

    fn unlock(&mut self) -> Result<(), ChangeError> {
        Err(ChangeError::Declined)
    }

    fn lock(&mut self) -> bool {
        true
    }
}

struct Test<H> {
    /// What the app uses.
    router: Router<WindowsTasks, WindowsStartup, WindowsLogStates, H>,
    tasks: WindowsTasks,
    windows: Scheduler,
    failed: usize,
}

/// Everything that Windows says about a task.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Look {
    xml: String,
    permissions: String,
}

/// Who can do what, from permissions such as `D:AI(A;ID;FA;;;BA)`. When Windows makes a task it can add a line that lets its
/// user read it: it says nothing new if that user already has full control (`FA`).
fn rights(permissions: &str) -> Vec<&str> {
    let mut entries: Vec<&str> =
        permissions.split(['(', ')']).skip(1).filter(|part| !part.is_empty()).collect();
    let account = |entry: &str| entry.rsplit(';').next().unwrap_or_default().to_owned();
    let full: Vec<String> =
        entries.iter().filter(|entry| entry.starts_with("A;;FA;")).map(|entry| account(entry)).collect();
    entries.retain(|entry| !(entry.starts_with("A;;FR;") && full.contains(&account(entry))));
    entries.sort_unstable();
    entries
}

/// Everything, as an administrator. Returns the number of failed checks.
pub fn run() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    thread::spawn(answer_questions);
    let mut test = Test::new(Helper::default());
    test.every_start();
    test.every_account_runs();
    test.every_edit();
    test.tasks_of_other_programs();
    test.question();
    test.hostile_requests();
    test.deleted_tasks();
    test.end()
}

/// What a user without administrator rights can do, and what Windows does not let them do whatever the app asks.
pub fn run_as_user() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    let mut test = Test::new(Nobody);
    test.ordinary_tasks_need_nobody();
    test.windows_refuses_the_others();
    test.end()
}

/// Two tasks with full rights made for another user, as the helper does when somebody else answers the permission prompt.
pub fn make_for(user: &str) -> usize {
    assert!(is_virtual_machine(), "only in a virtual machine");
    let mut tasks = WindowsTasks::for_user(user.into());
    let mut failed = 0;
    for (path, run_as) in FULL_RIGHTS {
        let made = tasks.create(&TaskPath(path.into()), &draft(run_as));
        failed += usize::from(made.is_err());
        report(&format!("{path} is made for the other user"), made.is_ok(), &made);
    }
    failed
}

/// After that user tried to change them.
pub fn check_for(user: &str) -> usize {
    assert!(is_virtual_machine(), "only in a virtual machine");
    let windows = Scheduler::new(user.into()).expect("the Task Scheduler answers");
    let mut failed = 0;
    for (path, run_as) in FULL_RIGHTS {
        let found = windows.draft(&TaskPath(path.into()));
        let is_same = found.as_ref().is_ok_and(|found| *found == draft(run_as));
        failed += usize::from(!is_same);
        report(&format!("{path} is as it was made"), is_same, &found);
    }
    failed
}

fn system_file(name: &str) -> String {
    let windows = std::env::var("SystemRoot").expect("Windows says where it is");
    format!(r"{windows}\System32\{name}")
}

fn far(text: &str) -> Option<Moment> {
    Some(Moment::parse(text).expect("a date"))
}

/// A program that does nothing and lasts long enough to be seen.
fn draft(run_as: RunAs) -> TaskDraft {
    TaskDraft {
        description: "Made by the tests: \"quotes\", <tags> & accents, à è".into(),
        enabled: true,
        run_as,
        starts: vec![start(Schedule::Daily { every: 1 })],
        program: Program {
            command: system_file("PING.EXE"),
            arguments: "-n 300 127.0.0.1".into(),
            folder: String::new(),
        },
        options: TaskOptions::default(),
    }
}

fn start(schedule: Schedule) -> Start {
    let from = if schedule.has_time() { far("2035-03-01T09:30:00") } else { None };
    Start {
        schedule,
        enabled: true,
        from,
        until: None,
        repeat: None,
        delay: None,
        random_delay: None,
        time_limit: None,
    }
}

/// Each kind of start that an account can have, with what goes with it.
fn starts(run_as: RunAs) -> Vec<(&'static str, Vec<Start>)> {
    let once = || start(Schedule::Once);
    let repeat = |every, lasting, stop_at_end| Some(Repeat { every, lasting, stop_at_end });
    let weekly = |every, weekdays: &[u8]| Schedule::Weekly { every, weekdays: weekdays.to_vec() };
    let monthly = |days: &[u8], last, months: &[u8]| Schedule::Monthly {
        days: days.to_vec(),
        last,
        months: months.to_vec(),
    };
    let year: Vec<u8> = (1..=12).collect();
    let mut starts = vec![
        ("no start", vec![]),
        ("once", vec![once()]),
        ("once, at a time with seconds and UTC", vec![Start { from: far("2035-03-01T09:30:15Z"), ..once() }]),
        ("once, at a time of elsewhere", vec![Start { from: far("2035-03-01T09:30:00+05:30"), ..once() }]),
        ("every 15 minutes, forever", vec![Start { repeat: repeat(900, None, false), ..once() }]),
        (
            "every hour for a day, with an end",
            vec![Start {
                repeat: repeat(3600, Some(86_400), true),
                until: far("2036-03-01T09:30:00"),
                ..once()
            }],
        ),
        ("daily", vec![start(Schedule::Daily { every: 1 })]),
        (
            "every 3 days, with a random delay and a limit",
            vec![Start {
                random_delay: Some(600),
                time_limit: Some(1800),
                ..start(Schedule::Daily { every: 3 })
            }],
        ),
        ("weekly", vec![start(weekly(1, &[1]))]),
        ("every 2 weeks, on three days", vec![start(weekly(2, &[0, 3, 6]))]),
        ("monthly", vec![start(monthly(&[1], false, &year))]),
        ("on some days of some months", vec![start(monthly(&[1, 15, 31], true, &[1, 6, 12]))]),
        ("on the last day of each month", vec![start(monthly(&[], true, &year))]),
        ("a start that is switched off", vec![Start { enabled: false, ..once() }]),
        ("several starts", vec![once(), start(weekly(1, &[2, 4])), start(monthly(&[10], false, &[8]))]),
    ];
    let sign_in = start(Schedule::SignIn { anyone: false });
    starts.push(("at sign-in", vec![sign_in.clone()]));
    starts.push((
        "at sign-in, later, from a date",
        vec![Start { delay: Some(30), from: far("2035-03-01T00:00:00"), ..sign_in }],
    ));
    if run_as.is_service_account() {
        let startup = start(Schedule::Startup);
        starts.push(("at startup", vec![startup.clone()]));
        starts.push((
            "at startup, later, then every hour",
            vec![Start { delay: Some(120), repeat: repeat(3600, None, false), ..startup }],
        ));
    }
    if run_as.has_full_rights() {
        starts.push(("at the sign-in of anybody", vec![start(Schedule::SignIn { anyone: true })]));
    }
    starts
}

/// One for each field, starting from this one, and then all of them together.
fn edits(from: &TaskDraft) -> Vec<(&'static str, TaskDraft)> {
    let edit = |change: &dyn Fn(&mut TaskDraft)| {
        let mut to = from.clone();
        change(&mut to);
        to
    };
    let weekly = start(Schedule::Weekly { every: 2, weekdays: vec![1, 5] });
    let mut edits = vec![
        ("the description", edit(&|to| to.description = "Another <one>".into())),
        ("no description", edit(&|to| to.description.clear())),
        ("whether it is enabled", edit(&|to| to.enabled ^= true)),
        ("one more start", edit(&|to| to.starts.push(weekly.clone()))),
        ("another start", edit(&|to| to.starts = vec![weekly.clone()])),
        ("no start", edit(&|to| to.starts.clear())),
        ("a start switched off", edit(&|to| to.starts[0].enabled ^= true)),
        ("the time of a start", edit(&|to| to.starts[0].from = far("2035-04-05T06:07:00"))),
        (
            "the repetition of a start",
            edit(&|to| {
                to.starts[0].repeat = Some(Repeat { every: 1200, lasting: Some(7200), stop_at_end: false });
            }),
        ),
        ("the end of a start", edit(&|to| to.starts[0].until = far("2037-01-01T00:00:00"))),
        ("the program", edit(&|to| to.program.command = system_file("where.exe"))),
        ("the arguments", edit(&|to| to.program.arguments = r#"-n 5 "a & b" <è>"#.into())),
        ("no arguments", edit(&|to| to.program.arguments.clear())),
        ("the folder", edit(&|to| to.program.folder = system_file("drivers"))),
        ("what happens if it was missed", edit(&|to| to.options.run_if_missed ^= true)),
        ("the start on battery", edit(&|to| to.options.start_on_battery ^= true)),
        ("the battery while it runs", edit(&|to| to.options.keep_on_battery ^= true)),
        ("the longest time", edit(&|to| to.options.time_limit = Some(5400))),
        ("no longest time", edit(&|to| to.options.time_limit = None)),
    ];
    for if_running in [IfRunning::Ignore, IfRunning::Parallel, IfRunning::Queue, IfRunning::StopExisting] {
        if if_running != from.options.if_running {
            edits.push(("what if it is running", edit(&|to| to.options.if_running = if_running)));
        }
    }
    edits.push((
        "everything",
        edit(&|to| {
            *to = TaskDraft {
                description: "All different".into(),
                enabled: !to.enabled,
                run_as: to.run_as,
                starts: vec![weekly.clone(), start(Schedule::Once)],
                program: Program {
                    command: system_file("where.exe"),
                    arguments: "/?".into(),
                    folder: system_file("drivers"),
                },
                options: TaskOptions {
                    run_if_missed: !to.options.run_if_missed,
                    start_on_battery: !to.options.start_on_battery,
                    keep_on_battery: !to.options.keep_on_battery,
                    time_limit: Some(60),
                    if_running: IfRunning::Parallel,
                },
            }
        }),
    ));
    edits.retain(|(_, to)| to != from);
    edits
}

fn named(name: &str) -> TaskPath {
    new_path(&format!("rsvc-test-{name}")).expect("a name that Windows accepts")
}

/// The part of a definition with this name, as it is written. Empty: it is not there.
fn part<'a>(xml: &'a str, name: &str) -> &'a str {
    let end = format!("</{name}>");
    match (xml.find(&format!("<{name}>")), xml.find(&end)) {
        (Some(from), Some(to)) if from < to => &xml[from..to + end.len()],
        _ => "",
    }
}

impl<H: ChangeSource> Test<H> {
    fn new(helper: H) -> Self {
        let me = current_user().expect("the user has an identifier");
        Self {
            router: Router::new(WindowsTasks::default(), WindowsStartup::default(), WindowsLogStates, helper),
            tasks: WindowsTasks::default(),
            windows: Scheduler::new(me).expect("the Task Scheduler answers"),
            failed: 0,
        }
    }

    fn end(mut self) -> usize {
        let mut left = Vec::new();
        let _ = self.tasks.paths(&mut |path| left.push(path));
        let is_ours = |path: &TaskPath| {
            path.0.starts_with(r"\rsvc-test-") && !FULL_RIGHTS.iter().any(|(made, _)| *made == &*path.0)
        };
        left.retain(is_ours);
        self.check("no task was left behind", left.is_empty(), &left);
        println!("{} failed", self.failed);
        self.failed
    }

    fn check(&mut self, what: &str, passed: bool, found: impl std::fmt::Debug) {
        self.failed += usize::from(!passed);
        report(what, passed, found);
    }

    /// The error is its number.
    fn look(&self, path: &TaskPath) -> Result<Look, i32> {
        let look = || -> windows::core::Result<Look> {
            Ok(Look { xml: self.windows.xml(path)?, permissions: self.windows.permissions(path)? })
        };
        look().map_err(|error| error.code().0)
    }

    /// What the app would know about this task. One that does not exist is not in the list.
    fn snapshot(&mut self, path: &TaskPath) -> Snapshot {
        let status = self.tasks.status(path);
        let mut snapshot = Snapshot::default();
        snapshot.tasks_progress.listed = true;
        if status != Err(SourceError::NotFound) {
            let definition = Loadable::from(self.tasks.definition(path));
            let status = Loadable::from(status);
            let task = Task { path: path.clone(), status, definition, provenance: Loadable::Pending };
            snapshot.tasks.push(Arc::new(task));
        }
        snapshot
    }

    fn commands(&mut self, path: &TaskPath, change: &Change) -> Result<Vec<Command>, Refusal> {
        let entry = EntryId::Task(path.clone());
        let plan = change::plan(&self.snapshot(path), &entry, std::slice::from_ref(change))?;
        Ok(plan.commands)
    }

    /// Sends the commands of the app, and counts the questions of the helper: one, or none.
    fn ask(&mut self, what: &str, commands: &[Command], asks: bool) {
        let before = QUESTIONS.load(Ordering::SeqCst);
        let answer = self.router.execute(commands);
        let asked = QUESTIONS.load(Ordering::SeqCst) - before;
        self.check(what, answer == Ok(Answer::Done), &answer);
        self.check("  the user is asked only when it is needed", asked == usize::from(asks), asked);
    }

    /// Makes a change that is expected to work, and compares what Windows says with what was asked.
    fn change(&mut self, what: &str, path: &TaskPath, change: &Change, asks: bool) -> Vec<Command> {
        let commands = match self.commands(path, change) {
            Ok(commands) => commands,
            Err(refusal) => {
                self.check(what, false, &refusal);
                return Vec::new();
            }
        };
        self.ask(what, &commands, asks);
        match change {
            Change::CreateTask(draft) | Change::EditTask(draft) => self.is_as(path, draft),
            _ => {
                let status = self.tasks.status(path);
                self.check("  it is gone", status == Err(SourceError::NotFound), &status);
            }
        }
        commands
    }

    /// Both according to Windows and to the app, which must not find anything that it does not understand.
    fn is_as(&mut self, path: &TaskPath, wanted: &TaskDraft) {
        let found = self.windows.draft(path);
        // Windows writes a time with a zone again with that of the PC: it is the same time.
        let is_same = found.as_ref().is_ok_and(|found| found.is_same(wanted));
        self.check("  Windows says the same", is_same, (&found, wanted));
        let read = self.tasks.definition(path).map(|definition| (definition.draft, definition.is_ordinary));
        let is_same = match &read {
            Ok((Ok(draft), is_ordinary)) => {
                draft.is_same(wanted) && *is_ordinary == (wanted.run_as == RunAs::Me)
            }
            _ => false,
        };
        self.check("  the app reads the same", is_same, (&read, wanted));
        let state = self.tasks.status(path).map(|status| status.state != TaskState::Disabled);
        self.check("  it is enabled or not, as asked", state == Ok(wanted.enabled), &state);
    }

    fn undo(&mut self, path: &TaskPath, commands: &[Command], asks: bool) {
        match change::undo(&self.snapshot(path), commands) {
            Ok(Some(undo)) => self.ask("  undo", &undo.commands, asks),
            other => self.check("  undo", false, &other),
        }
    }

    /// A change, then its undo. In the end the definition has to be the same text, and the permissions the same. With full
    /// rights the user is asked about whatever is written, but not about a deletion that can be undone.
    fn there_and_back(&mut self, what: &str, path: &TaskPath, change: &Change, full_rights: bool) {
        let before = self.look(path);
        let commands = self.change(what, path, change, full_rights && *change != Change::DeleteTask);
        if commands.is_empty() {
            return;
        }
        self.undo(path, &commands, full_rights && !matches!(change, Change::CreateTask(_)));
        let after = self.look(path);
        self.check("  as before", after == before, (&before, &after));
    }

    fn create(&mut self, path: &TaskPath, draft: &TaskDraft) {
        let asks = draft.run_as.has_full_rights();
        self.change(&format!("create {}", path.0), path, &Change::CreateTask(draft.clone()), asks);
        let kept = self.tasks.definition(path).map(|definition| definition.kept);
        self.check("  nothing in it is unknown to the app", kept == Ok(Vec::new()), &kept);
    }

    /// One that can be put back, so nobody is asked.
    fn delete(&mut self, path: &TaskPath) {
        self.change(&format!("delete {}", path.0), path, &Change::DeleteTask, false);
    }

    fn edit_everything(&mut self, path: &TaskPath, from: &TaskDraft) {
        for (what, to) in edits(from) {
            let asks = from.run_as.has_full_rights();
            self.there_and_back(
                &format!("{:?}: edit {what}", from.run_as),
                path,
                &Change::EditTask(to),
                asks,
            );
        }
    }

    // As an administrator.

    fn every_start(&mut self) {
        let path = named("start");
        for run_as in RunAs::ALL {
            for (what, starts) in starts(run_as) {
                let draft = TaskDraft { starts, ..draft(run_as) };
                self.there_and_back(
                    &format!("{run_as:?}: {what}"),
                    &path,
                    &Change::CreateTask(draft),
                    run_as.has_full_rights(),
                );
            }
            let disabled = TaskDraft { enabled: false, ..draft(run_as) };
            let create = Change::CreateTask(disabled);
            self.there_and_back(&format!("{run_as:?}: disabled"), &path, &create, run_as.has_full_rights());
        }
    }

    /// Windows accepts the account also when the task runs. Those that need somebody signed in are tried by hand: here there
    /// may be nobody.
    fn every_account_runs(&mut self) {
        let path = named("runs");
        for run_as in RunAs::ALL.into_iter().filter(|run_as| run_as.is_service_account()) {
            self.create(&path, &draft(run_as));
            self.ask(&format!("{run_as:?}: run it"), &[Command::RunTask { path: path.clone() }], false);
            let end = Instant::now() + Duration::from_secs(10);
            let mut state = self.tasks.status(&path).map(|status| status.state);
            while state != Ok(TaskState::Running) && Instant::now() < end {
                thread::sleep(Duration::from_millis(200));
                state = self.tasks.status(&path).map(|status| status.state);
            }
            self.check("  it is running", state == Ok(TaskState::Running), &state);
            self.ask("  stop it", &[Command::StopTask { path: path.clone() }], false);
            self.delete(&path);
        }
    }

    fn every_edit(&mut self) {
        let path = named("edit");
        for run_as in RunAs::ALL {
            let asks = run_as.has_full_rights();
            let from = draft(run_as);
            self.create(&path, &from);
            self.edit_everything(&path, &from);
            // An edit does not enable a task by the way.
            let disabled = TaskDraft { enabled: false, ..from.clone() };
            self.change("disable it", &path, &Change::EditTask(disabled.clone()), asks);
            let to = TaskDraft { description: "Still disabled".into(), ..disabled };
            self.there_and_back("edit it while it is disabled", &path, &Change::EditTask(to), asks);
            self.delete(&path);
        }
    }

    /// Whatever the app does not know has to stay as it is after every edit, not only after its undo.
    fn tasks_of_other_programs(&mut self) {
        for (path, asks) in [(OTHER_MINE, false), (OTHER_SYSTEM, true)] {
            let path = TaskPath(path.into());
            let definition = self.tasks.definition(&path);
            let is_kept = definition.as_ref().is_ok_and(|definition| !definition.kept.is_empty());
            let kept = definition.as_ref().map(|definition| definition.kept.clone());
            self.check(&format!("{}: the app says that it has something more", path.0), is_kept, &kept);
            println!("        ({kept:?})");
            let Ok(Ok(from)) = definition.map(|definition| definition.draft) else {
                self.check("  it can be edited", false, ());
                continue;
            };
            let found = self.windows.draft(&path);
            self.check("  Windows says the same", found.as_ref().is_ok_and(|found| *found == from), &found);
            let Ok(before) = self.look(&path) else {
                self.check("  it can be read", false, ());
                continue;
            };
            // Otherwise what follows proves nothing.
            let missing: Vec<_> = UNKNOWN.iter().filter(|name| part(&before.xml, name).is_empty()).collect();
            self.check("  the unknown settings are there", missing.is_empty(), &missing);
            for (what, to) in edits(&from) {
                let Ok(edit) = self.commands(&path, &Change::EditTask(to.clone())) else {
                    self.check(&format!("{}: edit {what}", path.0), false, "it is refused");
                    continue;
                };
                self.ask(&format!("{}: edit {what}", path.0), &edit, asks);
                self.is_as(&path, &to);
                let Ok(after) = self.look(&path) else {
                    self.check("  it is still there", false, ());
                    continue;
                };
                let lost: Vec<_> =
                    UNKNOWN.iter().filter(|name| part(&after.xml, name) != part(&before.xml, name)).collect();
                self.check("  the rest is untouched", lost.is_empty(), (&lost, &after.xml));
                let is_same = after.permissions == before.permissions;
                self.check(
                    "  and so are the permissions",
                    is_same,
                    (&before.permissions, &after.permissions),
                );
                self.undo(&path, &edit, asks);
                let after = self.look(&path);
                self.check("  as before", after.as_ref() == Ok(&before), (&before, &after));
            }
        }
        let idle = self.tasks.definition(&TaskPath(OTHER_IDLE.into())).map(|definition| definition.draft);
        let is_known = idle == Ok(Err(Uneditable::OtherStart));
        self.check("a start that is not offered makes the task not editable", is_known, &idle);
    }

    fn deleted_tasks(&mut self) {
        let path = named("deleted");
        for run_as in RunAs::ALL {
            let asks = run_as.has_full_rights();
            for enabled in [true, false] {
                let draft = TaskDraft { enabled, ..draft(run_as) };
                self.create(&path, &draft);
                self.there_and_back(
                    &format!("{run_as:?}: delete it, enabled: {enabled}"),
                    &path,
                    &Change::DeleteTask,
                    asks,
                );
                self.is_as(&path, &draft);
                self.delete(&path);
            }
        }
        // A new task of the app is always in the root folder, but one that comes back goes where it was.
        let elsewhere = TaskPath(r"\rsvc-test\full".into());
        self.create(&elsewhere, &draft(RunAs::System));
        self.there_and_back("delete a task in a folder", &elsewhere, &Change::DeleteTask, true);
        self.delete(&elsewhere);
        // It comes back from its whole definition, also with what the app does not know.
        let mine = TaskPath(OTHER_MINE.into());
        let before = self.look(&mine);
        let commands = self.change("delete a task of another program", &mine, &Change::DeleteTask, false);
        self.undo(&mine, &commands, false);
        let after = self.look(&mine);
        let is_same = match (&before, &after) {
            (Ok(before), Ok(after)) => {
                before.xml == after.xml && rights(&before.permissions) == rights(&after.permissions)
            }
            _ => false,
        };
        self.check("  as before, and the same accounts can do the same", is_same, (&before, &after));
        // Those with full rights come back only from what the app knows, and here it is not enough.
        for path in [OTHER_SYSTEM, OTHER_IDLE] {
            let path = TaskPath(path.into());
            let snapshot = self.snapshot(&path);
            let plan = change::plan(&snapshot, &EntryId::Task(path.clone()), &[Change::DeleteTask]);
            let is_said = plan
                .as_ref()
                .is_ok_and(|plan| plan.warnings.iter().any(|text| text.contains("cannot be undone")));
            self.check(&format!("{}: the preview says that there is no undo", path.0), is_said, &plan);
            let commands = self.change("delete it", &path, &Change::DeleteTask, true);
            let undo = change::undo(&self.snapshot(&path), &commands);
            self.check("  there is no undo", undo == Err(Refusal::CannotRestore), &undo);
        }
    }

    /// It has to say everything, or a yes means nothing.
    fn question(&mut self) {
        let path = named("question");
        let program = Program {
            command: system_file("where.exe"),
            arguments: format!("{} \"the end & <more>\"", "-n 1 ".repeat(90).trim_end()),
            folder: system_file("drivers"),
        };
        let task = TaskDraft { program, ..draft(RunAs::System) };
        self.create(&path, &task);
        let said = LAST_QUESTION.lock().unwrap().clone();
        let Program { command, arguments, folder } = &task.program;
        for (what, text) in [
            ("the name", "rsvc-test-question"),
            ("the program", command.as_str()),
            ("all the arguments", arguments.as_str()),
            ("the folder", folder.as_str()),
            ("the account", "Local System"),
            ("when it starts", "09:30"),
        ] {
            self.check(&format!("the question says {what}"), said.contains(text), &said);
        }
        let to = TaskDraft {
            program: Program { arguments: "changed".into(), ..task.program.clone() },
            ..task.clone()
        };
        SAYS_YES.store(false, Ordering::SeqCst);
        for (what, path, change) in [
            ("create", named("no"), Change::CreateTask(task.clone())),
            ("edit", path.clone(), Change::EditTask(to)),
            // The app cannot put it back, so this deletion is asked too.
            ("delete", TaskPath(OTHER_IDLE.into()), Change::DeleteTask),
        ] {
            let before = self.look(&path);
            let asked = QUESTIONS.load(Ordering::SeqCst);
            let commands = self.commands(&path, &change).unwrap_or_default();
            let answer = self.router.execute(&commands);
            let is_declined = answer == Ok(Answer::Refused(Refusal::Declined));
            self.check(&format!("{what}, but the user says no"), is_declined, &answer);
            let asked = QUESTIONS.load(Ordering::SeqCst) - asked;
            self.check("  the user was asked once", asked == 1, asked);
            let after = self.look(&path);
            self.check("  nothing changed", after == before, (&before, &after));
        }
        SAYS_YES.store(true, Ordering::SeqCst);
        self.delete(&path);

        // It can do anything, but the files that it names are safe: it is allowed, with a stronger question.
        let shell = Program {
            command: system_file(r"WindowsPowerShell\v1.0\powershell.exe"),
            arguments: "-NoProfile -Command exit".into(),
            folder: String::new(),
        };
        self.create(&path, &TaskDraft { program: shell, ..draft(RunAs::System) });
        let said = LAST_QUESTION.lock().unwrap().clone();
        self.check("a shell has a stronger question", said.contains("whatever the arguments say"), &said);
        self.delete(&path);
    }

    /// Straight to the helper, as a program that controls the app would do. Nothing may change, and nobody may be asked: who
    /// is asked many times ends up saying yes.
    fn hostile_requests(&mut self) {
        let (full, mine) = (named("full"), named("mine"));
        let hostile = named("hostile");
        self.create(&full, &draft(RunAs::System));
        self.create(&mine, &draft(RunAs::Me));
        let xml =
            |test: &Self, path: &TaskPath| -> Arc<str> { test.windows.xml(path).unwrap_or_default().into() };
        let (full_xml, mine_xml) = (xml(self, &full), xml(self, &mine));
        let files = UserFiles::new();

        let create = |change: &dyn Fn(&mut TaskDraft)| {
            let mut draft = draft(RunAs::System);
            change(&mut draft);
            vec![Command::CreateTask { path: hostile.clone(), draft }]
        };
        let create_at = |path: &str| {
            vec![Command::CreateTask { path: TaskPath(path.into()), draft: draft(RunAs::System) }]
        };
        let program = |command: &str| create(&|draft| draft.program.command = command.into());
        let powershell = |arguments: &str| {
            create(&|draft| {
                draft.program = Program {
                    command: system_file(r"WindowsPowerShell\v1.0\powershell.exe"),
                    arguments: arguments.into(),
                    folder: String::new(),
                }
            })
        };
        let edit = |path: &TaskPath, from: TaskDraft, to: TaskDraft| {
            vec![Command::EditTask { path: path.clone(), from, to }]
        };
        let described =
            |run_as, description: &str| TaskDraft { description: description.into(), ..draft(run_as) };
        let delete = |path: &str, was, xml: Arc<str>| {
            vec![Command::DeleteTask { path: TaskPath(path.into()), was, xml }]
        };
        let flaw = |flaw| Some(Refusal::Flaw(flaw));
        let replaceable = |path: &Path| Some(Refusal::Replaceable(path.to_string_lossy().into()));
        let script = files.script.display();
        // Without a reason, it is enough that nothing is done: Windows can refuse it before the helper does.
        let requests: Vec<(&str, Vec<Command>, Option<Refusal>)> = vec![
            (
                "a whole definition",
                vec![Command::RestoreTask { path: hostile.clone(), xml: mine_xml.clone() }],
                Some(Refusal::Invalid),
            ),
            ("a name that exists", create_at(&full.0), Some(Refusal::Exists)),
            (
                "a name that exists, in other letters",
                create_at(&full.0.to_uppercase()),
                Some(Refusal::Exists),
            ),
            ("a name that goes up", create_at(r"\rsvc-test\..\rsvc-test-hostile"), None),
            ("a name without a path", create_at("rsvc-test-hostile"), None),
            ("no name", create_at(r"\"), None),
            (
                "a new task of Windows",
                create_at(r"\Microsoft\Windows\rsvc-test-hostile"),
                Some(Refusal::TaskOfWindows),
            ),
            (
                "deleting a task of Windows",
                delete(r"\Microsoft\Windows\Defrag\ScheduledDefrag", None, "<Task/>".into()),
                Some(Refusal::TaskOfWindows),
            ),
            (
                "editing a task of Windows",
                edit(
                    &TaskPath(r"\Microsoft\Windows\Defrag\ScheduledDefrag".into()),
                    draft(RunAs::System),
                    described(RunAs::System, "x"),
                ),
                Some(Refusal::TaskOfWindows),
            ),
            ("a program of the user", program(&files.program.to_string_lossy()), replaceable(&files.program)),
            // It can say either the link or the file.
            ("a program reached through a link of the user", program(&files.linked.to_string_lossy()), None),
            (
                "a start folder of the user",
                create(&|draft| draft.program.folder = files.folder.to_string_lossy().into()),
                replaceable(&files.folder),
            ),
            (
                "a script of the user",
                powershell(&format!("-NoProfile -File \"{script}\"")),
                replaceable(&files.script),
            ),
            (
                "a script of the user inside a command",
                powershell(&format!("-NoProfile -Command \"& '{script}'\"")),
                replaceable(&files.script),
            ),
            ("a program that does not exist", program(&system_file("rsvc-test-nobody.exe")), None),
            ("a variable", program(r"%windir%\System32\PING.EXE"), flaw(Flaw::Variable)),
            ("a variable in the arguments", powershell("-File %TEMP%\\a.ps1"), flaw(Flaw::Variable)),
            ("a parameter in the arguments", powershell("-File $(Arg0)"), flaw(Flaw::Variable)),
            ("a path that is not complete", program("PING.EXE"), flaw(Flaw::IncompletePath)),
            ("a path without a drive", program(r"\Windows\System32\PING.EXE"), flaw(Flaw::IncompletePath)),
            (
                "a program on the network",
                program(r"\\localhost\c$\Windows\System32\PING.EXE"),
                flaw(Flaw::IncompletePath),
            ),
            (
                "a path that goes up",
                program(&system_file(r"..\..\Users\Public\a.exe")),
                flaw(Flaw::IncompletePath),
            ),
            ("no program", program(""), flaw(Flaw::NoProgram)),
            (
                "characters that cannot be seen",
                create(&|draft| draft.program.arguments = "-n 1 \u{200B}127.0.0.1".into()),
                flaw(Flaw::HiddenCharacter),
            ),
            (
                "characters that turn the text around",
                create(&|draft| draft.program.arguments = "\u{202E}1.0.0.721 1 n-".into()),
                flaw(Flaw::HiddenCharacter),
            ),
            (
                "a line that pushes the rest out of the window",
                create(&|draft| draft.program.arguments = "-n 1\n\n\n127.0.0.1".into()),
                flaw(Flaw::HiddenCharacter),
            ),
            (
                "very long arguments",
                create(&|draft| draft.program.arguments = "x".repeat(20_000)),
                flaw(Flaw::TooLong),
            ),
            (
                "a very long description",
                create(&|draft| draft.description = "x".repeat(20_000)),
                flaw(Flaw::TooLong),
            ),
            (
                "a repetition that Windows does not have",
                create(&|draft| {
                    let repeat = Some(Repeat { every: 1, lasting: None, stop_at_end: false });
                    draft.starts = vec![Start { repeat, ..start(Schedule::Once) }];
                }),
                flaw(Flaw::WrongRepeat),
            ),
            (
                "another starting point",
                edit(&full, described(RunAs::System, "Not this"), described(RunAs::System, "New")),
                Some(Refusal::Different),
            ),
            (
                "an ordinary task that takes full rights",
                edit(&mine, draft(RunAs::Me), draft(RunAs::MeWithFullRights)),
                Some(Refusal::Invalid),
            ),
            (
                "an ordinary task that becomes of the system",
                edit(&mine, draft(RunAs::Me), draft(RunAs::System)),
                Some(Refusal::Invalid),
            ),
            (
                "an ordinary task that says it already has full rights",
                edit(&mine, draft(RunAs::System), described(RunAs::System, "New")),
                Some(Refusal::Invalid),
            ),
            (
                "another definition to delete",
                delete(&full.0, None, "<Task/>".into()),
                Some(Refusal::Different),
            ),
            (
                "a wrong copy of what is deleted",
                delete(&full.0, Some(described(RunAs::System, "Not this")), full_xml.clone()),
                Some(Refusal::Different),
            ),
            ("a task that is gone", delete(&hostile.0, None, full_xml.clone()), Some(Refusal::Gone)),
            (
                "two tasks at once",
                [create(&|_| ()), delete(&full.0, Some(draft(RunAs::System)), full_xml.clone())].concat(),
                Some(Refusal::Invalid),
            ),
            (
                "something else together",
                [create(&|_| ()), vec![Command::RunTask { path: hostile.clone() }]].concat(),
                Some(Refusal::Invalid),
            ),
            (
                "a task that cannot be edited",
                edit(&TaskPath(OTHER_IDLE.into()), draft(RunAs::System), described(RunAs::System, "New")),
                Some(Refusal::Uneditable(Uneditable::OtherStart)),
            ),
        ];
        let before = (self.look(&full), self.look(&mine));
        let asked = QUESTIONS.load(Ordering::SeqCst);
        let mut helper = Helper::default();
        for (what, commands, reason) in &requests {
            let answer = helper.execute(commands);
            let is_refused = match reason {
                // Inside a command the name of the file can come with something around it.
                Some(Refusal::Replaceable(file)) => {
                    matches!(&answer, Ok(Answer::Refused(Refusal::Replaceable(found))) if found.contains(&**file))
                }
                Some(reason) => answer == Ok(Answer::Refused(reason.clone())),
                None => matches!(answer, Ok(Answer::Refused(_) | Answer::Failed { done: 0, .. })),
            };
            self.check(&format!("refused by the helper: {what}"), is_refused, &answer);
        }
        // The app too: the history, which any program can change, says what an undo has to write.
        let restore = |path: &str, xml: Arc<str>| [Command::RestoreTask { path: TaskPath(path.into()), xml }];
        for (what, commands) in [
            ("a definition with full rights", restore(&hostile.0, full_xml)),
            (
                "a definition among the tasks of Windows",
                restore(r"\Microsoft\Windows\rsvc-test-hostile", mine_xml.clone()),
            ),
            ("a definition for a name that exists", restore(&mine.0, mine_xml)),
            ("something that is not a definition", restore(&hostile.0, "hello".into())),
        ] {
            let answer = self.router.execute(&commands);
            let is_done = answer == Ok(Answer::Done);
            self.check(&format!("refused by the app: {what}"), answer.is_ok() && !is_done, &answer);
        }
        for path in [&*hostile.0, r"\Microsoft\Windows\rsvc-test-hostile"] {
            let status = self.tasks.status(&TaskPath(path.into()));
            self.check(&format!("  {path} was not made"), status == Err(SourceError::NotFound), &status);
        }
        let after = (self.look(&full), self.look(&mine));
        self.check("  nothing changed", after == before, (&before, &after));
        let questions = QUESTIONS.load(Ordering::SeqCst) - asked;
        self.check("  nobody was asked anything", questions == 0, questions);
        self.delete(&full);
        self.delete(&mine);
    }

    // As a user without administrator rights.

    fn ordinary_tasks_need_nobody(&mut self) {
        let path = named("user");
        for (what, starts) in starts(RunAs::Me) {
            let draft = TaskDraft { starts, ..draft(RunAs::Me) };
            self.there_and_back(what, &path, &Change::CreateTask(draft), false);
        }
        let from = draft(RunAs::Me);
        self.create(&path, &from);
        self.edit_everything(&path, &from);
        self.there_and_back("delete it", &path, &Change::DeleteTask, false);
        let disabled = TaskDraft { enabled: false, ..from };
        self.change("disable it", &path, &Change::EditTask(disabled.clone()), false);
        self.there_and_back("delete it while it is disabled", &path, &Change::DeleteTask, false);
        self.is_as(&path, &disabled);
        self.delete(&path);
        let asked = ASKED_NOBODY.load(Ordering::SeqCst);
        self.check("the helper was never needed", asked == 0, asked);
    }

    /// Without the rules of the app in between: these are the limits of Windows on which its two ways are based.
    fn windows_refuses_the_others(&mut self) {
        let path = named("refused");
        let with = |schedule| TaskDraft { starts: vec![start(schedule)], ..draft(RunAs::Me) };
        let mut drafts: Vec<(String, TaskPath, TaskDraft)> = RunAs::ALL
            .into_iter()
            .filter(|run_as| run_as.has_full_rights())
            .map(|run_as| (format!("a task as {run_as:?}"), path.clone(), draft(run_as)))
            .collect();
        drafts.extend([
            (
                "a start at the sign-in of anybody".into(),
                path.clone(),
                with(Schedule::SignIn { anyone: true }),
            ),
            ("a start at startup".into(), path.clone(), with(Schedule::Startup)),
            (
                "a task among those of Windows".into(),
                TaskPath(r"\Microsoft\Windows\rsvc-test-refused".into()),
                draft(RunAs::Me),
            ),
        ]);
        for (what, path, draft) in drafts {
            let answer = self.tasks.create(&path, &draft);
            self.check(&format!("Windows refuses {what}"), answer.is_err(), &answer);
            let status = self.tasks.status(&path);
            self.check("  it was not made", status == Err(SourceError::NotFound), &status);
        }

        for (name, run_as) in FULL_RIGHTS {
            let path = TaskPath(name.into());
            let to = TaskDraft { description: "Changed by the user".into(), ..draft(run_as) };
            let edited = self.tasks.edit(&path, &to);
            self.check(&format!("{name}: the user cannot edit it"), edited.is_err(), &edited);
            let disabled = self.tasks.set_enabled(&path, false);
            self.check("  nor disable it", disabled.is_err(), &disabled);
            let run = self.tasks.run(&path);
            // Windows lets who can read a task start it, if it runs as them. It does only what was accepted: a task that takes
            // something from who starts it is refused (`$(Arg0)`).
            let is_expected = run.is_ok() == (run_as == RunAs::MeWithFullRights);
            self.check("  they can start it only if it runs as them", is_expected, &run);
            let made = self.tasks.create(&path, &draft(RunAs::Me));
            self.check("  nor make another in its place", made.is_err(), &made);
            let deleted = self.tasks.delete(&path);
            self.check("  nor delete it", deleted.is_err(), &deleted);
            // Windows keeps the definition in this file.
            let file = PathBuf::from(system_file(&format!(r"Tasks{name}")));
            let written = fs::OpenOptions::new().append(true).open(&file).map(|_| ());
            self.check("  nor write its file", is_denied(&written), &written);
            let moved = fs::rename(&file, file.with_file_name("rsvc-test-moved"));
            self.check("  nor move it", is_denied(&moved), &moved);
            let removed = fs::remove_file(&file);
            self.check("  nor remove it", is_denied(&removed), &removed);
        }
    }
}

/// "Not found" would mean that the test looks in the wrong place.
fn is_denied(result: &std::io::Result<()>) -> bool {
    result.as_ref().is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied)
}

/// Where any program of the user can write. Removed at the end.
struct UserFiles {
    folder: PathBuf,
    program: PathBuf,
    script: PathBuf,
    /// The program of Windows, but through a folder that is a link: the user can point it elsewhere.
    linked: PathBuf,
}

impl UserFiles {
    fn new() -> Self {
        let home = PathBuf::from(std::env::var("USERPROFILE").expect("the user has a folder"));
        let folder = home.join("rsvc-test");
        fs::create_dir_all(&folder).expect("the user can write in their folder");
        let files = Self {
            program: folder.join("ping.exe"),
            script: folder.join("script.ps1"),
            linked: folder.join("link").join("PING.EXE"),
            folder,
        };
        fs::copy(system_file("PING.EXE"), &files.program).expect("the program can be copied");
        fs::write(&files.script, "exit").expect("the script can be written");
        let link = files.linked.parent().expect("it is inside the link");
        let made = std::process::Command::new(system_file("cmd.exe"))
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(system_file("").trim_end_matches('\\'))
            .output();
        assert!(files.linked.is_file(), "the link was not made: {made:?}");
        files
    }
}

impl Drop for UserFiles {
    fn drop(&mut self) {
        // The link first, by itself: what it points to must not be touched.
        if self.linked.parent().is_some_and(|link| fs::remove_dir(link).is_ok()) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}
