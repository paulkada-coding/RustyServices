//! Every command and its undo, on services and a task made for this, through the real `rsvc-helper`. **It changes the
//! PC, so it refuses to run outside a virtual machine.** Started by `tools/vm/run.ps1`; see `docs/vm-tests.md`.

use rsvc_core::{
    change::{self, Change, Command, Refusal},
    model::*,
    protocol::{self, Answer, Hello},
    row::EntryId,
    source::{ChangeSource, ServiceSource, TaskSource},
};
use rsvc_platform::{
    helper::{self, HELPER_FILE, Helper},
    pipe::Listener,
};
use std::{
    io::{Read as _, Write as _},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    core::{HSTRING, w},
};

const TASK: &str = r"\rsvc-test\task";

/// According to the firmware, which in a virtual machine is written by the program that runs it.
pub fn is_virtual_machine() -> bool {
    ["SystemProductName", "SystemManufacturer"].iter().any(|value| {
        let mut text = [0u16; 256];
        let mut size = size_of_val(&text) as u32;
        // SAFETY: the buffer has the declared size.
        let result = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!(r"HARDWARE\DESCRIPTION\System\BIOS"),
                &HSTRING::from(*value),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        let text = String::from_utf16_lossy(&text);
        result.is_ok()
            && ["VirtualBox", "VMware", "Virtual Machine", "QEMU"].iter().any(|name| text.contains(name))
    })
}

struct Test {
    helper: Helper,
    services: rsvc_services::WindowsServices,
    tasks: rsvc_tasks::WindowsTasks,
    failed: usize,
}

fn service(name: &str) -> EntryId {
    EntryId::Service(ServiceName(name.into()))
}

/// Returns the number of failed checks.
pub fn run() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    let mut test = Test {
        helper: Helper::default(),
        services: Default::default(),
        tasks: Default::default(),
        failed: 0,
    };
    test.commands();
    test.hostile_requests();
    test.hostile_messages();
    println!("{} failed", test.failed);
    test.failed
}

impl Test {
    fn check(&mut self, what: &str, passed: bool, found: impl std::fmt::Debug) {
        if passed {
            println!("ok      {what}");
        } else {
            self.failed += 1;
            println!("FAILED  {what}: {found:?}");
        }
    }

    fn snapshot(&mut self) -> Snapshot {
        let list = self.services.list().expect("the services can be listed");
        let services = list.into_iter().map(|status| {
            let config = Loadable::from(self.services.config(&status.name));
            Arc::new(Service { status, config, provenance: Loadable::Pending })
        });
        let services = services.collect();
        let path = TaskPath(TASK.into());
        let task = Task {
            status: Loadable::from(self.tasks.status(&path)),
            definition: Loadable::from(self.tasks.definition(&path)),
            path,
            provenance: Loadable::Pending,
        };
        Snapshot { services, tasks: vec![Arc::new(task)], ..Default::default() }
    }

    /// What the tests can change: the state and the properties of the test services, and whether the task is enabled.
    fn state(&mut self) -> Vec<String> {
        let snapshot = self.snapshot();
        let ours = snapshot.services.iter().filter(|service| service.status.name.0.starts_with("rsvc-test-"));
        let state = |service: &Arc<Service>| {
            let config = service.config.ready().map(|config| (config.start_type, &config.recovery));
            format!("{} {:?} {config:?}", service.status.name.0, service.status.state)
        };
        let task = snapshot.tasks[0].status.ready().map(|status| status.state != TaskState::Disabled);
        ours.map(state).chain([format!("task enabled {task:?}")]).collect()
    }

    fn execute(&mut self, entry: &EntryId, changes: &[Change]) -> (Vec<Command>, Answer) {
        match change::plan(&self.snapshot(), entry, changes) {
            Ok(plan) => {
                let answer = self.ask(&plan.commands);
                (plan.commands, answer)
            }
            Err(refusal) => {
                self.check(&format!("{entry:?}: {changes:?} is possible"), false, &refusal);
                (Vec::new(), Answer::Refused(refusal))
            }
        }
    }

    fn ask(&mut self, commands: &[Command]) -> Answer {
        self.helper.execute(commands).unwrap_or_else(|error| {
            self.check("the helper answers", false, &error);
            Answer::Refused(Refusal::Invalid)
        })
    }

    /// Makes a change that is expected to work.
    fn change(&mut self, entry: &EntryId, changes: &[Change]) -> Vec<Command> {
        let (commands, answer) = self.execute(entry, changes);
        self.check(&format!("{entry:?}: {changes:?}"), answer == Answer::Done, &answer);
        commands
    }

