use super::*;
use crate::model::{
    Action, LastResult, Provenance, Recovery, ServiceStatus, ServiceTrigger, ServiceTriggerKind,
    TaskDefinition, TaskStatus, Trigger, TriggerKind,
};
use StartType::{Automatic, Disabled, Manual};

/// An invented PC. `needs` is written with a different case on purpose.
fn service(name: &str, running: bool, start_type: StartType, needs: &[&str]) -> Service {
    let needs = needs.iter().map(|name| Dependency::Service(ServiceName(name.to_uppercase().into())));
    Service {
        status: ServiceStatus {
            name: ServiceName(name.into()),
            display_name: format!("The {name}").into(),
            state: if running { ServiceState::Running } else { ServiceState::Stopped },
            pid: None,
            failure: None,
            accepts_stop: running,
            is_user_copy: false,
        },
        config: Loadable::Ready(ServiceConfig {
            english: Default::default(),
            start_type,
            triggers: Vec::new(),
            account: String::new(),
            command: String::new(),
            depends_on: needs.collect(),
            recovery: Loadable::Ready(Recovery::default()),
            protected: Loadable::Ready(false),
            shares_process: false,
            description: Loadable::Pending,
        }),
        provenance: Loadable::Pending,
    }
}

fn pc(services: Vec<Service>) -> Snapshot {
    Snapshot { services: services.into_iter().map(Arc::new).collect(), ..Default::default() }
}

fn change(pc: &mut Snapshot, name: &str, change: impl FnOnce(&mut Service)) {
    let service = pc.services.iter_mut().find(|service| &*service.status.name.0 == name).unwrap();
    change(Arc::make_mut(service));
}

fn config(service: &mut Service) -> &mut ServiceConfig {
    let Loadable::Ready(config) = &mut service.config else { panic!("no configuration") };
    config
}

fn id(name: &str) -> EntryId {
    EntryId::Service(ServiceName(name.into()))
}

fn list(names: &[&str]) -> Vec<ServiceName> {
    names.iter().map(|name| ServiceName((*name).into())).collect()
}

fn ask(pc: &Snapshot, name: &str, changes: &[Change]) -> Result<Plan, Refusal> {
    plan(pc, &id(name), changes)
}

/// D needs C, which needs B and A; B needs A. E needs A and is stopped.
fn chain() -> Snapshot {
    pc(vec![
        service("A", true, Automatic, &[]),
        service("B", true, Manual, &["A"]),
        service("C", true, Manual, &["A", "B"]),
        service("D", true, Manual, &["C"]),
        service("E", false, Manual, &["A"]),
    ])
}

/// Does what the commands say, as the program with administrator rights will do, and checks that Windows would accept
/// each step.
fn execute(pc: &mut Snapshot, commands: &[Command]) {
    let running = |pc: &Snapshot, name: &ServiceName| {
        let found = pc.services.iter().find(|service| key(&service.status.name) == key(name));
        // What is not a service is a driver, already running.
        found.is_none_or(|service| service.status.state == ServiceState::Running)
    };
    let start = |pc: &mut Snapshot, name: &ServiceName| {
        let found = pc.services.iter().find(|service| service.status.name == *name).unwrap().clone();
        assert!(!is_disabled(&found), "{name} is disabled");
        assert!(needs(found.config.ready().unwrap()).all(|needed| running(pc, needed)), "{name}");
        change(pc, &name.0, |service| service.status.state = ServiceState::Running);
        change(pc, &name.0, |service| service.status.accepts_stop = true);
    };
    let stop = |pc: &mut Snapshot, name: &ServiceName| {
        for other in pc.services.iter().filter(|other| running(pc, &other.status.name)) {
            let mut needs = needs(other.config.ready().unwrap());
            assert!(!needs.any(|needed| key(needed) == key(name)), "{name} is used by {}", other.status.name);
        }
        change(pc, &name.0, |service| service.status.state = ServiceState::Stopped);
    };
    for command in commands {
        match command {
            Command::StartService { name, needs, then } => {
                needs.iter().chain([name]).chain(then).for_each(|name| start(pc, name));
            }
            Command::StopService { name, dependents } => {
                dependents.iter().chain([name]).for_each(|name| stop(pc, name));
            }
            Command::RestartService { name, dependents } => {
                dependents.iter().chain([name]).for_each(|name| stop(pc, name));
                [name].into_iter().chain(dependents.iter().rev()).for_each(|name| start(pc, name));
            }
            Command::SetStartType { name, from, to } => change(pc, &name.0, |service| {
                assert_eq!(config(service).start_type, *from);
                config(service).start_type = *to;
            }),
            Command::SetOnFailure { name, from, to } => change(pc, &name.0, |service| {
                let Loadable::Ready(recovery) = &mut config(service).recovery else { panic!() };
                assert_eq!(recovery.on_failure, *from);
                recovery.on_failure = to.clone();
            }),
            Command::SetAccount { name, from, to } => change(pc, &name.0, |service| {
                assert_eq!(config(service).account, *from);
                config(service).account = to.clone();
            }),
            _ => panic!("not for services"),
        }
    }
}

