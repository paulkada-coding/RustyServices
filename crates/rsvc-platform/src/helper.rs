//! Starts the program that makes the changes, through the permission prompt of Windows, and talks to it.

use crate::{approval::let_others_come_forward, error::problem, log_folder, pipe::Listener};
use rsvc_core::{
    change::Command,
    log_change::{LogCopy, ToRead},
    model,
    protocol::{self, Answer, Order},
    source::{Announce, ChangeError, ChangeSource, HelperEvent, Problem},
};
use std::{
    fs::File,
    io::{self, Write as _},
    os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Threading::{GetExitCodeProcess, GetProcessId, INFINITE, WaitForSingleObject},
        },
        UI::{
            Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

pub const APP_FILE: &str = "rsvc-app.exe";
pub const HELPER_FILE: &str = "rsvc-helper.exe";
/// From the answer to the prompt to the first message.
const START_PATIENCE: Duration = Duration::from_secs(30);

/// After it was told to end. It has nothing left to do, so it takes a moment.
const END_PATIENCE: Duration = Duration::from_secs(10);
/// Second argument of the other program, after the name of the pipe: it does not end when nobody needs it. It is said only
/// here, before the user gives the permission: no message can ask it later.
pub const UNTIL_LOCKED: &str = "--until-locked";
/// In the same place: it only installs a new version of the app, and accepts no change.
pub const UPDATE: &str = "--update";

/// What a new helper is started for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Change,
    UntilLocked,
    Update,
}

/// Started at the first change, and again if it went away because nobody needed it; or when the user asks for it, and then
/// it stays.
pub struct Helper {
    channel: Option<File>,
    /// Of the last one that was started. Windows does not give its number to another program while this is open.
    process: Option<OwnedHandle>,
    announce: Announce,
}

/// For who does not need to know what happens to it.
impl Default for Helper {
    fn default() -> Self {
        Self::new(Arc::new(|_| {}))
    }
}

impl ChangeSource for Helper {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        // Before anything else: a request that cannot be sent must not show the permission prompt.
        let request = encode(&Order::Change { commands: commands.to_vec() })?;
        self.send(&request, commands.iter().any(Command::asks_user))
    }

    fn read_log(&mut self, what: &ToRead) -> Result<Answer, ChangeError> {
        self.send(&encode(&Order::Read(what.clone()))?, false)
    }

    fn forget_log(&mut self, copy: &LogCopy) {
        log_folder::forget_read(Some(&copy.file));
    }

    fn unlock(&mut self) -> Result<(), ChangeError> {
        // It cannot be told to stay any more: a new one takes its place.
        self.lock();
        self.channel = Some(self.start(Start::UntilLocked)?);
        Ok(())
    }

    fn lock(&mut self) -> bool {
        // This is what tells it to end.
        self.channel = None;
        let Some(process) = &self.process else { return true };
        // SAFETY: the process handle is open.
        let id = unsafe { GetProcessId(HANDLE(process.as_raw_handle())) };
        let has_ended = has_ended(process, END_PATIENCE.as_millis() as u32);
        if has_ended {
            self.process = None;
            // The thread that watches it can be a little late.
            (self.announce)(HelperEvent::Ended(id));
        }
        has_ended
    }
}

impl Helper {
    pub fn new(announce: Announce) -> Self {
        Self { channel: None, process: None, announce }
    }

    /// A new one, ready for the first request.
    fn start(&mut self, what: Start) -> Result<File, ChangeError> {
        let (mut channel, process) = open_helper(what)?;
        protocol::greet(&mut channel).map_err(not_sent)?;
        let watched = process.try_clone().map_err(not_sent)?;
        // SAFETY: the process handle is open.
        let id = unsafe { GetProcessId(HANDLE(process.as_raw_handle())) };
        self.process = Some(process);
        let until_locked = what == Start::UntilLocked;
        (self.announce)(HelperEvent::Started(model::Helper { process: id, until_locked }));
        let announce = self.announce.clone();
        // It says when it ends, whoever made it end.
        thread::spawn(move || {
            if has_ended(&watched, INFINITE) {
                announce(HelperEvent::Ended(id));
            }
        });
        Ok(channel)
    }

