//! Turns startup apps on and off as the app does: those of the user by itself, those of everyone through the real
//! `rsvc-helper`. What is written is read from the registry, not from the code that wrote it. **It changes the PC, so it
//! refuses to run outside a virtual machine.** Started by `tools/vm/run.ps1`; see `docs/vm-tests.md`.
//!
//! Whether Windows obeys can be seen only after somebody signs in again: see `tools/vm/windows/hand-startup.ps1`, whose
//! entries run [`signed_in`].

use crate::vm::{QUESTIONS, answer_questions, is_virtual_machine, report};
use rsvc_core::{
    change::{self, Change, Command, Refusal},
    model::{Loadable, ServiceName, Snapshot},
    protocol::Answer,
    row::EntryId,
    source::{ChangeError, ChangeSource, SourceError, StartupControl, StartupSource as _},
    startup::{StartupEntry, StartupId, StartupPlace, StartupState},
};
use rsvc_engine::Router;
use rsvc_events::change::WindowsLogStates;
use rsvc_platform::{helper::Helper, shell::startup_folder};
use rsvc_startup::WindowsStartup;
use rsvc_tasks::WindowsTasks;
use std::{
    collections::BTreeMap,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup, KF_FLAG_CREATE, SHGetKnownFolderPath},
};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};

const VERSION: &str = r"Software\Microsoft\Windows\CurrentVersion";
const VERSION_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion";
/// `run.ps1` removes everything that begins with it, also after a failure.
const OURS: &str = "rsvc-test-";
/// The time of a file: some day of 2026.
const THEN: u64 = 134_426_898_590_000_000;

const OF_USER: [StartupPlace; 2] = [StartupPlace::UserRun, StartupPlace::UserFolder];
const OF_EVERYONE: [StartupPlace; 3] = [StartupPlace::PcRun, StartupPlace::PcRun32, StartupPlace::PcFolder];

/// How many times the helper was asked something.
static ASKED_HELPER: AtomicUsize = AtomicUsize::new(0);

/// `None` where it must not be needed.
struct Counted(Option<Helper>);

impl ChangeSource for Counted {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        ASKED_HELPER.fetch_add(1, Ordering::SeqCst);
        self.0.as_mut().map_or(Err(ChangeError::Declined), |helper| helper.execute(commands))
    }

    fn unlock(&mut self) -> Result<(), ChangeError> {
        Err(ChangeError::Declined)
    }

    fn lock(&mut self) -> bool {
        true
    }
}

/// What the test entries run when somebody signs in: a line in a file for each entry and user.
pub fn signed_in(name: &str) {
    let folder = PathBuf::from(std::env::var("ProgramData").expect("Windows says where it is"));
    let user = std::env::var("USERNAME").unwrap_or_default();
    let file = folder.join(r"rsvc-test\signed-in").join(format!("{user}.{name}.txt"));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    let file = fs::OpenOptions::new().create(true).append(true).open(file);
    file.and_then(|mut file| writeln!(file, "{now}")).expect("the file can be written");
}

fn half(place: StartupPlace) -> &'static Key {
    if place.is_for_everyone() { LOCAL_MACHINE } else { CURRENT_USER }
}

/// Written here again, and not taken from the code that is being tested.
fn list_of(place: StartupPlace) -> String {
    let name = match place {
        StartupPlace::UserRun | StartupPlace::PcRun => "Run",
        StartupPlace::PcRun32 => "Run32",
        StartupPlace::UserFolder | StartupPlace::PcFolder => "StartupFolder",
        other => panic!("{other:?} has no list"),
    };
    format!(r"{VERSION}\Explorer\StartupApproved\{name}")
}

/// The key with the entries of this place. `None`: it is a folder.
fn key_of(place: StartupPlace) -> Option<String> {
    Some(match place {
        StartupPlace::UserRun | StartupPlace::PcRun => format!(r"{VERSION}\Run"),
        StartupPlace::PcRun32 => format!(r"{VERSION_32}\Run"),
        StartupPlace::UserOnce | StartupPlace::PcOnce => format!(r"{VERSION}\RunOnce"),
        StartupPlace::UserPolicy | StartupPlace::PcPolicy => format!(r"{VERSION}\Policies\Explorer\Run"),
        _ => return None,
    })
}

