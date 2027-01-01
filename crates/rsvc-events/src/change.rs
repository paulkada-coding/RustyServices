//! What the changes to the logs need from Windows. The rules, and the order in which things are done, are in
//! `rsvc_core::log_change`.

use rsvc_core::{
    log_change::{
        Contents, LogCopy, LogSettings, LogState, PathFlaw, SMALLEST, ToRead, copy_permissions, default_path,
    },
    log_event::EventTime,
    log_properties::WhenFull,
    logs::{LogKind, LogName},
    model::Loadable,
    source::{LogControl, LogStates, SourceError},
    time::LocalTime,
};
use rsvc_platform::{
    approval, clock,
    error::file_error,
    event_export::{ExportFrom, export},
    event_lines::{self, Channel, RawLine, RawLogFile},
    event_settings::{self, NewSettings},
    log_folder::{self, Copies},
};
use std::{fs, path::Path, sync::Arc};

/// The logs of this PC, as the user of this process can read them. It changes nothing.
#[derive(Default)]
pub struct WindowsLogStates;

/// The same, for the program with administrator rights.
pub struct WindowsLogControl {
    /// The identifier of the user of the app, who reads the copies.
    user: String,
}

impl WindowsLogControl {
    pub fn for_user(user: String) -> Self {
        Self { user }
    }

    fn write_to_read(&self, what: &ToRead, file: &Path) -> Result<u64, SourceError> {
        match what {
            ToRead::Log(log) => export(ExportFrom::Log(&log.0), None, file)?,
            ToRead::Cleared(name) => {
                fs::copy(Copies::Cleared.folder()?.join(&**name), file)
                    .map_err(|error| file_error(&error))?;
            }
        }
        let events = event_lines::file_events(&file.to_string_lossy())?;
        log_folder::give_to_reader(file, &self.user)?;
        Ok(events)
    }
}

/// Windows has a number of its own for a log that is not there.
fn or_not_found(error: SourceError) -> SourceError {
    const NO_SUCH_LOG: u32 = 15007;
    match error {
        SourceError::Failed(problem) if problem.code == NO_SUCH_LOG => SourceError::NotFound,
        error => error,
    }
}

fn names() -> Result<Vec<LogName>, SourceError> {
    Ok(event_lines::channel_names()?.into_iter().map(|name| LogName(name.into())).collect())
}

fn state(log: &LogName) -> Result<LogState, SourceError> {
    let info = event_lines::channel_info(&log.0).map_err(or_not_found)?;
    let raw = event_lines::channel_properties(&log.0).map_err(or_not_found)?;
    // Windows does not count the events of a log that it has never written: it is not a failed read.
    let is_missing = !info.is_on && raw.file.as_ref().is_ok_and(RawLogFile::is_missing);
    // Nor does it ever count those of an analytic or debug log. While it is on, they change all the time.
    let events = match info.events {
        Loadable::Failed(_) if !is_missing && info.kind.is_direct() && !info.is_on => {
            Loadable::from(event_lines::count_by_reading(&log.0))
        }
        events => events,
    };
    let contents = match events {
        Loadable::Failed(_) if is_missing => Loadable::Ready(Contents::default()),
        Loadable::Pending => Loadable::Pending,
        Loadable::Denied => Loadable::Denied,
        Loadable::Failed(problem) => Loadable::Failed(problem),
        Loadable::Ready(0) => Loadable::Ready(Contents::default()),
        Loadable::Ready(events) => {
            // Those of an analytic or debug log can be read only from the oldest.
            let newest = if info.kind.is_direct() { None } else { first(log, LogKind::Operational) };
            let since = first(log, LogKind::Analytic).and_then(|line| local_time(line.file_time));
            Loadable::Ready(Contents { events, newest: newest.map(|line| line.number), since })
        }
    };
    Ok(LogState {
        kind: info.kind,
        settings: LogSettings {
            is_on: info.is_on,
            max_bytes: raw.max_bytes,
            when_full: WhenFull::from_flags(raw.keeps, raw.archives),
            path: raw.path.unwrap_or_else(|| default_path(log)).into(),
        },
        by_policy: event_settings::policy(&log.0),
        contents,
        file_bytes: raw.file.ok().and_then(|file| file.bytes),
    })
}

/// The newest event, or the oldest if it is read as an analytic log. `None`: it could not be read, and is only less to say.
fn first(log: &LogName, kind: LogKind) -> Option<RawLine> {
    Channel::open(&log.0, kind, false, None).ok()?.next(1).ok()?.lines.into_iter().next()
}