    /// To the one that is there, or to a new one.
    fn send(&mut self, request: &[u8], asks_user: bool) -> Result<Answer, ChangeError> {
        if asks_user && self.channel.is_some() {
            let_others_come_forward();
        }
        // It may have closed in the meantime. A message that cannot be written was not received, so it can be repeated.
        if let Some(mut channel) = self.channel.take()
            && channel.write_all(request).is_ok()
        {
            return self.answer(channel);
        }
        let mut channel = self.start(Start::Change)?;
        if asks_user {
            let_others_come_forward();
        }
        channel.write_all(request).map_err(not_sent)?;
        self.answer(channel)
    }

    fn answer(&mut self, mut channel: File) -> Result<Answer, ChangeError> {
        let answer = protocol::receive(&mut channel).map_err(|_| ChangeError::Lost)?;
        self.channel = Some(channel);
        Ok(answer)
    }
}

/// The message as it travels.
fn encode(order: &Order) -> Result<Vec<u8>, ChangeError> {
    let mut message = Vec::new();
    // In memory nothing else can go wrong.
    protocol::send(&mut message, order).map_err(|_| {
        let message = "This change is too long to be sent to the program that makes it, so nothing was changed. It can \
                       happen with a task that has a very long definition: use the Task Scheduler of Windows for it.";
        ChangeError::NotSent(Problem { code: 0, message: message.into() })
    })?;
    Ok(message)
}

fn not_sent(error: io::Error) -> ChangeError {
    let explained = || Problem { code: 0, message: error.to_string().into() };
    ChangeError::NotSent(error.raw_os_error().map_or_else(explained, |code| problem(code as u32)))
}

/// What the user answered to the permission prompt.
pub enum Prompt {
    Accepted(OwnedHandle),
    Declined,
}

/// Starts the helper through the permission prompt, and returns when the user has answered.
pub fn ask_elevated(argument: &str) -> io::Result<Prompt> {
    let program = helper_path()?;
    // In a thread of its own: this function of Windows wants COM in a way, and the tasks, which the caller can already be
    // using, in another.
    thread::scope(|scope| scope.spawn(|| run_elevated(&program, argument)).join())
        .unwrap_or_else(|_| Err(io::Error::other("the permission could not be asked")))
}

fn run_elevated(program: &Path, argument: &str) -> io::Result<Prompt> {
    let (file, argument) = (HSTRING::from(program), HSTRING::from(argument));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings live until the end of the call, and COM is released only if it was obtained.
    let result = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        result
    };
    match result {
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(Prompt::Declined),
        Err(error) => Err(error.into()),
        Ok(()) if info.hProcess.is_invalid() => Err(io::Error::other("no process")),
        // SAFETY: the handle is ours and nobody else closes it.
        Ok(()) => Ok(Prompt::Accepted(unsafe { OwnedHandle::from_raw_handle(info.hProcess.0) })),
    }
}

/// Waits for the end of a program, and says what it ended with.
pub fn wait(process: &OwnedHandle) -> io::Result<u32> {
    let handle = HANDLE(process.as_raw_handle());
    let mut code = 0;
    // SAFETY: the process handle is open, and the number lives until the end of the call.
    unsafe {
        WaitForSingleObject(handle, INFINITE);
        GetExitCodeProcess(handle, &mut code)?;
    }
    Ok(code)
}

/// Whether it ended within that many milliseconds. If it cannot be known, it is not said that it did.
fn has_ended(process: &OwnedHandle, patience: u32) -> bool {
    // SAFETY: the process handle is open.
    unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), patience) == WAIT_OBJECT_0 }
}

