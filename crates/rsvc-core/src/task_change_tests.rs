//! Nothing here touches the real PC: the tasks are invented.

use super::*;
use crate::{
    change::Change,
    model::{Action, TaskStatus, Trigger, TriggerKind},
    source::{TaskSource, UnreadableFolder},
    task_draft::{Flaw, Program, Schedule, Start, Uneditable},
    task_event::{EventKind, EventStart, EventValue},
    task_plan::tests::{definition, draft, path, pc as snapshot_of},
};
use std::collections::HashMap;

type Surprise = Box<dyn FnOnce(&mut Pc)>;

#[derive(Default)]
struct Pc {
    tasks: HashMap<TaskPath, TaskDefinition>,
    /// The calls that give an error.
    fails: HashMap<&'static str, SourceError>,
    replaceable: Option<&'static str>,
    runs_commands: bool,
    declines: bool,
    /// Who can write in the logs, whichever they are.
    writers: Option<LogWriters>,
    /// The questions about events that were looked at.
    asked: Vec<EventQuestion>,
    /// What happens while the question is open.
    meanwhile: Option<Surprise>,
    /// Windows writes something else.
    spoils: bool,
    ignores_deletions: bool,
    /// After a deletion nothing can be read any more.
    hides_deletions: bool,
    questions: Vec<String>,
    /// The programs whose files were looked at.
    examined: Vec<String>,
    done: Vec<String>,
}

impl Pc {
    /// With one task, `\Copy`.
    fn with(definition: TaskDefinition) -> Self {
        Self { tasks: HashMap::from([(path(r"\Copy"), definition)]), ..Default::default() }
    }

    fn act(&mut self, what: &'static str, path: &TaskPath) -> Result<(), SourceError> {
        if let Some(error) = self.fails.get(what) {
            return Err(error.clone());
        }
        self.done.push(format!("{what} {path}"));
        Ok(())
    }

    fn written(&self, draft: &TaskDraft) -> TaskDefinition {
        let description = if self.spoils { "Spoiled".into() } else { draft.description.clone() };
        definition(TaskDraft { description, ..draft.clone() })
    }

    /// The commands that the preview of the app would show.
    fn plan(&self, name: &str, change: Change) -> Vec<Command> {
        let tasks = self.tasks.iter().map(|(path, definition)| (&*path.0, definition.clone())).collect();
        change::plan(&snapshot_of(tasks), &EntryId::Task(path(name)), &[change]).unwrap().commands
    }

    /// It has to be refused before the question, and before any change.
    fn refused(&mut self, side: Side, commands: &[Command]) -> Refusal {
        let Ok(Err(refusal)) = check(self, side, commands) else { panic!("accepted: {commands:?}") };
        assert_eq!(make(self, side, commands), Answer::Refused(refusal.clone()));
        assert!(self.done.is_empty() && self.questions.is_empty(), "{commands:?}");
        refusal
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
        panic!("not needed")
    }

    fn definition(&mut self, path: &TaskPath) -> Result<TaskDefinition, SourceError> {
        match self.fails.get("read") {
            Some(error) => Err(error.clone()),
            None => self.tasks.get(path).cloned().ok_or(SourceError::NotFound),
        }
    }
}

impl TaskControl for Pc {
    fn set_enabled(&mut self, _: &TaskPath, _: bool) -> Result<(), SourceError> {
        panic!("not from here")
    }

    fn run(&mut self, _: &TaskPath) -> Result<(), SourceError> {
        panic!("not from here")
    }

    fn stop(&mut self, _: &TaskPath) -> Result<(), SourceError> {
        panic!("not from here")
    }

    fn create(&mut self, path: &TaskPath, draft: &TaskDraft) -> Result<(), SourceError> {
        self.act("create", path)?;
        let written = self.written(draft);
        assert_eq!(self.tasks.insert(path.clone(), written), None);
        Ok(())
    }

    fn edit(&mut self, path: &TaskPath, to: &TaskDraft) -> Result<(), SourceError> {
        self.act("edit", path)?;
        let written = self.written(to);
        assert!(self.tasks.insert(path.clone(), written).is_some());
        Ok(())
    }

    fn delete(&mut self, path: &TaskPath) -> Result<(), SourceError> {
        self.act("delete", path)?;
        if !self.ignores_deletions {
            self.tasks.remove(path);
        }
        if self.hides_deletions {
            self.fails.insert("read", SourceError::Denied);
        }
        Ok(())
    }

