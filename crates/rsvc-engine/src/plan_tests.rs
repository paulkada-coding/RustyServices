//! The plan alone, without threads: everything happens in the order that the test says.

use super::*;
use rsvc_core::{
    model::{Access, Helper, LastResult},
    task_draft::{Program, RunAs, TaskDraft, TaskOptions},
    time::LocalTime,
};
use std::time::Duration;

/// The process of the app, and that of the program with administrator rights.
const OWN: u32 = 70;
const HELPER: u32 = 71;

fn path(text: &str) -> TaskPath {
    TaskPath(text.into())
}

fn draft(description: &str) -> TaskDraft {
    TaskDraft {
        description: description.into(),
        enabled: true,
        run_as: RunAs::Me,
        starts: Vec::new(),
        program: Program { command: r"C:\Tools\tool.exe".into(), ..Default::default() },
        options: TaskOptions::default(),
    }
}

fn status(state: TaskState) -> TaskStatus {
    TaskStatus { state, last_run: None, last_result: LastResult::Success, next_run: None }
}

/// Every task does the same thing.
fn definition(description: &str) -> TaskDefinition {
    TaskDefinition {
        description: description.into(),
        author: String::new(),
        hidden: false,
        account: String::new(),
        elevated: false,
        triggers: Vec::new(),
        actions: vec![Action::Program { command: r"C:\Tools\tool.exe".into(), arguments: String::new() }],
        draft: Ok(draft(description)),
        kept: Vec::new(),
        is_ordinary: true,
        xml: "<Task/>".into(),
    }
}

fn record(command: Command, outcome: Outcome) -> Record {
    let time = LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 };
    Record { id: 1, time, name: "T".into(), commands: vec![command], outcome, undoes: None }
}

fn create(name: &str) -> Command {
    Command::CreateTask { path: path(name), draft: draft("") }
}

fn edit(name: &str) -> Command {
    Command::EditTask { path: path(name), from: draft(""), to: draft("new") }
}

fn delete(name: &str) -> Command {
    Command::DeleteTask { path: path(name), was: None, xml: "<Task/>".into() }
}

struct Test {
    plan: Plan,
    now: Instant,
}

impl Test {
    /// With a walk that has just begun, and its worker.
    fn walking() -> (Self, usize) {
        let now = Instant::now();
        let mut plan = Plan::new(Timing::default(), 2, OWN, now);
        let Some((walker, TaskJob::Walk)) = plan.next_task_job(now) else { panic!("the names come first") };
        (Self { plan, now }, walker)
    }

    /// After everything was read.
    fn loaded(names: &[&str]) -> Self {
        let (mut test, walker) = Self::walking();
        names.iter().for_each(|name| test.plan.task_found(path(name)));
        test.walked(walker);
        test.read(names);
        while test.next_origin().is_some() {}
        test
    }

    fn walked(&mut self, walker: usize) {
        self.plan.task_reply(walker, TaskReply::Walk(Ok(Vec::new())), self.now);
    }

    fn changed(&mut self, command: Command, outcome: Outcome) {
        self.plan.change_reply(ChangeReply::Ended(record(command, outcome)), self.now);
    }

    /// Answers everything that is asked about single tasks, of which only `there` exist, and says what it was.
    fn read(&mut self, there: &[&str]) -> Vec<String> {
        let mut asked = Vec::new();
        while let Some((worker, job)) = self.plan.next_task_job(self.now) {
            let exists = |path: &TaskPath| match there.iter().any(|name| **name == *path.0) {
                true => Ok(()),
                false => Err(SourceError::NotFound),
            };
            let reply = match job {
                TaskJob::Status(path) => {
                    asked.push(format!("status {path}"));
                    let result = exists(&path).map(|()| status(TaskState::Ready));
                    TaskReply::Status(path, result)
                }
                TaskJob::Definition(path) => {
                    asked.push(format!("definition {path}"));
                    let result = exists(&path).map(|()| Box::new(definition("")));
                    TaskReply::Definition(path, result)
                }
                TaskJob::Walk | TaskJob::Running => panic!("only single tasks: {asked:?}"),
            };
            self.plan.task_reply(worker, reply, self.now);
        }
        asked
    }