/// A new helper, to which nothing has been said yet. It returns when the user has answered the prompt.
pub fn open_helper(what: Start) -> Result<(File, OwnedHandle), ChangeError> {
    let listener = Listener::new().map_err(not_sent)?;
    let argument = match what {
        Start::Change => listener.name.clone(),
        Start::UntilLocked => format!("{} {UNTIL_LOCKED}", listener.name),
        Start::Update => format!("{} {UPDATE}", listener.name),
    };
    let process = match ask_elevated(&argument).map_err(not_sent)? {
        Prompt::Accepted(process) => process,
        Prompt::Declined => return Err(ChangeError::Declined),
    };
    let handle = HANDLE(process.as_raw_handle());
    // SAFETY: the process handle is open.
    let (id, is_alive) = unsafe { (GetProcessId(handle), || WaitForSingleObject(handle, 0) == WAIT_TIMEOUT) };
    let channel = listener.accept(id, START_PATIENCE, is_alive).map_err(not_sent)?;
    Ok((channel, process))
}

/// Always next to this program, wherever it is.
fn helper_path() -> io::Result<PathBuf> {
    let path = std::env::current_exe()?.with_file_name(HELPER_FILE);
    if path.is_file() {
        Ok(path)
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{HELPER_FILE} is missing: install the app again"),
        ))
    }
}

/// For the other program: whether who made the pipe is our app, in the same folder.
pub fn is_our_app(program: &Path) -> bool {
    let expected = std::env::current_exe().map(|helper| helper.with_file_name(APP_FILE));
    expected.is_ok_and(|expected| {
        expected.to_string_lossy().to_lowercase() == program.to_string_lossy().to_lowercase()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::model::TaskPath;

    fn delete(length: usize) -> Vec<Command> {
        vec![Command::DeleteTask { path: TaskPath(r"\T".into()), was: None, xml: "x".repeat(length).into() }]
    }

    #[test]
    fn a_request_arrives_as_it_was() {
        let commands = delete(1000);
        let order: Order =
            protocol::receive(&mut &encode(&Order::Change { commands: commands.clone() }).unwrap()[..])
                .unwrap();
        assert_eq!(order, Order::Change { commands });
    }

    /// With this test in the place of the other program: nothing is started.
    #[test]
    fn it_is_locked_only_when_the_program_has_ended() {
        use std::sync::Mutex;
        use windows::Win32::{
            Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle},
            System::Threading::GetCurrentProcess,
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut helper = {
            let events = events.clone();
            Helper::new(Arc::new(move |event| events.lock().unwrap().push(event)))
        };
        assert!(helper.lock(), "there is none");
        let mut this = HANDLE::default();
        // SAFETY: the handle is ours and nobody else closes it.
        let this = unsafe {
            let me = GetCurrentProcess();
            DuplicateHandle(me, me, me, &mut this, 0, false, DUPLICATE_SAME_ACCESS).unwrap();
            OwnedHandle::from_raw_handle(this.0)
        };
        assert!(!has_ended(&this, 0));
        // A program of Windows that ends at once.
        let program = r"C:\Windows\System32\whoami.exe";
        let ended = std::process::Command::new(program).stdout(std::process::Stdio::null()).spawn().unwrap();
        let id = ended.id();
        helper.process = Some(ended.into());
        assert!(helper.lock());
        assert!(helper.process.is_none());
        assert_eq!(*events.lock().unwrap(), [HelperEvent::Ended(id)]);
    }

    /// It ends before looking for the other program: this test does not start it.
    #[test]
    fn a_request_that_is_too_long_is_explained_without_asking_for_a_permission() {
        let error = Helper::default().execute(&delete(70_000)).unwrap_err();
        let ChangeError::NotSent(problem) = error else { panic!("{error:?}") };
        assert!(problem.to_string().contains("nothing was changed"), "{problem}");
    }
}
