use super::*;
use crate::{
    change::{Offers, is_in_place, is_undoable, offers, undo, verify},
    history::{History, Record},
    logs::TASK_HISTORY,
    model::{Action, LastResult, Provenance, TaskStatus, Trigger, TriggerKind},
    source::{Problem, SourceError, UnreadableFolder},
    task_draft::{Flaw, Program, Schedule, Start, TaskOptions, Uneditable},
    task_event::{EventKind, EventValue},
    time::LocalTime,
};

pub(crate) fn draft(run_as: RunAs) -> TaskDraft {
    TaskDraft {
        description: String::new(),
        enabled: true,
        run_as,
        starts: vec![Start {
            schedule: Schedule::SignIn { anyone: false },
            enabled: true,
            from: None,
            until: None,
            repeat: None,
            delay: None,
            random_delay: None,
            time_limit: None,
        }],
        program: Program {
            command: r"C:\Tools\copy.exe".into(),
            arguments: "/all".into(),
            folder: "".into(),
        },
        options: TaskOptions::default(),
    }
}

/// As Windows would describe it.
pub(crate) fn definition(draft: TaskDraft) -> TaskDefinition {
    let (logon, level) = match draft.run_as {
        RunAs::Me => ("InteractiveToken", "LeastPrivilege"),
        RunAs::MeWithFullRights => ("InteractiveToken", "HighestAvailable"),
        _ => ("", "HighestAvailable"),
    };
    let xml = format!(
        "<Task><LogonType>{logon}</LogonType><RunLevel>{level}</RunLevel><Command>{}</Command></Task>",
        draft.program.command
    );
    TaskDefinition {
        description: draft.description.clone(),
        author: String::new(),
        hidden: false,
        account: r"PC\Ann".into(),
        elevated: draft.run_as.has_full_rights(),
        triggers: vec![Trigger::new(TriggerKind::SignIn)],
        actions: vec![Action::Program {
            command: draft.program.command.clone(),
            arguments: draft.program.arguments.clone(),
        }],
        is_ordinary: draft.run_as == RunAs::Me,
        draft: Ok(draft),
        kept: Vec::new(),
        xml: xml.into(),
    }
}

pub(crate) fn path(text: &str) -> TaskPath {
    TaskPath(text.into())
}

fn id(text: &str) -> EntryId {
    EntryId::Task(path(text))
}

/// A PC whose tasks are all known.
pub(crate) fn pc(tasks: Vec<(&str, TaskDefinition)>) -> Snapshot {
    let mut snapshot = Snapshot::default();
    snapshot.tasks_progress.listed = true;
    for (name, definition) in tasks {
        let status = TaskStatus {
            state: TaskState::Ready,
            last_run: None,
            last_result: LastResult::Success,
            next_run: None,
        };
        snapshot.tasks.push(Arc::new(Task {
            path: path(name),
            status: Loadable::Ready(status),
            definition: Loadable::Ready(definition),
            provenance: Loadable::Pending,
        }));
    }
    snapshot
}

fn with_draft(name: &str, draft: TaskDraft) -> Snapshot {
    pc(vec![(name, definition(draft))])
}

fn change(pc: &mut Snapshot, change: impl FnOnce(&mut Task)) {
    change(Arc::make_mut(&mut pc.tasks[0]));
}

fn change_definition(pc: &mut Snapshot, how: impl FnOnce(&mut TaskDefinition)) {
    change(pc, |task| {
        let Loadable::Ready(definition) = &mut task.definition else { panic!("it is ready") };
        how(definition);
    });
}

fn ask(pc: &Snapshot, name: &str, change: Change) -> Result<Plan, Refusal> {
    crate::change::plan(pc, &id(name), &[change])
}

fn refused(pc: &Snapshot, name: &str, change: Change) -> Refusal {
    ask(pc, name, change).unwrap_err()
}