/// As [`startup_folder`], which finds nothing while the folder is not there. Who has never signed in has none yet, and here
/// Windows makes it, as it does at the first sign-in.
fn folder_of(place: StartupPlace) -> PathBuf {
    let folder = if place.is_for_everyone() { FOLDERID_CommonStartup } else { FOLDERID_Startup };
    // SAFETY: Windows gives a text that ends with a zero, and it is released once, after copying it.
    unsafe {
        let path = SHGetKnownFolderPath(&folder, KF_FLAG_CREATE, None).expect("the folder has a place");
        let text = path.to_hstring();
        CoTaskMemFree(Some(path.0.cast()));
        text.to_os_string().into()
    }
}

/// It runs nothing that can be seen, if somebody signs in before it is removed.
const PROGRAM: &str = r"C:\Windows\System32\cmd.exe /c rem";

/// An entry made for a test. Removed with what Windows would remember of it.
struct Made(StartupId);

impl Made {
    fn new(place: StartupPlace, name: &str) -> Self {
        let name = format!("{OURS}{name}{}", if key_of(place).is_none() { ".cmd" } else { "" });
        match key_of(place) {
            Some(key) => half(place).create(key).unwrap().set_string(&name, PROGRAM).unwrap(),
            None => {
                fs::write(folder_of(place).join(&name), "@rem").unwrap();
            }
        }
        Self(StartupId { place, name: name.into() })
    }

    fn write(&self, value: Option<&[u8]>) {
        let list = half(self.0.place).create(list_of(self.0.place)).unwrap();
        match value {
            Some(value) => list.set_bytes(&self.0.name, Type::Bytes, value).unwrap(),
            None => _ = list.remove_value(&self.0.name),
        }
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let StartupId { place, name } = &self.0;
        match key_of(*place) {
            Some(key) => _ = half(*place).create(key).and_then(|key| key.remove_value(name)),
            None => {
                let _ = fs::remove_file(folder_of(*place).join(&**name));
            }
        }
        if place.has_switch() {
            self.write(None);
        }
    }
}

/// Every switch of the PC, and of this user.
fn switches() -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    for (half, whose) in [(CURRENT_USER, "user"), (LOCAL_MACHINE, "PC")] {
        for list in ["Run", "Run32", "StartupFolder"] {
            let Ok(key) = half.open(format!(r"{VERSION}\Explorer\StartupApproved\{list}")) else { continue };
            for (name, value) in key.values().unwrap() {
                all.insert(format!("{whose} {list} {name}"), value.to_vec());
            }
        }
    }
    all
}

fn value(number: u8, time: u64) -> Vec<u8> {
    [&[number, 0, 0, 0][..], &time.to_le_bytes()].concat()
}

struct Test {
    router: Router<WindowsTasks, WindowsStartup, WindowsLogStates, Counted>,
    startup: WindowsStartup,
    failed: usize,
}

/// As an administrator: every place, through the helper where it is needed. Returns the number of failed checks.
pub fn run() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    thread::spawn(answer_questions);
    let asked = QUESTIONS.load(Ordering::SeqCst);
    let mut test = Test::new(Some(Helper::default()));
    for place in OF_USER.into_iter().chain(OF_EVERYONE) {
        test.every_form(place);
        test.what_is_not_known(place);
    }
    test.the_two_halves_disagree();
    test.policies();
    test.hostile_requests();
    let questions = QUESTIONS.load(Ordering::SeqCst) - asked;
    test.check("a startup app needs no question of the helper", questions == 0, questions);
    test.end()
}

