//! What the logs of Windows say about one service or one task: which events matter, whose they are, what they mean, and how
//! many failures they are. The texts come from other programs: they are only shown, shortened and without hidden characters.

use crate::{
    model::{LastResult, ServiceName},
    source::Problem,
    task_draft::is_hidden,
    time::LocalTime,
    words,
};
use std::sync::Arc;

/// Of a value written by who made the event.
const MAX_VALUE: usize = 300;
/// Of a sentence of Windows.
pub(crate) const MAX_SENTENCE: usize = 1000;
/// Events about the same service this near are the same failure.
const SAME_FAILURE: i64 = 5;
/// Seconds between the crash of a program and the end of its service. In every case measured the crash was written first, from 0.1
/// to 2 seconds before. Two different parts of Windows write the two events, so the other order is accepted too.
const CRASH_BEFORE: i64 = 10;
const CRASH_AFTER: i64 = 5;

/// The words of Windows for an error.
pub type ErrorText<'a> = &'a dyn Fn(u32) -> Arc<str>;

/// An event as it is in a log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: u32,
    /// Milliseconds from 1970, to compare events of any log.
    pub millis: i64,
    pub time: LocalTime,
    /// Name and text of each value, in the order in which they are written.
    pub values: Vec<(String, String)>,
    /// Some events have the name of the service here, as text.
    pub binary: Option<String>,
    /// The sentence of Windows, asked only when this app does not know the event.
    pub sentence: Option<String>,
}

impl Event {
    fn seconds(&self) -> i64 {
        self.millis.div_euclid(1000)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    fn nth(&self, ix: usize) -> Option<&str> {
        self.values.get(ix).map(|(_, value)| value.as_str())
    }
}

/// A service as it can be named in the logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceInLogs {
    pub name: ServiceName,
    /// Only if no other service has the same.
    pub display_name: Option<Arc<str>>,
    /// What it runs, if it is known.
    pub command: Option<Arc<str>>,
    /// Its name changes at each sign-in: the events of the copies of before count too.
    pub is_user_copy: bool,
}

/// What happened, in the terms of this app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    NotStarted,
    /// It needs this one, which did not start.
    NeedsService(Arc<str>),
    /// It needs one of this group, and none started.
    NeedsGroup(Arc<str>),
    NeedsMissing(Arc<str>),
    /// Milliseconds, if they are known.
    NoAnswerAtStart(Option<u64>),
    NoAnswer(Option<u64>),
    HungAtStart,
    StoppedWithError,
    /// A task, or one of its programs.
    EndedWithError,
    StoppedByItself,
    NotRestarted,
    WrongPassword(Arc<str>),
    NoRightToSignIn(Arc<str>),
    SlowAtShutdown,
    OftenSilent,
    TooLong,
    /// By whom, if it is known.
    StoppedOnRequest(Option<Arc<str>>),
    StoppedOnBattery,
    StoppedInUse,
    Replaced,
    AlreadyRunning,
    NoNetwork,
    InUse,
    OnBattery,
    NotSignedIn(Option<Arc<str>>),
    PastItsEnd,
    Missed,
    TooBusy,
    /// Not known to this app: its number and the sentence of Windows, which can be empty.
    Other(u32, Arc<str>),
}