#[test]
fn stopping_reaches_everything_that_depends_on_it() {
    let mut pc = chain();
    let plan = ask(&pc, "A", &[Change::Stop]).unwrap();
    assert_eq!(
        plan.commands,
        [Command::StopService { name: ServiceName("A".into()), dependents: list(&["D", "C", "B"]) }],
        "E is already stopped"
    );
    assert_eq!(plan.effects[0].names, ["The D".into(), "The C".into(), "The B".into()]);
    assert_eq!(plan.title(), "Stop “The A”?");
    assert_eq!(plan.confirm(), "Stop 4 services");
    assert!(plan.notes[0].contains("starts automatically"), "{:?}", plan.notes);
    assert_eq!(plan.also, Some(Change::SetStartType(Manual)));
    assert!(plan.warnings.is_empty());
    execute(&mut pc, &plan.commands);
    assert!(pc.services.iter().all(|service| service.status.state == ServiceState::Stopped));

    let plan = ask(&chain(), "D", &[Change::Stop]).unwrap();
    assert_eq!((plan.confirm().as_str(), plan.effects.len(), plan.also), ("Stop", 0, None));
}

#[test]
fn every_change_can_be_executed_and_undone() {
    let all: Vec<Vec<Change>> = vec![
        vec![Change::Stop],
        vec![Change::Restart],
        vec![Change::SetStartType(Manual)],
        vec![Change::SetStartType(Disabled)],
        vec![Change::SetStartType(Manual), Change::Stop],
        vec![Change::Stop, Change::SetStartType(Disabled)],
    ];
    for changes in all {
        for name in ["A", "B", "C", "D"] {
            let mut pc = chain();
            let Ok(plan) = ask(&pc, name, &changes) else { continue };
            execute(&mut pc, &plan.commands);
            let undo = undo(&pc, &plan.commands).unwrap();
            assert_eq!(undo.is_none(), changes == [Change::Restart], "{changes:?} {name}");
            if let Some(undo) = undo {
                assert_eq!(undo.also, None);
                execute(&mut pc, &undo.commands);
            }
            let before = chain();
            assert_eq!(pc.services, before.services, "{changes:?} {name}");
        }
    }
}

#[test]
fn two_changes_together() {
    let pc = chain();
    let both = ask(&pc, "D", &[Change::SetStartType(Disabled), Change::Stop]).unwrap();
    assert_eq!(both.title(), "Stop “The D” and disable it?");
    assert_eq!(both.confirm(), "Stop and disable");
    assert_eq!(both.also, None);
    let both = ask(&pc, "A", &[Change::Stop, Change::SetStartType(Manual)]).unwrap();
    assert_eq!(both.title(), "Stop “The A” and set it to manual?");
    assert_eq!(both.confirm(), "Stop 4 services and set to manual");
    assert!(!both.notes.iter().any(|note| note.contains("automatically")), "{:?}", both.notes);

    let mut pc = chain();
    change(&mut pc, "E", |service| config(service).start_type = Disabled);
    assert_eq!(ask(&pc, "E", &[Change::Start]), Err(Refusal::Disabled("The E".into())));
    let enable = ask(&pc, "E", &[Change::SetStartType(Automatic)]).unwrap();
    assert_eq!(enable.also, Some(Change::Start));
    let both = ask(&pc, "E", &[Change::Start, Change::SetStartType(Automatic)]).unwrap();
    assert_eq!(both.title(), "Set “The E” to automatic and start it?");
    execute(&mut pc, &both.commands);
}

