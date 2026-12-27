//! Putting a new version in the place of this one.
//!
//! The app gives the installer to the program with administrator rights through their pipe. That one checks it in memory
//! and writes it where only administrators can write. The programs in use are moved aside and a copy takes their place: so the
//! app can stay open until the end, tell how it went and open the new one, without any rights. See `docs/security.md`.

use crate::{
    approval::let_others_come_forward,
    download::{RELEASES, fetch},
    error::problem,
    helper::{APP_FILE, HELPER_FILE, Start, open_helper},
    pipe::{peer_process, program_of},
    replacement::{LAUNCHER_FILE, is_installed},
    safety::only_administrators_write,
    seal::ProjectSeal,
};
use rsvc_core::{
    source::{ChangeError, Problem},
    update::{Installer, Package, Reply, Seal, Version, offer},
};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_NO_MORE_FILES, HANDLE, HWND, LPARAM},
        Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
        Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
        },
    },
    core::{BOOL, HSTRING, PCWSTR},
};

/// How the app is opened after an update, followed by the number of the process that opens it.
const AFTER: &str = "--after-update=";
/// The previous copy closes when the new one has its window, or after `OPEN_PATIENCE`.
const CLOSE_PATIENCE: Duration = Duration::from_secs(40);
const OPEN_PATIENCE: Duration = Duration::from_secs(20);
/// From when a window is there to when it is in front. It may never be: the user can be in another program.
const FRONT_PATIENCE: Duration = Duration::from_secs(3);
const PROGRAMS: [&str; 3] = [APP_FILE, HELPER_FILE, LAUNCHER_FILE];
/// In the folder of the app. One folder inside it for each update.
const FOLDER: &str = "update";

/// The version of these programs, which are always built together.
pub fn installed_version() -> Version {
    env!("CARGO_PKG_VERSION").parse().expect("the version of the workspace has three numbers")
}

/// Whether this copy can be updated: the installer works only in one folder, and without the key nothing would be accepted.
pub fn is_possible() -> bool {
    is_installed() && ProjectSeal::new().has_key()
}

/// The releases of the project. The address is part of the program: nobody can choose another one.
#[derive(Default)]
pub struct WindowsUpdates(ProjectSeal);

impl Seal for WindowsUpdates {
    fn is_ours(&self, text: &[u8], signature: &[u8]) -> bool {
        self.0.is_ours(text, signature)
    }

    fn sha256(&self, bytes: &[u8]) -> Option<[u8; 32]> {
        self.0.sha256(bytes)
    }
}

impl WindowsUpdates {
    pub fn fetch(&mut self, address: &str, limit: usize) -> Result<Vec<u8>, Problem> {
        fetch(&RELEASES, address, limit)
    }

    /// Asks for the permission and waits for the end. `None`: the user said no.
    pub fn install(&mut self, package: &Package) -> Result<Option<Reply>, Problem> {
        let mut channel = match open_helper(Start::Update) {
            Ok((channel, _)) => channel,
            Err(ChangeError::Declined) => return Ok(None),
            Err(ChangeError::NotSent(problem)) => return Err(problem),
            Err(ChangeError::Lost) => return Err(ended()),
        };
        offer(&mut channel, package).map(Some).map_err(|_| ended())
    }
}

fn ended() -> Problem {
    own_problem("the program that installs has ended before saying how it went")
}

fn own_problem(message: &str) -> Problem {
    Problem { code: 0, message: message.into() }
}

fn problem_of(error: io::Error) -> Problem {
    match error.raw_os_error() {
        Some(code) => problem(code as u32),
        None => own_problem(&error.to_string()),
    }
}