impl What {
    pub fn words(&self) -> String {
        let within = |time: &Option<u64>| match time {
            Some(time) if *time >= 1000 => format!(" within {}", words::duration(time / 1000)),
            _ => " in time".into(),
        };
        match self {
            Self::NotStarted => "Did not start".into(),
            Self::NeedsService(name) => {
                format!("Did not start, because it needs “{name}”, which did not start")
            }
            Self::NeedsGroup(name) => {
                format!("Did not start, because it needs a service of the group “{name}”, and none started")
            }
            Self::NeedsMissing(name) => {
                format!("Did not start, because it needs “{name}”, which may not be installed")
            }
            Self::NoAnswerAtStart(time) => {
                format!("Did not start: it did not answer Windows{}", within(time))
            }
            Self::NoAnswer(time) => format!("Did not answer Windows{}", within(time)),
            Self::HungAtStart => "Hung while starting".into(),
            Self::StoppedWithError => "Stopped with an error".into(),
            Self::EndedWithError => "Ended with an error".into(),
            Self::StoppedByItself => "Stopped by itself, unexpectedly".into(),
            Self::NotRestarted => "Windows could not restart it after a failure".into(),
            Self::WrongPassword(account) => {
                format!("Did not start: Windows could not sign in as “{account}” with the password it has")
            }
            Self::NoRightToSignIn(account) => {
                format!("Did not start: “{account}” does not have the right “Log on as a service”")
            }
            Self::SlowAtShutdown => "Did not stop in time while Windows was shutting down".into(),
            Self::OftenSilent => "Stopped answering Windows several times".into(),
            Self::TooLong => "Stopped by Windows: it ran longer than its limit".into(),
            Self::StoppedOnRequest(None) => "Stopped before its end".into(),
            Self::StoppedOnRequest(Some(user)) => format!("Stopped on request of “{user}”"),
            Self::StoppedOnBattery => "Stopped by Windows, because the PC went on battery".into(),
            Self::StoppedInUse => "Stopped by Windows, because the PC was in use again".into(),
            Self::Replaced => "Stopped by Windows, to start it again".into(),
            Self::AlreadyRunning => "Did not start again, because it was already running".into(),
            Self::NoNetwork => "Did not start, because there was no network".into(),
            Self::InUse => "Did not start, because the PC was in use".into(),
            Self::OnBattery => "Did not start, because the PC was on battery".into(),
            Self::NotSignedIn(None) => "Did not start, because its user was not signed in".into(),
            Self::NotSignedIn(Some(user)) => format!("Did not start, because “{user}” was not signed in"),
            Self::PastItsEnd => "Did not start, because its last day has passed".into(),
            Self::Missed => "Did not start at its time".into(),
            Self::TooBusy => "Did not start, because the Task Scheduler had too much to do".into(),
            Self::Other(id, sentence) if sentence.is_empty() => {
                format!("Something that this app does not know (event {id})")
            }
            Self::Other(id, sentence) => format!("{sentence} (event {id})"),
        }
    }

    /// Of two events about the same failure of a service, whether the other one says more.
    fn says_less_than(&self, other: &Self) -> bool {
        let names_the_account = matches!(other, Self::WrongPassword(_) | Self::NoRightToSignIn(_));
        match self {
            Self::NoAnswerAtStart(_) => names_the_account || *other == Self::NotStarted,
            Self::NotStarted => names_the_account,
            _ => false,
        }
    }

    /// Of the events about the same run of a task, the one with the lowest number says why it failed.
    fn rank(&self) -> u8 {
        match self {
            Self::TooLong | Self::StoppedOnBattery | Self::StoppedInUse | Self::Replaced => 0,
            Self::StoppedOnRequest(Some(_)) => 0,
            Self::NotStarted => 1,
            Self::EndedWithError => 2,
            Self::StoppedOnRequest(None) => 3,
            Self::Other(..) => 4,
            _ => 1,
        }
    }
}

/// Failures for the same reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub what: What,
    pub why: Option<Problem>,
    /// The error that made its program crash, according to another log, where every program can write.
    pub crash: Option<Problem>,
    /// The most recent first. Never empty.
    pub times: Vec<LocalTime>,
    /// The number of the most recent event: the same thing can be told by more than one.
    pub event: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LogState {
    #[default]
    On,
    /// Windows does not write there now. `last` is the last event of before, if there is one.
    Off { last: Option<LocalTime> },
}

/// What a log says about an entry. Finding nothing means something only together with the rest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Records {
    /// The most recent first.
    pub groups: Vec<Group>,
    pub log: LogState,
    /// What happened before is not known. `None`: the log is empty.
    pub since: Option<LocalTime>,
    /// There were too many events: the older ones were not read, and `since` says from when they were.
    pub too_many: bool,
    /// The reading stopped halfway.
    pub incomplete: Option<Problem>,
    /// Events that make no sense, perhaps about this entry.
    pub unreadable: usize,
    /// The log with the crashes could not be read.
    pub crashes_unknown: Option<Problem>,
    /// Some events are about the copies of this service for the same or other users, at another sign-in.
    pub other_copies: bool,
    /// The log was asked, and no event is about this entry, not even one that is not a problem.
    pub no_events: bool,
}

