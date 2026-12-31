//! Every command and its undo, on services and a task made for this, through the real `rsvc-helper`. **It changes the
//! PC, so it refuses to run outside a virtual machine.** Started by `tools/vm/run.ps1`; see `docs/vm-tests.md`.

use rsvc_core::{
    change::{self, Change, Command, Refusal},
    model::{self, *},
    protocol::{self, Answer, Hello},
    row::EntryId,
    source::{ChangeSource, HelperEvent, ServiceSource, TaskSource},
};
use rsvc_platform::{
    approval,
    helper::{self, HELPER_FILE, Helper, Start, UNTIL_LOCKED},
    pipe::Listener,
};
use std::{
    io::{Read as _, Write as _},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        UI::WindowsAndMessaging::{
            FindWindowExW, GetWindowTextW, IDNO, IDYES, IsWindow, PostMessageW, SendMessageW, WM_COMMAND,
            WM_GETTEXT,
        },
    },
    core::{HSTRING, PCWSTR, w},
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

/// What the user answers to the questions of the helper, and how many there were.
pub static SAYS_YES: AtomicBool = AtomicBool::new(true);
pub static QUESTIONS: AtomicUsize = AtomicUsize::new(0);
/// What the last one said.
pub static LAST_QUESTION: Mutex<String> = Mutex::new(String::new());

