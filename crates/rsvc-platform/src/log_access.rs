//! Who can write in a log, and so start the tasks that wait for its events. It only reads.

use crate::{error::source_error, safety::allowed};
use rsvc_core::{
    source::{Problem, SourceError},
    task_event::LogWriters,
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_EVT_CHANNEL_NOT_FOUND, ERROR_EVT_INVALID_CHANNEL_PATH, ERROR_EVT_INVALID_QUERY,
            ERROR_EVT_QUERY_RESULT_STALE, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, HLOCAL,
            LocalFree,
        },
        Security::{
            Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            GetSecurityDescriptorDacl, PSECURITY_DESCRIPTOR,
        },
        System::EventLog::{
            EVT_VARIANT, EvtChannelConfigAccess, EvtGetChannelConfigProperty, EvtOpenChannelConfig, EvtQuery,
            EvtQueryChannelPath, EvtVarTypeString,
        },
    },
    core::{BOOL, Error, HSTRING, Owned, PCWSTR},
};

/// To write in a log; to change who can do what or become its owner; everything.
const WRITE: u32 = 0x2 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;

/// Permissions longer than this, in bytes, are not of a log.
const LONGEST: u32 = 128 * 1024;

/// An error if there is no such log. When Windows does not say who can write there, it is unknown.
pub fn writers(log: &str) -> Result<LogWriters, SourceError> {
    match permissions(log) {
        Ok(Some(text)) => Ok(writers_in(&text).unwrap_or(LogWriters::Unknown)),
        Ok(None) => Ok(LogWriters::Unknown),
        Err(error) if is_missing(&error) => {
            Err(problem(format!("There is no log called “{log}” on this PC.")))
        }
        Err(error) => match source_error(error) {
            SourceError::Denied => Ok(LogWriters::Unknown),
            error => Err(error),
        },
    }
}

/// Whether Windows understands a question about events, in XML. Nothing is read from the logs. One of them can be closed to this
/// program: who runs the tasks reads them all.
pub fn check_question(xml: &str) -> Result<(), SourceError> {
    // SAFETY: the text lives until the end of the call, and what Windows gives is closed once.
    let results = unsafe {
        EvtQuery(None, PCWSTR::null(), &HSTRING::from(xml), EvtQueryChannelPath.0)
            .map(|results| Owned::new(results))
    };
    match results {
        Ok(_) => Ok(()),
        Err(error)
            if [ERROR_EVT_INVALID_QUERY, ERROR_INVALID_PARAMETER, ERROR_EVT_QUERY_RESULT_STALE]
                .iter()
                .any(|wrong| error.code() == wrong.to_hresult()) =>
        {
            Err(problem("Windows does not understand this question about the events.".into()))
        }
        Err(error) if is_missing(&error) => {
            Err(problem("One of the logs of this question about the events is not on this PC.".into()))
        }
        Err(error) => match source_error(error) {
            SourceError::Denied => Ok(()),
            error => Err(error),
        },
    }
}

/// Our own words, not those of Windows.
fn problem(message: String) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

fn is_missing(error: &Error) -> bool {
    [ERROR_EVT_CHANNEL_NOT_FOUND, ERROR_EVT_INVALID_CHANNEL_PATH]
        .iter()
        .any(|missing| error.code() == missing.to_hresult())
}

/// As a text, such as `O:BAG:SYD:(A;;0x3;;;IU)`. `None`: Windows does not say it.
fn permissions(log: &str) -> Result<Option<String>, Error> {
    // It has to begin where a value can: whole blocks of it.
    let mut buffer = vec![EVT_VARIANT::default(); 256];
    // SAFETY: the name and the buffer live until the end of the calls, and the size of the buffer is passed in bytes. The text is
    // inside the buffer, ends with a zero, and is copied while the buffer is there.
    unsafe {
        let config = Owned::new(EvtOpenChannelConfig(None, &HSTRING::from(log), 0)?);
        let read = |buffer: &mut Vec<EVT_VARIANT>, used: &mut u32| {
            let size = size_of_val(&buffer[..]) as u32;
            EvtGetChannelConfigProperty(
                *config,
                EvtChannelConfigAccess,
                0,
                size,
                Some(buffer.as_mut_ptr()),
                used,
            )
        };
        let mut used = 0;
        if let Err(error) = read(&mut buffer, &mut used) {
            if error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult() || used > LONGEST {
                return Err(error);
            }
            buffer = vec![EVT_VARIANT::default(); (used as usize).div_ceil(size_of::<EVT_VARIANT>())];
            read(&mut buffer, &mut used)?;
        }
        if buffer[0].Type != EvtVarTypeString.0 as u32 || buffer[0].Anonymous.StringVal.is_null() {
            return Ok(None);
        }
        Ok(Some(String::from_utf16_lossy(buffer[0].Anonymous.StringVal.as_wide())))
    }
}

fn writers_in(permissions: &str) -> Result<LogWriters, Error> {
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the text lives until the end of the call. The list is inside the descriptor, which Windows allocates and which is
    // freed once, after its last use.
    let allowed = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(permissions),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let (mut is_there, mut is_default) = (BOOL::default(), BOOL::default());
        let mut list = std::ptr::null_mut();
        let found = GetSecurityDescriptorDacl(descriptor, &mut is_there, &mut list, &mut is_default);
        let allowed = match found {
            Err(error) => Err(error),
            Ok(()) if !is_there.as_bool() || list.is_null() => Ok(None),
            Ok(()) => allowed(list).map(Some),
        };
        LocalFree(Some(HLOCAL(descriptor.0)));
        allowed?
    };
    // Without a list there are no limits.
    let Some(allowed) = allowed else { return Ok(LogWriters::Everybody) };
    let who = allowed.iter().filter(|(rights, _)| rights & WRITE != 0).map(|(_, who)| of(who));
    Ok(who.fold(LogWriters::Protected, |all, one| match (all, one) {
        (LogWriters::Everybody, _) | (_, LogWriters::Everybody) => LogWriters::Everybody,
        (LogWriters::Unknown, _) | (_, LogWriters::Unknown) => LogWriters::Unknown,
        _ => LogWriters::Protected,
    }))
}