    /// Makes a change, then its undo, and compares the PC with how it was.
    fn there_and_back(&mut self, entry: &EntryId, changes: &[Change]) {
        let before = self.state();
        let commands = self.change(entry, changes);
        let changed = self.state();
        self.check("  the PC changed", changed != before, &changed);
        match change::undo(&self.snapshot(), &commands) {
            Ok(Some(undo)) => {
                let answer = self.ask(&undo.commands);
                self.check("  undo", answer == Answer::Done, &answer);
                let after = self.state();
                self.check("  as before", after == before, (&before, &after));
            }
            other => self.check("  undo", false, other),
        }
    }

    fn commands(&mut self) {
        use StartType::{Automatic, AutomaticDelayed, Disabled, Manual};
        let (base, user) = (service("rsvc-test-base"), service("rsvc-test-user"));
        self.there_and_back(&base, &[Change::Start]);
        // It also starts the one it needs.
        self.change(&user, &[Change::Start]);
        self.there_and_back(&base, &[Change::Stop]);
        self.there_and_back(&base, &[Change::Stop, Change::SetStartType(Disabled)]);
        let before = self.state();
        self.change(&base, &[Change::Restart]);
        let after = self.state();
        self.check("  both are running again", before == after, &after);
        // From each start type to each other one.
        for from in [Automatic, AutomaticDelayed, Disabled, Manual] {
            self.change(&base, &[Change::SetStartType(from)]);
            for to in [Automatic, AutomaticDelayed, Disabled, Manual] {
                if from != to {
                    self.there_and_back(&base, &[Change::SetStartType(to)]);
                }
            }
        }
        self.change(&base, &[Change::Stop]);
        self.recovery(&base);

        let (_, answer) = self.execute(&service("rsvc-test-fails"), &[Change::Start]);
        let failed = matches!(&answer, Answer::Failed { done: 0, problem } if problem.code != 0);
        self.check("a service that does not start", failed, &answer);

        let slow = service("rsvc-test-slow");
        self.change(&slow, &[Change::Start]);
        println!("        (this one takes more than a minute)");
        let (_, answer) = self.execute(&slow, &[Change::Stop]);
        self.check("a slow service is not a failure", answer == Answer::Unfinished, &answer);

        let task = EntryId::Task(TaskPath(TASK.into()));
        self.there_and_back(&task, &[Change::DisableTask]);
        self.change(&task, &[Change::RunTask]);
        thread::sleep(Duration::from_secs(2));
        self.change(&task, &[Change::StopTask]);
    }

    /// Each choice starting from each other one. The service has to be stopped and manual.
    fn recovery(&mut self, entry: &EntryId) {
        use RecoveryAction::{Nothing, OwnRestart, Restart, RestartPc};
        let choice = |actions: &[(RecoveryAction, u32)], forget_after, on_errors| {
            Change::SetOnFailure(OnFailure { actions: actions.to_vec(), forget_after, on_errors })
        };
        let choices = [
            choice(&[(Restart, 60_000); 3], Some(86_400), false),
            choice(&[(Nothing, 0), (OwnRestart, 5), (Restart, 0)], None, true),
            // It asks for a right that is switched off at first.
            choice(&[(Restart, 1000), (RestartPc, 60_000)], Some(0), false),
            choice(&[], None, true),
            choice(&[], None, false),
        ];
        for (ix, from) in choices.iter().enumerate() {
            // A new service already is as in the last one.
            if ix > 0 {
                self.change(entry, std::slice::from_ref(from));
            } else {
                self.there_and_back(entry, std::slice::from_ref(from));
                self.change(entry, std::slice::from_ref(from));
            }
            for to in choices.iter().filter(|to| *to != from) {
                self.there_and_back(entry, std::slice::from_ref(to));
            }
        }
        self.there_and_back(entry, &[choices[0].clone(), Change::SetStartType(StartType::Disabled)]);
    }

