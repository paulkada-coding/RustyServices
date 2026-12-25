//! Starts the program that makes the changes, through the permission prompt of Windows, and talks to it.

use crate::{approval::let_others_come_forward, error::problem, pipe::Listener};
use rsvc_core::{
    change::Command,
    protocol::{self, Answer, Order},
    source::{ChangeError, ChangeSource, Problem},
};
use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    path::{Path, PathBuf},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HANDLE, WAIT_TIMEOUT},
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

/// Started at the first change, and again if it went away because nobody needed it.
#[derive(Default)]
pub struct Helper {
    channel: Option<File>,
}

impl ChangeSource for Helper {
    fn execute(&mut self, commands: &[Command]) -> Result<Answer, ChangeError> {
        let order = Order { commands: commands.to_vec() };
        let asks_user = commands.iter().any(|command| matches!(command, Command::SetAccount { .. }));
        if asks_user && self.channel.is_some() {
            let_others_come_forward();
        }
        // It may have closed in the meantime. A message that cannot be written was not received, so it can be repeated.
        if let Some(mut channel) = self.channel.take()
            && protocol::send(&mut channel, &order).is_ok()
        {
            return self.answer(channel);
        }
        let mut channel = start()?;
        protocol::greet(&mut channel).map_err(not_sent)?;
        if asks_user {
            let_others_come_forward();
        }
        protocol::send(&mut channel, &order).map_err(not_sent)?;
        self.answer(channel)
    }
}

impl Helper {
    fn answer(&mut self, mut channel: File) -> Result<Answer, ChangeError> {
        let answer = protocol::receive(&mut channel).map_err(|_| ChangeError::Lost)?;
        self.channel = Some(channel);
        Ok(answer)
    }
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
    let (file, argument) = (HSTRING::from(program.as_path()), HSTRING::from(argument));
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

/// A new helper, to which nothing has been said yet. It returns when the user has answered the prompt.
pub fn start() -> Result<File, ChangeError> {
    let listener = Listener::new().map_err(not_sent)?;
    let process = match ask_elevated(&listener.name).map_err(not_sent)? {
        Prompt::Accepted(process) => process,
        Prompt::Declined => return Err(ChangeError::Declined),
    };
    let handle = HANDLE(process.as_raw_handle());
    // SAFETY: the process handle is open.
    let (id, is_alive) = unsafe { (GetProcessId(handle), || WaitForSingleObject(handle, 0) == WAIT_TIMEOUT) };
    listener.accept(id, START_PATIENCE, is_alive).map_err(not_sent)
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
