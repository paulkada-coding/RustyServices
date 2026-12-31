//! What can be chosen about a task: a closed list of fields, never the text that Windows keeps. The app, the preview, the
//! history and the program with administrator rights all use this same description.

use crate::{
    model::TaskPath,
    task_event::{EventQuestion, EventStart},
    time::LocalTime,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDraft {
    pub description: String,
    pub enabled: bool,
    pub run_as: RunAs,
    /// Empty: it runs only when somebody asks.
    pub starts: Vec<Start>,
    pub program: Program,
    pub options: TaskOptions,
}

/// Longer paths of tasks do not fit in the name of the file where Windows keeps them.
const MAX_NAME: usize = 200;
/// For an ordinary task, only so that the history and the messages stay small.
const MAX_TEXT: usize = 8000;
/// With full rights everything has to fit in the window where the user says yes.
const MAX_SHOWN_PATH: usize = 260;
pub(crate) const MAX_SHOWN_TEXT: usize = 500;
/// The description is not shown there.
const MAX_DESCRIPTION: usize = 2000;
/// Windows accepts no more.
const MAX_STARTS: usize = 48;
const MAX_SHOWN_STARTS: usize = 8;
/// Of all the questions about events together: they are shown whole, in pages.
const MAX_SHOWN_QUESTIONS: usize = 2000;

const MINUTE: u64 = 60;
const DAY: u64 = 86_400;
/// Longer times are certainly a mistake.
const MAX_TIME: u64 = 366 * DAY;

impl TaskDraft {
    /// Whether Windows would accept it, and whether the user can see everything that matters before saying yes.
    pub fn check(&self) -> Result<(), Flaw> {
        let full_rights = self.run_as.has_full_rights();
        self.program.check(full_rights)?;
        let (max, max_starts) =
            if full_rights { (MAX_DESCRIPTION, MAX_SHOWN_STARTS) } else { (MAX_TEXT, MAX_STARTS) };
        // Only a description can have more than one line.
        let one_line = self.description.replace(['\n', '\r', '\t'], " ");
        check_text(&one_line, max, full_rights)?;
        if self.starts.len() > max_starts {
            return Err(Flaw::TooManyStarts);
        }
        self.starts.iter().try_for_each(|start| start.check(self.run_as))?;
        let questions: usize = self.events().map(EventStart::length).sum();
        if questions > if full_rights { MAX_SHOWN_QUESTIONS } else { MAX_TEXT } {
            return Err(Flaw::TooLong);
        }
        check_time(self.options.time_limit)
    }

    /// The starts that wait for an event.
    pub fn events(&self) -> impl Iterator<Item = &EventStart> {
        self.starts.iter().filter_map(|start| match &start.schedule {
            Schedule::Event(event) => Some(event),
            _ => None,
        })
    }

    pub fn questions(&self) -> impl Iterator<Item = &EventQuestion> {
        self.events().map(|event| &event.question)
    }

    /// Equal, apart from what Windows does not keep: spaces around the texts, and how a line ends.
    pub fn is_same(&self, other: &Self) -> bool {
        self.as_kept() == other.as_kept()
    }

    /// Whether it says the same as `other`, whichever of them is enabled.
    pub(crate) fn is_same_but_enabled(&self, other: &Self) -> bool {
        Self { enabled: other.enabled, ..self.clone() }.is_same(other)
    }

    fn as_kept(&self) -> Self {
        let text = |text: &str| text.trim().replace("\r\n", "\n");
        Self {
            description: text(&self.description),
            program: Program {
                command: text(&self.program.command),
                arguments: text(&self.program.arguments),
                folder: text(&self.program.folder),
            },
            starts: self.starts.iter().map(Start::as_kept).collect(),
            ..self.clone()
        }
    }
}

/// Where a new task goes: the root folder.
pub fn new_path(name: &str) -> Result<TaskPath, Flaw> {
    let name = name.trim();
    if name.contains('\\') {
        return Err(Flaw::Name);
    }
    let path = TaskPath(format!(r"\{name}").into());
    check_path(&path)?;
    Ok(path)
}

/// Whether a task can be created there. The folder is not always the root one: a deleted task goes back to its own.
pub(crate) fn check_path(path: &TaskPath) -> Result<(), Flaw> {
    let names = path.0.strip_prefix('\\').ok_or(Flaw::Name)?;
    for name in names.split('\\') {
        let is_refused = |c: char| c.is_control() || r#"/:*?"<>|"#.contains(c);
        if name.is_empty() || name != name.trim() || name.ends_with('.') || name.chars().any(is_refused) {
            return Err(Flaw::Name);
        } else if name.chars().any(is_hidden) {
            return Err(Flaw::HiddenCharacter);
        }
    }
    if names.chars().count() > MAX_NAME { Err(Flaw::Name) } else { Ok(()) }
}

fn check_text(text: &str, max: usize, full_rights: bool) -> Result<(), Flaw> {
    if text.chars().any(if full_rights { is_hidden } else { char::is_control }) {
        Err(Flaw::HiddenCharacter)
    } else if text.chars().count() > max {
        Err(Flaw::TooLong)
    } else {
        Ok(())
    }
}

/// Characters that a person does not see, takes for a normal space, or that change the order of the others: with them, what
/// is read in a window is not what will run.
pub(crate) fn is_hidden(c: char) -> bool {
    let is_blank = c.is_control() || (c.is_whitespace() && c != ' ');
    is_blank
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                // For private use: every font draws them in its own way, or not at all.
                | '\u{e000}'..='\u{f8ff}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{ffff}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{10ffff}'
        )
}

