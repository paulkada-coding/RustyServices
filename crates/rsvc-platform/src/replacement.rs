//! Opening this app where Windows would open its consoles.
//!
//! Windows opens every `.msc` file with the command of one registry key. While the replacement is on, that command is
//! `rsvc-launcher`, which opens the app for the consoles that the user chose and gives everything else to `mmc.exe`.
//! See `docs/security.md`.

use crate::{
    console::Console,
    error::problem,
    helper::{Prompt, ask_elevated, wait},
};
use rsvc_core::source::Problem;
use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::Com::CoTaskMemFree,
        UI::Shell::{
            FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify,
            SHGetKnownFolderPath,
        },
    },
    core::Error,
};
use windows_registry::{Key, LOCAL_MACHINE};

pub const LAUNCHER_FILE: &str = "rsvc-launcher.exe";

/// The consoles in whose place the app opens. Each is a choice of its own: here tasks cannot be created, in the console they can.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Consoles {
    pub services: bool,
    pub tasks: bool,
    pub events: bool,
}

impl Consoles {
    pub const NONE: Self = Self { services: false, tasks: false, events: false };
    /// The first four are those of the versions that had only two consoles: Windows may still have them.
    const ALL: [&str; 8] = [
        "--consoles=none",
        "--consoles=services",
        "--consoles=tasks",
        "--consoles=both",
        "--consoles=events",
        "--consoles=services,events",
        "--consoles=tasks,events",
        "--consoles=all",
    ];

    /// What the helper is started with, instead of the name of a pipe, and the launcher before the file to open.
    pub fn argument(self) -> &'static str {
        Self::ALL
            [Console::ALL.iter().enumerate().map(|(ix, it)| usize::from(self.has(*it)) << ix).sum::<usize>()]
    }

    pub fn from_argument(argument: &OsStr) -> Option<Self> {
        let number = Self::ALL.iter().position(|text| argument == *text)?;
        let add = |consoles: Self, (ix, console): (usize, &Console)| {
            consoles.with(*console, number & (1 << ix) != 0)
        };
        Some(Console::ALL.iter().enumerate().fold(Self::NONE, add))
    }

    pub fn has(self, console: Console) -> bool {
        match console {
            Console::Services => self.services,
            Console::TaskScheduler => self.tasks,
            Console::EventViewer => self.events,
        }
    }

    /// The same, except for one.
    pub fn with(mut self, console: Console, replaced: bool) -> Self {
        match console {
            Console::Services => self.services = replaced,
            Console::TaskScheduler => self.tasks = replaced,
            Console::EventViewer => self.events = replaced,
        }
        self
    }

    fn is_within(self, other: Self) -> bool {
        Console::ALL.into_iter().all(|console| self.has(console) <= other.has(console))
    }
}

/// For the whole PC. Never the one of the user: any program can write there, and malware has used it to get
/// administrator rights.
const KEY: &str = r"SOFTWARE\Classes\MSCFile\shell\open\command";
/// The replacement starts only from this, so going back needs nothing to be remembered.
const WINDOWS_COMMAND: &str = r#"%SystemRoot%\system32\mmc.exe "%1" %*"#;
/// Some versions of Windows 11 write it so. It is the same command.
const WINDOWS_COMMAND_QUOTED: &str = r#""%SystemRoot%\system32\mmc.exe" "%1" %*"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replacement {
    Off,
    /// At least for one.
    On(Consoles),
    /// Another program, or somebody, has changed the command: it is left alone.
    Other,
    /// Off, and this copy cannot turn it on: it is not where the installer puts it.
    NotInstalled,
}

pub fn read() -> Result<Replacement, Problem> {
    let state = open(false).and_then(|key| read_from(&key)).map_err(explain)?;
    Ok(if state == Replacement::Off && !is_installed() { Replacement::NotInstalled } else { state })
}

/// For the app: asks for permission, waits for the answer and reads the result. So never call it from the UI thread. If
/// the user refuses, nothing has changed and it is not an error.
pub fn ask(wanted: Consoles) -> Result<Replacement, Problem> {
    let problem_of = |error: io::Error| match error.raw_os_error() {
        Some(code) => problem(code as u32),
        None => Problem { code: 0, message: error.to_string().into() },
    };
    if let Prompt::Accepted(process) = ask_elevated(wanted.argument()).map_err(problem_of)? {
        match wait(&process).map_err(problem_of)? {
            0 => {}
            FAILED => return Err(own_problem("it was refused")),
            code => return Err(problem(code)),
        }
    }
    read()
}

/// What the helper ends with when it is not an error of Windows.
const FAILED: u32 = u32::MAX;