/// These tests have administrator rights too, or Windows would not let them press the button.
pub fn answer_questions() {
    loop {
        thread::sleep(Duration::from_millis(50));
        // SAFETY: the texts live until the end of the call. A window that has gone away in the meantime is an error.
        unsafe {
            let Some((question, title)) = find_question() else { continue };
            // It appears a little before it can answer.
            thread::sleep(Duration::from_millis(300));
            // A long question continues in other windows: "RustyWinAdmin - part 2 of 3".
            let continues = title.contains(" - part ") && !title.contains(" - part 1 of ");
            let text = text_of(question);
            {
                let mut last = LAST_QUESTION.lock().unwrap();
                *last = if continues { format!("{last}{text}") } else { text };
            }
            if !continues {
                // Before the answer, after which the tests go on.
                QUESTIONS.fetch_add(1, Ordering::SeqCst);
            }
            let button = if SAYS_YES.load(Ordering::SeqCst) { IDYES } else { IDNO };
            let _ = PostMessageW(Some(question), WM_COMMAND, WPARAM(button.0 as usize), Default::default());
            let end = Instant::now() + Duration::from_secs(5);
            while IsWindow(Some(question)).as_bool() && Instant::now() < end {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// The window of the helper and its title.
fn find_question() -> Option<(HWND, String)> {
    let mut last = None;
    // SAFETY: the buffer is valid until the end of the call. A window that has gone away in the meantime has no title.
    unsafe {
        // The class of the simplest windows with a question.
        while let Ok(window) = FindWindowExW(None, last, w!("#32770"), PCWSTR::null()) {
            let mut title = [0u16; 100];
            let length = GetWindowTextW(window, &mut title).max(0) as usize;
            let title = String::from_utf16_lossy(&title[..length.min(title.len())]);
            if title.starts_with(approval::TITLE) {
                return Some((window, title));
            }
            last = Some(window);
        }
    }
    None
}

/// Everything written in a window.
fn text_of(window: HWND) -> String {
    let mut all = String::new();
    let mut last = None;
    // SAFETY: the buffer has the declared length. A window that has gone away in the meantime has no texts.
    unsafe {
        while let Ok(part) = FindWindowExW(Some(window), last, w!("Static"), PCWSTR::null()) {
            let mut text = vec![0u16; 32 * 1024];
            let (size, place) = (WPARAM(text.len()), LPARAM(text.as_mut_ptr() as isize));
            let length = SendMessageW(part, WM_GETTEXT, Some(size), Some(place)).0 as usize;
            all += &String::from_utf16_lossy(&text[..length.min(text.len())]);
            all.push('\n');
            last = Some(part);
        }
    }
    all
}

/// One line for each check.
pub fn report(what: &str, passed: bool, found: impl std::fmt::Debug) {
    if passed {
        println!("ok      {what}");
    } else {
        println!("FAILED  {what}: {found:?}");
    }
}

struct Test {
    helper: Helper,
    services: rsvc_services::WindowsServices,
    tasks: rsvc_tasks::WindowsTasks,
    failed: usize,
}

/// With what happens to its process, and when.
struct Watched {
    helper: Helper,
    events: Arc<Mutex<Vec<(Instant, HelperEvent)>>>,
}

impl Watched {
    fn new() -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let helper = Helper::new(Arc::new(move |event| seen.lock().unwrap().push((Instant::now(), event))));
        Self { helper, events }
    }

    fn events(&self) -> Vec<(Instant, HelperEvent)> {
        self.events.lock().unwrap().clone()
    }

    /// The one that was started last, if it has not ended.
    fn running(&self) -> Option<model::Helper> {
        self.events().into_iter().fold(None, |running, (_, event)| match event {
            HelperEvent::Started(helper) => Some(helper),
            HelperEvent::Ended(process) => running.filter(|helper: &model::Helper| helper.process != process),
        })
    }

    fn ends_soon(&self) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while self.running().is_some() && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        self.running().is_none()
    }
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
    thread::spawn(answer_questions);
    // They wait while the others work.
    let idle = [Watched::new(), Watched::new()];
    let idle = test.start_idle(idle);
    test.commands();
    test.rights();
    test.hostile_requests();
    test.hostile_messages();
    test.end_idle(idle);
    println!("{} failed", test.failed);
    test.failed
}

impl Test {
    fn check(&mut self, what: &str, passed: bool, found: impl std::fmt::Debug) {
        self.failed += usize::from(!passed);
        report(what, passed, found);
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
    /// Once nothing is moving: a slow service that is still stopping would look like a change made by what is being tested.
    fn state(&mut self) -> Vec<String> {
        let is_ours = |service: &&Arc<Service>| service.status.name.0.starts_with("rsvc-test-");
        let is_moving = |service: &Arc<Service>| {
            matches!(service.status.state, ServiceState::Starting | ServiceState::Stopping)
        };
        let end = Instant::now() + Duration::from_secs(120);
        let mut snapshot = self.snapshot();
        while snapshot.services.iter().filter(is_ours).any(is_moving) && Instant::now() < end {
            thread::sleep(Duration::from_millis(500));
            snapshot = self.snapshot();
        }
        let ours = snapshot.services.iter().filter(is_ours);
        let state = |service: &Arc<Service>| {
            let config =
                service.config.ready().map(|config| (config.start_type, &config.account, &config.recovery));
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
        self.accounts(&base);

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

    /// The users with a password are tested from the window: only Windows can ask for it. The service has to be stopped.
    fn accounts(&mut self, entry: &EntryId) {
        let to = |account: &str| Change::SetAccount(account.into());
        let accounts = [
            to("LocalSystem"),
            to(r"NT AUTHORITY\LocalService"),
            to(r"NT AUTHORITY\NetworkService"),
            to(r"NT SERVICE\rsvc-test-base"),
        ];
        let before = self.state();
        SAYS_YES.store(false, Ordering::SeqCst);
        let (_, answer) = self.execute(entry, &accounts[1..2]);
        self.check("the user says no", answer == Answer::Refused(Refusal::Declined), &answer);
        let after = self.state();
        self.check("  nothing changed", after == before, (&before, &after));
        SAYS_YES.store(true, Ordering::SeqCst);

        let asked = QUESTIONS.load(Ordering::SeqCst);
        let mut changes = 0;
        for (ix, from) in accounts.iter().enumerate() {
            if ix > 0 {
                self.change(entry, std::slice::from_ref(from));
                changes += 1;
            }
            // Windows has to accept it also when it starts.
            self.change(entry, &[Change::Start]);
            self.change(entry, &[Change::Stop]);
            for to in accounts.iter().filter(|to| *to != from) {
                self.there_and_back(entry, std::slice::from_ref(to));
                changes += 2;
            }
        }
        self.change(entry, &accounts[..1]);
        let failure = OnFailure {
            actions: vec![(RecoveryAction::Restart, 1000)],
            forget_after: Some(60),
            on_errors: false,
        };
        let all =
            [accounts[1].clone(), Change::SetStartType(StartType::Disabled), Change::SetOnFailure(failure)];
        self.there_and_back(entry, &all);
        changes += 3;
        let asked = QUESTIONS.load(Ordering::SeqCst) - asked;
        self.check("the user was asked every time", asked == changes, (asked, changes));

        let nobody = [to(r".\rsvc-test-nobody")];
        let before = self.state();
        let (_, answer) = self.execute(entry, &nobody);
        let failed = matches!(&answer, Answer::Failed { done: 0, problem } if problem.code != 0);
        self.check("a user that does not exist", failed, &answer);
        let after = self.state();
        self.check("  nothing changed", after == before, (&before, &after));
    }

    /// One started by a change, and one that the user unlocked: only the first has to end when nobody needs it.
    fn start_idle(&mut self, [mut changed, mut unlocked]: [Watched; 2]) -> [Watched; 2] {
        // It is refused, but only after the program has started.
        let answer = changed.helper.execute(&[]);
        self.check("idle: a change starts it", answer == Ok(Answer::Refused(Refusal::Invalid)), &answer);
        let answer = unlocked.helper.unlock();
        self.check("idle: the user unlocks", answer == Ok(()), &answer);
        [changed, unlocked]
    }

    fn end_idle(&mut self, [changed, mut unlocked]: [Watched; 2]) {
        println!("        (this one waits until the two have been idle for more than 5 minutes)");
        let started = changed.events()[0].0;
        thread::sleep((started + Duration::from_secs(330)).saturating_duration_since(Instant::now()));
        let events = changed.events();
        let lasted = events.get(1).map(|(time, _)| (*time - started).as_secs());
        let as_expected = lasted.is_some_and(|lasted| (299..330).contains(&lasted));
        self.check("the one started by a change ended after 5 minutes", as_expected, &events);
        let events = unlocked.events();
        self.check("the unlocked one is still there", events.len() == 1, &events);
        let answer = unlocked.helper.execute(&[]);
        self.check("  and answers", answer == Ok(Answer::Refused(Refusal::Invalid)), &answer);
        let has_ended = unlocked.helper.lock();
        self.check("  until it is locked", has_ended && unlocked.running().is_none(), unlocked.events());
    }

    /// Unlocking and locking. The permission prompt is not here: these tests already have administrator rights.
    fn rights(&mut self) {
        let base = service("rsvc-test-base");
        let mut watched = Watched::new();
        let answer = watched.helper.unlock();
        self.check("unlock", answer == Ok(()), &answer);
        let first = watched.running();
        self.check("  it is there", first.as_ref().is_some_and(|helper| helper.until_locked), &first);

        // With the same program, one after the other.
        std::mem::swap(&mut self.helper, &mut watched.helper);
        self.there_and_back(&base, &[Change::Start]);
        self.there_and_back(&base, &[Change::SetStartType(StartType::Disabled)]);
        let asked = QUESTIONS.load(Ordering::SeqCst);
        self.there_and_back(&base, &[Change::SetAccount(r"NT AUTHORITY\LocalService".into())]);
        let asked = QUESTIONS.load(Ordering::SeqCst) - asked;
        self.check("  the questions about accounts are still there", asked == 2, asked);
        let stop = Command::StopService { name: ServiceName("RpcSs".into()), dependents: Vec::new() };
        let answer = self.ask(&[stop]);
        self.check("  so are the rules", answer == Answer::Refused(Refusal::Essential), &answer);
        std::mem::swap(&mut self.helper, &mut watched.helper);
        self.check("  always the same program", watched.events().len() == 1, watched.events());

        let has_ended = watched.helper.lock();
        self.check("lock", has_ended && watched.running().is_none(), watched.events());
        let answer = watched.helper.execute(&[]);
        let next = watched.running();
        let for_a_while = answer.is_ok() && next.as_ref().is_some_and(|helper| !helper.until_locked);
        self.check("  the next change starts another one, for a while", for_a_while, (&answer, &next));
        let answer = watched.helper.unlock();
        let stays = watched.running();
        let replaced = answer.is_ok() && stays.as_ref().is_some_and(|helper| helper.until_locked);
        self.check("  which cannot be told to stay: a new one takes its place", replaced, watched.events());

        if let Some(helper) = stays {
            let killed = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &helper.process.to_string()])
                .stdout(std::process::Stdio::null())
                .status();
            let is_known = watched.ends_soon();
            self.check("closed by somebody else: it is known", is_known, (&killed, watched.events()));
            let answer = watched.helper.execute(&[]);
            self.check("  and the next change works", answer.is_ok(), &answer);
        }

        let mut closing = Watched::new();
        let answer = closing.helper.unlock();
        closing.helper = Helper::default();
        let has_ended = closing.ends_soon();
        self.check("unlocked, and the app closes: it ends", answer.is_ok() && has_ended, closing.events());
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
        let run_as = |target: &str, to: &str| Command::SetAccount {
            name: name(target),
            from: "LocalSystem".into(),
            to: to.into(),
        };
        let asked = QUESTIONS.load(Ordering::SeqCst);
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
            ("the account of an essential service", vec![run_as("RpcSs", "LocalSystem")], Refusal::Essential),
            (
                "the account of a service that shares its process",
                vec![run_as("Dhcp", "LocalSystem")],
                Refusal::SharesProcess,
            ),
            (
                "the account of another service",
                vec![run_as("rsvc-test-base", r"NT SERVICE\TrustedInstaller")],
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
        let questions = QUESTIONS.load(Ordering::SeqCst) - asked;
        self.check("  nobody was asked anything", questions == 0, questions);
        self.change(&service("rsvc-test-base"), &[Change::Stop]);
    }

    /// Not even written well. The helper has to close without an answer.
    fn hostile_messages(&mut self) {
        let framed = |text: &str| [&(text.len() as u32).to_le_bytes(), text.as_bytes()].concat();
        let messages = [
            ("a huge message", protocol::VERSION, u32::MAX.to_le_bytes().to_vec()),
            ("not JSON", protocol::VERSION, framed("hello")),
            (
                "an unknown command",
                protocol::VERSION,
                framed(r#"{"Change":{"commands":[{"RunProgram":{"path":"cmd"}}]}}"#),
            ),
            (
                "a task with its whole definition",
                protocol::VERSION,
                framed(
                    r#"{"Change":{"commands":[{"CreateTask":{"path":"\\rsvc-test-hostile","xml":"<Task/>"}}]}}"#,
                ),
            ),
            ("a file to be read", protocol::VERSION, framed(r#"{"Read":{"File":"C:\\Windows\\win.ini"}}"#)),
            ("another version", protocol::VERSION + 1, Vec::new()),
        ];
        let both = messages.iter().flat_map(|message| [(false, message.clone()), (true, message.clone())]);
        for (until_locked, (what, greeting, message)) in both {
            // The one that stays is not more patient than the other.
            let start = if until_locked { Start::UntilLocked } else { Start::Change };
            let (mut pipe, _) = helper::open_helper(start).expect("the helper starts");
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
            (vec!["rsvc-00000000000000000000000000000000", "--stay"], 2),
            (vec!["rsvc-00000000000000000000000000000000", UNTIL_LOCKED, "b"], 2),
            (vec!["--consoles=none", UNTIL_LOCKED], 2),
            (vec!["rsvc-00000000000000000000000000000000", UNTIL_LOCKED], 3),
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