/// As a user without administrator rights: their own entries need nobody, and those of everyone cannot be touched.
pub fn run_as_user() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    let mut test = Test::new(None);
    for place in OF_USER {
        test.every_form(place);
    }
    let before = switches();
    for place in OF_EVERYONE {
        let name =
            if key_of(place).is_none() { "rsvc-test-of-everyone.cmd" } else { "rsvc-test-of-everyone" };
        let id = StartupId { place, name: name.into() };
        let found = test.startup.entry(&id);
        test.check(&format!("{place:?}: a user sees the entry of everyone"), found.is_ok(), &found);
        let set = test.startup.set(&id, false);
        test.check("  and Windows does not let them turn it off", set == Err(SourceError::Denied), &set);
    }
    let after = switches();
    test.check("  nothing changed", after == before, (&before, &after));
    test.end()
}

/// For [`run_as_user`], which cannot make them.
pub fn make_for_everyone(is_there: bool) {
    assert!(is_virtual_machine(), "only in a virtual machine");
    for place in OF_EVERYONE {
        let made = Made::new(place, "of-everyone");
        if is_there {
            std::mem::forget(made);
        }
    }
}

impl Test {
    fn new(helper: Option<Helper>) -> Self {
        let startup = WindowsStartup::default();
        let router = Router::new(WindowsTasks::default(), startup, WindowsLogStates, Counted(helper));
        Self { router, startup: WindowsStartup::default(), failed: 0 }
    }

    fn end(self) -> usize {
        println!("{} failed", self.failed);
        self.failed
    }

    fn check(&mut self, what: &str, passed: bool, found: impl std::fmt::Debug) {
        self.failed += usize::from(!passed);
        report(what, passed, found);
    }

    /// What the app would know: everything, because the entries can have the same name in two places.
    fn snapshot(&mut self) -> Snapshot {
        let mut snapshot = Snapshot::default();
        snapshot.startup_progress.listed = true;
        snapshot.startup = self.startup.places().entries.into_iter().map(Arc::new).collect();
        snapshot
    }

    fn entry(&mut self, id: &StartupId) -> StartupEntry {
        self.startup.entry(id).unwrap_or_else(|error| {
            let folder = startup_folder(id.place.is_for_everyone());
            panic!(
                "{id:?} is not there: {error:?}. For the app the folder is {folder:?}, and it is {:?}",
                folder_of(id.place)
            )
        })
    }

    fn state(&mut self, id: &StartupId) -> Loadable<StartupState> {
        self.entry(id).state
    }

    /// Makes one change as the window does, and says whether the helper had a part in it.
    fn ask(&mut self, commands: &[Command]) -> (Result<Answer, ChangeError>, bool) {
        let before = ASKED_HELPER.load(Ordering::SeqCst);
        let answer = self.router.execute(commands);
        (answer, ASKED_HELPER.load(Ordering::SeqCst) != before)
    }

    /// There and back, from each value that Windows could have written before.
    fn every_form(&mut self, place: StartupPlace) {
        let forms: [(Option<Vec<u8>>, bool); 9] = [
            (None, true),
            (Some(value(0, 0)), true),
            (Some(value(2, 0)), true),
            (Some(value(4, 0)), true),
            (Some(value(6, 0)), true),
            (Some(value(1, 0)), false),
            (Some(value(3, THEN)), false),
            (Some(value(5, THEN)), false),
            (Some(value(7, THEN)), false),
        ];
        let made = Made::new(place, "form");
        let id = made.0.clone();
        let entry = EntryId::Startup(id.clone());
        for (form, is_on) in forms {
            made.write(form.as_deref());
            let number = form.as_ref().map(|form| form[0]);
            let what = format!("{place:?}, from {number:?}");
            let state = self.state(&id);
            let found = state.ready().and_then(|state| state.is_on());
            self.check(
                &format!("{what}: it is {}", if is_on { "on" } else { "off" }),
                found == Some(is_on),
                &state,
            );

            let others = |all: BTreeMap<String, Vec<u8>>| -> BTreeMap<_, _> {
                all.into_iter().filter(|(name, _)| !name.contains(OURS)).collect()
            };
            let before = others(switches());
            let change = if is_on { Change::TurnOff } else { Change::TurnOn };
            let snapshot = self.snapshot();
            let plan = match change::plan(&snapshot, &entry, &[change]) {
                Ok(plan) => plan,
                Err(refusal) => {
                    self.check("  the change is possible", false, refusal);
                    continue;
                }
            };
            self.make(&id, &plan.commands, !is_on);
            let snapshot = self.snapshot();
            match change::undo(&snapshot, &plan.commands) {
                Ok(Some(undo)) => self.make(&id, &undo.commands, is_on),
                other => self.check("  undo", false, other),
            }
            let after = others(switches());
            self.check("  the other switches are as before", after == before, (&before, &after));
        }
    }