    fn restore(&mut self, path: &TaskPath, xml: &str) -> Result<(), SourceError> {
        self.act("restore", path)?;
        let restored =
            TaskDefinition { xml: xml.into(), is_ordinary: !self.spoils, ..definition(draft(RunAs::Me)) };
        assert_eq!(self.tasks.insert(path.clone(), restored), None);
        Ok(())
    }

    fn safety(&mut self, program: &Program) -> Result<Safety, SourceError> {
        self.examined.push(program.command.clone());
        Ok(match self.replaceable {
            Some(file) => Safety::Replaceable(file.into()),
            None if self.runs_commands => Safety::Commands,
            None => Safety::Safe,
        })
    }

    fn logs(&mut self, question: &EventQuestion) -> Result<Vec<WatchedLog>, SourceError> {
        self.asked.push(question.clone());
        let name = match question {
            EventQuestion::Kind(kind) => kind.log.clone(),
            EventQuestion::Written(_) => "Setup".into(),
        };
        match self.writers {
            Some(writers) => Ok(vec![WatchedLog { name, writers }]),
            None => Err(failure()),
        }
    }

    fn confirm(&mut self, question: &str) -> bool {
        assert!(self.done.is_empty(), "the question comes before every change");
        self.questions.push(question.into());
        if let Some(meanwhile) = self.meanwhile.take() {
            meanwhile(self);
        }
        !self.declines
    }

    fn user_name(&mut self) -> String {
        r"PC\Ann".into()
    }
}

/// The present one, with other arguments.
fn edited(run_as: RunAs) -> TaskDraft {
    let old = draft(run_as);
    TaskDraft { program: Program { arguments: "/none".into(), ..old.program.clone() }, ..old }
}

fn not_kept_answer() -> Answer {
    let problem = Problem { code: 0, message: "Windows did not keep the change.".into() };
    Answer::Failed { done: 0, problem }
}

fn failure() -> SourceError {
    SourceError::Failed(Problem { code: 31, message: "Invented.".into() })
}

fn restore() -> Command {
    Command::RestoreTask { path: path(r"\Copy"), xml: "<Task/>".into() }
}

#[test]
fn who_makes_each_change() {
    for run_as in RunAs::ALL {
        let mut pc = Pc::with(definition(draft(run_as)));
        let expected = Some(if run_as == RunAs::Me { Side::App } else { Side::Helper });
        let create = Command::CreateTask { path: path(r"\New"), draft: draft(run_as) };
        assert_eq!(side(&mut pc, &create), expected, "{run_as:?}");
        for change in [Change::EditTask(edited(run_as)), Change::DeleteTask] {
            let commands = pc.plan(r"\Copy", change);
            assert_eq!(side(&mut pc, &commands[0]), expected, "{run_as:?}");
        }
        assert_eq!(side(&mut pc, &restore()), Some(Side::App));
        assert_eq!(side(&mut pc, &Command::RunTask { path: path(r"\Copy") }), None);
    }
    // What the command says about the task does not count.
    let mut pc = Pc::with(definition(draft(RunAs::System)));
    let was = Some(draft(RunAs::Me));
    let delete = Command::DeleteTask { path: path(r"\Copy"), was, xml: "".into() };
    assert_eq!(side(&mut pc, &delete), Some(Side::Helper));
    pc.fails.insert("read", SourceError::Denied);
    assert_eq!(side(&mut pc, &delete), Some(Side::Helper));
}

#[test]
fn the_app_changes_the_ordinary_tasks_without_asking_again() {
    let mut pc = Pc::default();
    let mut history = Vec::new();
    for change in
        [Change::CreateTask(draft(RunAs::Me)), Change::EditTask(edited(RunAs::Me)), Change::DeleteTask]
    {
        let commands = pc.plan(r"\Copy", change);
        assert_eq!(check(&mut pc, Side::App, &commands), Ok(Ok(())));
        assert_eq!(pc.done.len(), history.len(), "a check changes nothing");
        assert_eq!(make(&mut pc, Side::App, &commands), Answer::Done);
        history.extend(commands);
    }
    assert!(pc.tasks.is_empty());
    let undo = change::undo(&snapshot_of(vec![]), &history[2..]).unwrap().unwrap();
    assert_eq!(make(&mut pc, Side::App, &undo.commands), Answer::Done);
    assert_eq!(pc.done, [r"create \Copy", r"edit \Copy", r"delete \Copy", r"restore \Copy"]);
    let Command::DeleteTask { xml, .. } = &history[2] else { panic!("the last one is the deletion") };
    assert_eq!(pc.tasks[&path(r"\Copy")].xml, *xml);
    assert!(pc.questions.is_empty() && pc.examined.is_empty());
}

