//! The channel between the app and the program with administrator rights. The app creates it, and each end checks which
//! process is at the other one.

use crate::{account::current_user, safety::owner};
use std::{
    ffi::OsString,
    fs::File,
    io,
    os::windows::{
        ffi::OsStringExt as _,
        io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    },
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, GENERIC_READ,
            GENERIC_WRITE, HANDLE, HLOCAL, LocalFree,
        },
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_KERNEL_OBJECT,
            },
            Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
            SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
        },
        System::{
            Pipes::*,
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
    },
    core::{HSTRING, PWSTR},
};

const PREFIX: &str = "rsvc-";
const BUFFER: u32 = 4096;

fn full_name(name: &str) -> HSTRING {
    HSTRING::from(format!(r"\\.\pipe\{name}"))
}

/// Names come from the command line of a program with administrator rights: only ours are accepted, or it could be sent
/// to any file or computer.
fn is_valid(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|rest| {
        rest.len() == 32 && rest.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    })
}

/// 32 characters that nobody can guess.
pub(crate) fn random_name() -> io::Result<String> {
    let mut random = [0u8; 16];
    // SAFETY: the buffer is valid.
    unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    Ok(random.iter().fold(String::new(), |name, byte| format!("{name}{byte:02x}")))
}

/// The end of the app, before anybody is connected.
pub struct Listener {
    pub name: String,
    pipe: File,
}

impl Listener {
    pub fn new() -> io::Result<Self> {
        Self::with_name(format!("{PREFIX}{}", random_name()?))
    }

    fn with_name(name: String) -> io::Result<Self> {
        // Only this user, and the administrators: on a standard account the permission is given by another user.
        // The owner says who made the pipe: see `peer_user`.
        let user = current_user()?;
        let rules = format!("O:{user}D:P(A;;GRGW;;;{user})(A;;GRGW;;;BA)");
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: Windows allocates the descriptor, which is freed below after its last use.
        let handle = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(rules),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateNamedPipeW(
                &full_name(&name),
                // It fails if somebody else already made a pipe with this name.
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT,
                1,
                BUFFER,
                BUFFER,
                0,
                Some(&security),
            );
            let error = io::Error::last_os_error();
            LocalFree(Some(HLOCAL(descriptor.0)));
            if handle.is_invalid() {
                return Err(error);
            }
            handle
        };
        // SAFETY: the handle is ours and nobody else closes it.
        let pipe = File::from(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        Ok(Self { name, pipe })
    }

    /// Waits for the process `expected`; anybody else is sent away. `is_alive` says whether it makes sense to go on.
    pub fn accept(self, expected: u32, patience: Duration, is_alive: impl Fn() -> bool) -> io::Result<File> {
        let end = Instant::now() + patience;
        let pipe = HANDLE(self.pipe.as_raw_handle());
        loop {
            // SAFETY: the pipe is open, and never waits because of its mode.
            let connected = match unsafe { ConnectNamedPipe(pipe, None) } {
                Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
                // Somebody came and left.
                Err(error) if error.code() == ERROR_NO_DATA.to_hresult() => {
                    // SAFETY: the pipe is open.
                    unsafe { DisconnectNamedPipe(pipe)? };
                    false
                }
                Err(error) if error.code() != ERROR_PIPE_LISTENING.to_hresult() => return Err(error.into()),
                _ => false,
            };
            if connected {
                let mut client = 0;
                // SAFETY: the pipe is open.
                unsafe {
                    if GetNamedPipeClientProcessId(pipe, &mut client).is_ok() && client == expected {
                        // From now on reads and writes wait, as with any file.
                        SetNamedPipeHandleState(pipe, Some(&PIPE_WAIT), None, None)?;
                        return Ok(self.pipe);
                    }
                    DisconnectNamedPipe(pipe)?;
                }
                continue;
            }
            if !is_alive() || Instant::now() >= end {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the other program did not connect"));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The end of the program with administrator rights. `is_trusted` receives the program that made the pipe.
pub fn connect(name: &str, is_trusted: impl Fn(&Path) -> bool) -> io::Result<File> {
    if !is_valid(name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a name of ours"));
    }
    // SAFETY: the name lives until the end of the call.
    let handle = unsafe {
        CreateFileW(
            &full_name(name),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            // The other end can learn who we are, but not act in our place.
            SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )?
    };
    // SAFETY: the handle is ours and nobody else closes it.
    let pipe = File::from(unsafe { OwnedHandle::from_raw_handle(handle.0) });
    let mut server = 0;
    // SAFETY: the pipe is open.
    unsafe { GetNamedPipeServerProcessId(handle, &mut server)? };
    if is_trusted(&program_of(server)?) {
        Ok(pipe)
    } else {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "the pipe belongs to another program"))
    }
}

/// The process of the program that made the pipe.
pub(crate) fn peer_process(channel: &File) -> io::Result<u32> {
    let mut process = 0;
    // SAFETY: the pipe is open until the end of the call.
    unsafe { GetNamedPipeServerProcessId(HANDLE(channel.as_raw_handle()), &mut process)? };
    Ok(process)
}

/// The identifier of the user of the program that made the pipe. It is read from the pipe, not from the program: on a standard
/// account that one belongs to another user, and Windows would not let it be opened. Nobody can write there the name of
/// somebody else, except an administrator.
pub fn peer_user(channel: &File) -> io::Result<String> {
    // SAFETY: the pipe is open until the end of the call.
    let user = unsafe { owner(HANDLE(channel.as_raw_handle()), SE_KERNEL_OBJECT)? };
    // Only the accounts of persons: `S-1-5-21-...` those of a PC or of a domain, `S-1-12-1-...` those of a company in the cloud.
    if user.starts_with("S-1-5-21-") || user.starts_with("S-1-12-1-") {
        Ok(user)
    } else {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "the pipe does not belong to a user"))
    }
}