/// Does what the commands say, as Windows would.
fn execute(pc: &mut Snapshot, commands: &[Command]) {
    assert_eq!(verify(pc, commands), Ok(()), "the program that makes the changes would accept them");
    let [command] = commands else { panic!("only one: {commands:?}") };
    match command.clone() {
        Command::CreateTask { path, draft } => pc.tasks.extend(with_draft(&path.0, draft).tasks),
        Command::EditTask { to, .. } => change_definition(pc, |old| *old = definition(to)),
        Command::DeleteTask { path, .. } => pc.tasks.retain(|task| task.path != path),
        Command::RestoreTask { path, xml } => {
            let definition = TaskDefinition { xml, ..definition(draft(RunAs::Me)) };
            pc.tasks.extend(self::pc(vec![(&*path.0, definition)]).tasks);
        }
        _ => panic!("not about a definition"),
    }
}

fn names(plan: &Plan, effect: usize) -> Vec<&str> {
    plan.effects[effect].names.iter().map(|name| &**name).collect()
}

#[test]
fn creating_an_ordinary_task() {
    let mut pc = pc(vec![]);
    let plan = ask(&pc, r"\Copy", Change::CreateTask(draft(RunAs::Me))).unwrap();
    assert_eq!(plan.title(), "Create “Copy”?");
    assert_eq!(plan.confirm(), "Create");
    assert_eq!(names(&plan, 0), [r"C:\Tools\copy.exe", "with these arguments: /all"]);
    assert_eq!(names(&plan, 1), ["At sign-in"]);
    assert_eq!(names(&plan, 2), ["You"]);
    assert_eq!(plan.effects.len(), 3, "the usual settings are not listed");
    assert_eq!((plan.warnings.len(), &plan.also), (0, &None));
    assert!(plan.notes.iter().any(|note| note.contains("do not write passwords")), "{:?}", plan.notes);
    assert!(!plan.notes.iter().any(|note| note.contains("separate window")));
    assert!(!plan.commands[0].asks_user());

    assert_eq!(is_in_place(&pc, &plan.commands[0]), Some(false));
    execute(&mut pc, &plan.commands);
    assert_eq!(is_in_place(&pc, &plan.commands[0]), Some(true));
    let undo = undo(&pc, &plan.commands).unwrap().unwrap();
    assert_eq!(undo.changes, [Change::DeleteTask]);
    execute(&mut pc, &undo.commands);
    assert!(pc.tasks.is_empty());
}