#[test]
fn starting_brings_what_it_needs() {
    let mut pc = chain();
    for name in ["D", "C", "B", "A"] {
        change(&mut pc, name, |service| service.status.state = ServiceState::Stopped);
    }
    change(&mut pc, "A", |service| {
        config(service).depends_on =
            vec![Dependency::Service(ServiceName("Tcpip".into())), Dependency::Group("Net".into())];
    });
    let plan = ask(&pc, "C", &[Change::Start]).unwrap();
    assert_eq!(
        plan.commands,
        [Command::StartService { name: ServiceName("C".into()), needs: list(&["A", "B"]), then: Vec::new() }]
    );
    assert_eq!(plan.confirm(), "Start 3 services");
    execute(&mut pc.clone(), &plan.commands);
    change(&mut pc, "A", |service| config(service).start_type = Disabled);
    assert_eq!(ask(&pc, "C", &[Change::Start]), Err(Refusal::Disabled("The A".into())));
}

#[test]
fn services_that_windows_needs_are_not_touched() {
    let mut pc = pc(vec![
        service("RpcSs", true, Automatic, &[]),
        service("Base", true, Automatic, &[]),
        service("Power", true, Automatic, &["base"]),
    ]);
    for change in [Change::Stop, Change::Restart, Change::SetStartType(Manual)] {
        assert_eq!(ask(&pc, "RpcSs", &[change]), Err(Refusal::Essential));
    }
    assert_eq!(offers(&pc, &id("RpcSs")), Offers { refused: vec![Refusal::Essential], ..Default::default() });
    let reaches = Refusal::Reaches { name: "The Power".into(), essential: true };
    for refused in [Change::Stop, Change::Restart, Change::SetStartType(Disabled)] {
        assert_eq!(ask(&pc, "Base", &[refused]), Err(reaches.clone()));
    }
    assert!(ask(&pc, "Base", &[Change::SetStartType(Manual)]).is_ok());

    change(&mut pc, "Power", |service| service.status.name = ServiceName("Antivirus".into()));
    change(&mut pc, "Antivirus", |service| config(service).protected = Loadable::Ready(true));
    assert_eq!(ask(&pc, "Antivirus", &[Change::Stop]), Err(Refusal::Protected));
    let reaches = Refusal::Reaches { name: "The Power".into(), essential: false };
    assert_eq!(ask(&pc, "Base", &[Change::Stop]), Err(reaches));
}

#[test]
fn a_stopped_essential_service_can_be_started() {
    let pc = pc(vec![service("Schedule", false, Automatic, &[])]);
    assert_eq!(offers(&pc, &id("Schedule")).possible, [Change::Start]);
}

