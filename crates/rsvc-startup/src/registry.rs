//! The entries written in the registry, and which entries are off.

use crate::failure;
use rsvc_core::{
    model::Loadable,
    source::{Problem, SourceError},
    startup::{StartupEntry, StartupId, StartupList, StartupPlace, StartupState, UnreadablePlace, approval},
    startup_change::switches,
};
use rsvc_platform::{clock::utc_offset, error::source_error};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use windows_registry::{Key, Type, Value};

const CURRENT_VERSION: &str = r"Software\Microsoft\Windows\CurrentVersion";
const CURRENT_VERSION_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion";

struct RunKey {
    place: StartupPlace,
    version: &'static str,
    name: &'static str,
    /// The policy that makes Windows ignore this key.
    ignored_by: Option<&'static str>,
}

/// The one of the user before the one of the PC: see [`Approvals::state`].
const KEYS: [RunKey; 8] = {
    use StartupPlace::*;
    const fn key(
        place: StartupPlace,
        version: &'static str,
        name: &'static str,
        ignored_by: Option<&'static str>,
    ) -> RunKey {
        RunKey { place, version, name, ignored_by }
    }
    [
        key(UserRun, CURRENT_VERSION, "Run", Some("DisableCurrentUserRun")),
        key(PcRun, CURRENT_VERSION, "Run", Some("DisableLocalMachineRun")),
        key(PcRun32, CURRENT_VERSION_32, "Run", Some("DisableLocalMachineRun")),
        key(UserOnce, CURRENT_VERSION, "RunOnce", Some("DisableCurrentUserRunOnce")),
        key(PcOnce, CURRENT_VERSION, "RunOnce", Some("DisableLocalMachineRunOnce")),
        key(PcOnce32, CURRENT_VERSION_32, "RunOnce", Some("DisableLocalMachineRunOnce")),
        key(UserPolicy, CURRENT_VERSION, r"Policies\Explorer\Run", None),
        key(PcPolicy, CURRENT_VERSION, r"Policies\Explorer\Run", None),
    ]
};

/// The two halves of the registry. The tests give others.
pub struct Registry<'a> {
    /// `None` for the program with administrator rights: its user can be another one.
    pub user: Option<&'a Key>,
    pub pc: &'a Key,
}

