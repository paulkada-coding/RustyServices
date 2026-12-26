//! Looks for new versions of the app, downloads them and has them installed, in a thread of its own. Nothing is installed
//! without being asked, and nothing that is not ours is ever offered.

use rsvc_core::{
    source::Problem,
    update::{MAX_SETUP, MAX_TEXT, Package, Refusal, Release, Reply, SIGNATURE_LENGTH, Seal, Version},
};
use std::{
    fmt, fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

/// The signed text of the last release, and its signature, after the address of the releases.
const TEXT: &str = "latest/download/update.json";
const SIGNATURE: &str = "latest/download/update.json.sig";

/// What the updates need from Windows and from the network.
pub trait UpdateSource: Seal + Send + 'static {
    /// `address` comes after the one of the releases. A longer answer than `limit` is an error.
    fn fetch(&mut self, address: &str, limit: usize) -> Result<Vec<u8>, Problem>;
    /// Asks for the permission and waits for the end. `None`: the user said no.
    fn install(&mut self, package: &Package) -> Result<Option<Reply>, Problem>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Check,
    /// Whether to look for new versions without being asked.
    Automatic(bool),
    Install,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Checking,
    Downloading(Version),
    /// Downloaded and checked: it can be installed.
    Ready(Version),
    Installing(Version),
    /// The files on the disk are the new ones: the app has to start again.
    Installed(Version),
}

/// The answer to something that the user asked. What the app does by itself says nothing when it does not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    UpToDate,
    CannotCheck(Trouble),
    CannotInstall(Trouble),
    CannotSave(Problem),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Problem(Problem),
    Refused(Refusal),
    InUse,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Problem(problem) => problem.fmt(f),
            Self::Refused(refusal) => write!(f, "{refusal}."),
            Self::InUse => f.write_str(
                "another user of this PC has the app open, or a change is being made. Try again after that.",
            ),
        }
    }
}

impl From<Problem> for Trouble {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

impl From<Refusal> for Trouble {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Updates {
    pub automatic: bool,
    pub stage: Stage,
    pub said: Option<Said>,
}

#[derive(Clone, Copy)]
pub struct Rhythm {
    /// After the start of the app, which has more urgent things to do.
    pub first: Duration,
    pub every: Duration,
    /// After an attempt that did not work.
    pub retry: Duration,
}

impl Default for Rhythm {
    fn default() -> Self {
        const HOUR: Duration = Duration::from_secs(60 * 60);
        Self { first: Duration::from_secs(10), every: 24 * HOUR, retry: HOUR }
    }
}

/// `folder` is the one of the app for this user. `announce` receives the state whenever it changes. The thread ends when
/// the answer of this function is dropped.
pub fn start(
    source: impl UpdateSource,
    folder: &Path,
    installed: Version,
    rhythm: Rhythm,
    announce: impl Fn(Updates) + Send + 'static,
) -> mpsc::Sender<Ask> {
    let (sender, asked) = mpsc::channel();
    let store = Store { folder: folder.to_owned() };
    thread::spawn(move || {
        let state = Updates { automatic: store.is_automatic(), ..Updates::default() };
        let mut worker = Worker { source, store, installed, state, announce };
        worker.start();
        worker.serve(&asked, rhythm);
    });
    sender
}

struct Worker<S, A> {
    source: S,
    store: Store,
    installed: Version,
    state: Updates,
    announce: A,
}

impl<S: UpdateSource, A: Fn(Updates)> Worker<S, A> {
    fn start(&mut self) {
        // Downloaded another time, and not installed yet.
        if let Some((release, _)) = self.saved() {
            self.state.stage = Stage::Ready(release.version);
        }
        self.tell();
    }

    fn serve(&mut self, asked: &mpsc::Receiver<Ask>, rhythm: Rhythm) {
        let mut next = Instant::now() + rhythm.first;
        while !matches!(self.state.stage, Stage::Installed(_)) {
            let ask = if self.state.automatic {
                match asked.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(ask) => Some(ask),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match asked.recv() {
                    Ok(ask) => Some(ask),
                    Err(_) => return,
                }
            };
            self.state.said = None;
            match ask {
                Some(Ask::Automatic(automatic)) => match self.store.set_automatic(automatic) {
                    Ok(()) => self.state.automatic = automatic,
                    Err(error) => self.state.said = Some(Said::CannotSave(problem(&error))),
                },
                Some(Ask::Install) => {
                    if let Err(trouble) = self.install() {
                        self.state.said = Some(Said::CannotInstall(trouble));
                    }
                }
                Some(Ask::Check) | None => {
                    let result = self.check();
                    next = Instant::now() + if result.is_ok() { rhythm.every } else { rhythm.retry };
                    if ask.is_some() {
                        self.state.said = match result {
                            Ok(true) => None,
                            Ok(false) => Some(Said::UpToDate),
                            Err(trouble) => Some(Said::CannotCheck(trouble)),
                        };
                    }
                }
            }
            self.tell();
        }
    }

