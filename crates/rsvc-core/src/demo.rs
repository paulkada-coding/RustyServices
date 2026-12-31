//! Invented entries for the tests: they do not depend on what is installed on the PC.

use crate::{
    model::*,
    source::Problem,
    startup::{StartupEntry, StartupId, StartupPlace, StartupState},
    task_draft::{Program, RunAs, Schedule, Start, TaskDraft, TaskOptions, Uneditable},
    time::LocalTime,
    words,
};
use std::sync::Arc;

const SUBJECTS: [&str; 6] = ["Example", "Contoso", "Fabrikam", "Northwind", "Printer", "Backup"];
const SERVICES: [&str; 4] = ["Updater", "Sync Service", "Host", "Monitor"];
const TASKS: [&str; 4] = ["Nightly Cleanup", "Update Check", "Report", "Upload"];

pub struct Demo {
    snapshot: Snapshot,
    random: Random,
}

impl Demo {
    /// The same `seed` always gives the same entries and the same changes.
    pub fn new(services: usize, tasks: usize, seed: u64) -> Self {
        let mut random = Random(seed | 1);
        let done = Progress { listed: true, ..Default::default() };
        let snapshot = Snapshot {
            revision: 1,
            services: (0..services).map(|ix| Arc::new(invent_service(ix, &mut random))).collect(),
            tasks: (0..tasks).map(|ix| Arc::new(invent_task(ix, &mut random))).collect(),
            startup: Vec::new(),
            processes: Loadable::Pending,
            origins_progress: Progress::default(),
            services_progress: done.clone(),
            tasks_progress: done.clone(),
            logs: Vec::new(),
            read_logs: Vec::new(),
            startup_progress: done,
            changes: Changes::default(),
            own: Own::default(),
            recorded: None,
        };
        Self { snapshot, random }
    }

    /// Adds startup apps, some for each place.
    pub fn with_startup(mut self, count: usize) -> Self {
        let entries = (0..count).map(|ix| Arc::new(invent_startup(ix, &mut self.random)));
        self.snapshot.startup = entries.collect();
        self
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.clone()
    }

    /// Changes the state of about one entry in five, as a refresh of the real data could.
    pub fn tick(&mut self) {
        self.snapshot.revision += 1;
        for service in &mut self.snapshot.services {
            if self.random.below(5) == 0 {
                let status = &mut Arc::make_mut(service).status;
                (status.state, status.pid) = invent_state(&mut self.random);
                status.accepts_stop = status.state == ServiceState::Running;
            }
        }
        for task in &mut self.snapshot.tasks {
            if self.random.below(5) == 0 {
                Arc::make_mut(task).status = Loadable::Ready(invent_status(&mut self.random));
            }
        }
    }
}

fn invent_service(ix: usize, random: &mut Random) -> Service {
    let (state, pid) = invent_state(random);
    let start_type = random.pick(&[
        StartType::Automatic,
        StartType::AutomaticDelayed,
        StartType::Manual,
        StartType::Manual,
        StartType::Disabled,
    ]);
    Service {
        status: ServiceStatus {
            name: ServiceName(format!("DemoSvc{}", ix + 1).into()),
            display_name: format!("{} {} {}", random.pick(&SUBJECTS), random.pick(&SERVICES), ix + 1).into(),
            state,
            pid,
            failure: None,
            accepts_stop: state == ServiceState::Running,
            is_user_copy: false,
        },
        config: Loadable::Ready(ServiceConfig {
            english: Default::default(),
            start_type,
            triggers: if random.below(4) == 0 {
                vec![ServiceTrigger { kind: ServiceTriggerKind::Device, starts: true }]
            } else {
                Vec::new()
            },
            depends_on: Vec::new(),
            recovery: Loadable::Ready(Recovery::default()),
            protected: Loadable::Ready(false),
            shares_process: false,
            account: "LocalSystem".into(),
            command: format!(r"C:\Example\service{}.exe", ix + 1),
            description: Loadable::Ready("An invented service".into()),
        }),
        provenance: invent_provenance(random),
    }
}