impl Records {
    /// How many failures.
    pub fn count(&self) -> usize {
        self.groups.iter().map(|group| group.times.len()).sum()
    }
}

/// One failure.
struct Failure {
    event: u32,
    seconds: i64,
    time: LocalTime,
    what: What,
    why: Option<Problem>,
    crash: Option<Problem>,
    /// Of a task: Windows gives a name to each run.
    run: Option<String>,
}

impl Failure {
    fn new(event: &Event, what: What, why: Option<Problem>) -> Self {
        Self {
            event: event.id,
            seconds: event.seconds(),
            time: event.time,
            what,
            why,
            crash: None,
            run: None,
        }
    }
}

// Services.

/// The numbers for which the app has its own words. For the others it asks Windows.
pub fn knows_service_event(id: u32) -> bool {
    matches!(id, 7000..=7003 | 7009 | 7011 | 7022..=7024 | 7031 | 7032 | 7034 | 7038 | 7041 | 7043 | 7044 | 7046)
}

/// `events` are those of the service manager about any service, `crashes` those of any program.
pub fn of_service(
    service: &ServiceInLogs,
    windows: &str,
    events: &[Event],
    crashes: &[Event],
    text: ErrorText,
) -> (Vec<Group>, bool) {
    let mut other_copies = false;
    let mut failures = Vec::new();
    for event in events {
        let Some(is_same_copy) = service.is_in(event) else { continue };
        other_copies |= !is_same_copy;
        let (what, why) = service_event(event, text);
        let mut failure = Failure::new(event, what, why);
        if failure.what == What::StoppedByItself {
            failure.crash = service.crash_of(event, windows, events, crashes, text);
        }
        failures.push(failure);
    }
    let says_more = |this: &Failure, other: &Failure| {
        (this.seconds - other.seconds).abs() <= SAME_FAILURE && this.what.says_less_than(&other.what)
    };
    let kept: Vec<bool> =
        failures.iter().map(|this| !failures.iter().any(|other| says_more(this, other))).collect();
    let mut kept = kept.into_iter();
    failures.retain(|_| kept.next() == Some(true));
    (group(failures), other_copies)
}

/// Whether the crashes are needed to explain any of these events.
pub fn needs_crashes<'a>(service: &ServiceInLogs, events: &'a [Event]) -> impl Iterator<Item = &'a Event> {
    let is_known = service.command.is_some();
    events.iter().filter(move |event| is_known && is_sudden_end(event) && service.is_in(event).is_some())
}

fn is_sudden_end(event: &Event) -> bool {
    matches!(event.id, 7031 | 7034)
}

/// The seconds in which a crash can explain the end of a service.
pub fn crash_window(event: &Event) -> (i64, i64) {
    (event.seconds() - CRASH_BEFORE, event.seconds() + CRASH_AFTER)
}

fn service_event(event: &Event, text: ErrorText) -> (What, Option<Problem>) {
    let error = |ix| event.nth(ix).and_then(|value| error(value, text));
    let name = |ix| shown(event.nth(ix).unwrap_or("?"));
    let time = |ix: usize| event.nth(ix).and_then(|value| value.trim().parse().ok());
    match event.id {
        7000 => (What::NotStarted, error(1)),
        7001 => (What::NeedsService(name(1)), error(2)),
        7002 => (What::NeedsGroup(name(1)), None),
        7003 => (What::NeedsMissing(name(1)), None),
        7009 => (What::NoAnswerAtStart(time(0)), None),
        7011 => (What::NoAnswer(time(0)), None),
        7022 | 7044 => (What::HungAtStart, None),
        7023 => (What::StoppedWithError, error(1)),
        // The number was chosen by the service: the words of Windows for the same one would mislead.
        7024 => {
            let reported = |code| Problem { code, message: "The service reported".into() };
            (What::StoppedWithError, event.nth(1).and_then(number).filter(|code| *code != 0).map(reported))
        }
        7031 | 7034 => (What::StoppedByItself, None),
        7032 => (What::NotRestarted, error(3)),
        7038 => (What::WrongPassword(name(1)), error(2)),
        7041 => (What::NoRightToSignIn(name(1)), None),
        7043 => (What::SlowAtShutdown, None),
        7046 => (What::OftenSilent, None),
        id => (What::Other(id, sentence(event)), None),
    }
}

