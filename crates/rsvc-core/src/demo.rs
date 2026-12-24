//! Invented entries for the tests: they do not depend on what is installed on the PC.

use crate::{model::*, source::Problem, time::LocalTime};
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
            processes: Loadable::Pending,
            origins_progress: Progress::default(),
            services_progress: done.clone(),
            tasks_progress: done,
            changes: Changes::default(),
        };
        Self { snapshot, random }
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
            description: "An invented task".into(),
            author: "Contoso".into(),
            hidden: random.below(5) == 0,
            account: "SYSTEM".into(),
            elevated: false,
            triggers: vec![Trigger::new(kind)],
            actions: vec![Action::Program {
                command: r"C:\Example\task.exe".into(),
                arguments: "/run".into(),
            }],
        }),
        provenance: invent_provenance(random),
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
    fn same_seed_same_data() {
        let (mut a, mut b) = (Demo::new(300, 200, 7), Demo::new(300, 200, 7));
        a.tick();
        b.tick();
        assert_eq!(a.snapshot().services, b.snapshot().services);
        assert_eq!(a.snapshot().tasks, b.snapshot().tasks);
    }
}