/// For the helper, which has the rights to do it. The answer is what it has to end with: 0 if it is done.
pub fn replace(wanted: Consoles) -> u32 {
    // In another folder a normal program could replace the launcher, which Windows starts for programs with full rights too.
    let ours =
        launcher().ok().filter(|launcher| launcher.is_file()).map(|launcher| command(&launcher, wanted));
    let result = match open(true).and_then(|key| write_to(&key, wanted, ours.as_deref(), is_installed())) {
        // Without a command there is nothing of ours to remove.
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(wanted == Consoles::NONE),
        result => result,
    };
    match result {
        Ok(true) => {
            // SAFETY: no pointers. The programs that are open look again at what opens the files.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
            0
        }
        Ok(false) => FAILED,
        Err(error) => explain(error).code,
    }
}

fn explain(error: Error) -> Problem {
    let code = error.code().0 as u32;
    problem(if code >> 16 == 0x8007 { code & 0xFFFF } else { code })
}

fn own_problem(message: &str) -> Problem {
    Problem { code: 0, message: message.into() }
}

fn open(write: bool) -> Result<Key, Error> {
    let mut options = LOCAL_MACHINE.options();
    options.read();
    if write {
        options.write();
    }
    options.open(KEY)
}

fn read_from(key: &Key) -> Result<Replacement, Error> {
    let command = key.get_string("")?;
    let is_windows = |theirs: &str| command.eq_ignore_ascii_case(theirs);
    Ok(if [WINDOWS_COMMAND, WINDOWS_COMMAND_QUOTED].into_iter().any(is_windows) {
        Replacement::Off
    } else if let Some(at) = command.to_ascii_lowercase().find(LAUNCHER_FILE) {
        // Wherever it is: it must always be possible to turn it off. The same if somebody has changed what follows.
        let mut words = command[at..].split_whitespace().skip(1);
        Replacement::On(words.find_map(|word| Consoles::from_argument(word.as_ref())).unwrap_or_default())
    } else {
        Replacement::Other
    })
}

/// Whether it is done. `ours` is the command for `wanted`, if the launcher is there. A copy that is not installed can only
/// replace less than now.
fn write_to(key: &Key, wanted: Consoles, ours: Option<&str>, is_installed: bool) -> Result<bool, Error> {
    let now = read_from(key)?;
    if wanted == Consoles::NONE {
        if matches!(now, Replacement::On(_)) {
            key.set_expand_string("", WINDOWS_COMMAND)?;
        }
        return Ok(!matches!(read_from(key)?, Replacement::On(_)));
    }
    let is_allowed = match now {
        Replacement::Other => false,
        Replacement::On(now) => is_installed || wanted.is_within(now),
        Replacement::Off | Replacement::NotInstalled => is_installed,
    };
    let Some(ours) = ours.filter(|_| is_allowed) else { return Ok(false) };
    key.set_expand_string("", ours)?;
    Ok(key.get_string("")? == ours)
}

fn command(launcher: &Path, consoles: Consoles) -> String {
    format!(r#""{}" {} "%1" %*"#, launcher.display(), consoles.argument())
}

/// Where the installer puts it, asked to Windows: the variables of the environment can be changed by who starts us.
fn installed_folder() -> Result<PathBuf, Error> {
    // SAFETY: Windows gives a text that ends with a zero, and it is released once, after copying it.
    let programs = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)?;
        let text = path.to_hstring();
        CoTaskMemFree(Some(path.0.cast()));
        text.to_os_string()
    };
    Ok(PathBuf::from(programs).join("RustyWinAdmin"))
}

fn launcher() -> Result<PathBuf, Error> {
    installed_folder().map(|folder| folder.join(LAUNCHER_FILE))
}