fn is_same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `AarSvc_ac749f` is a copy of `AarSvc`.
fn template(name: &str) -> &str {
    match name.rsplit_once('_') {
        Some((template, copy)) if !copy.is_empty() && copy.bytes().all(|c| c.is_ascii_hexdigit()) => template,
        _ => name,
    }
}

impl ServiceInLogs {
    /// Whether the event is about this service, and then whether it is about this very copy. Each number has the name in its own
    /// place: elsewhere the same text means something else.
    fn is_in(&self, event: &Event) -> Option<bool> {
        let (written, can_be_display) = match (event.id, &event.binary) {
            (7009 | 7011, _) => (event.nth(1)?, true),
            (7032, _) => (event.nth(2)?, true),
            // Sometimes followed by a bar and a number.
            (_, Some(name)) => (name.split('/').next()?, false),
            (_, None) => (event.nth(0)?, true),
        };
        let written = written.trim();
        let names = [Some(&self.name.0), self.display_name.as_ref().filter(|_| can_be_display)];
        let mut names = names.into_iter().flatten();
        if names.clone().any(|name| is_same(name, written)) {
            return Some(true);
        }
        let is_copy =
            |name: &Arc<str>| template(written) != written && is_same(template(name), template(written));
        (self.is_user_copy && names.any(is_copy)).then_some(false)
    }

    /// The crash of its program that ended it here. If there are two that could be, nobody knows which.
    ///
    /// Another service can run the same program, and a service that is started again can crash again. So a crash belongs to the
    /// end that is nearest to it, whichever service it is of: no reason is better than the one of another.
    fn crash_of(
        &self,
        end: &Event,
        windows: &str,
        events: &[Event],
        crashes: &[Event],
        text: ErrorText,
    ) -> Option<Problem> {
        let (from, to) = crash_window(end);
        let is_nearest = |crash: &Event| {
            let distance = |end: &Event| (end.millis - crash.millis).abs();
            // The crash of a program with many services says of which one it was: the ends of the others do not count.
            let is_rival = |other: &&Event| {
                is_sudden_end(other) && (!is_of_many_services(crash) || self.is_in(other).is_some())
            };
            let mut others = events.iter().filter(is_rival).filter(|other| *other != end);
            others.all(|other| distance(other) > distance(end))
        };
        let mut own = crashes.iter().filter(|crash| {
            (from..=to).contains(&crash.seconds())
                && self.runs_what_crashed(crash, windows)
                && is_nearest(crash)
        });
        let crash = own.next().filter(|_| own.next().is_none())?;
        let code = crash_value(crash, "ExceptionCode", 6).and_then(hexadecimal)?;
        Some(Problem { code, message: crash_text(code).map_or_else(|| text(code), Into::into) })
    }

    fn runs_what_crashed(&self, crash: &Event, windows: &str) -> bool {
        let (Some(command), Some(name), Some(path)) =
            (&self.command, crash_value(crash, "AppName", 0), crash_value(crash, "AppPath", 10))
        else {
            return false;
        };
        let (command, path) = (whole_path(command, windows), whole_path(path, windows));
        let is_its_program = !path.is_empty()
            && command
                .strip_prefix(&*path)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['"', ' ']));
        is_its_program
            && (!is_of_many_services(crash) || is_same(name, &format!("{SHARED_PROGRAM}_{}", self.name)))
    }
}

/// Many services are in a program with this name, and Windows adds which one it was.
const SHARED_PROGRAM: &str = "svchost.exe";

fn is_of_many_services(crash: &Event) -> bool {
    let path = crash_value(crash, "AppPath", 10).unwrap_or_default().trim().to_lowercase();
    path.ends_with(&format!(r"\{SHARED_PROGRAM}"))
}

/// Older versions of Windows do not name the values.
fn crash_value<'a>(crash: &'a Event, name: &str, ix: usize) -> Option<&'a str> {
    crash
        .value(name)
        .or_else(|| crash.nth(ix).filter(|_| crash.values.iter().all(|(name, _)| name.is_empty())))
}