    /// The task whose origin was asked, after answering.
    fn next_origin(&mut self) -> Option<TaskPath> {
        let OriginJob::Task(path, _) = self.plan.next_origin_job(self.now)? else { panic!("no services") };
        self.plan.origin_reply(OriginReply(EntryId::Task(path.clone()), Err(SourceError::Denied)));
        Some(path)
    }

    fn names(&self) -> Vec<&str> {
        self.plan.tasks.keys().map(|path| &*path.0).collect()
    }
}

#[test]
fn a_walk_in_progress_neither_loses_a_new_task_nor_brings_back_a_deleted_one() {
    let (mut test, walker) = Test::walking();
    test.plan.task_found(path(r"\Kept"));
    test.plan.task_found(path(r"\Old"));
    test.changed(delete(r"\Old"), Outcome::Done);
    test.changed(create(r"\New"), Outcome::Done);
    assert_eq!(test.names(), [r"\Kept", r"\New"]);
    let asked = test.read(&[r"\Kept", r"\New"]);
    assert_eq!(asked[..2], [r"status \New", r"definition \New"], "before the others");
    // The walk had already listed that folder.
    test.plan.task_found(path(r"\Old"));
    test.walked(walker);
    assert_eq!(test.names(), [r"\Kept", r"\New"]);
    assert!(test.read(&[]).is_empty());

    // Somebody else makes it again: the next walk sees it.
    test.plan.request(Request::Refresh, test.now);
    let Some((walker, TaskJob::Walk)) = test.plan.next_task_job(test.now) else { panic!() };
    [r"\Kept", r"\New", r"\Old"].iter().for_each(|name| test.plan.task_found(path(name)));
    test.walked(walker);
    assert_eq!(test.names(), [r"\Kept", r"\New", r"\Old"]);
}

#[test]
fn a_task_deleted_and_put_back_during_a_walk() {
    let (mut test, walker) = Test::walking();
    test.plan.task_found(path(r"\T"));
    test.changed(delete(r"\T"), Outcome::Done);
    test.changed(Command::RestoreTask { path: path(r"\T"), xml: "<Task/>".into() }, Outcome::Done);
    test.plan.task_found(path(r"\T"));
    test.walked(walker);
    assert_eq!(test.names(), [r"\T"]);
    test.read(&[r"\T"]);
    assert_eq!(test.names(), [r"\T"]);
}

#[test]
fn answers_asked_before_a_change_do_not_count() {
    let mut test = Test::loaded(&[r"\T"]);
    test.plan.request(Request::Select(Some(EntryId::Task(path(r"\T")))), test.now);
    let Some((first, TaskJob::Status(_))) = test.plan.next_task_job(test.now) else { panic!() };
    let Some((second, TaskJob::Definition(_))) = test.plan.next_task_job(test.now) else { panic!() };
    test.changed(edit(r"\T"), Outcome::Done);
    test.plan.task_reply(first, TaskReply::Status(path(r"\T"), Err(SourceError::NotFound)), test.now);
    test.plan.task_reply(
        second,
        TaskReply::Definition(path(r"\T"), Ok(Box::new(definition("late")))),
        test.now,
    );
    assert_eq!(test.names(), [r"\T"]);
    let description = |test: &Test| {
        test.plan.tasks[&path(r"\T")].entry.definition.ready().map(|found| found.description.clone())
    };
    assert_eq!(description(&test).as_deref(), Some(""));
    assert_eq!(test.read(&[r"\T"]), [r"status \T", r"definition \T"]);
}