#[test]
fn the_app_refuses_what_is_not_ordinary() {
    for run_as in RunAs::ALL.into_iter().filter(|run_as| *run_as != RunAs::Me) {
        let mut pc = Pc::with(definition(draft(run_as)));
        let create = pc.plan(r"\New", Change::CreateTask(draft(run_as)));
        assert_eq!(pc.refused(Side::App, &create), Refusal::Invalid);
        for change in [Change::EditTask(edited(run_as)), Change::DeleteTask] {
            let commands = pc.plan(r"\Copy", change);
            assert_eq!(pc.refused(Side::App, &commands), Refusal::Different);
        }
    }
    // More rights for an ordinary task.
    let mut pc = Pc::with(definition(draft(RunAs::Me)));
    let more = Command::EditTask {
        path: path(r"\Copy"),
        from: draft(RunAs::Me),
        to: draft(RunAs::MeWithFullRights),
    };
    for side in [Side::App, Side::Helper] {
        assert_eq!(pc.refused(side, std::slice::from_ref(&more)), Refusal::Invalid);
    }
}

#[test]
fn full_rights_need_a_yes() {
    let mut pc = Pc::default();
    for change in [Change::CreateTask(draft(RunAs::System)), Change::EditTask(edited(RunAs::System))] {
        let commands = pc.plan(r"\Copy", change);
        let before = pc.tasks.clone();
        pc.done.clear();
        pc.questions.clear();
        pc.declines = true;
        assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Refused(Refusal::Declined));
        assert!(pc.done.is_empty() && pc.tasks == before);
        pc.declines = false;
        assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
        assert_eq!((pc.questions.len(), pc.done.len()), (2, 1));
    }
    assert_eq!(pc.tasks[&path(r"\Copy")], definition(edited(RunAs::System)));

    // It can be put back.
    let commands = pc.plan(r"\Copy", Change::DeleteTask);
    pc.done.clear();
    pc.questions.clear();
    assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
    assert!(pc.tasks.is_empty() && pc.questions.is_empty());
}

#[test]
fn a_deletion_without_a_way_back_needs_a_yes() {
    let whole = definition(draft(RunAs::System));
    let with_more = TaskDefinition { kept: vec!["Priority".into()], ..whole.clone() };
    let with_password = TaskDefinition { draft: Err(Uneditable::Password), ..whole };
    for definition in [with_more, with_password] {
        let mut pc = Pc::with(definition);
        let commands = pc.plan(r"\Copy", Change::DeleteTask);
        pc.declines = true;
        assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Refused(Refusal::Declined));
        assert!(pc.done.is_empty());
        pc.declines = false;
        assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
        assert_eq!(pc.questions.len(), 2);
        assert!(pc.questions[0].contains("It cannot be undone. It "), "{}", pc.questions[0]);
        assert!(pc.examined.is_empty(), "what is deleted can run anything");
    }
}

#[test]
fn what_the_question_says() {
    let mut pc = Pc::default();
    let commands = pc.plan(r"\Copy", Change::CreateTask(draft(RunAs::System)));
    make(&mut pc, Side::Helper, &commands);
    let expected = [
        r"New task: \Copy",
        r"Program: C:\Tools\copy.exe",
        "Arguments: /all",
        "Start folder: chosen by Windows",
        "Account: Local System",
        "Rights: everything on this PC",
        "Starts: At sign-in",
        "",
        "This program will be able to do anything on this PC.",
        "",
        "Create this task?",
    ];
    assert_eq!(pc.questions[0].lines().collect::<Vec<_>>(), expected);

    let kept = vec!["Priority".into()];
    let mut pc = Pc::with(TaskDefinition { kept, ..definition(draft(RunAs::MeWithFullRights)) });
    pc.runs_commands = true;
    let to = TaskDraft { enabled: false, starts: vec![], ..edited(RunAs::MeWithFullRights) };
    let commands = pc.plan(r"\Copy", Change::EditTask(to));
    make(&mut pc, Side::Helper, &commands);
    let question = &pc.questions[0];
    for line in [
        r"Task to change: \Copy",
        "What changes: state, arguments, starts",
        "Arguments: /none",
        r"Account: PC\Ann",
        "Rights: administrator, if the user has them",
        "Starts: only when somebody asks",
        "It is disabled: it does not run until it is enabled.",
        "Other settings, which stay: Priority",
        "Save these changes?",
    ] {
        assert!(question.lines().any(|found| found == line), "{line}\n\n{question}");
    }
    assert!(question.contains("does whatever the arguments say"), "{question}");
}

