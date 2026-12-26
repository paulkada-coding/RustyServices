//! The programs that start when the user signs in: where they are written, and how Windows remembers which are off. The
//! reasons are in `docs/startup.md`.

use crate::{
    model::{Loadable, Provenance},
    source::SourceError,
    time::LocalTime,
};
use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc};

/// Where Windows looks for what to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupPlace {
    UserRun,
    UserFolder,
    /// Declared by a packaged app, such as those of the Store.
    Package,
    PcRun,
    /// Where the programs of 32 bits write, without knowing it.
    PcRun32,
    PcFolder,
    UserOnce,
    PcOnce,
    PcOnce32,
    UserPolicy,
    PcPolicy,
}

impl StartupPlace {
    pub const ALL: [Self; 11] = [
        Self::UserRun,
        Self::UserFolder,
        Self::Package,
        Self::PcRun,
        Self::PcRun32,
        Self::PcFolder,
        Self::UserOnce,
        Self::PcOnce,
        Self::PcOnce32,
        Self::UserPolicy,
        Self::PcPolicy,
    ];

    /// It starts for whoever signs in, and only an administrator can change it.
    pub fn is_for_everyone(self) -> bool {
        match self {
            Self::PcRun | Self::PcRun32 | Self::PcFolder | Self::PcOnce | Self::PcOnce32 | Self::PcPolicy => {
                true
            }
            Self::UserRun | Self::UserFolder | Self::Package | Self::UserOnce | Self::UserPolicy => false,
        }
    }

    /// Windows starts it at the next sign-in and then forgets it.
    pub fn is_once(self) -> bool {
        matches!(self, Self::UserOnce | Self::PcOnce | Self::PcOnce32)
    }

    /// For a heading, among those of the other places.
    pub fn label(self) -> &'static str {
        match self {
            Self::UserRun => "Registry, for you",
            Self::UserFolder => "Startup folder, for you",
            Self::Package => "Packaged apps",
            Self::PcRun => "Registry, for everyone",
            Self::PcRun32 => "Registry, for everyone (32 bit)",
            Self::PcFolder => "Startup folder, for everyone",
            Self::UserOnce => "Only once, for you",
            Self::PcOnce => "Only once, for everyone",
            Self::PcOnce32 => "Only once, for everyone (32 bit)",
            Self::UserPolicy => "Policy, for you",
            Self::PcPolicy => "Policy, for everyone",
        }
    }

    /// Where to look for it without this app.
    pub fn written_in(self) -> &'static str {
        match self {
            Self::UserRun => r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            Self::UserFolder => "Your Startup folder (shell:startup)",
            Self::Package => "The manifest of the app",
            Self::PcRun => r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
            Self::PcRun32 => r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            Self::PcFolder => "The Startup folder of everyone (shell:common startup)",
            Self::UserOnce => r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            Self::PcOnce => r"HKLM\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            Self::PcOnce32 => r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
            Self::UserPolicy => r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
            Self::PcPolicy => r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
        }
    }

    /// Windows has a place to write that an entry of this one is off. It has none for what starts once, or was decided by
    /// an administrator with a policy.
    pub fn has_switch(self) -> bool {
        !self.is_once() && !matches!(self, Self::UserPolicy | Self::PcPolicy)
    }
}

/// `name` is that of the value in the registry or of the file. For a packaged app it is the family of the package and
/// the name of what it starts, with a `\` in between: neither can contain one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct StartupId {
    pub place: StartupPlace,
    pub name: Arc<str>,
}

impl fmt::Display for StartupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupState {
    On,
    Off {
        /// In UTC as Windows wrote it, in local time in a [`StartupEntry`]. `None` when it did not write it.
        since: Option<LocalTime>,
    },
    /// An administrator decided for everybody: it cannot be changed from here.
    OnByPolicy,
    OffByPolicy,
    /// Windows wrote something that is not known. It is not guessed, and not changed.
    Unknown,
}