/// For the app, after an update: opens the new one, and waits until its window is there. Only then this one can close: Windows
/// lets a window come to the front only while the program that allows it is in front. It waits: never from the UI thread.
pub fn open_new() -> Result<(), Problem> {
    let program = std::env::current_exe().map_err(problem_of)?;
    let argument = format!("{AFTER}{}", std::process::id());
    let mut new = Command::new(program).arg(argument).spawn().map_err(problem_of)?;
    let begin = Instant::now();
    let mut shown = None;
    while begin.elapsed() < OPEN_PATIENCE {
        let_others_come_forward();
        if let Some(status) = new.try_wait().map_err(problem_of)? {
            return Err(problem_of(io::Error::other(format!("it ended by itself ({status})."))));
        }
        if shown.is_none() && has_window(new.id()) {
            shown = Some(Instant::now());
        }
        if shown.is_some_and(|shown| is_in_front(new.id()) || shown.elapsed() > FRONT_PATIENCE) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn owner(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: the number lives until the end of the call. A window that is gone gives zero.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

fn is_in_front(process: u32) -> bool {
    // SAFETY: no pointers.
    owner(unsafe { GetForegroundWindow() }) == process
}

/// Whether the program has a window that can be seen.
fn has_window(process: u32) -> bool {
    struct Search {
        process: u32,
        is_found: bool,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: it is the search below, which lives until the end of the enumeration.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        // SAFETY: no pointers.
        search.is_found = owner(window) == search.process && unsafe { IsWindowVisible(window) }.as_bool();
        (!search.is_found).into()
    }
    let mut search = Search { process, is_found: false };
    // SAFETY: `look` is called only during the call. It gives an error also when `look` stops it.
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut search) as isize)) };
    search.is_found
}

/// For the app that has just been opened by the previous version: the number of its process.
pub fn previous(argument: Option<&OsStr>) -> Option<u32> {
    argument?.to_str()?.strip_prefix(AFTER)?.parse().ok()
}

/// Until the previous version has ended. It waits: never from the UI thread.
pub fn wait_for_previous(process: u32) {
    if let Some(process) = open_process(process) {
        wait_for(&process, CLOSE_PATIENCE);
    }
}

/// `None`: it has already ended, or it is not of this user.
fn open_process(process: u32) -> Option<OwnedHandle> {
    // SAFETY: the handle is ours and nobody else closes it.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, false, process).ok()?;
        Some(OwnedHandle::from_raw_handle(handle.0))
    }
}

fn wait_for(process: &OwnedHandle, patience: Duration) {
    // SAFETY: the process handle is open.
    unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), patience.as_millis() as u32) };
}

/// For the program with administrator rights.
pub struct WindowsInstaller {
    folder: PathBuf,
    /// The app that asked, which stays open.
    app: u32,
    /// What was moved aside, and could not be deleted because it is running.
    left: Option<PathBuf>,
    is_done: bool,
}

impl WindowsInstaller {
    /// Only where the installer puts the app.
    pub fn new(channel: &File) -> io::Result<Self> {
        let program = std::env::current_exe()?;
        let folder = program.parent().filter(|_| is_installed()).ok_or(io::ErrorKind::PermissionDenied)?;
        Ok(Self { folder: folder.to_owned(), app: peer_process(channel)?, left: None, is_done: false })
    }

    /// Deletes what the update left, when the app of before has ended. The last file is this program: Windows deletes it at the
    /// next start of the PC.
    pub fn clean(self) {
        let Some(left) = self.left else { return };
        // After a failure the app stays open, and the user can try again at once.
        if self.is_done
            && let Some(app) = open_process(self.app)
        {
            wait_for(&app, CLOSE_PATIENCE);
        }
        for program in PROGRAMS {
            let _ = fs::remove_file(left.join(program));
        }
        if fs::remove_dir_all(&left).is_ok() {
            let _ = fs::remove_dir(self.folder.join(FOLDER));
            return;
        }
        for path in [&left.join(HELPER_FILE), &left] {
            // SAFETY: the path lives until the end of the call. If it does not work, the next update deletes it.
            let _ = unsafe {
                MoveFileExW(&HSTRING::from(path.as_path()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT)
            };
        }
    }
}

impl Installer for WindowsInstaller {
    fn is_in_use(&mut self) -> bool {
        let ours = [self.app, std::process::id()];
        // If it cannot be known, it may be.
        processes(&[APP_FILE, HELPER_FILE]).map_or(true, |processes| {
            processes.iter().any(|process| {
                !ours.contains(process)
                    && program_of(*process).map_or(true, |program| {
                        program
                            .parent()
                            .is_none_or(|parent| parent.as_os_str().eq_ignore_ascii_case(&self.folder))
                    })
            })
        })
    }