/// Whether this program is where the installer puts it.
pub(crate) fn is_installed() -> bool {
    let (Ok(folder), Ok(program)) = (installed_folder(), std::env::current_exe()) else { return false };
    program.parent().is_some_and(|parent| parent.as_os_str().eq_ignore_ascii_case(&folder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_registry::{CURRENT_USER, Type};

    /// A key of our own, not the one that Windows uses. Removed also if the test fails.
    struct Scratch(String, Key);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = format!(r"Software\rsvc-test-{name}-{}", std::process::id());
            let key = CURRENT_USER.create(&path).unwrap();
            Self(path, key)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    const SERVICES: Consoles = Consoles { services: true, ..Consoles::NONE };
    const TASKS: Consoles = Consoles { tasks: true, ..Consoles::NONE };
    const EVENTS: Consoles = Consoles { events: true, ..Consoles::NONE };
    const BOTH: Consoles = Consoles { events: false, ..EVERY };
    const EVERY: Consoles = Consoles { services: true, tasks: true, events: true };

    fn ours(consoles: Consoles) -> String {
        command(Path::new(r"C:\Program Files\RustyWinAdmin\rsvc-launcher.exe"), consoles)
    }

    fn write(key: &Key, wanted: Consoles, is_installed: bool) -> bool {
        write_to(key, wanted, Some(&ours(wanted)), is_installed).unwrap()
    }

    #[test]
    fn the_command_says_which_consoles_and_keeps_what_follows() {
        let expected = r#""C:\Program Files\RustyWinAdmin\rsvc-launcher.exe" --consoles=services "%1" %*"#;
        assert_eq!(ours(SERVICES), expected);
        let two = [SERVICES, TASKS].map(|one| one.with(Console::EventViewer, true));
        for consoles in [Consoles::NONE, SERVICES, TASKS, BOTH, EVENTS, two[0], two[1], EVERY] {
            assert_eq!(Consoles::from_argument(consoles.argument().as_ref()), Some(consoles));
            for console in Console::ALL {
                assert!(consoles.with(console, true).has(console));
                assert!(!consoles.with(console, false).has(console));
            }
        }
        assert_eq!(SERVICES.with(Console::TaskScheduler, true), BOTH);
        assert_eq!(BOTH.with(Console::Services, false), TASKS);
        // Written by the versions before the Event Viewer.
        let old = [("services", SERVICES), ("tasks", TASKS), ("both", BOTH), ("all", EVERY)];
        for (name, consoles) in old {
            assert_eq!(consoles.argument(), format!("--consoles={name}"));
        }
        assert_eq!(Consoles::from_argument("--consoles=some".as_ref()), None);
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn on_and_off_again_leaves_everything_as_before() {
        let scratch = Scratch::new("on-off");
        let key = &scratch.1;
        key.set_expand_string("", WINDOWS_COMMAND).unwrap();
        let before = key.get_value("").unwrap();
        assert_eq!(read_from(key).unwrap(), Replacement::Off);
        for wanted in [SERVICES, SERVICES, BOTH, TASKS, EVERY] {
            assert!(write(key, wanted, true));
            assert_eq!(read_from(key).unwrap(), Replacement::On(wanted));
            assert_eq!(key.get_string("").unwrap(), ours(wanted));
            assert_eq!(key.get_type("").unwrap(), Type::ExpandString);
        }
        for _ in 0..2 {
            assert!(write(key, Consoles::NONE, true));
            assert_eq!(key.get_value("").unwrap(), before);
        }
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn the_command_of_windows_can_have_quotes() {
        let scratch = Scratch::new("quotes");
        let key = &scratch.1;
        key.set_expand_string("", WINDOWS_COMMAND_QUOTED).unwrap();
        assert_eq!(read_from(key).unwrap(), Replacement::Off);
        assert!(write(key, SERVICES, true) && write(key, Consoles::NONE, true));
        assert_eq!(key.get_string("").unwrap(), WINDOWS_COMMAND);
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn a_choice_of_others_is_not_touched() {
        let scratch = Scratch::new("others");
        let key = &scratch.1;
        let theirs = r#""C:\Tools\other.exe" "%1""#;
        key.set_string("", theirs).unwrap();
        assert_eq!(read_from(key).unwrap(), Replacement::Other);
        assert!(!write(key, SERVICES, true));
        assert!(write(key, Consoles::NONE, true), "there is nothing of ours to remove");
        assert_eq!(key.get_string("").unwrap(), theirs);
        assert_eq!(key.get_type("").unwrap(), Type::String);
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn a_copy_that_is_not_installed_can_only_replace_less() {
        let scratch = Scratch::new("copy");
        let key = &scratch.1;
        key.set_expand_string("", WINDOWS_COMMAND).unwrap();
        assert!(!write(key, SERVICES, false));
        assert_eq!(read_from(key).unwrap(), Replacement::Off);
        assert!(write(key, SERVICES, true));
        assert!(!write(key, BOTH, false));
        assert!(!write(key, TASKS, false));
        assert_eq!(read_from(key).unwrap(), Replacement::On(SERVICES));
        assert!(write(key, BOTH, true) && write(key, TASKS, false));
        assert!(!write_to(key, SERVICES, None, true).unwrap(), "without the launcher");
        assert!(write(key, Consoles::NONE, false));
        assert_eq!(read_from(key).unwrap(), Replacement::Off);
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn a_launcher_that_was_moved_can_still_be_turned_off() {
        let scratch = Scratch::new("moved");
        let key = &scratch.1;
        key.set_string("", r#"D:\Old\RSVC-Launcher.exe "%1""#).unwrap();
        assert_eq!(read_from(key).unwrap(), Replacement::On(Consoles::NONE));
        assert!(write(key, Consoles::NONE, true));
        assert_eq!(key.get_string("").unwrap(), WINDOWS_COMMAND);
    }

    /// It only reads, so it is safe on any PC.
    #[test]
    fn the_real_state_can_be_read_without_rights() {
        read().unwrap();
        assert!(!is_installed(), "the tests do not run from the installed app");
    }
}