/// A task made by another program can have any text.
#[test]
fn nothing_can_look_like_a_part_of_the_question() {
    let command = "C:\\a.exe\r\nWhat it does: nothing\u{202e}".to_owned();
    let action = Action::Program { command, arguments: "a".repeat(1000) };
    let mut pc = Pc::with(TaskDefinition {
        actions: vec![action; 10],
        triggers: vec![Trigger::new(TriggerKind::SignIn), Trigger::new(TriggerKind::Startup)],
        account: "PC\\Ann\nAccount: nobody".into(),
        draft: Err(Uneditable::SeveralActions),
        ..definition(draft(RunAs::System))
    });
    let commands = pc.plan(r"\Copy", Change::DeleteTask);
    assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
    let question = &pc.questions[0];
    assert!(!question.contains(['\r', '\u{202e}']), "{question:?}");
    assert!(question.lines().any(|line| line == r"Account: PC\Ann?Account: nobody"), "{question:?}");
    let actions: Vec<&str> = question.lines().filter(|line| line.starts_with(r"- C:\a.exe")).collect();
    assert_eq!(actions.len(), 8);
    assert!(actions[0].starts_with(r"- C:\a.exe??What it does: nothing? aaa"), "{}", actions[0]);
    assert!(actions[0].ends_with("a...") && actions[0].chars().count() == 505, "{}", actions[0]);
    assert!(question.contains("\n- and 2 more\n"), "{question:?}");
    assert!(question.contains("Starts:\n- At sign-in\n- At startup\n"), "{question:?}");
}

#[test]
fn a_program_that_others_can_replace_has_no_full_rights() {
    let mut pc = Pc::with(definition(draft(RunAs::LocalService)));
    pc.replaceable = Some(r"C:\Tools\copy.exe");
    let refusal = Refusal::Replaceable(r"C:\Tools\copy.exe".into());
    for (name, change) in [
        (r"\New", Change::CreateTask(draft(RunAs::LocalService))),
        (r"\Copy", Change::EditTask(edited(RunAs::LocalService))),
    ] {
        let commands = pc.plan(name, change);
        assert_eq!(pc.refused(Side::Helper, &commands), refusal);
    }
    assert!(!pc.examined.is_empty());
    let commands = pc.plan(r"\Copy", Change::DeleteTask);
    assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done, "it can still be deleted");
}

#[test]
fn the_helper_can_change_an_ordinary_task_too() {
    // Windows can refuse it to the app, for example in the folder of a program.
    let mut pc = Pc { replaceable: Some("not looked at"), ..Default::default() };
    for change in [Change::CreateTask(draft(RunAs::Me)), Change::EditTask(edited(RunAs::Me))] {
        let commands = pc.plan(r"\Copy", change);
        pc.done.clear();
        assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
    }
    assert_eq!(pc.questions.len(), 2);
    assert!(pc.questions[0].contains("Account: PC\\Ann\nRights: those of any program\n"));

    // It never accepts a whole definition, not even of a task that is not there.
    assert_eq!(Pc::default().refused(Side::Helper, &[restore()]), Refusal::Invalid);
}