    /// `is_on`: how it has to be at the end, with the same bytes that Windows writes.
    fn make(&mut self, id: &StartupId, commands: &[Command], is_on: bool) {
        let what = if is_on { "turned on" } else { "turned off" };
        let (answer, asked) = self.ask(commands);
        self.check(&format!("  {what}"), answer == Ok(Answer::Done), &answer);
        self.check("    by who has to do it", asked == id.place.is_for_everyone(), asked);
        let list = half(id.place).open(list_of(id.place)).and_then(|key| key.get_value(&id.name));
        let bytes = list.map(|value| (value.ty(), value.to_vec()));
        let is_right = bytes.as_ref().is_ok_and(|(kind, bytes)| {
            let Some((number, time)) = bytes.split_first_chunk::<4>() else { return false };
            let Ok(time) = <[u8; 8]>::try_from(time) else { return false };
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
            let age = (now + 11_644_473_600).saturating_sub(u64::from_le_bytes(time) / 10_000_000);
            let is_time_right = if is_on { time == [0; 8] } else { age < 60 };
            *kind == Type::Bytes && *number == [if is_on { 2 } else { 3 }, 0, 0, 0] && is_time_right
        });
        self.check("    with the bytes of Windows", is_right, &bytes);
        let state = self.state(id);
        let found = state.ready().and_then(|state| state.is_on());
        self.check("    and it is read so", found == Some(is_on), &state);
    }

    fn what_is_not_known(&mut self, place: StartupPlace) {
        let made = Made::new(place, "strange");
        let long = [value(3, THEN), vec![0]].concat();
        let strange: [&[u8]; 6] =
            [&[], &[3], &value(3, THEN)[..11], &long, &value(8, 0), &[3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]];
        for bytes in strange {
            made.write(Some(bytes));
            let state = self.state(&made.0);
            let is_unknown = state == Loadable::Ready(StartupState::Unknown);
            self.check(&format!("{place:?}, {bytes:?}: it is not known"), is_unknown, &state);
            self.refused("  it is not changed", &made.0, Refusal::NotKnown);
        }
    }

    /// Both by the window, and by the helper if it was asked anyway.
    fn refused(&mut self, what: &str, id: &StartupId, reason: Refusal) {
        let before = switches();
        let command =
            Command::SetStartup { id: id.clone(), runs: Some(PROGRAM.into()), from: true, to: false };
        let commands = [command];
        let (answer, _) = self.ask(&commands);
        self.check(what, answer == Ok(Answer::Refused(reason.clone())), &answer);
        if id.place.is_for_everyone() {
            self.helper_refuses(what, &commands, &reason);
        }
        let after = switches();
        self.check("    nothing was written", after == before, (&before, &after));
    }

    fn helper_refuses(&mut self, what: &str, commands: &[Command], reason: &Refusal) {
        thread_local!(static HELPER: std::cell::RefCell<Helper> = Default::default());
        let answer = HELPER.with_borrow_mut(|helper| helper.execute(commands));
        let what = format!("  the helper refuses: {}", what.trim_start());
        self.check(&what, answer == Ok(Answer::Refused(reason.clone())), &answer);
    }

    fn the_two_halves_disagree(&mut self) {
        let made = Made::new(StartupPlace::PcRun, "halves");
        let list = CURRENT_USER.create(list_of(StartupPlace::PcRun)).unwrap();
        list.set_bytes(&made.0.name, Type::Bytes, &value(3, THEN)).unwrap();
        let state = self.state(&made.0);
        let is_unknown = state == Loadable::Ready(StartupState::Unknown);
        self.check("on for the PC and off for the user: it is not known", is_unknown, &state);
        let _ = list.remove_value(&made.0.name);
    }