#[test]
fn after_an_edit_the_origin_is_checked_again_too() {
    let mut test = Test::loaded(&[r"\Other", r"\T"]);
    // To compare: the same reads without an edit.
    test.plan.request(Request::Select(Some(EntryId::Task(path(r"\T")))), test.now);
    assert_eq!(test.read(&[r"\Other", r"\T"]).len(), 2);
    assert_eq!(test.next_origin(), None);

    test.changed(edit(r"\T"), Outcome::Done);
    assert_eq!(test.read(&[r"\Other", r"\T"]), [r"status \T", r"definition \T"]);
    assert_eq!(test.next_origin(), Some(path(r"\T")));
    assert_eq!(test.next_origin(), None);
}

#[test]
fn a_change_that_was_not_made_for_certain() {
    let mut test = Test::loaded(&[r"\T"]);
    test.changed(create(r"\New"), Outcome::NotDone);
    assert_eq!(test.names(), [r"\T"], "the user said no");
    test.changed(create(r"\New"), Outcome::Interrupted);
    test.read(&[r"\T"]);
    assert_eq!(test.names(), [r"\T"], "it was not there");
    test.changed(create(r"\New"), Outcome::Interrupted);
    test.read(&[r"\New", r"\T"]);
    assert_eq!(test.names(), [r"\New", r"\T"], "it was there");
    test.changed(delete(r"\T"), Outcome::Interrupted);
    assert_eq!(test.names(), [r"\New", r"\T"], "nobody knows yet");
    test.read(&[r"\New"]);
    assert_eq!(test.names(), [r"\New"]);
}

#[test]
fn tasks_that_are_running() {
    let mut test = Test::loaded(&[r"\A", r"\B"]);
    for name in [r"\A", r"\B"] {
        test.plan.request(Request::Select(Some(EntryId::Task(path(name)))), test.now);
        let Some((worker, TaskJob::Status(_))) = test.plan.next_task_job(test.now) else { panic!() };
        let running = TaskReply::Status(path(name), Ok(status(TaskState::Running)));
        test.plan.task_reply(worker, running, test.now);
        test.read(&[r"\A", r"\B"]);
    }
    // The run in progress goes on, and Windows still lists it.
    test.changed(delete(r"\A"), Outcome::Done);
    test.now += Duration::from_secs(11);
    let Some((worker, TaskJob::Running)) = test.plan.next_task_job(test.now) else { panic!() };
    test.changed(edit(r"\B"), Outcome::Done);
    let running = vec![path(r"\A"), path(r"\B")];
    test.plan.task_reply(worker, TaskReply::Running(Ok(running)), test.now);
    assert_eq!(test.names(), [r"\B"]);
    assert_eq!(test.read(&[r"\B"]), [r"status \B", r"definition \B"]);
    assert_eq!(test.names(), [r"\B"]);
}

#[test]
fn after_a_crash_the_definitions_decide() {
    for (command, description, expected) in [
        (edit(r"\T"), "new", Outcome::Done),
        (edit(r"\T"), "", Outcome::NotDone),
        (create(r"\Gone"), "", Outcome::NotDone),
        (delete(r"\Gone"), "", Outcome::Done),
    ] {
        let (mut test, walker) = Test::walking();
        let Some(ChangeJob::Read) = test.plan.next_change_job() else { panic!("the history comes first") };
        let history = History { records: vec![record(command.clone(), Outcome::Pending)], unreadable: 0 };
        test.plan.change_reply(ChangeReply::History(Ok(history)), test.now);
        test.plan.task_found(path(r"\T"));
        test.walked(walker);
        let Some((worker, TaskJob::Status(_))) = test.plan.next_task_job(test.now) else { panic!() };
        let ready = TaskReply::Status(path(r"\T"), Ok(status(TaskState::Ready)));
        test.plan.task_reply(worker, ready, test.now);
        test.plan.snapshot(test.now).expect("there is something new");
        if command.entry() == EntryId::Task(path(r"\T")) {
            assert!(test.plan.next_change_job().is_none(), "its definition is still being read");
        }
        let Some((worker, TaskJob::Definition(_))) = test.plan.next_task_job(test.now) else { panic!() };
        let read = TaskReply::Definition(path(r"\T"), Ok(Box::new(definition(description))));
        test.plan.task_reply(worker, read, test.now);
        test.plan.snapshot(test.now + Duration::from_secs(1)).expect("the definition is new");
        let Some(ChangeJob::Save(saved)) = test.plan.next_change_job() else { panic!("{command:?}") };
        assert_eq!(saved.outcome, expected, "{command:?}");
    }
}