#[test]
fn warnings_name_the_consequence_even_for_the_others() {
    let mut pc = pc(vec![
        service("Base", true, Manual, &[]),
        service("Dhcp", true, Automatic, &["Base"]),
        service("Secret", true, Manual, &[]),
    ]);
    let dhcp = "Without “The Dhcp”, the PC can lose its network connection.";
    assert_eq!(ask(&pc, "Base", &[Change::Stop]).unwrap().warnings, [dhcp]);
    assert_eq!(ask(&pc, "Dhcp", &[Change::SetStartType(Manual)]).unwrap().warnings, [dhcp]);
    let delayed = Change::SetStartType(StartType::AutomaticDelayed);
    assert!(ask(&pc, "Dhcp", &[delayed]).unwrap().warnings.is_empty(), "it still starts");

    change(&mut pc, "Secret", |service| service.config = Loadable::Denied);
    let notes = ask(&pc, "Base", &[Change::SetStartType(Disabled)]).unwrap().notes;
    assert!(notes[0].starts_with("1 service could not be read"), "{notes:?}");
    assert_eq!(ask(&pc, "Secret", &[Change::Stop]), Err(Refusal::NotKnown));

    change(&mut pc, "Dhcp", |service| {
        let provenance = Provenance { origin: Origin::Windows, file: "".into() };
        service.provenance = Loadable::Ready(provenance);
        service.status.name = ServiceName("Small".into());
    });
    let warnings = ask(&pc, "Small", &[Change::SetStartType(Disabled)]).unwrap().warnings;
    assert!(warnings[0].starts_with("It is part of Windows"), "{warnings:?}");
}

#[test]
fn what_is_not_known_is_not_guessed() {
    let mut pc = chain();
    change(&mut pc, "E", |service| service.config = Loadable::Pending);
    assert_eq!(ask(&pc, "D", &[Change::Stop]), Err(Refusal::StillReading), "E could need it");
    assert_eq!(ask(&pc, "D", &[Change::SetStartType(Disabled)]), Err(Refusal::StillReading));
    assert_eq!(ask(&pc, "E", &[Change::Start]), Err(Refusal::StillReading));
    assert_eq!(ask(&pc, "Nobody", &[Change::Start]), Err(Refusal::Gone));

    let mut pc = chain();
    change(&mut pc, "D", |service| service.status.accepts_stop = false);
    assert_eq!(ask(&pc, "A", &[Change::Stop]), Err(Refusal::CannotBeStopped("The D".into())));
    change(&mut pc, "D", |service| service.status.state = ServiceState::Stopping);
    assert_eq!(ask(&pc, "A", &[Change::Stop]), Err(Refusal::Busy("The D".into())));
    change(&mut pc, "D", |service| service.status.state = ServiceState::Unknown);
    assert_eq!(ask(&pc, "A", &[Change::Stop]), Err(Refusal::NotKnown));
    change(&mut pc, "D", |service| config(service).start_type = StartType::Unknown);
    assert_eq!(ask(&pc, "D", &[Change::SetStartType(Manual)]), Err(Refusal::NotKnown));
}

#[test]
fn a_restart_must_be_able_to_start_everything_again() {
    let mut pc = chain();
    change(&mut pc, "C", |service| config(service).start_type = Disabled);
    assert_eq!(ask(&pc, "A", &[Change::Restart]), Err(Refusal::Disabled("The C".into())));
    assert_eq!(ask(&pc, "C", &[Change::Restart]), Err(Refusal::Disabled("The C".into())));
    assert!(ask(&pc, "A", &[Change::Stop]).is_ok());
}

#[test]
fn services_that_need_each_other_in_a_circle() {
    let pc = pc(vec![service("A", true, Manual, &["B", "A"]), service("B", true, Manual, &["A"])]);
    let plan = ask(&pc, "A", &[Change::Stop]).unwrap();
    assert_eq!(plan.effects[0].names, ["The B".into()]);
}

#[test]
fn copies_made_for_a_user_and_triggers() {
    let mut pc = chain();
    change(&mut pc, "D", |service| {
        service.status.is_user_copy = true;
        config(service).start_type = Automatic;
        let trigger = ServiceTrigger { kind: ServiceTriggerKind::Device, starts: true };
        config(service).triggers = vec![trigger, trigger];
    });
    let offers = offers(&pc, &id("D"));
    assert_eq!(offers.possible, [Change::Stop, Change::Restart]);
    assert_eq!(offers.refused, [Refusal::UserCopy]);
    let plan = ask(&pc, "D", &[Change::Stop]).unwrap();
    assert_eq!(plan.also, None, "its start type cannot be changed");
    assert_eq!(plan.notes[1], "Windows starts it again when a device is connected.");
}