/// `None` is always accepted: no limit, or no wait.
fn check_time(seconds: Option<u64>) -> Result<(), Flaw> {
    if seconds.is_none_or(|seconds| (1..=MAX_TIME).contains(&seconds)) {
        Ok(())
    } else {
        Err(Flaw::WrongNumber)
    }
}

/// Accounts that need no password. "Me" is always the user of the app, also for the program with administrator rights, which
/// may have been started by somebody else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunAs {
    /// While signed in, with the rights that any program has.
    Me,
    /// While signed in, with administrator rights if the user has them.
    MeWithFullRights,
    System,
    LocalService,
    NetworkService,
}

impl RunAs {
    pub const ALL: [Self; 5] =
        [Self::Me, Self::MeWithFullRights, Self::System, Self::LocalService, Self::NetworkService];

    /// Only the program with administrator rights can make such a task, after a yes of the user in its own window.
    pub fn has_full_rights(self) -> bool {
        self != Self::Me
    }

    /// Nobody has to be signed in.
    pub fn is_service_account(self) -> bool {
        matches!(self, Self::System | Self::LocalService | Self::NetworkService)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// Without quotes around it.
    pub command: String,
    pub arguments: String,
    /// Where it starts. Empty: Windows chooses.
    pub folder: String,
}

impl Program {
    fn check(&self, full_rights: bool) -> Result<(), Flaw> {
        let Self { command, arguments, folder } = self;
        if command.trim().is_empty() {
            return Err(Flaw::NoProgram);
        }
        let (path, text) = if full_rights { (MAX_SHOWN_PATH, MAX_SHOWN_TEXT) } else { (MAX_TEXT, MAX_TEXT) };
        for (text, max) in [(command, path), (folder, path), (arguments, text)] {
            check_text(text, max, full_rights)?;
        }
        if command.contains('"') || folder.contains('"') {
            return Err(Flaw::IncompletePath);
        }
        if !full_rights {
            return Ok(());
        }
        // Whoever starts a task can choose what Windows writes in place of `$(Arg0)`.
        let is_variable = |text: &String| text.contains('%') || text.to_ascii_lowercase().contains("$(arg");
        if [command, arguments, folder].into_iter().any(is_variable) {
            Err(Flaw::Variable)
        } else if !is_complete(command)
            || command.ends_with('\\')
            || !(folder.is_empty() || is_complete(folder))
        {
            Err(Flaw::IncompletePath)
        } else {
            Ok(())
        }
    }
}

/// On a drive letter, and written in the plainest way: `C:\Tools\..\x.exe` is not where it seems to be.
fn is_complete(path: &str) -> bool {
    let Some((drive, rest)) = path.split_once(r":\") else { return false };
    let rest = rest.strip_suffix('\\').unwrap_or(rest);
    let is_plain = |name: &str| {
        !name.is_empty()
            && !name.ends_with(['.', ' '])
            && !name.chars().any(|c| c.is_control() || r#"/:*?"<>|"#.contains(c))
    };
    drive.len() == 1
        && drive.chars().all(|c| c.is_ascii_alphabetic())
        && (rest.is_empty() || rest.split('\\').all(is_plain))
}

/// One of the moments when a task starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub schedule: Schedule,
    pub enabled: bool,
    /// The time of a schedule; for the others, the moment from which they count. Only `SignIn`, `Startup` and
    /// `Event` can do without.
    pub from: Option<Moment>,
    pub until: Option<Moment>,
    pub repeat: Option<Repeat>,
    /// Seconds to wait. Only for `SignIn`, `Startup` and `Event`.
    pub delay: Option<u64>,
    /// At most this many seconds later, at random. Only for the schedules. Kept, not offered.
    pub random_delay: Option<u64>,
    /// The run started by this one is stopped after so many seconds. Kept, not offered.
    pub time_limit: Option<u64>,
}

impl Start {
    fn as_kept(&self) -> Self {
        let moment = |moment: Option<Moment>| moment.map(Moment::in_utc);
        let schedule = match &self.schedule {
            Schedule::Event(event) => Schedule::Event(event.as_kept()),
            schedule => schedule.clone(),
        };
        Self { schedule, from: moment(self.from), until: moment(self.until), ..self.clone() }
    }

    fn check(&self, run_as: RunAs) -> Result<(), Flaw> {
        match self.schedule {
            Schedule::Startup | Schedule::SignIn { anyone: true } if !run_as.has_full_rights() => {
                return Err(Flaw::StartNeedsFullRights);
            }
            Schedule::Startup if !run_as.is_service_account() => return Err(Flaw::StartNotPossible),
            _ => {}
        }
        self.schedule.check()?;
        if let Schedule::Event(event) = &self.schedule {
            event.check(run_as.has_full_rights())?;
        }
        if self.schedule.has_time() && self.from.is_none() {
            return Err(Flaw::WrongDate);
        }
        if ![self.from, self.until].iter().flatten().all(Moment::exists) {
            return Err(Flaw::WrongDate);
        }
        if let (Some(from), Some(until)) = (self.from, self.until)
            && !until.can_follow(from)
        {
            return Err(Flaw::EndsBeforeStart);
        }
        if let Some(repeat) = self.repeat {
            repeat.check()?;
        }
        let unusable = if self.schedule.has_time() { self.delay } else { self.random_delay };
        if unusable.is_some() {
            return Err(Flaw::WrongNumber);
        }
        [self.delay, self.random_delay, self.time_limit].into_iter().try_for_each(check_time)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Schedule {
    Once,
    Daily {
        every: u16,
    },
    Weekly {
        every: u16,
        /// 0 is Sunday. In order, each once, never empty.
        weekdays: Vec<u8>,
    },
    Monthly {
        /// From 1 to 31, in order, each once. Can be empty only with `last`.
        days: Vec<u8>,
        /// The last day of the month too.
        last: bool,
        /// 1 is January. In order, each once, never empty.
        months: Vec<u8>,
    },
    SignIn {
        /// Of anybody, not only of the user of the app.
        anyone: bool,
    },
    Startup,
    /// When Windows, or a program, writes in a log.
    Event(EventStart),
}

impl Schedule {
    /// It happens at a time and not because of an event.
    pub fn has_time(&self) -> bool {
        !matches!(self, Self::SignIn { .. } | Self::Startup | Self::Event(_))
    }

    fn check(&self) -> Result<(), Flaw> {
        let is_list = |numbers: &[u8], from: u8, to: u8| {
            numbers.is_sorted_by(|a, b| a < b) && numbers.iter().all(|number| (from..=to).contains(number))
        };
        let is_right = match self {
            Self::Once | Self::SignIn { .. } | Self::Startup | Self::Event(_) => true,
            Self::Daily { every } => (1..=365).contains(every),
            Self::Weekly { weekdays, .. } if weekdays.is_empty() => return Err(Flaw::NoDays),
            Self::Weekly { every, weekdays } => (1..=52).contains(every) && is_list(weekdays, 0, 6),
            Self::Monthly { days, last: false, .. } if days.is_empty() => return Err(Flaw::NoDays),
            Self::Monthly { months, .. } if months.is_empty() => return Err(Flaw::NoMonths),
            Self::Monthly { days, last, months } => {
                if !is_list(days, 1, 31) || !is_list(months, 1, 12) {
                    return Err(Flaw::WrongNumber);
                }
                // 30 February: it would never start.
                let longest = months.iter().map(|month| days_in(LEAP_YEAR, u32::from(*month))).max();
                if !last && days.first().map(|day| u32::from(*day)) > longest {
                    return Err(Flaw::WrongDate);
                }
                true
            }
        };
        if is_right { Ok(()) } else { Err(Flaw::WrongNumber) }
    }
}

const LEAP_YEAR: i32 = 2024;

fn days_in(year: i32, month: u32) -> u32 {
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => 31,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    /// Seconds between two runs.
    pub every: u64,
    /// For how many seconds. `None`: without an end.
    pub lasting: Option<u64>,
    /// A run still going at the end is stopped. Kept, not offered.
    pub stop_at_end: bool,
}

impl Repeat {
    fn check(self) -> Result<(), Flaw> {
        let is_every_right = (MINUTE..=31 * DAY).contains(&self.every);
        let is_total_right = self.lasting.is_none_or(|lasting| lasting > self.every && lasting <= MAX_TIME);
        if is_every_right && is_total_right { Ok(()) } else { Err(Flaw::WrongRepeat) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskOptions {
    /// As soon as possible, if the PC was off at the right time.
    pub run_if_missed: bool,
    pub start_on_battery: bool,
    /// It goes on when the PC is unplugged.
    pub keep_on_battery: bool,
    /// Seconds. `None`: it can last forever.
    pub time_limit: Option<u64>,
    pub if_running: IfRunning,
}

/// The time limit of Windows when a task does not say one: 3 days.
pub const USUAL_TIME_LIMIT: u64 = 259_200;

impl Default for TaskOptions {
    /// Those proposed for a new task. Unlike those of Windows, a PC on battery or switched off at the right time does not make
    /// the task silently not run.
    fn default() -> Self {
        Self {
            run_if_missed: true,
            start_on_battery: true,
            keep_on_battery: true,
            time_limit: Some(USUAL_TIME_LIMIT),
            if_running: IfRunning::Ignore,
        }
    }
}

/// When it has to start and the previous run is not over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IfRunning {
    /// `IgnoreNew`: what Windows does if nothing is said.
    Ignore,
    Parallel,
    Queue,
    StopExisting,
}

/// A date and time as written in a definition. In the messages and in the history it is the same text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub time: LocalTime,
    pub second: u32,
    /// Minutes ahead of UTC. `None`: the time of the PC, wherever it is.
    pub zone: Option<i32>,
}

impl Moment {
    /// `None` also if something would be lost, such as fractions of a second.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (time, zone) = LocalTime::parse(text)?;
        let clock = text.split_once('T')?.1;
        let clock = &clock[..clock.find(['Z', '+', '-']).unwrap_or(clock.len())];
        let second = match clock.split(':').nth(2) {
            None => 0,
            Some(second) => second.parse().ok().filter(|second| *second < 60)?,
        };
        Some(Self { time, second, zone })
    }

    fn exists(&self) -> bool {
        let LocalTime { year, month, day, hour, minute } = self.time;
        // The dates of Windows begin in 1601.
        (1601..=9999).contains(&year)
            && (1..=12).contains(&month)
            && (1..=days_in(year, month)).contains(&day)
            && hour < 24
            && minute < 60
            && self.second < 60
            && self.zone.is_none_or(|zone| (-14 * 60..=14 * 60).contains(&zone))
    }

    /// The same instant. Windows writes a time that has a zone again with the zone of the PC.
    fn in_utc(self) -> Self {
        match self.zone {
            Some(zone) if self.exists() => {
                Self { time: self.time.plus_minutes(-zone), zone: Some(0), ..self }
            }
            _ => self,
        }
    }

    /// Whether it is after `other`. A time with a zone and one without cannot be compared here: they are accepted.
    fn can_follow(self, other: Self) -> bool {
        let shifts = match (self.zone, other.zone) {
            (None, None) => (0, 0),
            (Some(mine), Some(theirs)) => (-mine, -theirs),
            _ => return true,
        };
        (self.time.plus_minutes(shifts.0), self.second) > (other.time.plus_minutes(shifts.1), other.second)
    }
}

impl From<LocalTime> for Moment {
    fn from(time: LocalTime) -> Self {
        Self { time, second: 0, zone: None }
    }
}

/// As Windows writes it: `2026-12-24T14:05:00`.
impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LocalTime { year, month, day, hour, minute } = self.time;
        write!(f, "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{:02}", self.second)?;
        match self.zone {
            None => Ok(()),
            Some(0) => write!(f, "Z"),
            Some(zone) => {
                let sign = if zone < 0 { '-' } else { '+' };
                write!(f, "{sign}{:02}:{:02}", zone.abs() / 60, zone.abs() % 60)
            }
        }
    }
}

impl Serialize for Moment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Moment {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| D::Error::custom("not a date"))
    }
}