impl Test {
    fn own(&self) -> &Own {
        &self.plan.own
    }

    fn helper_started(&mut self, process: u32, until_locked: bool) {
        self.plan.helper_event(HelperEvent::Started(Helper { process, until_locked }));
    }

    /// The next thing that the worker of the changes is told.
    fn next_change_job(&mut self) -> Option<&'static str> {
        self.plan.next_change_job().map(|job| match job {
            ChangeJob::Read => "read",
            ChangeJob::Make(_) => "make",
            ChangeJob::Save(_) => "save",
            ChangeJob::Unlock => "unlock",
            ChangeJob::Lock => "lock",
            ChangeJob::ReadLog(..) => "read log",
        })
    }

    fn processes(&mut self, processes: Read<Processes>) {
        self.plan.service_reply(ServiceReply::List(Ok(Vec::new()), processes), self.now);
    }
}

fn change() -> Request {
    Request::Change(ChangeRequest { name: "T".into(), commands: vec![edit(r"\T")], undoes: None })
}

#[test]
fn the_rights_that_are_shown_are_not_those_that_were_asked() {
    let mut test = Test::loaded(&[]);
    assert_eq!(test.next_change_job(), Some("read"));
    test.plan.request(Request::Lock, test.now);
    assert_eq!(test.next_change_job(), None, "there is nothing to lock");

    test.plan.request(Request::Unlock, test.now);
    test.plan.request(Request::Unlock, test.now);
    assert_eq!((test.next_change_job(), test.next_change_job()), (Some("unlock"), None), "only once");
    assert_eq!(test.own().access(), Access::Unlocking);
    test.helper_started(HELPER, true);
    test.plan.change_reply(ChangeReply::Unlocked(Ok(())), test.now);
    assert_eq!(test.own().access(), Access::Administrator { until_locked: true });
    test.plan.request(Request::Unlock, test.now);
    assert_eq!(test.next_change_job(), None);

    // During a change: it still has the rights, until the end.
    test.plan.request(change(), test.now);
    test.plan.request(Request::Lock, test.now);
    test.plan.request(Request::Lock, test.now);
    let jobs = [test.next_change_job(), test.next_change_job(), test.next_change_job()];
    assert_eq!(jobs, [Some("make"), Some("lock"), None]);
    assert_eq!(test.own().access(), Access::Locking);
    test.changed(edit(r"\T"), Outcome::Done);
    assert_eq!(test.own().access(), Access::Locking);
    test.plan.helper_event(HelperEvent::Ended(HELPER));
    test.plan.change_reply(ChangeReply::Locked(true), test.now);
    assert_eq!((test.own().access(), &test.own().problem), (Access::Standard, &None));
}

#[test]
fn an_unlock_that_was_not_given() {
    let problem = Problem { code: 2, message: "Invented.".into() };
    for (answer, expected) in [
        (ChangeError::Declined, None),
        (ChangeError::NotSent(problem.clone()), Some(SwitchProblem::NotUnlocked(problem))),
    ] {
        let mut test = Test::loaded(&[]);
        test.plan.request(Request::Unlock, test.now);
        test.plan.change_reply(ChangeReply::Unlocked(Err(answer)), test.now);
        assert_eq!((test.own().access(), &test.own().problem), (Access::Standard, &expected));
        test.plan.request(Request::Refresh, test.now);
        assert_eq!(test.own().problem, None, "the user has read it");
        test.plan.request(Request::Unlock, test.now);
        assert_eq!(test.own().access(), Access::Unlocking, "it can be asked again");
    }
}