impl StartupState {
    /// `value`: what is in `StartupApproved` for an entry of the registry or of a folder. Its form is not documented: 4 bytes
    /// for a number, whose lowest bit means "off", then the time when it was turned off, or zeros. Without a value the entry
    /// is on.
    pub fn from_approval(value: Option<&[u8]>) -> Self {
        let Some(value) = value else { return Self::On };
        match value {
            &[number @ 0..=7, 0, 0, 0, a, b, c, d, e, f, g, h] => {
                if number & 1 == 0 {
                    return Self::On;
                }
                Self::Off { since: LocalTime::from_file_time(u64::from_le_bytes([a, b, c, d, e, f, g, h])) }
            }
            _ => Self::Unknown,
        }
    }

    /// `value`: the `State` of what a packaged app starts, with the numbers of `StartupTaskState`. `None`: it is not there, and
    /// it does not mean "on" here. `since`: when it was turned off, in seconds from 1970, if Windows wrote it.
    pub fn from_package(value: Option<u32>, since: Option<u64>) -> Self {
        match value {
            Some(0 | 1) => {
                let since = since.and_then(file_time).and_then(LocalTime::from_file_time);
                Self::Off { since }
            }
            Some(2) => Self::On,
            Some(3) => Self::OffByPolicy,
            Some(4) => Self::OnByPolicy,
            _ => Self::Unknown,
        }
    }

    /// `None` when it is not known.
    pub fn is_on(self) -> Option<bool> {
        match self {
            Self::On | Self::OnByPolicy => Some(true),
            Self::Off { .. } | Self::OffByPolicy => Some(false),
            Self::Unknown => None,
        }
    }

    /// Neither decided by a policy nor unknown.
    pub fn can_change(self) -> bool {
        matches!(self, Self::On | Self::Off { .. })
    }
}

/// The time of a file, in UTC, from the seconds since 1970.
pub fn file_time(seconds: u64) -> Option<u64> {
    seconds.checked_add(11_644_473_600)?.checked_mul(10_000_000)
}

/// What to write in `StartupApproved`, in the same form as Task Manager. `now`: the time of a file, in UTC.
pub fn approval(on: bool, now: u64) -> [u8; 12] {
    let (number, time) = if on { (2, 0) } else { (3, now) };
    let mut value = [0; 12];
    value[0] = number;
    value[4..].copy_from_slice(&u64::to_le_bytes(time));
    value
}