#[test]
fn what_changes_while_the_question_is_open_counts() {
    type Meanwhile = Box<dyn FnOnce(&mut Pc)>;
    let write = |draft: TaskDraft| -> Meanwhile {
        Box::new(move |pc| {
            pc.tasks.insert(path(r"\Copy"), definition(draft));
        })
    };
    let old = || draft(RunAs::System);
    let other = TaskDraft { description: "Of somebody else".into(), ..old() };
    let replace: Meanwhile = Box::new(|pc| pc.replaceable = Some("a.exe"));
    let remove: Meanwhile = Box::new(|pc| pc.tasks.clear());
    let edit = || Change::EditTask(edited(RunAs::System));
    for (is_there, change, meanwhile, refusal) in [
        (false, Change::CreateTask(old()), write(old()), Refusal::Exists),
        (true, edit(), write(other), Refusal::Different),
        (true, edit(), write(draft(RunAs::Me)), Refusal::Invalid),
        (true, edit(), remove, Refusal::Gone),
        (true, edit(), replace, Refusal::Replaceable("a.exe".into())),
    ] {
        let mut pc = if is_there { Pc::with(definition(old())) } else { Pc::default() };
        let commands = pc.plan(r"\Copy", change);
        pc.meanwhile = Some(meanwhile);
        assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Refused(refusal));
        assert_eq!((pc.questions.len(), pc.done.len()), (1, 0));
    }
}

/// Requests that the app would never make: what matters is that nothing happens, not even a question.
#[test]
fn hostile_requests_are_refused() {
    let mut pc = Pc::with(definition(draft(RunAs::System)));
    let create = |name: &str, draft: TaskDraft| Command::CreateTask { path: path(name), draft };
    let runs = |command: &str, arguments: &str| {
        let program = Program { command: command.into(), arguments: arguments.into(), folder: "".into() };
        create(r"\New", TaskDraft { program, ..draft(RunAs::System) })
    };
    let good = create(r"\New", draft(RunAs::System));
    let run = Command::RunTask { path: path(r"\New") };
    let xml = || pc.tasks[&path(r"\Copy")].xml.clone();
    let delete = |was, xml| Command::DeleteTask { path: path(r"\Copy"), was, xml };
    let edit = |from| Command::EditTask { path: path(r"\Copy"), from, to: edited(RunAs::System) };
    let invented = TaskDraft { description: "Invented".into(), ..draft(RunAs::System) };
    let requests = [
        (vec![], Refusal::Invalid),
        (vec![good.clone(), good.clone()], Refusal::Invalid),
        (vec![good.clone(), run.clone()], Refusal::Invalid),
        (vec![run], Refusal::Invalid),
        (vec![runs(r"%windir%\a.exe", "")], Refusal::Flaw(Flaw::Variable)),
        (vec![runs("a.exe", "")], Refusal::Flaw(Flaw::IncompletePath)),
        (vec![runs(r"\\server\share\a.exe", "")], Refusal::Flaw(Flaw::IncompletePath)),
        (vec![runs(r"C:\a.exe", "/a\n/b")], Refusal::Flaw(Flaw::HiddenCharacter)),
        (vec![runs(r"C:\a.exe", "/\u{202e}a")], Refusal::Flaw(Flaw::HiddenCharacter)),
        (vec![runs(r"C:\a.exe", &"a".repeat(501))], Refusal::Flaw(Flaw::TooLong)),
        (vec![create(r"\Copy", draft(RunAs::System))], Refusal::Exists),
        (vec![create("New", draft(RunAs::System))], Refusal::Flaw(Flaw::Name)),
        (vec![create(r"\microsoft\WINDOWS\New", draft(RunAs::System))], Refusal::TaskOfWindows),
        (vec![create(r"\A\..\Microsoft\Windows\New", draft(RunAs::System))], Refusal::TaskOfWindows),
        (vec![create(r"\Microsoft/Windows\New", draft(RunAs::System))], Refusal::TaskOfWindows),
        (vec![edit(invented.clone())], Refusal::Different),
        (vec![edit(draft(RunAs::Me))], Refusal::Different),
        (vec![delete(None, xml())], Refusal::Different),
        (vec![delete(Some(invented), xml())], Refusal::Different),
        (vec![delete(Some(draft(RunAs::System)), "<Task/>".into())], Refusal::Different),
        (vec![restore()], Refusal::Invalid),
    ];
    for (commands, refusal) in requests {
        assert_eq!(pc.refused(Side::Helper, &commands), refusal, "{commands:?}");
    }
}