/// Why an existing task cannot be edited from here: something would be lost, or a password would be needed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Uneditable {
    /// Windows keeps a password for it, or runs it also when the user is not signed in.
    Password,
    /// It runs as another user or as a group.
    OtherAccount,
    SeveralActions,
    /// It does something different from running a program.
    OtherAction,
    /// One of its starts is of a kind that this app does not offer.
    OtherStart,
    /// This part of the definition, as Windows calls it, is not known to the app.
    UnknownPart(String),
}

impl fmt::Display for Uneditable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password => write!(
                f,
                "It runs also while its user is not signed in, or with a saved password: this app cannot write that again."
            ),
            Self::OtherAccount => write!(f, "It runs as another user or as a group."),
            Self::SeveralActions => write!(f, "It does several things, or none: this app writes only one."),
            Self::OtherAction => write!(f, "What it does is not to run a program."),
            Self::OtherStart => write!(f, "One of its starts is of a kind that this app cannot write."),
            Self::UnknownPart(part) => {
                write!(f, "Its definition has a part that this app does not know: {part}.")
            }
        }
    }
}

/// What is wrong with a draft. The text is a complete sentence, for the form and for a refusal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Flaw {
    /// Empty, too long, or with characters that Windows does not accept in a name.
    Name,
    NoProgram,
    /// With full rights the program needs its complete path, on a drive of this PC.
    IncompletePath,
    /// Texts such as `%windir%`, which any program can change, are not accepted with full rights.
    Variable,
    TooLong,
    /// Characters that cannot be seen, or that change the order of the others.
    HiddenCharacter,
    /// Local Service and the others are never signed in, "me" is not signed in at startup, and so on.
    StartNotPossible,
    /// Only with full rights: the startup of the PC and the sign-in of anybody.
    StartNeedsFullRights,
    NoDays,
    NoMonths,
    WrongDate,
    EndsBeforeStart,
    /// Out of what Windows accepts: from 1 minute to 31 days, and shorter than its total.
    WrongRepeat,
    WrongNumber,
    TooManyStarts,
    /// Of the events.
    NoLog,
    /// The name of a log, of a source or of what the events are about, that a question cannot hold.
    EventName,
    /// Not a question that Windows understands.
    WrongQuestion,
    /// Values of the event for the program: they are kept, never written.
    EventValues,
}

