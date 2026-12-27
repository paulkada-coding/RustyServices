//! Reads a file from the network, through the functions of Windows, which know its certificates and its proxy. Only the app
//! uses it, only for new versions of itself, and it sends nothing about the PC or the user.

use crate::error::problem;
use rsvc_core::source::Problem;
use std::{ffi::c_void, ptr::null};
use windows::{
    Win32::{Foundation::GetLastError, Networking::WinHttp::*},
    core::{Error, HSTRING, PCWSTR, w},
};

/// In milliseconds, for each step and not for the whole file.
const PATIENCE: i32 = 30_000;
const PIECE: usize = 64 * 1024;

/// Where the releases are.
#[derive(Clone, Copy, Debug)]
pub struct Server {
    pub is_secure: bool,
    pub host: &'static str,
    pub port: u16,
    /// It begins and ends with `/`.
    pub folder: &'static str,
}

#[cfg(not(feature = "update-test"))]
pub const RELEASES: Server = Server {
    is_secure: true,
    host: "github.com",
    port: 443,
    folder: "/paulkada-coding/RustyServices/releases/",
};
/// For the test of an update from one version to the next: a server on the same PC.
#[cfg(feature = "update-test")]
pub const RELEASES: Server = Server { is_secure: false, host: "127.0.0.1", port: 8765, folder: "/" };

/// Closed at the end, also after an error.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, Problem> {
        // SAFETY: always safe. It is read right after the call that gave the handle.
        if handle.is_null() { Err(problem(unsafe { GetLastError() }.0)) } else { Ok(Self(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and nobody else closes it.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn explain(error: Error) -> Problem {
    let code = error.code().0 as u32;
    let code = if code >> 16 == 0x8007 { code & 0xFFFF } else { code };
    let known = match code {
        ERROR_WINHTTP_CANNOT_CONNECT | ERROR_WINHTTP_NAME_NOT_RESOLVED => {
            "there is no connection to the server"
        }
        ERROR_WINHTTP_TIMEOUT => "the server does not answer",
        ERROR_WINHTTP_CONNECTION_ERROR => "the connection was interrupted",
        ERROR_WINHTTP_SECURE_FAILURE => "the connection is not safe",
        // Windows has words for these only in a library of its own.
        12000..=12199 => "the download did not work",
        _ => return problem(code),
    };
    own_problem(format!("{known} (error {code})."))
}

fn own_problem(message: String) -> Problem {
    Problem { code: 0, message: message.into() }
}

/// The whole file. Longer than `limit` is an error, and nothing more is read. It waits: never from the UI thread.
pub fn fetch(server: &Server, address: &str, limit: usize) -> Result<Vec<u8>, Problem> {
    let path = HSTRING::from(format!("{}{address}", server.folder));
    let flags = if server.is_secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
    // SAFETY: the texts and the buffers live until the end of the calls, which know their length. Each handle is closed after
    // those made from it, because it was made before them.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("RustyServices"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, PATIENCE, PATIENCE, PATIENCE, PATIENCE).map_err(explain)?;
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(server.host), server.port, 0))?;
        // Windows follows the other addresses that the server gives, but never from a safe one to one that is not.
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            flags,
        ))?;
        let no_cookies = WINHTTP_DISABLE_COOKIES.to_le_bytes();
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&no_cookies))
            .map_err(explain)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(explain)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(explain)?;

        let mut status = 0u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut (size_of::<u32>() as u32),
            std::ptr::null_mut(),
        )
        .map_err(explain)?;
        if status != 200 {
            return Err(own_problem(format!("the server answered {status}.")));
        }

        let mut file = Vec::new();
        let mut piece = vec![0u8; PIECE];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, piece.as_mut_ptr().cast(), PIECE as u32, &mut read)
                .map_err(explain)?;
            if read == 0 {
                return Ok(file);
            }
            if file.len() + read as usize > limit {
                return Err(own_problem("the file is longer than expected.".into()));
            }
            file.extend(&piece[..read as usize]);
        }
    }
}

/// With a server inside this test: the network is not used.
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read as _, Write as _},
        net::TcpListener,
        sync::mpsc,
        thread,
    };

    /// It gives the same answer to everybody, and says what it was asked.
    fn server(answer: Vec<u8>) -> (Server, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, asked) = mpsc::channel();
        thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                let mut request = Vec::new();
                let mut piece = [0; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut piece) {
                        Ok(length) if length > 0 => request.extend(&piece[..length]),
                        _ => break,
                    }
                }
                let _ = sender.send(String::from_utf8_lossy(&request).into_owned());
                let _ = stream.write_all(&answer);
            }
        });
        (Server { is_secure: false, host: "127.0.0.1", port, folder: "/releases/" }, asked)
    }

    fn answer(head: &str, body: &[u8]) -> Vec<u8> {
        [format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").as_bytes(), body].concat()
    }

    #[test]
    fn a_file_arrives_whole_and_little_is_said() {
        let body: Vec<u8> = (0..300_000u32).map(|number| number as u8).collect();
        let (server, asked) = server(answer("200 OK\r\nContent-Length: 300000\r\nSet-Cookie: a=b", &body));
        for _ in 0..2 {
            assert_eq!(fetch(&server, "latest/update.json", 300_000).unwrap(), body);
            let request = asked.recv().unwrap();
            assert!(request.starts_with("GET /releases/latest/update.json HTTP/1.1\r\n"), "{request}");
            assert!(
                request.contains("User-Agent: RustyServices\r\n") && !request.contains("Cookie"),
                "{request}"
            );
        }
        assert!(fetch(&server, "x", 299_999).is_err(), "too long");
    }

    #[test]
    fn an_interrupted_download_is_never_a_file_that_passes() {
        let (server, _asked) = server(answer("200 OK\r\nContent-Length: 1000", &[1; 400]));
        // Windows says it, or gives what arrived: then its length and its hash are wrong.
        assert!(fetch(&server, "x", 1000).map_or(true, |file| file.len() == 400));
    }

    #[test]
    fn what_is_not_there_is_an_error() {
        let (server, _asked) = server(answer("404 Not Found\r\nContent-Length: 2", b"no"));
        assert!(fetch(&server, "x", 1000).unwrap_err().to_string().contains("404"));
    }

    #[test]
    fn without_a_server_it_says_so() {
        // Not a port that was just free: Windows could give it to the server of another test.
        let nobody = Server { is_secure: false, host: "127.0.0.1", port: 1, folder: "/" };
        let problem = fetch(&nobody, "x", 10).unwrap_err().to_string();
        assert!(problem.contains("no connection"), "{problem}");
    }
}