fn invent_state(random: &mut Random) -> (ServiceState, Option<u32>) {
    if random.below(2) == 0 {
        (ServiceState::Running, Some(1000 + random.below(9000) as u32))
    } else {
        (ServiceState::Stopped, None)
    }
}

fn invent_task(ix: usize, random: &mut Random) -> Task {
    let folder = if random.below(2) == 0 { "" } else { r"\Contoso" };
    let kind =
        random.pick(&[TriggerKind::SignIn, TriggerKind::Daily, TriggerKind::Weekly, TriggerKind::Event]);
    Task {
        path: TaskPath(
            format!(r"{folder}\{} {} {}", random.pick(&SUBJECTS), random.pick(&TASKS), ix + 1).into(),
        ),
        status: Loadable::Ready(invent_status(random)),
        definition: Loadable::Ready(TaskDefinition {
            hidden: random.below(5) == 0,
            ..invent_definition(ix, kind)
        }),
        provenance: invent_provenance(random),
    }
}

/// The first ones can be edited, each with another account; after them, one for each reason not to. Then again.
fn invent_definition(ix: usize, kind: TriggerKind) -> TaskDefinition {
    let run_as = [RunAs::Me, RunAs::MeWithFullRights, RunAs::System].get(ix % 8).copied();
    let schedule = match kind {
        TriggerKind::Daily => Some(Schedule::Daily { every: 1 }),
        TriggerKind::Weekly => Some(Schedule::Weekly { every: 1, weekdays: vec![1, 4] }),
        TriggerKind::SignIn => Some(Schedule::SignIn { anyone: run_as == Some(RunAs::System) }),
        _ => None,
    };
    let start = schedule.map(|schedule| Start {
        from: schedule
            .has_time()
            .then(|| LocalTime { year: 2026, month: 12, day: 1, hour: 9, minute: 30 }.into()),
        schedule,
        enabled: true,
        until: None,
        repeat: None,
        delay: None,
        random_delay: None,
        time_limit: None,
    });
    let trigger = start.as_ref().map_or_else(|| Trigger::new(kind), words::as_trigger);
    let program =
        Program { command: r"C:\Example\task.exe".into(), arguments: "/run".into(), folder: String::new() };
    let mut actions =
        vec![Action::Program { command: program.command.clone(), arguments: program.arguments.clone() }];
    let draft = match (run_as, start, ix % 8) {
        (Some(run_as), Some(start), _) => Ok(TaskDraft {
            description: "An invented task".into(),
            enabled: true,
            run_as,
            starts: vec![start],
            program,
            options: TaskOptions::default(),
        }),
        (Some(_), None, _) => Err(Uneditable::OtherStart),
        (None, _, 3) => Err(Uneditable::Password),
        (None, _, 4) => Err(Uneditable::OtherAccount),
        (None, _, 5) => {
            actions.push(actions[0].clone());
            Err(Uneditable::SeveralActions)
        }
        (None, _, 6) => {
            actions = vec![Action::Component { class: "{00000000-0000-0000-0000-000000000000}".into() }];
            Err(Uneditable::OtherAction)
        }
        (None, ..) => Err(Uneditable::UnknownPart("Invented".into())),
    };
    let is_ordinary = run_as == Some(RunAs::Me);
    let logon = if is_ordinary { "InteractiveToken" } else { "Invented" };
    TaskDefinition {
        description: "An invented task".into(),
        author: "Contoso".into(),
        hidden: false,
        account: match (run_as, ix % 8) {
            (Some(RunAs::Me | RunAs::MeWithFullRights), _) | (None, 3) => r"PC\Ann".into(),
            (None, 4) => r"PC\Bob".into(),
            _ => "SYSTEM".into(),
        },
        elevated: run_as == Some(RunAs::MeWithFullRights),
        triggers: vec![trigger],
        actions,
        draft,
        // One in two of those that can be edited.
        kept: if ix % 16 < 8 { Vec::new() } else { vec!["Priority".into()] },
        is_ordinary,
        xml: format!("<Task><!-- {ix} --><LogonType>{logon}</LogonType></Task>").into(),
    }
}