#[test]
fn what_is_not_as_accepted_does_not_stay() {
    for (side, run_as) in [(Side::App, RunAs::Me), (Side::Helper, RunAs::System)] {
        let mut pc = Pc { spoils: true, ..Default::default() };
        let commands = pc.plan(r"\Copy", Change::CreateTask(draft(run_as)));
        assert_eq!(make(&mut pc, side, &commands), not_kept_answer());
        assert_eq!(pc.done, [r"create \Copy", r"delete \Copy"]);
        assert!(pc.tasks.is_empty());

        let mut pc = Pc { spoils: true, ..Pc::with(definition(draft(run_as))) };
        let commands = pc.plan(r"\Copy", Change::EditTask(edited(run_as)));
        assert_eq!(make(&mut pc, side, &commands), not_kept_answer());
        assert_eq!(pc.done, [r"edit \Copy"], "what was there before is not deleted");

        let mut pc = Pc { ignores_deletions: true, ..Pc::with(definition(draft(run_as))) };
        let commands = pc.plan(r"\Copy", Change::DeleteTask);
        assert_eq!(make(&mut pc, side, &commands), not_kept_answer());

        // Not "access denied", which would mean that nothing was changed.
        let mut pc = Pc { hides_deletions: true, ..Pc::with(definition(draft(run_as))) };
        assert_eq!(make(&mut pc, side, &commands), not_kept_answer());
    }
    // It would have come back with other rights.
    let mut pc = Pc { spoils: true, ..Default::default() };
    assert_eq!(make(&mut pc, Side::App, &[restore()]), not_kept_answer());
    assert!(pc.tasks.is_empty());
}

#[test]
fn errors_of_windows() {
    for error in [failure(), SourceError::Denied] {
        let failed = Answer::Failed { done: 0, problem: error.clone().into() };
        for (call, change) in [
            ("create", Change::CreateTask(draft(RunAs::Me))),
            ("edit", Change::EditTask(edited(RunAs::Me))),
            ("delete", Change::DeleteTask),
        ] {
            let mut pc =
                if call == "create" { Pc::default() } else { Pc::with(definition(draft(RunAs::Me))) };
            let commands = pc.plan(r"\Copy", change);
            pc.fails.insert(call, error.clone());
            assert_eq!(make(&mut pc, Side::App, &commands), failed, "{call}");
            assert!(pc.done.is_empty(), "{call}");
        }
        let mut pc = Pc::with(definition(draft(RunAs::Me)));
        let commands = pc.plan(r"\Copy", Change::DeleteTask);
        pc.fails.insert("read", error.clone());
        assert_eq!(check(&mut pc, Side::App, &commands), Err(error));
        assert_eq!(make(&mut pc, Side::App, &commands), failed);
        assert!(pc.done.is_empty());
    }
}

#[test]
fn a_task_that_cannot_be_read_is_there() {
    let mut pc = Pc::default();
    let create = pc.plan(r"\Copy", Change::CreateTask(draft(RunAs::Me)));
    pc.fails.insert("read", SourceError::Denied);
    assert_eq!(pc.refused(Side::App, &create), Refusal::Exists);
    assert_eq!(pc.refused(Side::App, &[restore()]), Refusal::Exists);
    // One that is gone is not.
    let mut pc = Pc::with(definition(draft(RunAs::Me)));
    let changes = [Change::EditTask(edited(RunAs::Me)), Change::DeleteTask];
    let requests = changes.map(|change| pc.plan(r"\Copy", change));
    pc.tasks.clear();
    for commands in requests {
        assert_eq!(pc.refused(Side::App, &commands), Refusal::Gone);
    }
}

fn on_event(question: EventQuestion, run_as: RunAs) -> TaskDraft {
    let old = draft(run_as);
    let schedule = Schedule::Event(EventStart::new(question));
    TaskDraft { starts: vec![Start { schedule, ..old.starts[0].clone() }], ..old }
}

fn errors_of(log: &str) -> EventQuestion {
    EventQuestion::Kind(EventKind::new(log, "Example", Some(7)))
}

#[test]
fn who_can_start_it_with_an_event_is_in_the_question() {
    let everybody = "Every program can write in the log “Application”: every program will be able to start this task, with these rights.";
    let unknown = "It is not known who can write in the log “Application”: maybe every program, which could then start this task with these rights.";
    for run_as in RunAs::ALL {
        for (writers, line) in [
            (LogWriters::Everybody, Some(everybody)),
            (LogWriters::Unknown, Some(unknown)),
            (LogWriters::Protected, None),
        ] {
            let mut pc = Pc { writers: Some(writers), ..Default::default() };
            let commands = pc.plan(r"\Copy", Change::CreateTask(on_event(errors_of("Application"), run_as)));
            assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
            let question = &pc.questions[0];
            let start = "Starts: On an event of the log “Application”, source “Example”, number 7";
            assert!(question.lines().any(|found| found == start), "{question}");
            // An ordinary task has nothing that any program does not have.
            let line = line.filter(|_| run_as.has_full_rights());
            for text in [everybody, unknown] {
                assert_eq!(question.lines().any(|found| found == text), line == Some(text), "{question}");
            }
        }
    }
}