    fn install(&mut self, setup: &[u8]) -> Result<(), Problem> {
        let work = work_folder(&self.folder).map_err(problem_of)?;
        // An administrator could have opened the folder of the app to everybody.
        if !only_administrators_write(&work) {
            let _ = fs::remove_dir_all(&work);
            return Err(own_problem(
                "the folder of the app can be written by programs without administrator rights",
            ));
        }
        let result = install_in(&self.folder, &work, setup, run);
        self.left = Some(work);
        self.is_done = result.is_ok();
        result
    }
}

/// Silent: the user has already said yes. It must not close any program, and there is none to close.
fn run(setup: &Path) -> io::Result<()> {
    let work = setup.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let status = Command::new(setup)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCLOSEAPPLICATIONS"])
        // The usual folder for these files belongs to the user: a program without rights could change them.
        .env("TEMP", work)
        .env("TMP", work)
        .current_dir(work)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        let code = status.code().unwrap_or_default();
        Err(io::Error::other(format!(
            "the installer ended with the code {code}. The version of before is still there"
        )))
    }
}

/// A new empty folder, with the same permissions as the one of the app.
fn work_folder(folder: &Path) -> io::Result<PathBuf> {
    let all = folder.join(FOLDER);
    // Of another time.
    let _ = fs::remove_dir_all(&all);
    match fs::create_dir(&all) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let mut random = [0u8; 8];
    // SAFETY: the buffer is valid.
    unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    let work = all.join(rsvc_core::update::hex(&random));
    fs::create_dir(&work)?;
    Ok(work)
}

/// Moves the programs aside, installs, and if it does not work puts them back.
fn install_in(
    folder: &Path,
    work: &Path,
    setup: &[u8],
    run: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), Problem> {
    let file = work.join("setup.exe");
    let mut moved = Vec::new();
    let result = write_new(&file, setup)
        .and_then(|()| PROGRAMS.iter().try_for_each(|program| step_aside(folder, work, program, &mut moved)))
        .and_then(|()| run(&file))
        .and_then(|()| {
            let missing = PROGRAMS.iter().find(|program| !folder.join(program).is_file());
            missing.map_or(Ok(()), |program| Err(io::Error::other(format!("{program} was not installed"))))
        });
    let _ = fs::remove_file(&file);
    result.map_err(|error| {
        let stuck = moved.iter().filter(|program| put_back(folder, work, program).is_err()).count();
        if stuck == 0 {
            problem_of(error)
        } else {
            own_problem(&format!(
                "{error}. The programs of before could not be put back: download the installer again from the page of the project"
            ))
        }
    })
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Windows does not let a running program be replaced, but it does let it be moved. The copy is ready before the move, so that
/// the place is empty only for a moment.
fn step_aside(
    folder: &Path,
    work: &Path,
    program: &'static str,
    moved: &mut Vec<&'static str>,
) -> io::Result<()> {
    let (place, copy) = (folder.join(program), work.join(format!("{program}.copy")));
    fs::copy(&place, &copy)?;
    rename(&place, &work.join(program))?;
    moved.push(program);
    rename(&copy, &place)
}

fn put_back(folder: &Path, work: &Path, program: &str) -> io::Result<()> {
    let place = folder.join(program);
    // Somebody may have started what is there now.
    if place.exists() && fs::remove_file(&place).is_err() {
        rename(&place, &work.join(format!("{program}.new")))?;
    }
    rename(&work.join(program), &place)
}

/// An antivirus looks at a program that has just been written, and for a moment nobody can move it.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..30 {
        match fs::rename(from, to) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                thread::sleep(Duration::from_millis(100))
            }
            result => return result,
        }
    }
    fs::rename(from, to)
}

/// The numbers of the processes with these names, whoever started them.
fn processes(names: &[&str]) -> windows::core::Result<Vec<u32>> {
    let mut found = Vec::new();
    // SAFETY: the structure says its size, and the handle is closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let snapshot = OwnedHandle::from_raw_handle(snapshot.0);
        let handle = HANDLE(snapshot.as_raw_handle());
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut next = Process32FirstW(handle, &mut entry);
        while next.is_ok() {
            let length = entry.szExeFile.iter().position(|&unit| unit == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            if names.iter().any(|other| other.eq_ignore_ascii_case(&name)) {
                found.push(entry.th32ProcessID);
            }
            next = Process32NextW(handle, &mut entry);
        }
        match next {
            Err(error) if error.code() != ERROR_NO_MORE_FILES.to_hresult() => Err(error),
            _ => Ok(found),
        }
    }
}