impl fmt::Display for Flaw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Name => {
                "Write a name, not too long, without a dot at the end and without these characters: \\ / : * ? \" < > |"
            }
            Self::NoProgram => "Choose the program to run.",
            Self::IncompletePath => {
                r"Write the complete path, starting with the drive and without quotes, such as C:\Tools\backup.exe."
            }
            Self::Variable => {
                "With this account, texts such as %windir% or $(Arg0) are not accepted: other programs can change what they mean. Write the real path."
            }
            Self::TooLong => {
                "One of the texts is too long. With administrator rights they have to be short enough to be read before confirming."
            }
            Self::HiddenCharacter => {
                "One of the texts has characters that cannot be seen, or that change the order of the others."
            }
            Self::StartNotPossible => "At the startup of the PC you are not signed in yet: choose another start or account.",
            Self::StartNeedsFullRights => {
                "The startup of the PC and the sign-in of anybody are only for a task with administrator rights."
            }
            Self::NoDays => "Choose at least one day.",
            Self::NoMonths => "Choose at least one month.",
            Self::WrongDate => "Write a date and a time that exist.",
            Self::EndsBeforeStart => "The end has to come after the start.",
            Self::WrongRepeat => {
                "It can be repeated every 1 minute at least and every 31 days at most, for a longer time than that."
            }
            Self::WrongNumber => "One of the numbers is out of what Windows accepts.",
            Self::TooManyStarts => "It has too many starts.",
            Self::NoLog => "Choose the log of the event.",
            Self::EventName => {
                "Windows cannot look for one of these names. That of a log cannot have these characters: < > & | \\ : ? * or quotes. A source cannot have both kinds of quotes, or a single one together with & or <."
            }
            Self::WrongQuestion => {
                "This is not a question about the events that Windows understands. It has to be in XML, on logs of this PC, and to begin with <QueryList>."
            }
            Self::EventValues => {
                "This app does not write starts that give values of the event to the program: it only keeps those of a task that already has them."
            }
        })
    }
}

#[cfg(test)]
#[path = "task_draft_tests.rs"]
mod tests;