/// In a form that can be compared: in lower case, and without the shorter ways to write the folder of Windows. The programs that
/// come with a driver are in a folder whose name ends with a code, which is another one after each update.
fn whole_path(path: &str, windows: &str) -> String {
    let path = path_from_the_disk(path, windows);
    let drivers = format!(r"{}\system32\driverstore\filerepository\", windows.to_lowercase());
    match path.strip_prefix(&drivers).and_then(|rest| rest.split_once('\\')) {
        Some((folder, file)) => format!(r"{drivers}{}\{file}", template(folder)),
        None => path,
    }
}

fn path_from_the_disk(path: &str, windows: &str) -> String {
    let (path, windows) = (path.trim().to_lowercase(), windows.to_lowercase());
    let path = path.trim_start_matches('"').trim_start_matches(r"\??\");
    for start in ["%systemroot%", "%windir%", r"\systemroot"] {
        if let Some(rest) = path.strip_prefix(start) {
            return format!("{windows}{rest}");
        }
    }
    if path.starts_with(r"system32\") { format!(r"{windows}\{path}") } else { path.into() }
}

/// The most common reasons, for who does not write programs.
fn crash_text(code: u32) -> Option<&'static str> {
    Some(match code {
        0xC000_0005 => "It used memory that was not its own.",
        0xC000_0374 => "It damaged its own memory.",
        0xC000_0409 => "It found something seriously wrong in itself, and closed.",
        0xC000_00FD => "It used all the memory for its calls.",
        0xC000_0006 => "It could not read a part of itself from the disk.",
        0xC000_001D => "It ran an instruction that this processor does not know.",
        0xC000_0094 => "It divided a number by zero.",
        0xE043_4352 => "A .NET program had an error that it did not handle.",
        _ => return None,
    })
}

// Tasks.

/// As for the services.
pub fn knows_task_event(id: u32) -> bool {
    matches!(id, 101 | 103 | 111 | 112 | 114 | 126..=128 | 130 | 131 | 133 | 135 | 151 | 153 | 201..=203 | 305)
        || matches!(id, 322..=330 | 332)
}

/// `events` are those of one task.
pub fn of_task(path: &str, events: &[Event], text: ErrorText) -> Vec<Group> {
    let mut failures: Vec<Failure> = Vec::new();
    for event in events.iter().filter(|event| event.value("TaskName").is_some_and(|name| is_same(name, path)))
    {
        let Some((what, why)) = task_event(event, text) else { continue };
        let mut failure = Failure::new(event, what, why);
        // The run named by 322 is the one that goes on.
        if event.id != 322 {
            let names = ["InstanceId", "TaskInstanceId", "StoppedTaskInstanceId"];
            failure.run = names.into_iter().find_map(|name| event.value(name)).map(str::to_lowercase);
        }
        match failures.iter_mut().find(|other| failure.run.is_some() && other.run == failure.run) {
            Some(same) if failure.what.rank() < same.what.rank() => *same = failure,
            Some(_) => {}
            None => failures.push(failure),
        }
    }
    // One of these events does not say of which run it is, but another one follows.
    let of_runs: Vec<i64> = failures.iter().filter(|it| it.run.is_some()).map(|it| it.seconds).collect();
    let mut last_alone: Option<i64> = None;
    failures.sort_by_key(|failure| failure.seconds);
    failures.retain(|failure| {
        if failure.run.is_some() || failure.what != What::NotStarted {
            return true;
        }
        let is_near = |other: &i64| (failure.seconds - other).abs() <= SAME_FAILURE;
        let is_repeated = of_runs.iter().any(is_near) || last_alone.as_ref().is_some_and(is_near);
        if !is_repeated {
            last_alone = Some(failure.seconds);
        }
        !is_repeated
    });
    group(failures)
}

/// `None`: it is not a problem.
fn task_event(event: &Event, text: ErrorText) -> Option<(What, Option<Problem>)> {
    let user = |name| event.value(name).filter(|user| !user.trim().is_empty()).map(shown);
    let result = || {
        let code = event.value("ResultCode").and_then(number)?;
        let code = if event.id == 201 { exit_code(event, code) } else { code };
        match LastResult::from_code(code, text) {
            LastResult::Failed(problem) => Some(problem),
            LastResult::NeverRun | LastResult::Success | LastResult::Information(_) => None,
        }
    };
    Some(match event.id {
        101 | 103 | 126 | 151 | 203 | 305 => (What::NotStarted, result()),
        127 => (What::NotStarted, None),
        // Said also of a program that ended well.
        201 => (What::EndedWithError, Some(result()?)),
        202 => (What::EndedWithError, result()),
        111 => (What::StoppedOnRequest(None), None),
        330 => (What::StoppedOnRequest(user("UserContext")), None),
        329 => (What::TooLong, None),
        327 => (What::StoppedOnBattery, None),
        328 => (What::StoppedInUse, None),
        323 => (What::Replaced, None),
        322 => (What::AlreadyRunning, None),
        112 => (What::NoNetwork, None),
        135 => (What::InUse, None),
        326 => (What::OnBattery, None),
        332 => (What::NotSignedIn(user("UserName")), None),
        128 => (What::PastItsEnd, None),
        153 => (What::Missed, None),
        130 | 131 | 133 => (What::TooBusy, None),
        // It starts late, or after another run: it starts all the same.
        114 | 324 | 325 => return None,
        id => (What::Other(id, sentence(event)), None),
    })
}

/// When a program ends with a number that is not negative, Windows writes it here as if it were an error of its own: 3 becomes
/// 0x80070003, "path not found". The last result of the task has the 3. An action that is not a program gives true errors.
fn exit_code(event: &Event, code: u32) -> u32 {
    let is_program = event.value("ActionName").is_some_and(|name| name.contains('\\'));
    if is_program && code >> 16 == 0x8007 && code & 0xFFFF != 0 { code & 0xFFFF } else { code }
}

// Common to both.

fn group(mut failures: Vec<Failure>) -> Vec<Group> {
    failures.sort_by_key(|failure| std::cmp::Reverse(failure.seconds));
    let mut groups: Vec<Group> = Vec::new();
    for Failure { event, time, what, why, crash, .. } in failures {
        match groups.iter_mut().find(|group| (&group.what, &group.why, &group.crash) == (&what, &why, &crash))
        {
            Some(group) => group.times.push(time),
            None => groups.push(Group { what, why, crash, times: vec![time], event }),
        }
    }
    groups
}

/// The errors are written as `%%1053`, as a number, or with their own words. `None`: zero, which is no error.
fn error(value: &str, text: ErrorText) -> Option<Problem> {
    match number(value) {
        Some(0) => None,
        Some(code) => Some(Problem { code, message: text(code) }),
        None => Some(Problem { code: 0, message: shown(value) }),
    }
}

fn number(value: &str) -> Option<u32> {
    let value = value.trim().trim_start_matches('%');
    if value.starts_with("0x") { hexadecimal(value) } else { value.parse().ok() }
}

fn hexadecimal(value: &str) -> Option<u32> {
    let value = value.trim();
    u32::from_str_radix(value.strip_prefix("0x").unwrap_or(value), 16).ok()
}

fn shown(value: &str) -> Arc<str> {
    clean(value, MAX_VALUE).into()
}

fn sentence(event: &Event) -> Arc<str> {
    clean(event.sentence.as_deref().unwrap_or_default(), MAX_SENTENCE).into()
}

/// How a character of an event is shown, if it is. Windows writes a mark of direction around each number of a date,
/// which does nothing among letters that go from left to right, and some sources use spaces that do not break: a `?`
/// in their place would only make the text hard to read. What can deceive the reader becomes `?`.
pub(crate) fn visible(c: char) -> Option<char> {
    match c {
        '\u{200e}' => None,
        '\u{a0}' | '\u{202f}' => Some(' '),
        c if is_hidden(c) => Some('?'),
        c => Some(c),
    }
}

/// In one line, not too long, and with a mark where something could not be seen.
pub(crate) fn clean(text: &str, longest: usize) -> String {
    let one_line = |c: char| if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c };
    let mut letters = text.trim().chars().map(one_line).filter_map(visible);
    let mut result: String = letters.by_ref().take(longest).collect();
    if letters.next().is_some() {
        result.push('…');
    }
    result
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