    fn policies(&mut self) {
        let key = format!(r"{VERSION}\Policies\Explorer");
        for (policy, places) in [
            ("DisableCurrentUserRun", &[StartupPlace::UserRun][..]),
            ("DisableLocalMachineRun", &[StartupPlace::PcRun, StartupPlace::PcRun32]),
        ] {
            let policies = LOCAL_MACHINE.create(&key).unwrap();
            if policies.get_value(policy).is_ok() {
                self.check(&format!("{policy} is free for the test"), false, "somebody uses it");
                continue;
            }
            policies.set_u32(policy, 1).unwrap();
            for &place in places {
                let made = Made::new(place, "policy");
                let state = self.state(&made.0);
                let is_off = state == Loadable::Ready(StartupState::OffByPolicy);
                self.check(&format!("{policy}: {place:?} is off"), is_off, &state);
                self.refused("  and cannot be changed", &made.0, Refusal::ByPolicy);
            }
            policies.remove_value(policy).unwrap();
        }
        let decided = Made::new(StartupPlace::PcPolicy, "decided");
        self.refused("an entry decided by a policy", &decided.0, Refusal::ByPolicy);
        let once = Made::new(StartupPlace::PcOnce, "once");
        self.refused("an entry that starts once", &once.0, Refusal::OnlyOnce);
    }

    /// Well written, but not something that the app would ask to the helper.
    fn hostile_requests(&mut self) {
        let (mine, everyone) =
            (Made::new(StartupPlace::UserRun, "hostile"), Made::new(StartupPlace::PcRun, "hostile"));
        let set = |id: &StartupId, runs: &str, from, to| Command::SetStartup {
            id: id.clone(),
            runs: Some(runs.into()),
            from,
            to,
        };
        let named = |name: &str| StartupId { place: StartupPlace::PcRun, name: name.into() };
        let good = set(&everyone.0, PROGRAM, true, false);
        let stop = Command::StopService { name: ServiceName("rsvc-test-base".into()), dependents: vec![] };
        let package = StartupId { place: StartupPlace::Package, name: r"Nobody_123\Start".into() };
        let requests = [
            ("an entry of the user", vec![set(&mine.0, PROGRAM, true, false)], Refusal::Invalid),
            ("a packaged app", vec![set(&package, PROGRAM, true, false)], Refusal::Invalid),
            (
                "an entry that is not there",
                vec![set(&named("rsvc-test-none"), PROGRAM, true, false)],
                Refusal::Gone,
            ),
            ("another key", vec![set(&named(r"..\RunOnce"), PROGRAM, true, false)], Refusal::Gone),
            ("no name", vec![set(&named(""), PROGRAM, true, false)], Refusal::Gone),
            ("a long name", vec![set(&named(&"a".repeat(20_000)), PROGRAM, true, false)], Refusal::Gone),
            ("another command", vec![set(&everyone.0, "calc.exe", true, false)], Refusal::Different),
            ("a wrong starting point", vec![set(&everyone.0, PROGRAM, false, true)], Refusal::NothingToDo),
            ("no change", vec![set(&everyone.0, PROGRAM, false, false)], Refusal::Different),
            ("twice", vec![good.clone(), good.clone()], Refusal::Invalid),
            ("with a service", vec![good, stop], Refusal::Invalid),
        ];
        let before = switches();
        for (what, commands, reason) in requests {
            self.helper_refuses(what, &commands, &reason);
        }
        let after = switches();
        self.check("  nothing was written", after == before, (&before, &after));
    }
}

/// If this program is a copy with the name of what it has to say, because a packaged app cannot give arguments.
pub fn name_in_file() -> Option<String> {
    let file = std::env::current_exe().ok()?;
    Some(Path::new(&file).file_stem()?.to_str()?.strip_prefix("rsvc-signed-in-")?.to_owned())
}