#[test]
fn while_a_change_is_made_the_prompt_can_be_already_open() {
    let mut test = Test::loaded(&[]);
    test.next_change_job();
    test.plan.request(change(), test.now);
    test.plan.request(Request::Unlock, test.now);
    assert_eq!((test.next_change_job(), test.next_change_job()), (Some("make"), None));
    // That change started it: the rights are there, for a while.
    test.helper_started(HELPER, false);
    assert_eq!(test.own().access(), Access::Administrator { until_locked: false });
    test.changed(edit(r"\T"), Outcome::Done);
    test.plan.helper_event(HelperEvent::Ended(HELPER));
    assert_eq!((test.own().access(), &test.own().problem), (Access::Standard, &None), "as expected");
}

#[test]
fn a_helper_that_ends_by_itself() {
    let mut test = Test::loaded(&[]);
    test.helper_started(HELPER, true);
    test.plan.helper_event(HelperEvent::Ended(HELPER));
    let ended = Some(SwitchProblem::Ended);
    assert_eq!((test.own().access(), &test.own().problem), (Access::Standard, &ended), "the user is told");

    // The next change started another one, and only then the end of the first is known again.
    test.helper_started(HELPER + 1, false);
    test.plan.helper_event(HelperEvent::Ended(HELPER));
    let own = test.own();
    assert_eq!((own.access(), &own.problem), (Access::Administrator { until_locked: false }, &None));
}

#[test]
fn a_helper_that_does_not_end_still_has_the_rights() {
    let mut test = Test::loaded(&[]);
    test.helper_started(HELPER, true);
    test.plan.request(Request::Lock, test.now);
    test.plan.change_reply(ChangeReply::Locked(false), test.now);
    let unlocked = Access::Administrator { until_locked: true };
    assert_eq!((test.own().access(), &test.own().problem), (unlocked, &Some(SwitchProblem::NotLocked)));
    test.plan.request(Request::Refresh, test.now);
    assert_eq!(test.own().problem, Some(SwitchProblem::NotLocked), "it is still so");
    test.plan.helper_event(HelperEvent::Ended(HELPER));
    assert_eq!((test.own().access(), &test.own().problem), (Access::Standard, &None), "in the end it did");
}

#[test]
fn what_the_two_programs_use_is_never_mixed_nor_invented() {
    let usage = |memory: u64, cpu| Usage { memory: memory << 20, cpu };
    let mut test = Test::loaded(&[]);
    let (app, helper) = (usage(48, Some(0.2)), usage(3, None));
    test.processes(Ok([(OWN, app), (4, usage(100, None))].into()));
    assert_eq!((&test.own().usage, &test.own().helper_usage), (&Loadable::Ready(app), &Loadable::Pending));
    let shown = test.plan.snapshot(test.now).unwrap();
    assert_eq!(shown.own.usage, Loadable::Ready(app));
    assert!(shown.processes.ready().unwrap().is_empty(), "neither is a service");

    test.helper_started(HELPER, true);
    test.processes(Ok([(OWN, app)].into()));
    assert_eq!(test.own().helper_usage, Loadable::Pending, "it had just started");
    test.processes(Ok([(OWN, app), (HELPER, helper)].into()));
    assert_eq!(
        (&test.own().usage, &test.own().helper_usage),
        (&Loadable::Ready(app), &Loadable::Ready(helper))
    );

    test.processes(Err(SourceError::Denied));
    assert_eq!((&test.own().usage, &test.own().helper_usage), (&Loadable::Denied, &Loadable::Denied));
    test.processes(Ok(Processes::default()));
    assert!(matches!(test.own().usage, Loadable::Failed(_)), "missing is not zero");
}

#[test]
fn a_difference_that_cannot_be_seen_does_not_draw_the_window_again() {
    let mut test = Test::loaded(&[]);
    let show = |test: &mut Test, memory| {
        test.processes(Ok([(OWN, Usage { memory, cpu: Some(0.2) })].into()));
        test.now += Duration::from_secs(2);
        test.plan.snapshot(test.now).is_some()
    };
    assert!(show(&mut test, 48 << 20));
    assert!(!show(&mut test, (48 << 20) + 1));
    assert!(show(&mut test, 60 << 20));
}