#[test]
fn a_request_is_accepted_only_if_it_says_what_would_happen_now() {
    let stop = |dependents: &[&str]| Command::StopService {
        name: ServiceName("A".into()),
        dependents: list(dependents),
    };
    let pc = chain();
    assert_eq!(verify(&pc, &[stop(&["D", "C", "B"])]), Ok(()));
    assert_eq!(verify(&pc, &[stop(&["D", "C"])]), Err(Refusal::AlsoAffects("B".into())));
    assert_eq!(verify(&pc, &[stop(&["D", "C", "B", "E"])]), Err(Refusal::Different));
    assert_eq!(verify(&pc, &[stop(&["B", "C", "D"])]), Err(Refusal::Different), "the order matters");
    let set = |name: &str, from, to| Command::SetStartType { name: ServiceName(name.into()), from, to };
    assert_eq!(verify(&pc, &[set("A", Automatic, Manual)]), Ok(()));
    assert_eq!(verify(&pc, &[set("A", Manual, Disabled)]), Err(Refusal::Different));
    assert_eq!(verify(&pc, &[set("A", Automatic, StartType::Boot)]), Err(Refusal::NotKnown));
    assert_eq!(verify(&pc, &[]), Err(Refusal::Invalid));
    assert_eq!(verify(&pc, &[stop(&["D", "C", "B"]), set("B", Manual, Disabled)]), Err(Refusal::Invalid));
    let twice = [set("A", Automatic, Manual), set("A", Automatic, Manual)];
    assert!(verify(&pc, &twice).is_err());
    let essential = Command::StopService { name: ServiceName("RpcSs".into()), dependents: vec![] };
    let with_rpc = super::tests::pc(vec![service("RpcSs", true, Automatic, &[])]);
    assert_eq!(verify(&with_rpc, &[essential]), Err(Refusal::Essential));

    // An undo, which also starts the dependents again.
    let mut stopped = chain();
    execute(&mut stopped, &[stop(&["D", "C", "B"])]);
    let undo = undo(&stopped, &[stop(&["D", "C", "B"])]).unwrap().unwrap();
    assert_eq!(verify(&stopped, &undo.commands), Ok(()));
}

#[test]
fn an_undo_does_not_overwrite_later_changes() {
    let mut pc = chain();
    let commands = ask(&pc, "A", &[Change::Stop, Change::SetStartType(Manual)]).unwrap().commands;
    assert_eq!(undo(&pc, &commands), Err(Refusal::NothingToDo), "it was never executed");
    execute(&mut pc, &commands);
    change(&mut pc, "C", |service| config(service).start_type = Disabled);
    let plan = undo(&pc, &commands).unwrap().unwrap();
    let Command::StartService { then, .. } = &plan.commands[1] else { panic!("{:?}", plan.commands) };
    assert_eq!(then, &list(&["B"]), "C was disabled in the meantime, and D needs it");
    execute(&mut pc.clone(), &plan.commands);
    change(&mut pc, "A", |service| config(service).start_type = Disabled);
    assert_eq!(undo(&pc, &commands), Err(Refusal::ChangedSince));
    pc.services.clear();
    assert_eq!(undo(&pc, &commands), Err(Refusal::Gone));
}

fn task(state: TaskState) -> (Snapshot, EntryId) {
    let path = TaskPath(r"\Contoso\Report".into());
    let task = Task {
        path: path.clone(),
        status: Loadable::Ready(TaskStatus {
            state,
            last_run: None,
            last_result: LastResult::Success,
            next_run: None,
        }),
        definition: Loadable::Ready(TaskDefinition {
            description: String::new(),
            author: String::new(),
            hidden: false,
            account: "SYSTEM".into(),
            elevated: true,
            triggers: vec![Trigger::new(TriggerKind::SignIn)],
            actions: vec![Action::Program { command: "report.exe".into(), arguments: "/all".into() }],
            draft: Err(Uneditable::OtherAccount),
            kept: Vec::new(),
            is_ordinary: false,
            xml: "<Task/>".into(),
        }),
        provenance: Loadable::Ready(Provenance { origin: Origin::Windows, file: "".into() }),
    };
    (Snapshot { tasks: vec![Arc::new(task)], ..Default::default() }, EntryId::Task(path))
}