    fn tell(&self) {
        (self.announce)(self.state.clone());
    }

    fn enter(&mut self, stage: Stage) {
        self.state.stage = stage;
        self.tell();
    }

    /// Whether there is a new version, ready to be installed. If it cannot be known, one that was ready still is.
    fn check(&mut self) -> Result<bool, Trouble> {
        let before = self.state.stage;
        self.enter(Stage::Checking);
        let result = self.look();
        self.state.stage = match &result {
            Ok(Some(version)) => Stage::Ready(*version),
            Ok(None) => Stage::Idle,
            Err(_) if matches!(before, Stage::Ready(_)) => before,
            Err(_) => Stage::Idle,
        };
        result.map(|version| version.is_some())
    }

    fn look(&mut self) -> Result<Option<Version>, Trouble> {
        let text = self.source.fetch(TEXT, MAX_TEXT)?;
        let signature = self.source.fetch(SIGNATURE, SIGNATURE_LENGTH)?;
        let release = match Release::read(&self.source, &text, &signature, self.installed) {
            Ok(release) => release,
            Err(Refusal::NotNewer(_)) => {
                self.store.forget();
                return Ok(None);
            }
            Err(refusal) => return Err(refusal.into()),
        };
        if self.saved().is_some_and(|(_, package)| package.text == text) {
            return Ok(Some(release.version));
        }
        self.enter(Stage::Downloading(release.version));
        let setup = self.source.fetch(&release.setup_address(), release.size)?;
        release.check(&self.source, &setup)?;
        self.store.save(&Package { text, signature, setup }).map_err(|error| problem(&error))?;
        Ok(Some(release.version))
    }

    /// What was downloaded, checked again: any program of the user can change those files. What is not good is deleted.
    fn saved(&self) -> Option<(Release, Package)> {
        let package = self.store.load().ok()?;
        let good = Release::read(&self.source, &package.text, &package.signature, self.installed)
            .and_then(|release| release.check(&self.source, &package.setup).map(|()| release));
        match good {
            Ok(release) => Some((release, package)),
            Err(_) => {
                self.store.forget();
                None
            }
        }
    }

    fn install(&mut self) -> Result<(), Trouble> {
        if !matches!(self.state.stage, Stage::Ready(_)) {
            return Ok(());
        }
        let Some((release, package)) = self.saved() else {
            self.state.stage = Stage::Idle;
            return Err(Refusal::Damaged.into());
        };
        self.enter(Stage::Installing(release.version));
        let reply = self.source.install(&package);
        self.state.stage = Stage::Ready(release.version);
        match reply? {
            // The user said no: nothing to explain.
            None => Ok(()),
            Some(Reply::Installed) => {
                self.state.stage = Stage::Installed(release.version);
                self.store.forget();
                Ok(())
            }
            Some(Reply::InUse) => Err(Trouble::InUse),
            Some(Reply::Failed(problem)) => Err(problem.into()),
            Some(Reply::Refused(refusal)) => Err(refusal.into()),
            Some(Reply::Continue) => Err(problem(&io::ErrorKind::InvalidData.into()).into()),
        }
    }
}

/// The files of this user: the choice, and the version that waits.
struct Store {
    folder: PathBuf,
}

const ON: &str = r#"{"automatic":true}"#;
const OFF: &str = r#"{"automatic":false}"#;

impl Store {
    fn choice(&self) -> PathBuf {
        self.folder.join("updates.json")
    }

    /// On, unless the user turned it off. If the choice is there but cannot be read, the network is left alone.
    fn is_automatic(&self) -> bool {
        match fs::read_to_string(self.choice()) {
            Ok(text) => text.trim() == ON,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    }

    fn set_automatic(&self, automatic: bool) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        fs::write(self.choice(), if automatic { ON } else { OFF })
    }

    fn files(&self) -> [PathBuf; 3] {
        ["update.json", "update.json.sig", "setup.exe"].map(|name| self.folder.join("update").join(name))
    }

    fn load(&self) -> io::Result<Package> {
        let [text, signature, setup] = self.files();
        Ok(Package {
            text: read(&text, MAX_TEXT)?,
            signature: read(&signature, SIGNATURE_LENGTH)?,
            setup: read(&setup, MAX_SETUP)?,
        })
    }

    /// If it stops half-way, what is there will not pass the checks.
    fn save(&self, package: &Package) -> io::Result<()> {
        self.forget();
        fs::create_dir_all(self.folder.join("update"))?;
        let [text, signature, setup] = self.files();
        fs::write(setup, &package.setup)?;
        fs::write(signature, &package.signature)?;
        fs::write(text, &package.text)
    }

    /// Only files of ours, one by one.
    fn forget(&self) {
        for file in self.files() {
            let _ = fs::remove_file(file);
        }
        let _ = fs::remove_dir(self.folder.join("update"));
    }
}

/// One byte more than the limit is enough to fail the checks.
fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn problem(error: &io::Error) -> Problem {
    Problem { code: 0, message: error.to_string().into() }
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