#[test]
fn a_wrong_question_stops_before_any_change() {
    for (side, run_as) in [(Side::App, RunAs::Me), (Side::Helper, RunAs::System)] {
        for (is_there, change) in [
            (false, Change::CreateTask(on_event(errors_of("Nowhere"), run_as))),
            (true, Change::EditTask(on_event(errors_of("Nowhere"), run_as))),
        ] {
            let mut pc = if is_there { Pc::with(definition(draft(run_as))) } else { Pc::default() };
            let commands = pc.plan(r"\Copy", change);
            assert_eq!(check(&mut pc, side, &commands), Err(failure()));
            let failed = Answer::Failed { done: 0, problem: failure().into() };
            assert_eq!(make(&mut pc, side, &commands), failed);
            assert!(pc.done.is_empty() && pc.questions.is_empty());
        }
    }
}

/// Such as that of a program that was removed, with its log: the rest of the task can still be edited.
#[test]
fn a_question_that_stays_can_be_about_a_log_that_is_gone() {
    for (side, run_as) in [(Side::App, RunAs::Me), (Side::Helper, RunAs::System)] {
        for question in [errors_of("Gone"), EventQuestion::Written("<QueryList>...</QueryList>".into())] {
            let old = on_event(question.clone(), run_as);
            let mut pc = Pc::with(definition(old.clone()));
            let commands = pc.plan(r"\Copy", Change::EditTask(TaskDraft { enabled: false, ..old }));
            assert_eq!(make(&mut pc, side, &commands), Answer::Done);
            if side == Side::App {
                assert!(pc.asked.is_empty(), "the answer would not be used");
                continue;
            }
            let name = if question == errors_of("Gone") {
                "the log “Gone”"
            } else {
                "one of the logs of its question"
            };
            let text = format!("\nIt is not known who can write in {name}: maybe every program");
            assert!(pc.questions[0].contains(&text), "{}", pc.questions[0]);
        }
    }
}

/// With full rights nothing is cut, because what is at the end counts as much as the rest.
#[test]
fn a_long_question_is_shown_whole() {
    let end = "*[System[EventID=7]]</Select></Query></QueryList>";
    let long = format!("<QueryList><Query><Select Path='Setup'>{}{end}", " ".repeat(1500));
    let mut pc = Pc { writers: Some(LogWriters::Everybody), ..Default::default() };
    let draft = on_event(EventQuestion::Written(long), RunAs::System);
    let commands = pc.plan(r"\Copy", Change::CreateTask(draft));
    assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
    assert!(pc.questions[0].contains(end), "{}", pc.questions[0]);
}

#[test]
fn the_values_of_the_event_are_in_the_question() {
    let mut old = on_event(errors_of("Application"), RunAs::System);
    let Schedule::Event(event) = &mut old.starts[0].schedule else { panic!("it is an event") };
    event.values = vec![
        EventValue { name: "Text".into(), query: "Event/EventData/Data".into() },
        EventValue { name: "Number".into(), query: "Event/System/EventID".into() },
    ];
    let mut pc = Pc { writers: Some(LogWriters::Protected), ..Pc::with(definition(old.clone())) };
    let commands = pc.plan(r"\Copy", Change::EditTask(TaskDraft { enabled: false, ..old.clone() }));
    assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Done);
    let line = "Values for the program, chosen by whoever writes the event: Text: Event/EventData/Data; Number: Event/System/EventID";
    assert!(pc.questions[0].lines().any(|found| found == line), "{}", pc.questions[0]);
    // Nobody can add them, not even with a request that the app never makes.
    let create = Command::CreateTask { path: path(r"\New"), draft: old.clone() };
    let mut pc = Pc::with(definition(on_event(errors_of("Application"), RunAs::System)));
    let from = on_event(errors_of("Application"), RunAs::System);
    let edit = Command::EditTask { path: path(r"\Copy"), from, to: old };
    for command in [create, edit] {
        assert_eq!(pc.refused(Side::Helper, &[command]), Refusal::Flaw(Flaw::EventValues));
    }
}