pub(crate) fn program_of(process: u32) -> io::Result<PathBuf> {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer has the declared length, and the handle is closed after its last use.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process)?;
        let result =
            QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        result?;
    }
    Ok(OsString::from_wide(&path[..length as usize]).into())
}

/// All inside this process: no other program is started.
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};

    const PATIENCE: Duration = Duration::from_secs(5);

    #[test]
    fn the_two_ends_find_each_other() {
        let listener = Listener::new().unwrap();
        let name = listener.name.clone();
        let other = thread::spawn(move || {
            let mut pipe = connect(&name, |program| *program == std::env::current_exe().unwrap()).unwrap();
            assert_eq!(peer_user(&pipe).unwrap(), current_user().unwrap());
            let mut heard = [0; 5];
            pipe.read_exact(&mut heard).unwrap();
            pipe.write_all(&heard).unwrap();
        });
        let mut pipe = listener.accept(std::process::id(), PATIENCE, || true).unwrap();
        pipe.write_all(b"hello").unwrap();
        let mut answer = Vec::new();
        // The end of the other program is seen as an error, never as a silence.
        let error = pipe.read_to_end(&mut answer).err().map(|error| error.kind());
        assert_eq!(answer, b"hello");
        assert!(matches!(error, None | Some(io::ErrorKind::BrokenPipe)), "{error:?}");
        other.join().unwrap();
    }

    #[test]
    fn strangers_are_sent_away() {
        let listener = Listener::new().unwrap();
        let name = listener.name.clone();
        let stranger = thread::spawn(move || {
            let mut pipe = connect(&name, |_| true).unwrap();
            pipe.read_exact(&mut [0; 1]).is_err()
        });
        let error = listener.accept(1, Duration::from_millis(300), || true).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(stranger.join().unwrap());

        let listener = Listener::new().unwrap();
        let error = connect(&listener.name, |_| false).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn nobody_waits_for_a_program_that_is_gone() {
        let start = Instant::now();
        assert!(Listener::new().unwrap().accept(1, PATIENCE, || false).is_err());
        assert!(start.elapsed() < PATIENCE);
    }

    #[test]
    fn a_name_cannot_be_taken_twice_nor_invented() {
        let first = Listener::new().unwrap();
        assert!(Listener::with_name(first.name.clone()).is_err());
        for name in ["", "rsvc-", "rsvc-1", r"..\..\C:\a.txt", r"rsvc-\\server\pipe\0123456789abcdef0123"] {
            assert_eq!(connect(name, |_| true).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{name}");
        }
        assert!(is_valid(&first.name), "{}", first.name);
    }
}
