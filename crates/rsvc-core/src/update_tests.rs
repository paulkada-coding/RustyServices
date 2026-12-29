use super::{invented::InventedSeal, *};
use std::{collections::VecDeque, sync::mpsc, thread};

const OURS: InventedSeal = InventedSeal(7);

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

fn read(package: &Package, installed: &str) -> Result<Release, Refusal> {
    Release::read(&OURS, &package.text, &package.signature, version(installed))
}

#[test]
fn versions_are_numbers_and_not_texts() {
    assert!(version("0.10.0") > version("0.9.9"));
    assert!(version("1.0.0") > version("0.99.99"));
    assert_eq!(version("0.1.0").to_string(), "0.1.0");
    for wrong in ["", "1", "1.2", "1.2.3.4", "1.2.x", "01.2.3", "+1.2.3", "1.2.-3", " 1.2.3", "1.2.70000"] {
        assert!(wrong.parse::<Version>().is_err(), "{wrong:?}");
    }
}

#[test]
fn a_newer_release_is_accepted_with_its_file() {
    let package = OURS.package("0.2.0", b"the installer");
    let release = read(&package, "0.1.9").unwrap();
    assert_eq!(release.version, version("0.2.0"));
    assert_eq!(release.check(&OURS, &package.setup), Ok(()));
    assert_eq!(release.setup_address(), "download/v0.2.0/RustyWinAdmin-0.2.0-setup.exe");
}

#[test]
fn an_older_version_or_the_same_is_refused() {
    let package = OURS.package("0.2.0", b"the installer");
    for installed in ["0.2.0", "0.2.1", "0.10.0", "1.0.0"] {
        assert_eq!(read(&package, installed), Err(Refusal::NotNewer(version("0.2.0"))));
    }
}

#[test]
fn an_older_release_cannot_pass_for_a_new_one() {
    let mut package = OURS.package("0.1.0", b"the installer");
    package.text = String::from_utf8(package.text).unwrap().replace("0.1.0", "9.0.0").into_bytes();
    assert_eq!(read(&package, "0.2.0"), Err(Refusal::NotOurs));
}

#[test]
fn only_our_signature_is_good() {
    let good = OURS.package("0.2.0", b"the installer");
    let stranger = InventedSeal(8).package("0.2.0", b"the installer");
    assert_eq!(read(&stranger, "0.1.0"), Err(Refusal::NotOurs));
    for signature in
        [vec![], good.signature[..63].to_vec(), [&good.signature[..], &[0]].concat(), vec![0; 64]]
    {
        assert_eq!(read(&Package { signature, ..good.clone() }, "0.1.0"), Err(Refusal::NotOurs));
    }
}

#[test]
fn a_damaged_file_is_refused() {
    let package = OURS.package("0.2.0", b"the installer");
    let release = read(&package, "0.1.0").unwrap();
    for file in [&b"the installeR"[..], b"the installe", b"the installer ", b""] {
        assert_eq!(release.check(&OURS, file), Err(Refusal::Damaged));
    }
}