    /// Well written, but not something that the app would ask.
    fn hostile_requests(&mut self) {
        let name = |name: &str| ServiceName(name.into());
        let stop = |target: &str| Command::StopService { name: name(target), dependents: Vec::new() };
        self.change(&service("rsvc-test-user"), &[Change::Start]);
        let before = self.state();
        let (from, to) = (StartType::Automatic, StartType::Disabled);
        let set = |target: &str, from, to| Command::SetStartType { name: name(target), from, to };
        let fail = |target: &str, action| Command::SetOnFailure {
            name: name(target),
            from: OnFailure::default(),
            to: OnFailure { actions: vec![(action, 0)], ..Default::default() },
        };
        let mut requests = vec![
            ("an essential service", vec![stop("RpcSs")], Refusal::Essential),
            ("the start of an essential service", vec![set("RpcSs", from, to)], Refusal::Essential),
            ("a service that does not exist", vec![stop("rsvc-test-nobody")], Refusal::Gone),
            (
                "a dependent that was not said",
                vec![stop("rsvc-test-base")],
                Refusal::AlsoAffects("rsvc-test-user".into()),
            ),
            ("a wrong starting point", vec![set("rsvc-test-base", from, to)], Refusal::Different),
            (
                "a start type for drivers",
                vec![set("rsvc-test-base", StartType::Manual, StartType::Boot)],
                Refusal::NotKnown,
            ),
            (
                "the recovery of an essential service",
                vec![fail("RpcSs", RecoveryAction::Nothing)],
                Refusal::Essential,
            ),
            (
                "a command that it does not have",
                vec![fail("rsvc-test-base", RecoveryAction::RunCommand)],
                Refusal::Invalid,
            ),
            ("nothing", vec![], Refusal::Invalid),
            ("two entries at once", vec![stop("rsvc-test-user"), stop("rsvc-test-slow")], Refusal::Invalid),
            (
                "a task that does not exist",
                vec![Command::RunTask { path: TaskPath(r"\..\x".into()) }],
                Refusal::NotKnown,
            ),
        ];
        // Which ones are protected depends on the version of Windows.
        let is_protected = |service: &&Arc<Service>| {
            service.config.ready().is_some_and(|config| config.protected == Loadable::Ready(true))
        };
        let snapshot = self.snapshot();
        let protected = snapshot.services.iter().find(is_protected);
        self.check("there is a protected service", protected.is_some(), "none");
        if let Some(service) = protected {
            println!("        ({})", service.status.name.0);
            let commands = vec![stop(&service.status.name.0)];
            requests.push(("a protected service", commands, Refusal::Protected));
        }
        for (what, commands, reason) in requests {
            let answer = self.helper.execute(&commands);
            self.check(&format!("refused: {what}"), answer == Ok(Answer::Refused(reason)), &answer);
        }
        let after = self.state();
        self.check("  nothing changed", after == before, (&before, &after));
        self.change(&service("rsvc-test-base"), &[Change::Stop]);
    }

    /// Not even written well. The helper has to close without an answer.
    fn hostile_messages(&mut self) {
        let framed = |text: &str| [&(text.len() as u32).to_le_bytes(), text.as_bytes()].concat();
        for (what, greeting, message) in [
            ("a huge message", protocol::VERSION, u32::MAX.to_le_bytes().to_vec()),
            ("not JSON", protocol::VERSION, framed("hello")),
            (
                "an unknown command",
                protocol::VERSION,
                framed(r#"{"commands":[{"RunProgram":{"path":"cmd"}}]}"#),
            ),
            ("another version", protocol::VERSION + 1, Vec::new()),
        ] {
            let mut pipe = helper::start().expect("the helper starts");
            protocol::send(&mut pipe, &Hello { version: greeting }).unwrap();
            let hello = protocol::receive::<Hello>(&mut pipe);
            self.check(&format!("{what}: the helper is there"), hello.is_ok(), &hello);
            let _ = pipe.write_all(&message);
            let mut answer = Vec::new();
            let start = Instant::now();
            let _ = pipe.read_to_end(&mut answer);
            let closed = answer.is_empty() && start.elapsed() < Duration::from_secs(5);
            self.check("  it closes without an answer", closed, &answer);
        }
        for (arguments, code) in [
            (vec![], 2),
            (vec!["a", "b"], 2),
            (vec![r"C:\Windows\win.ini"], 3),
            (vec!["rsvc-00000000000000000000000000000000"], 3),
        ] {
            let folder = std::env::current_exe().unwrap().with_file_name(HELPER_FILE);
            let status = std::process::Command::new(folder).args(&arguments).status();
            let found = status.as_ref().ok().and_then(|status| status.code());
            self.check(&format!("started with {arguments:?}"), found == Some(code), &status);
        }
    }
}

/// Run from a program that is not the app: the helper has to go away. `helper` is its path.
pub fn impostor(helper: &str) -> usize {
    assert!(is_virtual_machine(), "only in a virtual machine");
    let listener = Listener::new().expect("the pipe can be made");
    let status = std::process::Command::new(helper).arg(&listener.name).status();
    let refused = status.as_ref().is_ok_and(|status| status.code() == Some(3));
    println!("{}  a pipe made by another program: {status:?}", if refused { "ok    " } else { "FAILED" });
    usize::from(!refused)
}