fn local_time(file_time: u64) -> Option<EventTime> {
    let utc = LocalTime::from_file_time(file_time)?;
    let second = ((file_time / 10_000_000) % 60) as u8;
    Some(EventTime { time: utc.plus_minutes(clock::utc_offset(utc).unwrap_or_default()), second })
}

impl LogStates for WindowsLogStates {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        names()
    }

    fn state(&mut self, log: &LogName) -> Result<LogState, SourceError> {
        state(log)
    }

    fn place(&mut self, path: &str) -> Result<Result<(), PathFlaw>, SourceError> {
        log_folder::place(path)
    }
}

impl LogStates for WindowsLogControl {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        names()
    }

    fn state(&mut self, log: &LogName) -> Result<LogState, SourceError> {
        state(log)
    }

    fn place(&mut self, path: &str) -> Result<Result<(), PathFlaw>, SourceError> {
        log_folder::place(path)
    }
}

/// Windows wants a multiple of 64 KB, and says 4 KB more than it was asked: without this, undoing would make it grow.
fn rounded(bytes: u64) -> u64 {
    const BLOCK: u64 = 64 * 1024;
    (bytes / BLOCK * BLOCK).max(SMALLEST)
}

fn flags(when: WhenFull) -> (bool, bool) {
    match when {
        WhenFull::Overwrite => (false, false),
        WhenFull::Archive => (true, true),
        WhenFull::Stop => (true, false),
    }
}

/// "Example-Chat-Operational 2026-12-31 14.05". No character of the log can lead out of the folder.
fn copy_name(log: &LogName, now: LocalTime) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || " -_".contains(c);
    let name: String = log.0.chars().take(120).map(|c| if is_plain(c) { c } else { '-' }).collect();
    let LocalTime { year, month, day, hour, minute } = now;
    format!("{} {year:04}-{month:02}-{day:02} {hour:02}.{minute:02}", name.trim())
}

impl LogControl for WindowsLogControl {
    fn set(&mut self, log: &LogName, from: &LogSettings, to: &LogSettings) -> Result<(), SourceError> {
        let new = NewSettings {
            is_on: (from.is_on != to.is_on).then_some(to.is_on),
            max_bytes: (from.max_bytes != to.max_bytes).then(|| rounded(to.max_bytes)),
            when_full: (from.when_full != to.when_full).then(|| flags(to.when_full)),
            path: (from.path != to.path).then_some(&*to.path),
        };
        // Where Windows puts its logs there is nothing to make.
        let own = new.path.filter(|path| !path.eq_ignore_ascii_case(&default_path(log)));
        let is_new_folder = own.map(log_folder::prepare).transpose()?.unwrap_or(false);
        let result = event_settings::write(&log.0, &new);
        if result.is_err()
            && is_new_folder
            && let Some(folder) = own.and_then(|path| Path::new(path).parent())
        {
            // Only if it is empty.
            let _ = fs::remove_dir(folder);
        }
        result
    }

    fn new_copy(&mut self, log: &LogName) -> Result<Arc<str>, SourceError> {
        let folder = Copies::Cleared.folder()?;
        let name = copy_name(log, clock::now());
        let names = (1..).map(|ix| if ix == 1 { name.clone() } else { format!("{name} ({ix})") });
        let mut files = names.map(|name| folder.join(format!("{name}.evtx")));
        let file = files.find(|file| fs::symlink_metadata(file).is_err()).expect("the numbers do not end");
        Ok(file.to_string_lossy().into())
    }

    fn clear(&mut self, log: &LogName, copy: Option<&str>) -> Result<(), SourceError> {
        event_settings::clear(&log.0, copy.map(Path::new))
    }

    fn export(&mut self, log: &LogName, copy: &str) -> Result<(), SourceError> {
        export(ExportFrom::Log(&log.0), None, Path::new(copy))
    }

    fn finish_copy(&mut self, log: &LogName, copy: &str) -> Result<u64, SourceError> {
        // If this fails only administrators can read it, as it was made: the app can still ask for it.
        let _ = event_settings::permissions(&log.0)
            .and_then(|rules| log_folder::give(Path::new(copy), &copy_permissions(&rules)));
        event_lines::file_events(copy)
    }