#[test]
fn a_signed_text_that_makes_no_sense_is_refused() {
    let hash = "0".repeat(64);
    for text in [
        "".to_owned(),
        "{}".into(),
        format!(r#"{{"app":"Another","version":"0.2.0","size":1,"sha256":"{hash}"}}"#),
        format!(r#"{{"app":"RustyWinAdmin","version":"0.2","size":1,"sha256":"{hash}"}}"#),
        format!(r#"{{"app":"RustyWinAdmin","version":"0.2.0","size":0,"sha256":"{hash}"}}"#),
        format!(r#"{{"app":"RustyWinAdmin","version":"0.2.0","size":999999999,"sha256":"{hash}"}}"#),
        format!(r#"{{"app":"RustyWinAdmin","version":"0.2.0","size":-1,"sha256":"{hash}"}}"#),
    ] {
        let signature = OURS.sign(text.as_bytes());
        let result = Release::read(&OURS, text.as_bytes(), &signature, version("0.1.0"));
        assert_eq!(result, Err(Refusal::Unreadable), "{text}");
    }
    let more = OURS.text("0.2.0", b"x");
    let more = String::from_utf8(more).unwrap().replace('}', r#","new":true}"#);
    let signature = OURS.sign(more.as_bytes());
    assert!(Release::read(&OURS, more.as_bytes(), &signature, version("0.1.0")).is_ok(), "it can say more");
}

#[test]
fn hexadecimal_there_and_back() {
    assert_eq!(from_hex(&hex(&[0, 15, 255])), Some(vec![0, 15, 255]));
    for wrong in ["0", "0g", "+1", "èè"] {
        assert_eq!(from_hex(wrong), None, "{wrong}");
    }
}

/// One end of a channel inside the test.
struct End {
    sender: mpsc::Sender<Vec<u8>>,
    receiver: mpsc::Receiver<Vec<u8>>,
    waiting: VecDeque<u8>,
}

fn ends() -> (End, End) {
    let (to_second, from_first) = mpsc::channel();
    let (to_first, from_second) = mpsc::channel();
    let end = |sender, receiver| End { sender, receiver, waiting: VecDeque::new() };
    (end(to_second, from_second), end(to_first, from_first))
}

impl Read for End {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.waiting.is_empty() {
            match self.receiver.recv() {
                Ok(bytes) => self.waiting.extend(bytes),
                Err(_) => return Ok(0),
            }
        }
        self.waiting.read(buffer)
    }
}

impl Write for End {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.sender.send(bytes.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Invented {
    in_use: bool,
    fails: bool,
    installed: Vec<Vec<u8>>,
}

fn problem() -> Problem {
    Problem { code: 5, message: "no".into() }
}

impl Installer for Invented {
    fn is_in_use(&mut self) -> bool {
        self.in_use
    }

    fn install(&mut self, setup: &[u8]) -> Result<(), Problem> {
        if self.fails {
            return Err(problem());
        }
        self.installed.push(setup.to_vec());
        Ok(())
    }
}

/// Both sides, and what was installed.
fn exchange(package: Package, mut installer: Invented) -> (io::Result<Reply>, Vec<Vec<u8>>) {
    let (mut app, mut helper) = ends();
    let helper = thread::spawn(move || {
        let _ = accept(&mut helper, &OURS, version("0.1.0"), &mut installer);
        installer.installed
    });
    let reply = offer(&mut app, &package);
    drop(app);
    (reply, helper.join().unwrap())
}

#[test]
fn the_helper_installs_what_is_ours() {
    let setup = vec![3; 200_000];
    let (reply, installed) = exchange(OURS.package("0.2.0", &setup), Invented::default());
    assert_eq!((reply.unwrap(), installed), (Reply::Installed, vec![setup]));
}

#[test]
fn the_helper_does_not_trust_the_app() {
    let good = OURS.package("0.2.0", b"the installer");
    let cases = [
        (InventedSeal(9).package("0.2.0", b"the installer"), Refusal::NotOurs),
        (OURS.package("0.1.0", b"the installer"), Refusal::NotNewer(version("0.1.0"))),
        (OURS.package("0.0.9", b"the installer"), Refusal::NotNewer(version("0.0.9"))),
        (Package { setup: b"the installeR".to_vec(), ..good }, Refusal::Damaged),
    ];
    for (package, refusal) in cases {
        let (reply, installed) = exchange(package, Invented::default());
        assert_eq!((reply.unwrap(), installed), (Reply::Refused(refusal), vec![]));
    }
}

#[test]
fn an_app_that_goes_away_half_way_installs_nothing() {
    let (mut app, mut helper) = ends();
    let mut installer = Invented::default();
    let package = OURS.package("0.2.0", b"the installer");
    let text = String::from_utf8(package.text).unwrap();
    send(&mut app, &Offer { text, signature: hex(&package.signature) }).unwrap();
    app.write_all(b"the inst").unwrap();
    drop(app);
    assert!(accept(&mut helper, &OURS, version("0.1.0"), &mut installer).is_err());
    assert!(installer.installed.is_empty());
}

#[test]
fn in_use_or_failed() {
    let package = || OURS.package("0.2.0", b"the installer");
    let (reply, installed) = exchange(package(), Invented { in_use: true, ..Invented::default() });
    assert_eq!((reply.unwrap(), installed), (Reply::InUse, vec![]));
    let (reply, _) = exchange(package(), Invented { fails: true, ..Invented::default() });
    assert_eq!(reply.unwrap(), Reply::Failed(problem()));
}