#[test]
fn tasks() {
    let possible = |state| {
        let (pc, id) = task(state);
        offers(&pc, &id).possible
    };
    assert_eq!(possible(TaskState::Ready), [Change::RunTask, Change::DisableTask, Change::DeleteTask]);
    assert_eq!(possible(TaskState::Running), [Change::StopTask, Change::DisableTask, Change::DeleteTask]);
    assert_eq!(possible(TaskState::Disabled), [Change::EnableTask, Change::DeleteTask]);
    assert_eq!(possible(TaskState::Unknown), []);

    let (ready, id) = task(TaskState::Ready);
    let run = plan(&ready, &id, &[Change::RunTask]).unwrap();
    assert_eq!(run.title(), "Run “Report” now?");
    assert_eq!(run.effects[0].names, ["report.exe /all".into()]);
    assert_eq!(undo(&ready, &run.commands), Ok(None));

    let disable = plan(&ready, &id, &[Change::DisableTask]).unwrap();
    assert!(disable.warnings[0].starts_with("It is part of Windows"));
    assert_eq!(undo(&ready, &disable.commands), Err(Refusal::NothingToDo));
    let (disabled, _) = task(TaskState::Disabled);
    assert_eq!(is_in_place(&disabled, &disable.commands[0]), Some(true));
    assert_eq!(is_in_place(&ready, &disable.commands[0]), Some(false));
    assert_eq!(undo(&disabled, &disable.commands).unwrap().unwrap().changes, [Change::EnableTask]);
    let mut unread = ready.clone();
    Arc::make_mut(&mut unread.tasks[0]).status = Loadable::Denied;
    assert_eq!(plan(&unread, &id, &[Change::RunTask]), Err(Refusal::NotKnown));
    assert_eq!(plan(&ready, &id, &[Change::Stop]), Err(Refusal::NothingToDo));
}

fn on_failure(actions: &[(RecoveryAction, u32)], forget_after: Option<u32>) -> OnFailure {
    OnFailure { actions: actions.to_vec(), forget_after, on_errors: false }
}