    fn discard_copy(&mut self, copy: &str) {
        let _ = fs::remove_file(copy);
    }

    fn cleared(&mut self) -> Result<Vec<Arc<str>>, SourceError> {
        let files = fs::read_dir(Copies::Cleared.folder()?).map_err(|error| file_error(&error))?;
        let mut names = Vec::new();
        for file in files {
            let file = file.map_err(|error| file_error(&error))?;
            // Not a folder, nor a link.
            if file.file_type().is_ok_and(|kind| kind.is_file())
                && let Some(name) = file.file_name().to_str().filter(|name| name.ends_with(".evtx"))
            {
                names.push(name.into());
            }
        }
        Ok(names)
    }

    fn copy_to_read(&mut self, what: &ToRead) -> Result<LogCopy, SourceError> {
        log_folder::remove_old(&Copies::Reading.folder()?);
        let file = Copies::Reading.new_file()?;
        match self.write_to_read(what, &file) {
            Ok(events) => Ok(LogCopy { file: file.to_string_lossy().into(), events }),
            Err(error) => {
                let _ = fs::remove_file(&file);
                Err(error)
            }
        }
    }

    fn confirm(&mut self, question: &str) -> bool {
        approval::confirm(question)
    }
}

/// They only read.
#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::log_change;

    #[test]
    fn a_log_of_this_pc() {
        let mut logs = WindowsLogStates;
        let application = LogName("Application".into());
        assert!(logs.names().unwrap().contains(&application));
        let state = logs.state(&application).unwrap();
        assert!(state.settings.is_on && !state.kind.is_direct());
        assert!(state.settings.max_bytes >= SMALLEST);
        let contents = state.contents.ready().unwrap();
        assert!(
            contents.events > 0 && contents.newest.unwrap() >= contents.events && contents.since.is_some()
        );
        assert_eq!(logs.state(&LogName("rsvc-nothing".into())), Err(SourceError::NotFound));
        let refused = log_change::check_name(&mut logs, &LogName("application".into()));
        assert_eq!(refused, Err(SourceError::NotFound), "letter by letter");
    }

    #[test]
    fn a_log_that_only_administrators_can_read() {
        let state = state(&LogName("Security".into())).unwrap();
        // The tests on GitHub run as administrator.
        assert!(matches!(state.contents, Loadable::Denied | Loadable::Ready(_)), "{state:?}");
        assert!(state.settings.is_on);
    }

    /// If the PC has none, there is nothing to look at.
    #[test]
    fn a_log_never_written_is_empty_and_not_unknown() {
        let never_written = names().unwrap().into_iter().find_map(|log| {
            let raw = event_lines::channel_properties(&log.0).ok()?;
            let is_missing = raw.file.is_ok_and(|file| file.is_missing());
            let is_on = event_lines::channel_info(&log.0).ok()?.is_on;
            (is_missing && !is_on).then_some((log, raw.path?))
        });
        let Some((log, path)) = never_written else { return };
        let root = std::env::var("SystemRoot").unwrap();
        let file = path.to_lowercase().replace("%systemroot%", &root);
        assert!(!Path::new(&file).exists(), "{file}");
        assert_eq!(state(&log).unwrap().contents, Loadable::Ready(Contents::default()), "{log:?}");
    }

    /// Counted in both ways, where Windows can do both.
    #[test]
    fn events_are_counted_by_reading_them() {
        let events = || event_lines::channel_info("Setup").unwrap().events.ready().copied().unwrap();
        let before = events();
        let read = event_lines::count_by_reading("Setup").unwrap();
        assert!((before..=events()).contains(&read), "{before} {read}");
    }

    #[test]
    fn sizes_do_not_grow() {
        const MB: u64 = 1 << 20;
        assert_eq!([20 * MB, 20 * MB + 4096, MB + 4096, 10].map(rounded), [20 * MB, 20 * MB, MB, MB]);
    }

    #[test]
    fn the_name_of_a_copy_stays_in_its_folder() {
        let now = LocalTime { year: 2026, month: 1, day: 2, hour: 3, minute: 4 };
        let of = |name: &str| copy_name(&LogName(name.into()), now);
        assert_eq!(of("Example-Chat/Operational"), "Example-Chat-Operational 2026-01-02 03.04");
        assert_eq!(of(r"..\..\x:y%4*?"), "------x-y-4-- 2026-01-02 03.04");
        assert!(of(&"x".repeat(500)).len() < 150);
    }
}