fn invent_startup(ix: usize, random: &mut Random) -> StartupEntry {
    let place = StartupPlace::ALL[ix % StartupPlace::ALL.len()];
    let title: Arc<str> = format!("{} Helper {}", random.pick(&SUBJECTS), ix + 1).into();
    let state = match place {
        StartupPlace::UserPolicy | StartupPlace::PcPolicy => StartupState::OnByPolicy,
        place if place.is_once() => StartupState::On,
        _ => random.pick(&[StartupState::On, StartupState::Off { since: None }, StartupState::Unknown]),
    };
    let missing =
        Problem { code: crate::startup::FILE_NOT_FOUND, message: "The file does not exist.".into() };
    StartupEntry {
        id: StartupId { place, name: title.clone() },
        title,
        runs: Loadable::Ready(format!(r"C:\Example\helper{}.exe", ix + 1).into()),
        state: Loadable::Ready(state),
        provenance: if ix % 5 == 4 { Loadable::Failed(missing) } else { invent_provenance(random) },
    }
}

fn invent_provenance(random: &mut Random) -> Loadable<Provenance> {
    let origin = match random.below(3) {
        0 => Origin::ThirdParty("Contoso".into()),
        1 => Origin::Unsigned,
        _ => Origin::Windows,
    };
    Loadable::Ready(Provenance { origin, file: r"C:\Example\file.exe".into() })
}

fn invent_status(random: &mut Random) -> TaskStatus {
    let day = 1 + random.below(28) as u32;
    let failure = LastResult::Failed(Problem { code: 1, message: "The program reported".into() });
    TaskStatus {
        state: random.pick(&[TaskState::Ready, TaskState::Ready, TaskState::Running, TaskState::Disabled]),
        last_run: Some(LocalTime { year: 2026, month: 12, day, hour: 9, minute: 30 }),
        last_result: if random.below(4) == 0 { failure } else { LastResult::Success },
        next_run: None,
    }
}

/// xorshift64: enough to invent data, and it needs no dependency.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.below(options.len() as u64) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_tasks_can_be_edited_and_some_not() {
        let snapshot = Demo::new(0, 200, 7).snapshot();
        let definitions: Vec<&TaskDefinition> =
            snapshot.tasks.iter().filter_map(|task| task.definition.ready()).collect();
        for run_as in [RunAs::Me, RunAs::MeWithFullRights, RunAs::System] {
            let found = definitions.iter().find(|it| it.draft.as_ref().is_ok_and(|it| it.run_as == run_as));
            assert_eq!(found.unwrap().is_ordinary, run_as == RunAs::Me);
        }
        for reason in [
            Uneditable::Password,
            Uneditable::OtherAccount,
            Uneditable::SeveralActions,
            Uneditable::OtherAction,
            Uneditable::OtherStart,
            Uneditable::UnknownPart("Invented".into()),
        ] {
            assert!(definitions.iter().any(|it| it.draft.as_ref().err() == Some(&reason)), "{reason:?}");
        }
        for draft in definitions.iter().filter_map(|it| it.draft.as_ref().ok()) {
            assert_eq!(draft.check(), Ok(()));
        }
    }

    #[test]
    fn same_seed_same_data() {
        let (mut a, mut b) = (Demo::new(300, 200, 7), Demo::new(300, 200, 7));
        a.tick();
        b.tick();
        assert_eq!(a.snapshot().services, b.snapshot().services);
        assert_eq!(a.snapshot().tasks, b.snapshot().tasks);
    }
}