#[test]
fn what_happens_if_it_fails() {
    use RecoveryAction::{Nothing, Restart, RestartPc, RunCommand, Unknown};
    let mut pc = chain();
    let to = on_failure(&[(Restart, 60_000), (Nothing, 0)], Some(86_400));
    let recovery = ask(&pc, "A", &[Change::SetOnFailure(to.clone())]).unwrap();
    assert_eq!(recovery.title(), "Change what happens if “The A” fails?");
    assert_eq!(recovery.confirm(), "Change recovery");
    assert_eq!(
        recovery.effects[0].names,
        ["Failure 1: restart it after 1 min".into(), "Then always: nothing".into()]
    );
    assert_eq!(recovery.notes[1], "After 1 day without failures, it starts from the first again.");
    assert_eq!(recovery.warnings, Vec::<String>::new());

    // Together with the start type, and back.
    let before = pc.clone();
    let both = [Change::SetOnFailure(to.clone()), Change::SetStartType(Disabled)];
    let plan = ask(&pc, "A", &both).unwrap();
    assert_eq!(plan.commands.len(), 2);
    assert_eq!(verify(&pc, &plan.commands), Ok(()));
    assert_eq!(is_in_place(&pc, &recovery.commands[0]), Some(false));
    execute(&mut pc, &plan.commands);
    assert_eq!(is_in_place(&pc, &recovery.commands[0]), Some(true));
    let back = undo(&pc, &plan.commands).unwrap().unwrap();
    assert_eq!(verify(&pc, &back.commands), Ok(()));
    let mut undone = pc.clone();
    execute(&mut undone, &back.commands);
    assert_eq!(undone.services, before.services);
    assert_eq!(undo(&undone, &plan.commands), Err(Refusal::NothingToDo));
    // Somebody else changed it in the meantime.
    let mut other = pc.clone();
    let pc_restarts = on_failure(&[(RestartPc, 0)], None);
    change(&mut other, "A", |service| {
        config(service).recovery =
            Loadable::Ready(Recovery { on_failure: pc_restarts.clone(), command: String::new() });
    });
    assert_eq!(undo(&other, &recovery.commands), Err(Refusal::ChangedSince));

    // Restarting the PC is not a small thing.
    let plan = ask(&pc, "A", &[Change::SetOnFailure(pc_restarts.clone())]).unwrap();
    assert!(plan.warnings[0].contains("the PC restarts by itself"), "{:?}", plan.warnings);
    assert!(plan.notes[0].contains("will not start it again"), "{:?}", plan.notes);

    // Requests that the app does not make.
    let refused = |pc: &Snapshot, to: OnFailure| ask(pc, "A", &[Change::SetOnFailure(to)]).unwrap_err();
    assert_eq!(refused(&pc, to), Refusal::NothingToDo);
    assert_eq!(refused(&pc, on_failure(&[(RunCommand, 0)], None)), Refusal::Invalid, "it has no command");
    assert_eq!(refused(&pc, on_failure(&[(Unknown, 0)], None)), Refusal::Invalid);
    assert_eq!(refused(&pc, on_failure(&[(Restart, 0); 33], None)), Refusal::Invalid);
    assert_eq!(refused(&pc, on_failure(&[], Some(5))), Refusal::Invalid);
    let forged =
        Command::SetOnFailure { name: ServiceName("A".into()), from: OnFailure::default(), to: pc_restarts };
    assert_eq!(verify(&pc, &[forged]), Err(Refusal::Different), "a wrong starting point");
}

#[test]
fn when_what_happens_if_it_fails_cannot_be_changed() {
    use RecoveryAction::{Restart, RunCommand, Unknown};
    let mut pc = pc(vec![service("RpcSs", true, Automatic, &[]), service("X", true, Manual, &[])]);
    let ask = |pc: &Snapshot, name: &str| {
        plan(pc, &id(name), &[Change::SetOnFailure(on_failure(&[(Restart, 0)], None))]).map(|_| ())
    };
    let set = |pc: &mut Snapshot, recovery: Loadable<Recovery>| {
        change(pc, "X", |service| config(service).recovery = recovery);
    };
    assert_eq!(ask(&pc, "RpcSs"), Err(Refusal::Essential));
    assert!(!offers(&pc, &id("RpcSs")).on_failure);
    assert!(offers(&pc, &id("X")).on_failure);
    let unknown = Recovery { on_failure: on_failure(&[(Unknown, 0)], None), command: String::new() };
    for (recovery, refusal) in [
        (Loadable::Pending, Refusal::StillReading),
        (Loadable::Denied, Refusal::NotKnown),
        (Loadable::Ready(unknown), Refusal::NotKnown),
    ] {
        set(&mut pc, recovery);
        assert_eq!(ask(&pc, "X"), Err(refusal));
        assert!(!offers(&pc, &id("X")).on_failure);
    }
    // The command that it already has can be kept, moved or removed.
    set(
        &mut pc,
        Loadable::Ready(Recovery {
            on_failure: on_failure(&[(RunCommand, 0)], None),
            command: "a.exe".into(),
        }),
    );
    let moved = Change::SetOnFailure(on_failure(&[(Restart, 0), (RunCommand, 0)], None));
    let plan = plan(&pc, &id("X"), &[moved]).unwrap();
    assert_eq!(plan.effects[0].names[1], "Then always: run a.exe".into());
    change(&mut pc, "X", |service| service.status.is_user_copy = true);
    assert_eq!(ask(&pc, "X"), Err(Refusal::UserCopy));
}