impl Registry<'_> {
    pub fn read(&self, list: &mut StartupList) {
        // Those of the user, which come first.
        let mut namesakes = HashSet::new();
        for key in &KEYS {
            let place = key.place;
            let Some(half) = self.half(place) else { continue };
            let path = format!(r"{}\{}", key.version, key.name);
            let values = match values(half, &path) {
                Ok(values) => values,
                Err(error) => {
                    list.unreadable.push(UnreadablePlace { place, name: path.into(), error });
                    continue;
                }
            };
            if values.is_empty() {
                continue;
            }
            let approvals = self.approvals(place);
            let ignored = key.ignored_by.map_or(Ok(false), |policy| self.policy(policy));
            for (name, value) in values {
                let runs = text(&value);
                // Often the value without a name is there, and is empty.
                if runs.ready().is_some_and(|runs| runs.trim().is_empty()) {
                    continue;
                }
                let state = match (&ignored, &approvals) {
                    (Err(error), _) => Loadable::from(Err(error.clone())),
                    (Ok(true), _) => Loadable::Ready(StartupState::OffByPolicy),
                    // Only in the list of `Run` can the two halves speak of entries with the same name.
                    (Ok(false), Some(approvals)) => approvals.state(
                        &name,
                        place == StartupPlace::PcRun && namesakes.contains(&name.to_lowercase()),
                    ),
                    (Ok(false), None) if place.is_once() => Loadable::Ready(StartupState::On),
                    (Ok(false), None) => Loadable::Ready(StartupState::OnByPolicy),
                };
                if place == StartupPlace::UserRun {
                    namesakes.insert(name.to_lowercase());
                }
                let title: Arc<str> = if name.is_empty() { "(Default)".into() } else { name.as_str().into() };
                list.entries.push(StartupEntry {
                    id: StartupId { place, name: name.into() },
                    title,
                    runs,
                    state,
                    provenance: Loadable::Pending,
                });
            }
        }
    }

    /// `None` if Windows has no switch for this place.
    pub fn approvals(&self, place: StartupPlace) -> Option<Approvals> {
        let path = approved(place)?;
        let read = |half: &Key| -> ByName {
            let values = values(half, &path)?;
            // Windows does not distinguish capital letters in these names.
            Ok(values.into_iter().map(|(name, value)| (name.to_lowercase(), value.to_vec())).collect())
        };
        let of_user = self.user.filter(|_| place.is_for_everyone()).map(read);
        Some(Approvals { own: read(self.half(place)?), of_user })
    }

    fn half(&self, place: StartupPlace) -> Option<&Key> {
        if place.is_for_everyone() { Some(self.pc) } else { self.user }
    }

    /// `now`: the time of a file, in UTC.
    pub fn set(&self, id: &StartupId, on: bool, now: u64) -> Result<(), SourceError> {
        let (Some(half), Some(path)) = (self.half(id.place), approved(id.place)) else {
            return Err(failure("Windows has no switch for this startup app."));
        };
        // The list is not there until something is turned off for the first time.
        let list = half.create(path).map_err(source_error)?;
        list.set_bytes(&id.name, Type::Bytes, &approval(on, now)).map_err(source_error)
    }

    /// An administrator can write it for the PC, which counts first, or for the user.
    fn policy(&self, name: &str) -> Result<bool, SourceError> {
        for half in [Some(self.pc), self.user].into_iter().flatten() {
            let value = half
                .open(format!(r"{CURRENT_VERSION}\Policies\Explorer"))
                .and_then(|key| key.get_u32(name))
                .map_err(source_error);
            match value {
                Ok(value) => return Ok(value != 0),
                Err(SourceError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(false)
    }
}

fn approved(place: StartupPlace) -> Option<String> {
    Some(format!(r"{CURRENT_VERSION}\Explorer\StartupApproved\{}", switches(place)?))
}

type ByName = Result<HashMap<String, Vec<u8>>, SourceError>;

/// What Windows remembers of the entries that were turned off, and on again, in one place.
pub struct Approvals {
    own: ByName,
    /// Only for the places of the PC. Without administrator rights, Task Manager could write here that one of their entries
    /// is off: whether it does, and what Windows then makes of it, is still to be proved.
    of_user: Option<ByName>,
}

impl Approvals {
    /// `has_namesake`: the user has an entry with this name too, so what is written in their half is about that one.
    /// If the two halves disagree, the state is not known.
    pub fn state(&self, name: &str, has_namesake: bool) -> Loadable<StartupState> {
        let name = name.to_lowercase();
        let find = |values: &ByName| match values {
            Ok(values) => Ok(values.get(&name).map(|value| StartupState::from_approval(Some(value)))),
            Err(error) => Err(error.clone()),
        };
        let of_user = self.of_user.as_ref().filter(|_| !has_namesake).map_or(Ok(None), find);
        let state = find(&self.own).and_then(|own| {
            let own = own.unwrap_or(StartupState::On);
            Ok(match of_user? {
                Some(of_user) if of_user.is_on() != own.is_on() => StartupState::Unknown,
                _ => in_local_time(own),
            })
        });
        state.into()
    }
}

pub fn in_local_time(state: StartupState) -> StartupState {
    match state {
        StartupState::Off { since: Some(utc) } => {
            StartupState::Off { since: utc_offset(utc).map(|offset| utc.plus_minutes(offset)) }
        }
        state => state,
    }
}

/// None, if the key is not there.
fn values(half: &Key, path: &str) -> Result<Vec<(String, Value)>, SourceError> {
    let key = match half.open(path).map_err(source_error) {
        Ok(key) => key,
        Err(SourceError::NotFound) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let values = key.values().map_err(source_error)?.collect();
    Ok(values)
}

fn text(value: &Value) -> Loadable<Arc<str>> {
    if !matches!(value.ty(), Type::String | Type::ExpandString) {
        let message = "The value is not a text.".into();
        return Loadable::Failed(Problem { code: 0, message });
    }
    let text = value.as_wide().split(|&unit| unit == 0).next().unwrap_or_default();
    Loadable::Ready(String::from_utf16_lossy(text).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_registry::CURRENT_USER;

    const NOW: u64 = 134_426_898_590_000_000;

    /// An invented registry inside a key of our own, not the ones that Windows uses. Removed also if the test fails.
    struct Scratch {
        path: String,
        user: Key,
        pc: Key,
    }

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = format!(r"Software\rsvc-test-{name}-{}", std::process::id());
            let half = |half: &str| CURRENT_USER.create(format!(r"{path}\{half}")).unwrap();
            let (user, pc) = (half("user"), half("pc"));
            Self { path, user, pc }
        }

        fn read(&self) -> StartupList {
            let mut list = StartupList::default();
            self.registry().read(&mut list);
            list
        }

        fn registry(&self) -> Registry<'_> {
            Registry { user: Some(&self.user), pc: &self.pc }
        }

        /// The only one with this place.
        fn state(&self, place: StartupPlace) -> Loadable<StartupState> {
            let list = self.read();
            let mut found = list.entries.iter().filter(|entry| entry.id.place == place);
            let state = found.next().unwrap().state.clone();
            assert!(found.next().is_none());
            state
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.path);
        }
    }

    fn add(half: &Key, version: &str, key: &str, name: &str) {
        half.create(format!(r"{version}\{key}")).unwrap().set_string(name, r"C:\a.exe").unwrap();
    }

    fn approve(half: &Key, list: &str, name: &str, on: bool) {
        let key = half.create(format!(r"{CURRENT_VERSION}\Explorer\StartupApproved\{list}")).unwrap();
        key.set_bytes(name, Type::Bytes, &approval(on, NOW)).unwrap();
    }

    fn is_on(state: &Loadable<StartupState>) -> Option<bool> {
        state.ready().unwrap().is_on()
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn every_key_is_a_place() {
        let scratch = Scratch::new("places");
        assert_eq!(scratch.read(), StartupList::default());
        for key in &KEYS {
            let half = if key.place.is_for_everyone() { &scratch.pc } else { &scratch.user };
            add(half, key.version, key.name, "Example");
        }
        let list = scratch.read();
        assert!(list.unreadable.is_empty());
        let places: Vec<_> = list.entries.iter().map(|entry| entry.id.place).collect();
        assert_eq!(places, KEYS.map(|key| key.place));
        for entry in &list.entries {
            assert_eq!(is_on(&entry.state), Some(true));
            assert_eq!(entry.can_change(), entry.id.place.has_switch(), "{:?}", entry.id.place);
            assert_eq!(entry.runs, Loadable::Ready(r"C:\a.exe".into()));
        }
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn an_entry_that_is_off_says_since_when() {
        let scratch = Scratch::new("off");
        add(&scratch.user, CURRENT_VERSION, "Run", "Example");
        approve(&scratch.user, "Run", "EXAMPLE", false);
        let state = scratch.state(StartupPlace::UserRun);
        assert!(matches!(state, Loadable::Ready(StartupState::Off { since: Some(_) })), "{state:?}");
        approve(&scratch.user, "Run", "example", true);
        assert_eq!(scratch.state(StartupPlace::UserRun), Loadable::Ready(StartupState::On));
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn the_programs_of_32_bits_have_a_list_of_their_own() {
        let scratch = Scratch::new("32");
        add(&scratch.pc, CURRENT_VERSION, "Run", "Example");
        add(&scratch.pc, CURRENT_VERSION_32, "Run", "Example");
        approve(&scratch.pc, "Run32", "Example", false);
        assert_eq!(is_on(&scratch.state(StartupPlace::PcRun)), Some(true));
        assert_eq!(is_on(&scratch.state(StartupPlace::PcRun32)), Some(false));
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn what_is_turned_off_is_read_back() {
        let scratch = Scratch::new("set");
        let registry = scratch.registry();
        for key in &KEYS {
            let place = key.place;
            add(registry.half(place).unwrap(), key.version, key.name, "Example");
            let id = StartupId { place, name: "Example".into() };
            let result = registry.set(&id, false, NOW);
            assert_eq!(result.is_ok(), place.has_switch(), "{place:?}: {result:?}");
            if !place.has_switch() {
                continue;
            }
            let state = scratch.state(place);
            assert!(matches!(state, Loadable::Ready(StartupState::Off { since: Some(_) })), "{state:?}");
            registry.set(&id, true, NOW).unwrap();
            assert_eq!(scratch.state(place), Loadable::Ready(StartupState::On));
        }
        for place in [StartupPlace::UserFolder, StartupPlace::PcFolder] {
            registry.set(&StartupId { place, name: "a.lnk".into() }, false, NOW).unwrap();
            assert_eq!(is_on(&registry.approvals(place).unwrap().state("A.lnk", true)), Some(false));
        }
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn with_administrator_rights_the_user_is_nobody() {
        let scratch = Scratch::new("pc");
        add(&scratch.user, CURRENT_VERSION, "Run", "Mine");
        add(&scratch.pc, CURRENT_VERSION, "Run", "Example");
        approve(&scratch.user, "Run", "Example", false);
        let registry = Registry { user: None, pc: &scratch.pc };
        let mut list = StartupList::default();
        registry.read(&mut list);
        let [entry] = &list.entries[..] else { panic!("{list:?}") };
        assert_eq!((entry.id.place, is_on(&entry.state)), (StartupPlace::PcRun, Some(true)));
        let mine = StartupId { place: StartupPlace::UserRun, name: "Mine".into() };
        assert!(registry.set(&mine, false, NOW).is_err());
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn two_answers_are_no_answer() {
        let scratch = Scratch::new("two");
        add(&scratch.pc, CURRENT_VERSION, "Run", "Example");
        approve(&scratch.user, "Run", "Example", false);
        assert_eq!(scratch.state(StartupPlace::PcRun), Loadable::Ready(StartupState::Unknown));
        approve(&scratch.pc, "Run", "Example", false);
        assert_eq!(is_on(&scratch.state(StartupPlace::PcRun)), Some(false), "they agree");
        // Now what the user has is about their own entry.
        approve(&scratch.pc, "Run", "Example", true);
        add(&scratch.user, CURRENT_VERSION, "Run", "example");
        assert_eq!(is_on(&scratch.state(StartupPlace::PcRun)), Some(true));
        assert_eq!(is_on(&scratch.state(StartupPlace::UserRun)), Some(false));
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn a_policy_turns_a_key_off() {
        let scratch = Scratch::new("policy");
        add(&scratch.user, CURRENT_VERSION, "Run", "Example");
        add(&scratch.pc, CURRENT_VERSION, "Run", "Example");
        let policies = |half: &Key| half.create(format!(r"{CURRENT_VERSION}\Policies\Explorer")).unwrap();
        policies(&scratch.user).set_u32("DisableCurrentUserRun", 1).unwrap();
        assert_eq!(scratch.state(StartupPlace::UserRun), Loadable::Ready(StartupState::OffByPolicy));
        assert_eq!(scratch.state(StartupPlace::PcRun), Loadable::Ready(StartupState::On));
        policies(&scratch.pc).set_u32("DisableCurrentUserRun", 0).unwrap();
        assert_eq!(scratch.state(StartupPlace::UserRun), Loadable::Ready(StartupState::On));
        // Not a number: Windows could understand something else.
        policies(&scratch.pc).set_string("DisableCurrentUserRun", "yes").unwrap();
        assert!(scratch.state(StartupPlace::UserRun).is_unreadable());
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn values_that_start_nothing() {
        let scratch = Scratch::new("values");
        let key = scratch.user.create(format!(r"{CURRENT_VERSION}\Run")).unwrap();
        key.set_string("", "").unwrap();
        assert!(scratch.read().entries.is_empty());
        key.set_u32("Number", 1).unwrap();
        key.set_expand_string("", r"%windir%\a.exe").unwrap();
        let list = scratch.read();
        let entry = |title: &str| list.entries.iter().find(|entry| &*entry.title == title).unwrap();
        assert!(entry("Number").runs.is_unreadable());
        assert_eq!(entry("(Default)").runs, Loadable::Ready(r"%windir%\a.exe".into()));
        assert_eq!(list.entries.len(), 2);
    }
}
