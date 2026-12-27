use super::*;
use rsvc_core::update::invented::InventedSeal;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const OURS: InventedSeal = InventedSeal(7);
const SETUP: &[u8] = b"the installer of the new version";
const PATIENCE: Duration = Duration::from_secs(10);
/// Longer than any test.
const NEVER: Duration = Duration::from_secs(3600);
const BY_HAND: Rhythm = Rhythm { first: NEVER, every: NEVER, retry: NEVER };

type Answer = Result<Option<Reply>, Problem>;

/// An invented network, and an invented program with administrator rights.
#[derive(Default)]
struct World {
    /// What is at each address. `None`: no network.
    files: Option<HashMap<String, Vec<u8>>>,
    fetched: Vec<String>,
    answer: Option<Answer>,
    installed: Vec<Package>,
}

#[derive(Clone, Default)]
struct Source(Arc<Mutex<World>>);

impl Seal for Source {
    fn is_ours(&self, text: &[u8], signature: &[u8]) -> bool {
        OURS.is_ours(text, signature)
    }

    fn sha256(&self, bytes: &[u8]) -> Option<[u8; 32]> {
        OURS.sha256(bytes)
    }
}

fn error(message: &str) -> Problem {
    Problem { code: 0, message: message.into() }
}

impl UpdateSource for Source {
    fn fetch(&mut self, address: &str, limit: usize) -> Result<Vec<u8>, Problem> {
        let mut world = self.0.lock().unwrap();
        world.fetched.push(address.into());
        let files = world.files.as_ref().ok_or_else(|| error("no network"))?;
        let file = files.get(address).ok_or_else(|| error("404"))?;
        if file.len() > limit { Err(error("too long")) } else { Ok(file.clone()) }
    }

    fn install(&mut self, package: &Package) -> Answer {
        let mut world = self.0.lock().unwrap();
        world.installed.push(package.clone());
        world.answer.take().expect("nobody asked to install")
    }
}

struct Test {
    source: Source,
    folder: PathBuf,
    ask: mpsc::Sender<Ask>,
    states: mpsc::Receiver<Updates>,
}

impl Test {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("rsvc-updates-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Self::open(Source::default(), folder, BY_HAND)
    }

    fn open(source: Source, folder: PathBuf, rhythm: Rhythm) -> Self {
        let (sender, states) = mpsc::channel();
        let announce = move |state| {
            let _ = sender.send(state);
        };
        let ask = start(source.clone(), &folder, "0.1.0".parse().unwrap(), rhythm, announce);
        Self { source, folder, ask, states }
    }

    /// The app is closed and opened.
    fn again(self, rhythm: Rhythm) -> Self {
        let (source, folder) = (self.source.clone(), self.folder.clone());
        Self::open(source, folder, rhythm)
    }

    fn publish(&self, version: &str, change: impl FnOnce(&mut Package)) {
        let mut package = OURS.package(version, SETUP);
        change(&mut package);
        let address = format!("download/v{version}/RustyServices-{version}-setup.exe");
        self.source.0.lock().unwrap().files = Some(HashMap::from([
            (TEXT.to_owned(), package.text),
            (SIGNATURE.to_owned(), package.signature),
            (address, package.setup),
        ]));
    }

    fn next(&self) -> Updates {
        self.states.recv_timeout(PATIENCE).expect("a state")
    }

    /// The last state after an answer.
    fn ask(&self, ask: Ask) -> Updates {
        while self.states.try_recv().is_ok() {}
        self.ask.send(ask).unwrap();
        loop {
            let state = self.next();
            let is_busy =
                matches!(state.stage, Stage::Checking | Stage::Downloading(_) | Stage::Installing(_));
            if !is_busy {
                return state;
            }
        }
    }