/// What it means that this identifier can write. What is denied to others does not count: it can only make the answer more
/// careful than needed.
fn of(who: &str) -> LogWriters {
    /// Windows, its accounts for the services, whoever runs as a service, the administrators, and two groups that are almost
    /// administrators.
    const PROTECTED: [&str; 8] = [
        "S-1-5-18",
        "S-1-5-19",
        "S-1-5-20",
        "S-1-5-6",
        "S-1-5-33", // only a further limit for some services
        "S-1-5-32-544",
        "S-1-5-32-549",
        "S-1-5-32-551",
    ];
    /// Everyone, who is signed in here or from another PC, in any way, the users, the guests and the accounts of this PC.
    const EVERYBODY: [&str; 13] = [
        "S-1-1-0",
        "S-1-2-0",
        "S-1-2-1",
        "S-1-5-2",
        "S-1-5-3",
        "S-1-5-4",
        "S-1-5-7",
        "S-1-5-11",
        "S-1-5-15",
        "S-1-5-113",
        "S-1-5-32-545",
        "S-1-5-32-546",
        "S-1-15-2-1",
    ];
    if PROTECTED.contains(&who) || who.starts_with("S-1-5-80-") || who.starts_with("S-1-3-") {
        LogWriters::Protected
    } else if EVERYBODY.contains(&who) {
        LogWriters::Everybody
    } else {
        LogWriters::Unknown
    }
}

/// They only read, and work on any PC.
#[cfg(test)]
mod tests {
    use super::*;
    use LogWriters::*;

    #[test]
    fn the_logs_of_every_windows() {
        for (log, expected) in [
            ("Application", Everybody),
            ("application", Everybody),
            ("System", Protected),
            ("Security", Protected),
            ("Setup", Everybody),
            ("Microsoft-Windows-TaskScheduler/Operational", Everybody),
        ] {
            assert_eq!(writers(log), Ok(expected), "{log}");
        }
        for log in ["rsvc-no-such-log", "rsvc-no-such/log", ""] {
            let Err(SourceError::Failed(problem)) = writers(log) else { panic!("{log}") };
            assert!(problem.code != 0 || problem.message.contains("There is no log"), "{log}: {problem}");
        }
    }

    #[test]
    fn permissions_of_every_kind() {
        for (permissions, expected) in [
            ("O:BAG:SYD:(A;;0xf0007;;;SY)(A;;0x7;;;BA)(A;;0x1;;;IU)", Protected),
            ("O:BAG:SYD:(A;;0x7;;;BA)(A;;0x3;;;IU)", Everybody),
            ("O:BAG:SYD:(A;;0x2;;;AU)", Everybody),
            ("O:BAG:SYD:(A;;WD;;;WD)", Everybody),
            ("O:BAG:SYD:(A;;GA;;;BU)", Everybody),
            ("O:BAG:SYD:(D;;0x7;;;IU)(A;;0x3;;;IU)", Everybody),
            ("O:BAG:SYD:(A;;0x2;;;S-1-5-21-1-2-3-1001)", Unknown),
            ("O:BAG:SYD:(A;;0x2;;;S-1-5-21-1-2-3-1001)(A;;0x2;;;WD)", Everybody),
            ("O:BAG:SYD:(A;;0x2;;;S-1-5-80-1-2-3-4-5)(A;;0x2;;;SU)", Protected),
            ("O:BAG:SYD:(D;;0x7;;;WD)", Protected),
            ("O:BAG:SYD:", Protected),
            ("O:BAG:SYD:NO_ACCESS_CONTROL", Everybody),
            ("O:BAG:SY", Everybody),
        ] {
            assert_eq!(writers_in(permissions).unwrap(), expected, "{permissions}");
        }
        assert!(writers_in("nothing").is_err());
    }

    fn question(log: &str, condition: &str) -> String {
        format!(
            r#"<QueryList><Query Id="0" Path="{log}"><Select Path="{log}">{condition}</Select></Query></QueryList>"#
        )
    }

    #[test]
    fn questions_that_windows_understands_or_not() {
        for (log, condition) in [
            ("System", "*"),
            ("System", "*[System[Provider[@Name='A > B'] and EventID=7034]]"),
            ("Application", "*[System[EventID=1] and EventData[Data='a' or Data=\"b'c\"]]"),
            ("Application", "*[EventData[Data[@Name='TaskName']='a' and Data[@Name='ResultCode']!='0']]"),
            // It can be closed to the program that runs the tests.
            ("Security", "*"),
        ] {
            assert_eq!(check_question(&question(log, condition)), Ok(()), "{condition}");
        }
        for (log, condition) in [("System", "*[System["), ("System", "hello("), ("rsvc-no-such-log", "*")] {
            let Err(SourceError::Failed(problem)) = check_question(&question(log, condition)) else {
                panic!("{condition}")
            };
            println!("{problem}");
            assert_eq!(problem.code, 0, "{condition}: {problem}");
        }
    }
}