/// The `State` to write for a packaged app: "on", or "off by the user", as Task Manager does.
pub fn package_state(on: bool) -> u32 {
    if on { 2 } else { 1 }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupEntry {
    pub id: StartupId,
    /// The name to show. For a packaged app it is the one that the app declares, otherwise that of `id`.
    pub title: Arc<str>,
    /// The command, or the file with its arguments. A shortcut can be impossible to read.
    pub runs: Loadable<Arc<str>>,
    pub state: Loadable<StartupState>,
    pub provenance: Loadable<Provenance>,
}

impl StartupEntry {
    /// The program is not there any more. `None` if it is not known.
    pub fn is_missing(&self) -> Option<bool> {
        match &self.provenance {
            Loadable::Ready(_) => Some(false),
            Loadable::Failed(problem) if problem.code == FILE_NOT_FOUND => Some(true),
            _ => None,
        }
    }

    pub fn can_change(&self) -> bool {
        self.id.place.has_switch() && self.state.ready().is_some_and(|state| state.can_change())
    }
}

/// The number that Windows gives to this error.
pub const FILE_NOT_FOUND: u32 = 2;

/// A part of the list, with what is missing from it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupList {
    pub entries: Vec<StartupEntry>,
    pub unreadable: Vec<UnreadablePlace>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadablePlace {
    pub place: StartupPlace,
    /// Which key or folder. For a packaged app its family, or nothing if none of them could be read.
    pub name: Arc<str>,
    pub error: SourceError,
}

impl UnreadablePlace {
    /// Whether the entry could still be there, although it was not found.
    pub fn covers(&self, id: &StartupId) -> bool {
        self.place == id.place
            && (self.place != StartupPlace::Package
                || self.name.is_empty()
                || id.name.rsplit_once('\\').is_some_and(|(family, _)| *family == *self.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_could_not_be_read_covers_only_its_entries() {
        let id = |place, name: &str| StartupId { place, name: name.into() };
        let unreadable =
            |place, name: &str| UnreadablePlace { place, name: name.into(), error: SourceError::Denied };
        let key = unreadable(StartupPlace::PcRun, "Run");
        assert!(key.covers(&id(StartupPlace::PcRun, "A")) && !key.covers(&id(StartupPlace::UserRun, "A")));
        let app = id(StartupPlace::Package, r"Chat_1a\Start");
        assert!(unreadable(StartupPlace::Package, "Chat_1a").covers(&app));
        assert!(!unreadable(StartupPlace::Package, "Other_1a").covers(&app));
        assert!(unreadable(StartupPlace::Package, "").covers(&app), "none could be read");
    }

    const OFF: StartupState = StartupState::Off { since: None };

    #[test]
    fn the_lowest_bit_turns_an_entry_off() {
        for number in [0, 2, 4, 6] {
            let value = |number: u8| [number, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            assert_eq!(StartupState::from_approval(Some(&value(number))), StartupState::On);
            assert_eq!(StartupState::from_approval(Some(&value(number + 1))), OFF);
        }
        assert_eq!(StartupState::from_approval(None), StartupState::On);
    }

    #[test]
    fn what_is_not_recognized_is_not_guessed() {
        let long = [2; 13];
        for value in [&[][..], &[3], &[2, 0, 0, 0], &[3; 12], &[8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &long] {
            assert_eq!(StartupState::from_approval(Some(value)), StartupState::Unknown, "{value:?}");
        }
        assert_eq!(StartupState::from_package(None, None), StartupState::Unknown);
        assert_eq!(StartupState::from_package(Some(5), None), StartupState::Unknown);
        assert_eq!(StartupState::Unknown.is_on(), None);
        assert!(!StartupState::Unknown.can_change());
    }

    #[test]
    fn what_is_written_is_read_back() {
        let now = 134_426_898_590_000_000;
        assert_eq!(approval(true, now), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(StartupState::from_approval(Some(&approval(true, now))), StartupState::On);
        let since = LocalTime { year: 2026, month: 12, day: 25, hour: 16, minute: 30 };
        assert_eq!(
            StartupState::from_approval(Some(&approval(false, now))),
            StartupState::Off { since: Some(since) }
        );
        assert_eq!(StartupState::from_package(Some(package_state(true)), Some(1)), StartupState::On);
        assert_eq!(StartupState::from_package(Some(package_state(false)), None), OFF);
        // The two forms of the same time.
        let off = StartupState::from_package(Some(0), Some(1_798_216_259));
        assert_eq!(off, StartupState::Off { since: Some(since) });
        assert_eq!(StartupState::from_package(Some(1), Some(u64::MAX)), OFF);
    }

    #[test]
    fn only_what_windows_can_turn_off_can_be_changed() {
        let entry = |place, state| StartupEntry {
            id: StartupId { place, name: "Example".into() },
            title: "Example".into(),
            runs: Loadable::Pending,
            state,
            provenance: Loadable::Pending,
        };
        let changeable =
            StartupPlace::ALL.map(|place| entry(place, Loadable::Ready(StartupState::On)).can_change());
        assert_eq!(changeable, [true, true, true, true, true, true, false, false, false, false, false]);
        for state in [
            Loadable::Pending,
            Loadable::Denied,
            Loadable::Ready(StartupState::Unknown),
            Loadable::Ready(StartupState::OnByPolicy),
            Loadable::Ready(StartupState::OffByPolicy),
        ] {
            assert!(!entry(StartupPlace::UserRun, state).can_change());
        }
    }
}
