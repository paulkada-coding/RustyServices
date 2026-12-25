//! What can be chosen about a task: a closed list of fields, never the text that Windows keeps. The app, the preview, the
//! history and the program with administrator rights all use this same description.

use crate::time::LocalTime;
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

/// One of the moments when a task starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub schedule: Schedule,
    pub enabled: bool,
    /// The time of a schedule; for the others, the moment from which they count. Only `SignIn` and `Startup` can do without.
    pub from: Option<Moment>,
    pub until: Option<Moment>,
    pub repeat: Option<Repeat>,
    /// Seconds to wait. Only for `SignIn` and `Startup`.
    pub delay: Option<u64>,
    /// At most this many seconds later, at random. Only for the schedules. Kept, not offered.
    pub random_delay: Option<u64>,
    /// The run started by this one is stopped after so many seconds. Kept, not offered.
    pub time_limit: Option<u64>,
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
}

impl Schedule {
    /// It happens at a time and not because of an event.
    pub fn has_time(&self) -> bool {
        !matches!(self, Self::SignIn { .. } | Self::Startup)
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
}