#[test]
fn another_account() {
    let mut pc = chain();
    let to = |account: &str| [Change::SetAccount(account.into())];
    let plan = ask(&pc, "E", &to(r".\Ann")).unwrap();
    assert_eq!(plan.title(), "Change the account of “The E”?");
    assert_eq!(plan.effects[0].names, [r"from Local System to .\Ann".into()]);
    assert!(plan.notes[1].contains(r"the password of .\Ann"), "{:?}", plan.notes);
    assert_eq!((plan.also, plan.warnings), (None, vec![]), "it is stopped");
    let plan = ask(&pc, "A", &to(r"NT AUTHORITY\LocalService")).unwrap();
    assert!(plan.notes[1].contains("confirm it again"));
    assert_eq!(plan.also, Some(Change::Restart));
    let with_restart = [&to(r"NT AUTHORITY\LocalService")[..], &[Change::Restart]].concat();
    let plan = ask(&pc, "A", &with_restart).unwrap();
    assert!(matches!(plan.commands[..], [Command::SetAccount { .. }, Command::RestartService { .. }]));
    assert_eq!(verify(&pc, &plan.commands), Ok(()));

    // All the properties together, and back.
    let failure = on_failure(&[(RecoveryAction::Restart, 0)], None);
    let all = [Change::SetStartType(Disabled), Change::SetOnFailure(failure), to(r".\Ann")[0].clone()];
    let before = pc.clone();
    let plan = ask(&pc, "A", &all).unwrap();
    assert!(
        matches!(plan.commands[0], Command::SetAccount { .. }),
        "the one that can be refused is the first"
    );
    assert_eq!(
        plan.title(),
        "Change the account of “The A”, disable it and change what happens if it fails?"
    );
    assert_eq!(verify(&pc, &plan.commands), Ok(()));
    let mut again = plan.commands.clone();
    again[1] = again[0].clone();
    assert!(verify(&pc, &again).is_err());
    execute(&mut pc, &plan.commands);
    assert_eq!(is_in_place(&pc, &plan.commands[0]), Some(true));
    let back = undo(&pc, &plan.commands).unwrap().unwrap();
    assert!(back.warnings[0].contains("anything on this PC"), "{:?}", back.warnings);
    assert!(back.notes.iter().any(|note| note.contains(r"the password of .\Ann will be needed")));
    let mut undone = pc.clone();
    execute(&mut undone, &back.commands);
    assert_eq!(undone.services, before.services);
    change(&mut pc, "A", |service| config(service).account = r".\Bob".into());
    assert_eq!(undo(&pc, &plan.commands[..1]), Err(Refusal::ChangedSince));
}

#[test]
fn accounts_that_cannot_be_changed() {
    let ask = |pc: &Snapshot, name: &str, to: &str| {
        plan(pc, &id(name), &[Change::SetAccount(to.into())]).map(|_| ()).unwrap_err()
    };
    let mut pc = pc(vec![service("RpcSs", true, Automatic, &[]), service("X", true, Manual, &[])]);
    assert_eq!(ask(&pc, "RpcSs", r".\Ann"), Refusal::Essential);
    assert_eq!(ask(&pc, "X", "localsystem"), Refusal::NothingToDo);
    for wrong in ["Ann", r"NT SERVICE\Other", r"NT AUTHORITY\Other", ".\\a\nb"] {
        assert_eq!(ask(&pc, "X", wrong), Refusal::Invalid, "{wrong:?}");
    }
    change(&mut pc, "X", |service| config(service).account = r"NT SERVICE\Other".into());
    assert_eq!(ask(&pc, "X", r".\Ann"), Refusal::NotKnown, "it could not be put back");
    change(&mut pc, "X", |service| config(service).shares_process = true);
    assert_eq!(ask(&pc, "X", r".\Ann"), Refusal::SharesProcess);
    assert_eq!(can_set_account(&pc, &id("X")), Err(Refusal::SharesProcess));
    change(&mut pc, "X", |service| service.status.is_user_copy = true);
    assert_eq!(ask(&pc, "X", r".\Ann"), Refusal::UserCopy);
}