    fn setups_fetched(&self) -> usize {
        let world = self.source.0.lock().unwrap();
        world.fetched.iter().filter(|address| address.ends_with(".exe")).count()
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        // Only at the end: `again` opens the same folder.
        if Arc::strong_count(&self.source.0) <= 2 {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

fn ready(version: &str) -> Stage {
    Stage::Ready(version.parse().unwrap())
}

#[test]
fn a_new_version_is_downloaded_once_and_waits_also_without_network() {
    let test = Test::new("once");
    assert_eq!(test.next(), Updates { automatic: true, ..Updates::default() });
    test.publish("0.2.0", |_| {});
    assert_eq!(test.ask(Ask::Check), Updates { automatic: true, stage: ready("0.2.0"), said: None });
    assert_eq!(test.ask(Ask::Check).stage, ready("0.2.0"));
    assert_eq!(test.setups_fetched(), 1);

    test.source.0.lock().unwrap().files = None;
    let state = test.ask(Ask::Check);
    assert_eq!(state.stage, ready("0.2.0"), "it is still good");
    assert_eq!(state.said, Some(Said::CannotCheck(error("no network").into())));
    let test = test.again(BY_HAND);
    assert_eq!(test.next().stage, ready("0.2.0"));
}

#[test]
fn nothing_new() {
    for version in ["0.1.0", "0.0.9"] {
        let test = Test::new(&format!("nothing-{version}"));
        test.next();
        test.publish(version, |_| {});
        let state = test.ask(Ask::Check);
        assert_eq!((state.stage, state.said), (Stage::Idle, Some(Said::UpToDate)));
        assert_eq!(test.setups_fetched(), 0);
    }
}

#[test]
fn what_is_not_ours_or_is_damaged_is_never_offered() {
    type Damage = fn(&mut Package);
    let cases: [(&str, Damage, Refusal); 4] = [
        ("changed", |package| package.setup[3] ^= 1, Refusal::Damaged),
        ("interrupted", |package| package.setup.truncate(10), Refusal::Damaged),
        ("text", |package| package.text[40] ^= 1, Refusal::NotOurs),
        ("stranger", |package| *package = InventedSeal(8).package("0.2.0", SETUP), Refusal::NotOurs),
    ];
    for (name, damage, refusal) in cases {
        let test = Test::new(name);
        test.next();
        test.publish("0.2.0", damage);
        let state = test.ask(Ask::Check);
        assert_eq!(state.stage, Stage::Idle, "{name}");
        assert_eq!(state.said, Some(Said::CannotCheck(refusal.into())), "{name}");
        // The next attempt starts from nothing.
        test.publish("0.2.0", |_| {});
        assert_eq!(test.ask(Ask::Check).stage, ready("0.2.0"), "{name}");
    }
}

#[test]
fn a_file_changed_while_it_waits_is_not_installed() {
    let test = Test::new("changed-later");
    test.next();
    test.publish("0.2.0", |_| {});
    test.ask(Ask::Check);
    fs::write(test.folder.join("update").join("setup.exe"), b"something else").unwrap();
    let state = test.ask(Ask::Install);
    assert_eq!(state.said, Some(Said::CannotInstall(Refusal::Damaged.into())));
    assert_eq!(state.stage, Stage::Idle);
    assert!(test.source.0.lock().unwrap().installed.is_empty());
    assert_eq!(test.ask(Ask::Check).stage, ready("0.2.0"), "it is downloaded again");
}

#[test]
fn the_user_says_no_and_then_yes() {
    let test = Test::new("no-then-yes");
    test.next();
    assert_eq!(test.ask(Ask::Install).stage, Stage::Idle, "there is nothing to install");
    test.publish("0.2.0", |_| {});
    test.ask(Ask::Check);
    let answer = |answer| {
        test.source.0.lock().unwrap().answer = Some(answer);
        test.ask(Ask::Install)
    };
    let state = answer(Ok(None));
    assert_eq!((state.stage, state.said), (ready("0.2.0"), None));

    for (reply, trouble) in [
        (Ok(Some(Reply::InUse)), Trouble::InUse),
        (Ok(Some(Reply::Failed(error("full")))), error("full").into()),
        (Ok(Some(Reply::Refused(Refusal::NotOurs))), Refusal::NotOurs.into()),
        (Err(error("lost")), error("lost").into()),
    ] {
        let state = answer(reply);
        assert_eq!((state.stage, state.said), (ready("0.2.0"), Some(Said::CannotInstall(trouble))));
    }

    let state = answer(Ok(Some(Reply::Installed)));
    assert_eq!((state.stage, state.said), (Stage::Installed("0.2.0".parse().unwrap()), None));
    assert_eq!(test.source.0.lock().unwrap().installed.last(), Some(&OURS.package("0.2.0", SETUP)));
    assert!(!test.folder.join("update").exists(), "nothing is left");
}

#[test]
fn it_looks_by_itself_unless_it_was_turned_off() {
    let soon = Rhythm { first: Duration::ZERO, every: NEVER, retry: Duration::from_millis(1) };
    let test = Test::new("by-itself");
    test.next();
    assert!(!test.ask(Ask::Automatic(false)).automatic);
    let test = test.again(soon);
    assert!(!test.next().automatic, "the choice is remembered");
    assert!(test.states.recv_timeout(Duration::from_millis(200)).is_err());
    assert!(test.source.0.lock().unwrap().fetched.is_empty(), "the network was not used");

    // Without network it tries again, and says nothing.
    assert!(test.ask(Ask::Automatic(true)).automatic);
    let end = Instant::now() + PATIENCE;
    while test.source.0.lock().unwrap().fetched.len() < 3 {
        assert!(Instant::now() < end);
        assert_eq!(test.next().said, None);
    }
    test.publish("0.2.0", |_| {});
    while test.next().stage != ready("0.2.0") {}
}

#[test]
fn a_choice_that_cannot_be_read_leaves_the_network_alone() {
    let test = Test::new("unreadable");
    test.next();
    fs::create_dir_all(&test.folder).unwrap();
    fs::write(test.folder.join("updates.json"), "???").unwrap();
    let test = test.again(BY_HAND);
    assert!(!test.next().automatic);
}