#[test]
fn what_a_new_task_needs() {
    let mut pc = with_draft(r"\Copy", draft(RunAs::Me));
    let create = || Change::CreateTask(draft(RunAs::Me));
    assert_eq!(refused(&pc, r"\Copy", create()), Refusal::Exists);
    assert_eq!(refused(&pc, r"\COPY", create()), Refusal::Exists, "for Windows it is the same name");
    assert!(ask(&pc, r"\Contoso\Copy", create()).is_ok(), "a deleted task goes back to its folder");
    assert_eq!(refused(&pc, "New", create()), Refusal::Flaw(Flaw::Name));
    assert_eq!(refused(&pc, r"\New\", create()), Refusal::TaskOfWindows, "it is not written as Windows does");
    assert_eq!(refused(&pc, r"\Ne:w", create()), Refusal::Flaw(Flaw::Name));
    let no_program = TaskDraft { program: Program::default(), ..draft(RunAs::Me) };
    assert_eq!(refused(&pc, r"\New", Change::CreateTask(no_program)), Refusal::Flaw(Flaw::NoProgram));

    let problem = Problem { code: 5, message: "".into() };
    let folder = |name| UnreadableFolder { path: path(name), error: SourceError::Failed(problem.clone()) };
    pc.tasks_progress.unreadable_folders = vec![folder(r"\Contoso")];
    assert_eq!(refused(&pc, r"\Contoso\New", create()), Refusal::NotKnown);
    assert!(ask(&pc, r"\New", create()).is_ok());
    pc.tasks_progress.unreadable_folders = vec![folder(r"\")];
    assert_eq!(refused(&pc, r"\New", create()), Refusal::NotKnown);
    pc.tasks_progress.listed = false;
    assert_eq!(refused(&pc, r"\New", create()), Refusal::StillReading);
}

#[test]
fn full_rights_and_shells_have_warnings() {
    let pc = pc(vec![]);
    let warnings = |run_as, command: &str| {
        let program = Program { command: command.into(), ..draft(run_as).program };
        ask(&pc, r"\New", Change::CreateTask(TaskDraft { program, ..draft(run_as) })).unwrap()
    };
    let plan = warnings(RunAs::System, r"C:\Windows\System32\cmd.exe");
    assert!(plan.warnings[0].contains("“cmd.exe” does whatever it is told"), "{:?}", plan.warnings);
    assert!(plan.warnings[1].contains("anything on this PC"), "{:?}", plan.warnings);
    assert!(plan.notes.iter().any(|note| note.contains("separate window")), "{:?}", plan.notes);
    assert!(plan.commands[0].asks_user());
    let plan = warnings(RunAs::MeWithFullRights, r"C:\Tools\copy.exe");
    assert!(plan.warnings[0].contains("without asking for permission"), "{:?}", plan.warnings);
    assert_eq!(warnings(RunAs::Me, "powershell").warnings.len(), 1);
    assert_eq!(warnings(RunAs::LocalService, r"C:\Tools\copy.exe").warnings.len(), 0);
}

#[test]
fn unusual_settings_are_named() {
    let options = TaskOptions { start_on_battery: false, time_limit: None, ..TaskOptions::default() };
    let draft = TaskDraft { options, enabled: false, starts: vec![], ..draft(RunAs::Me) };
    let plan = ask(&pc(vec![]), r"\New", Change::CreateTask(draft)).unwrap();
    assert_eq!(names(&plan, 1), ["Only when somebody asks"]);
    assert_eq!(names(&plan, 3), ["On battery: it does not start", "Time limit: none"]);
    assert!(plan.notes.iter().any(|note| note.starts_with("It will be disabled")), "{:?}", plan.notes);
}

#[test]
fn editing_says_what_differs_and_what_stays() {
    let old = draft(RunAs::Me);
    let mut pc = with_draft(r"\Copy", old.clone());
    change_definition(&mut pc, |task| task.kept = vec!["Priority".into(), "Hidden".into()]);
    let program = Program { arguments: "".into(), ..old.program.clone() };
    let new = TaskDraft { program, starts: vec![], ..old.clone() };
    let plan = ask(&pc, r"\Copy", Change::EditTask(new.clone())).unwrap();
    assert_eq!(plan.title(), "Save the changes to “Copy”?");
    assert_eq!(plan.confirm(), "Save changes");
    assert_eq!(
        names(&plan, 0),
        ["Arguments: from /all to none", "Starts: from At sign-in to only on request"]
    );
    assert_eq!(names(&plan, 1), ["Priority", "Hidden"]);
    assert_eq!(plan.commands[0].describe(), "Edited: Arguments, Starts");
    assert!(!plan.commands[0].asks_user());

    execute(&mut pc, &plan.commands);
    assert_eq!(is_in_place(&pc, &plan.commands[0]), Some(true));
    let back = undo(&pc, &plan.commands).unwrap().unwrap();
    assert_eq!(back.changes, [Change::EditTask(old.clone())]);
    let edited = pc.clone();
    execute(&mut pc, &back.commands);
    assert_eq!(is_in_place(&pc, &plan.commands[0]), Some(false));
    assert_eq!(undo(&pc, &plan.commands), Err(Refusal::NothingToDo), "it was already put back");

    // Somebody else edited it in the meantime.
    let mut other = edited;
    change_definition(&mut other, |task| task.draft = Ok(TaskDraft { enabled: false, ..new }));
    assert_eq!(undo(&other, &plan.commands), Err(Refusal::ChangedSince));
    change_definition(&mut other, |task| task.draft = Err(Uneditable::OtherAction));
    assert_eq!(undo(&other, &plan.commands), Err(Refusal::ChangedSince));
    other.tasks.clear();
    assert_eq!(undo(&other, &plan.commands), Err(Refusal::Gone));
}

#[test]
fn edits_that_are_refused() {
    let old = draft(RunAs::Me);
    let mut pc = with_draft(r"\Copy", old.clone());
    let edit = |draft: &TaskDraft| Change::EditTask(draft.clone());
    assert_eq!(refused(&pc, r"\Copy", edit(&old)), Refusal::NothingToDo);
    for run_as in RunAs::ALL.into_iter().filter(|run_as| *run_as != RunAs::Me) {
        assert_eq!(refused(&pc, r"\Copy", edit(&draft(run_as))), Refusal::Invalid, "{run_as:?}");
    }
    let new = TaskDraft { enabled: false, ..old.clone() };
    let wrong = TaskDraft { program: Program::default(), ..old };
    assert_eq!(refused(&pc, r"\Copy", edit(&wrong)), Refusal::Flaw(Flaw::NoProgram));
    assert_eq!(refused(&pc, r"\Other", edit(&new)), Refusal::Gone);
    change_definition(&mut pc, |task| task.draft = Err(Uneditable::Password));
    assert_eq!(refused(&pc, r"\Copy", edit(&new)), Refusal::Uneditable(Uneditable::Password));
    for (definition, refusal) in
        [(Loadable::Pending, Refusal::StillReading), (Loadable::Denied, Refusal::NotKnown)]
    {
        change(&mut pc, |task| task.definition = definition);
        assert_eq!(refused(&pc, r"\Copy", edit(&new)), refusal);
        assert_eq!(refused(&pc, r"\Copy", Change::DeleteTask), refusal);
    }
}

#[test]
fn an_old_task_with_full_rights_has_to_become_acceptable() {
    let mut old = draft(RunAs::System);
    old.program.command = r"%windir%\copy.exe".into();
    let pc = with_draft(r"\Copy", old.clone());
    let same_program = TaskDraft { enabled: false, ..old.clone() };
    assert_eq!(refused(&pc, r"\Copy", Change::EditTask(same_program)), Refusal::Flaw(Flaw::Variable));
    let plan = ask(&pc, r"\Copy", Change::EditTask(draft(RunAs::System))).unwrap();
    assert!(plan.notes.iter().any(|note| note.starts_with("This cannot be undone")), "{:?}", plan.notes);
    assert!(!is_undoable(&plan.commands[0]));
    assert!(plan.commands[0].asks_user());
    let delete = ask(&pc, r"\Copy", Change::DeleteTask).unwrap();
    assert!(delete.warnings.iter().any(|warning| warning.contains("%windir%")), "{:?}", delete.warnings);
    assert!(matches!(&delete.commands[..], [Command::DeleteTask { was: None, .. }]));
}

#[test]
fn an_ordinary_task_goes_back_exactly_as_it_was() {
    let mut pc = with_draft(r"\Contoso\Copy", draft(RunAs::Me));
    // Also what the app cannot describe.
    change_definition(&mut pc, |task| task.draft = Err(Uneditable::OtherStart));
    change_definition(&mut pc, |task| task.kept = vec!["Priority".into()]);
    let xml = pc.tasks[0].definition.ready().unwrap().xml.clone();
    let plan = ask(&pc, r"\Contoso\Copy", Change::DeleteTask).unwrap();
    assert_eq!(plan.title(), "Delete “Copy”?");
    assert_eq!(names(&plan, 0), [r"C:\Tools\copy.exe /all"]);
    assert_eq!(names(&plan, 1), ["At sign-in"]);
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    assert!(plan.notes.iter().any(|note| note.contains("can be undone")), "{:?}", plan.notes);
    assert!(plan.notes.iter().any(|note| note.contains("past runs is lost")), "{:?}", plan.notes);
    assert_eq!(undo(&pc, &plan.commands), Err(Refusal::NothingToDo), "it was never deleted");
    assert_eq!(is_in_place(&pc, &plan.commands[0]), Some(false));

    execute(&mut pc, &plan.commands);
    assert_eq!(is_in_place(&pc, &plan.commands[0]), Some(true));
    assert!(is_undoable(&plan.commands[0]) && !plan.commands[0].asks_user());
    let back = undo(&pc, &plan.commands).unwrap().unwrap();
    assert_eq!(back.changes, [Change::RestoreTask(xml)]);
    assert_eq!(back.title(), "Put back “Copy”?");
    execute(&mut pc, &back.commands);
    assert_eq!(pc.tasks.len(), 1);
    assert_eq!(undo(&pc, &back.commands), Ok(None));
    // Another one took its place.
    change_definition(&mut pc, |task| task.xml = "<Task/>".into());
    assert_eq!(undo(&pc, &plan.commands), Err(Refusal::Exists));
}

#[test]
fn a_task_with_full_rights_goes_back_only_from_its_draft() {
    let old = draft(RunAs::System);
    let mut pc = with_draft(r"\Copy", old.clone());
    let plan = ask(&pc, r"\Copy", Change::DeleteTask).unwrap();
    assert!(!plan.commands[0].asks_user());
    let mut without = pc.clone();
    execute(&mut without, &plan.commands);
    let back = undo(&without, &plan.commands).unwrap().unwrap();
    assert_eq!(back.changes, [Change::CreateTask(old.clone())]);
    execute(&mut without, &back.commands);
    assert_eq!(without.tasks[0].definition, pc.tasks[0].definition);

    // It would lose something.
    let mut final_ones = vec![pc.clone()];
    change_definition(&mut final_ones[0], |task| task.kept = vec!["Priority".into()]);
    for reason in [Uneditable::Password, Uneditable::OtherAccount, Uneditable::OtherAction] {
        change_definition(&mut pc, |task| task.draft = Err(reason));
        final_ones.push(pc.clone());
    }
    for mut pc in final_ones {
        let plan = ask(&pc, r"\Copy", Change::DeleteTask).unwrap();
        let warning = plan.warnings.iter().find(|text| text.starts_with("It cannot be undone from here."));
        assert!(warning.is_some(), "{:?}", plan.warnings);
        assert!(plan.commands[0].asks_user() && !is_undoable(&plan.commands[0]));
        execute(&mut pc, &plan.commands);
        assert_eq!(undo(&pc, &plan.commands), Err(Refusal::CannotRestore));
    }
}

#[test]
fn a_task_of_another_user_is_not_said_to_go_back() {
    let mut pc = with_draft(r"\Copy", draft(RunAs::Me));
    change_definition(&mut pc, |task| {
        task.is_ordinary = false;
        task.draft = Err(Uneditable::OtherAccount);
    });
    let plan = ask(&pc, r"\Copy", Change::DeleteTask).unwrap();
    assert!(plan.warnings[0].contains("another user"), "{:?}", plan.warnings);
}

#[test]
fn a_creation_is_undone_only_if_nobody_wrote_in_the_task() {
    let mut pc = with_draft(r"\Copy", draft(RunAs::Me));
    let created = [Command::CreateTask { path: path(r"\Copy"), draft: draft(RunAs::Me) }];
    let disabled = TaskDraft { enabled: false, ..draft(RunAs::Me) };
    change_definition(&mut pc, |task| task.draft = Ok(disabled));
    assert!(undo(&pc, &created).unwrap().is_some(), "disabling it is not writing in it");
    let described = TaskDraft { description: "Mine".into(), ..draft(RunAs::Me) };
    change_definition(&mut pc, |task| task.draft = Ok(described));
    assert_eq!(undo(&pc, &created), Err(Refusal::ChangedSince));
    change_definition(&mut pc, |task| task.draft = Err(Uneditable::OtherStart));
    assert_eq!(undo(&pc, &created), Err(Refusal::ChangedSince));
    change(&mut pc, |task| task.definition = Loadable::Pending);
    assert_eq!(undo(&pc, &created), Err(Refusal::StillReading));
    pc.tasks.clear();
    assert_eq!(undo(&pc, &created), Err(Refusal::NothingToDo));
    pc.tasks_progress.listed = false;
    assert_eq!(undo(&pc, &created), Err(Refusal::StillReading));
}

#[test]
fn the_tasks_of_windows_are_not_touched() {
    let name = r"\MICROSOFT\Windows\Copy";
    let pc = with_draft(name, draft(RunAs::System));
    let xml = pc.tasks[0].definition.ready().unwrap().xml.clone();
    let new = TaskDraft { enabled: false, ..draft(RunAs::System) };
    for change in [Change::EditTask(new), Change::DeleteTask] {
        assert_eq!(refused(&pc, name, change), Refusal::TaskOfWindows);
    }
    for change in [Change::CreateTask(draft(RunAs::Me)), Change::RestoreTask(xml)] {
        assert_eq!(refused(&pc, r"\Microsoft\Windows\New", change), Refusal::TaskOfWindows);
    }
    let offers = offers(&pc, &id(name));
    assert_eq!(offers.possible, [Change::RunTask, Change::DisableTask]);
    assert_eq!((offers.edit, offers.refused), (false, vec![Refusal::TaskOfWindows]));
}

#[test]
fn what_is_offered() {
    let mut pc = with_draft(r"\Copy", draft(RunAs::Me));
    let all = Offers {
        possible: vec![Change::RunTask, Change::DisableTask, Change::DeleteTask],
        edit: true,
        ..Default::default()
    };
    assert_eq!(offers(&pc, &id(r"\Copy")), all);
    change_definition(&mut pc, |task| task.draft = Err(Uneditable::OtherAction));
    let refused = vec![Refusal::Uneditable(Uneditable::OtherAction)];
    assert_eq!(offers(&pc, &id(r"\Copy")), Offers { edit: false, refused, ..all });
}

#[test]
fn tasks_of_others_have_a_warning() {
    let mut pc = with_draft(r"\Copy", draft(RunAs::Me));
    let edited = TaskDraft { enabled: false, ..draft(RunAs::Me) };
    let texts = |pc: &Snapshot, change| {
        let plan = ask(pc, &pc.tasks[0].path.0, change).unwrap();
        (plan.warnings, plan.notes)
    };
    change_definition(&mut pc, |task| task.author = "Contoso Ltd".into());
    let (warnings, notes) = texts(&pc, Change::DeleteTask);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(notes[0].contains("“Contoso Ltd”"), "{notes:?}");

    let origin = Origin::ThirdParty("Contoso".into());
    change(&mut pc, |task| {
        task.provenance = Loadable::Ready(Provenance { origin, file: r"C:\Tools\copy.exe".into() });
    });
    let (warnings, _) = texts(&pc, Change::DeleteTask);
    assert!(warnings[0].contains("“Contoso”") && warnings[0].contains("make the task again"), "{warnings:?}");
    let (warnings, _) = texts(&pc, Change::EditTask(edited));
    assert!(warnings[0].contains("may stop updating"), "{warnings:?}");

    // The history knows who made it.
    let time = LocalTime { year: 2026, month: 12, day: 24, hour: 9, minute: 5 };
    let record = |id, command, undoes| Record {
        id,
        time,
        name: "Copy".into(),
        commands: vec![command],
        outcome: Outcome::Done,
        undoes,
    };
    let create = || Command::CreateTask { path: path(r"\Copy"), draft: draft(RunAs::Me) };
    let delete = || Command::DeleteTask { path: path(r"\Copy"), was: None, xml: "".into() };
    let restore = || Command::RestoreTask { path: path(r"\Copy"), xml: "".into() };
    let mut is_mine = |records: Vec<Record>| {
        pc.changes.history = Arc::new(History { records, unreadable: 0 });
        texts(&pc, Change::DeleteTask).0.is_empty()
    };
    assert!(is_mine(vec![record(1, create(), None)]));
    assert!(!is_mine(vec![record(1, create(), None), record(2, delete(), None)]), "this is another one");
    assert!(is_mine(vec![
        record(1, create(), None),
        record(2, delete(), None),
        record(3, restore(), Some(2))
    ]));
    assert!(!is_mine(vec![record(1, delete(), None), record(2, create(), Some(1))]), "it was of a program");
    let failed = Record { outcome: Outcome::NotDone, ..record(1, create(), None) };
    assert!(!is_mine(vec![failed]));

    let pc = with_draft(r"\Microsoft\Office\Update", draft(RunAs::Me));
    let (warnings, _) = texts(&pc, Change::DeleteTask);
    assert!(warnings[0].contains("programs of Microsoft"), "{warnings:?}");
}

#[test]
fn a_run_in_progress_goes_on() {
    let mut pc = with_draft(r"\Copy", draft(RunAs::Me));
    change(&mut pc, |task| {
        let Loadable::Ready(status) = &mut task.status else { panic!("it is ready") };
        status.state = TaskState::Running;
    });
    let plan = ask(&pc, r"\Copy", Change::DeleteTask).unwrap();
    assert!(plan.notes.contains(&"The run in progress goes on.".to_owned()), "{:?}", plan.notes);
}

#[test]
fn a_definition_changes_alone() {
    let pc = with_draft(r"\Copy", draft(RunAs::Me));
    let plan = |changes: &[Change]| crate::change::plan(&pc, &id(r"\Copy"), changes);
    assert_eq!(plan(&[Change::DisableTask, Change::DeleteTask]), Err(Refusal::Invalid));
    assert_eq!(plan(&[Change::DeleteTask, Change::DeleteTask]), Err(Refusal::Invalid));
    let service = EntryId::Service(crate::model::ServiceName("A".into()));
    assert_eq!(crate::change::plan(&pc, &service, &[Change::DeleteTask]), Err(Refusal::Invalid));
}

#[test]
fn a_request_has_to_say_what_is_there_now() {
    let old = draft(RunAs::System);
    let pc = with_draft(r"\Copy", old.clone());
    let xml = pc.tasks[0].definition.ready().unwrap().xml.clone();
    let new = TaskDraft { enabled: false, ..old.clone() };
    let edit = |from: &TaskDraft, to: &TaskDraft| {
        verify(&pc, &[Command::EditTask { path: path(r"\Copy"), from: from.clone(), to: to.clone() }])
    };
    assert_eq!(edit(&old, &new), Ok(()));
    let invented = TaskDraft { description: "Invented".into(), ..old.clone() };
    assert_eq!(edit(&invented, &new), Err(Refusal::Different));
    assert_eq!(edit(&draft(RunAs::Me), &draft(RunAs::Me)), Err(Refusal::Invalid));
    let delete = |was, xml| verify(&pc, &[Command::DeleteTask { path: path(r"\Copy"), was, xml }]);
    assert_eq!(delete(Some(old.clone()), xml.clone()), Ok(()));
    assert_eq!(delete(None, xml.clone()), Err(Refusal::Different));
    assert_eq!(delete(Some(invented), xml), Err(Refusal::Different));
    assert_eq!(delete(Some(old.clone()), "<Task/>".into()), Err(Refusal::Different));
    let create = Command::CreateTask { path: path(r"\New"), draft: old };
    assert_eq!(verify(&pc, std::slice::from_ref(&create)), Ok(()));
    assert_eq!(verify(&pc, &[create.clone(), create]), Err(Refusal::Invalid));
}

#[test]
fn the_history_says_it_in_a_few_words() {
    let create = Command::CreateTask { path: path(r"\Copy"), draft: draft(RunAs::System) };
    assert_eq!(create.describe(), r"Created, to run C:\Tools\copy.exe with arguments as: Local System");
    let delete = Command::DeleteTask { path: path(r"\Copy"), was: None, xml: "".into() };
    assert_eq!(delete.describe(), "Deleted");
}

fn on_event(log: &str, id: Option<u16>, run_as: RunAs) -> TaskDraft {
    let question = EventQuestion::Kind(EventKind::new(log, "", id));
    let mut draft = draft(run_as);
    draft.starts[0].schedule = Schedule::Event(EventStart::new(question));
    draft
}

fn with_values(mut draft: TaskDraft, names: &[&str]) -> TaskDraft {
    let Schedule::Event(event) = &mut draft.starts[0].schedule else { panic!("it is an event") };
    let value = |name: &&str| EventValue { name: (*name).into(), query: "Event/System/EventID".into() };
    event.values = names.iter().map(value).collect();
    draft
}

#[test]
fn who_can_start_a_task_with_an_event() {
    let everybody = "Every program can write in ";
    let maybe = "If every program can write in ";
    for (log, warning) in [
        ("System", None),
        ("security", None),
        ("Application", Some(everybody)),
        ("Setup", Some(everybody)),
        (TASK_HISTORY, Some(everybody)),
        ("Contoso/Admin", Some(maybe)),
    ] {
        for run_as in RunAs::ALL {
            let plan =
                ask(&pc(vec![]), r"\Copy", Change::CreateTask(on_event(log, Some(7), run_as))).unwrap();
            let warning = warning.filter(|_| run_as.has_full_rights());
            for text in [everybody, maybe] {
                let is_there = plan.warnings.iter().any(|found| found.starts_with(text));
                assert_eq!(is_there, warning == Some(text), "{log} {run_as:?}: {:?}", plan.warnings);
            }
            assert!(names(&plan, 1)[0].starts_with(&format!("On an event of the log “{log}”, number 7")));
        }
    }
    let mut written = on_event("System", None, RunAs::System);
    let question = EventQuestion::Written("<QueryList>...</QueryList>".into());
    written.starts[0].schedule = Schedule::Event(EventStart::new(question));
    written.starts.push(written.starts[0].clone());
    let plan = ask(&pc(vec![]), r"\Copy", Change::CreateTask(written)).unwrap();
    let count = plan.warnings.iter().filter(|text| text.starts_with(maybe)).count();
    assert_eq!(count, 1, "the same thing is said once: {:?}", plan.warnings);
}

#[test]
fn events_that_are_too_many() {
    let warnings = |log, id| {
        let change = Change::CreateTask(on_event(log, id, RunAs::Me));
        ask(&pc(vec![]), r"\Copy", change).unwrap().warnings
    };
    assert!(warnings("System", Some(7)).is_empty());
    assert!(warnings("System", None)[0].contains("thousands of times"));
    assert!(warnings(TASK_HISTORY, Some(201))[0].contains("it could start itself"));
}

#[test]
fn values_of_an_event_only_stay() {
    let old = with_values(on_event("Application", Some(7), RunAs::Me), &["Text", "Number"]);
    assert_eq!(
        refused(&pc(vec![]), r"\New", Change::CreateTask(old.clone())),
        Refusal::Flaw(Flaw::EventValues)
    );
    let mut pc = with_draft(r"\Copy", old.clone());

    let renamed = TaskDraft { description: "Copies".into(), ..old.clone() };
    let plan = ask(&pc, r"\Copy", Change::EditTask(renamed)).unwrap();
    let text =
        "It gives to its program these values of the event, chosen by whoever writes it: Text, Number.";
    assert!(plan.notes.iter().any(|note| note.starts_with(text)), "{:?}", plan.notes);
    assert!(is_undoable(&plan.commands[0]));

    // Not on another start, nor on two.
    let other = with_values(on_event("Application", Some(7), RunAs::Me), &["Number"]);
    let mut twice = old.clone();
    twice.starts.push(old.starts[0].clone());
    for wrong in [other, twice] {
        assert_eq!(refused(&pc, r"\Copy", Change::EditTask(wrong)), Refusal::Flaw(Flaw::EventValues));
    }

    // They can go away, but not come back.
    let without = on_event("Application", Some(7), RunAs::Me);
    let plan = ask(&pc, r"\Copy", Change::EditTask(without)).unwrap();
    assert!(names(&plan, 0)[0].contains("giving these values of the event to its program: Text, Number"));
    assert!(
        plan.notes.iter().any(|note| note.starts_with("This cannot be undone from here.")),
        "{:?}",
        plan.notes
    );
    assert!(!is_undoable(&plan.commands[0]));
    let deleted = ask(&pc, r"\Copy", Change::DeleteTask).unwrap();
    assert!(is_undoable(&deleted.commands[0]), "Windows writes an ordinary one again as it was");
    execute(&mut pc, &plan.commands);
    assert_eq!(undo(&pc, &plan.commands), Err(Refusal::Flaw(Flaw::EventValues)));

    let full = with_values(on_event("Application", Some(7), RunAs::System), &["Text"]);
    let pc = with_draft(r"\Copy", full.clone());
    let plan = ask(&pc, r"\Copy", Change::EditTask(TaskDraft { enabled: false, ..full })).unwrap();
    assert!(
        plan.warnings.iter().any(|warning| warning.contains("whoever writes it: Text.")),
        "{:?}",
        plan.warnings
    );
    let plan = ask(&pc, r"\Copy", Change::DeleteTask).unwrap();
    assert!(
        plan.warnings.iter().any(|warning| warning.contains("values of the event")),
        "{:?}",
        plan.warnings
    );
    assert!(plan.commands[0].asks_user() && !is_undoable(&plan.commands[0]));
}