/// In a folder of their own, with invented programs and an invented installer.
#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("rsvc-update-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            for program in PROGRAMS {
                fs::write(folder.join(program), format!("old {program}")).unwrap();
            }
            Self(folder)
        }

        fn install(&self, run: impl FnOnce(&Path) -> io::Result<()>) -> Result<(), Problem> {
            let work = work_folder(&self.0).unwrap();
            install_in(&self.0, &work, b"the installer", run)
        }

        fn says(&self, program: &str) -> String {
            fs::read_to_string(self.0.join(program)).unwrap()
        }

        fn write_new(&self, programs: &[&str]) {
            programs.iter().for_each(|program| fs::write(self.0.join(program), "new").unwrap());
        }

        fn is_as_before(&self) -> bool {
            PROGRAMS.iter().all(|program| self.says(program) == format!("old {program}"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_new_programs_take_the_place_of_the_old_ones() {
        let scratch = Scratch::new("done");
        let result = scratch.install(|setup| {
            assert_eq!(fs::read(setup).unwrap(), b"the installer");
            assert!(scratch.is_as_before(), "no program is missing while the installer works");
            scratch.write_new(&PROGRAMS);
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert!(PROGRAMS.iter().all(|program| scratch.says(program) == "new"));
    }

    #[test]
    fn half_an_installation_is_undone() {
        let scratch = Scratch::new("half");
        let result = scratch.install(|_| {
            scratch.write_new(&PROGRAMS[..2]);
            fs::remove_file(scratch.0.join(PROGRAMS[2])).unwrap();
            Err(io::Error::other("the disk is full"))
        });
        assert!(result.unwrap_err().to_string().contains("the disk is full"));
        assert!(scratch.is_as_before());
    }

    #[test]
    fn an_installer_that_forgets_a_program_has_failed() {
        let scratch = Scratch::new("forgets");
        let result = scratch.install(|_| {
            scratch.write_new(&PROGRAMS[..2]);
            fs::remove_file(scratch.0.join(PROGRAMS[2]))
        });
        assert!(result.unwrap_err().to_string().contains(PROGRAMS[2]));
        assert!(scratch.is_as_before());
    }

    #[test]
    fn a_program_that_is_missing_from_the_start_stops_everything() {
        let scratch = Scratch::new("missing");
        fs::remove_file(scratch.0.join(PROGRAMS[1])).unwrap();
        assert!(scratch.install(|_| panic!("too early")).is_err());
        assert_eq!(scratch.says(PROGRAMS[0]), format!("old {}", PROGRAMS[0]));
    }

    /// A program of Windows, copied: the original is not touched.
    #[test]
    fn a_running_program_steps_aside_and_comes_back() {
        let scratch = Scratch::new("running");
        let place = scratch.0.join(PROGRAMS[1]);
        fs::copy(r"C:\Windows\System32\PING.EXE", &place).unwrap();
        let mut running = Command::new(&place)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(processes(&[PROGRAMS[1]]).unwrap().contains(&running.id()));
        assert!(fs::write(&place, "new").is_err(), "it cannot be replaced where it is");
        let result = scratch.install(|_| {
            scratch.write_new(&PROGRAMS);
            Err(io::Error::other("no"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&place).unwrap(), fs::read(r"C:\Windows\System32\PING.EXE").unwrap());
        assert!(running.try_wait().unwrap().is_none(), "it was not disturbed");
        running.kill().unwrap();
        running.wait().unwrap();
    }

    #[test]
    fn the_app_knows_when_it_was_opened_by_the_previous_one() {
        assert_eq!(previous(None), None);
        assert_eq!(previous(Some("--tasks".as_ref())), None);
        assert_eq!(previous(Some("--after-update=x".as_ref())), None);
        // A number that no process has.
        assert_eq!(previous(Some("--after-update=3".as_ref())), Some(3));
        wait_for_previous(3);
    }

    #[test]
    fn this_version_is_a_version() {
        assert_eq!(installed_version().to_string(), env!("CARGO_PKG_VERSION"));
    }
}
