//! Pure mapping from an app entry (service or registry-backed startup app) to its location in the
//! Windows Registry, for "Show in Registry".

use crate::{
    registry::path::{KeyPath, Name, Root},
    row::EntryId,
    startup::StartupPlace,
};

/// Registry key (and optional value name) where an entry is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryTarget {
    pub key: KeyPath,
    pub value: Option<Name>,
}

/// Returns the registry key (and value, for startup apps) for `entry`, or `None` for scheduled tasks,
/// startup folders, and packaged apps.
pub fn of_entry(entry: &EntryId) -> Option<RegistryTarget> {
    match entry {
        EntryId::Service(name) => {
            if name.0.is_empty() {
                return None;
            }
            let key = key_path(Root::LocalMachine, &["SYSTEM", "CurrentControlSet", "Services", &name.0]);
            Some(RegistryTarget { key, value: None })
        }
        EntryId::Task(_) | EntryId::Log(_) => None,
        EntryId::Startup(id) => {
            let key = startup_key(id.place)?;
            Some(RegistryTarget { key, value: Some(Name::from(id.name.as_ref())) })
        }
    }
}

fn startup_key(place: StartupPlace) -> Option<KeyPath> {
    let (root, segments): (Root, &[&str]) = match place {
        StartupPlace::UserRun => {
            (Root::CurrentUser, &["Software", "Microsoft", "Windows", "CurrentVersion", "Run"])
        }
        StartupPlace::PcRun => {
            (Root::LocalMachine, &["Software", "Microsoft", "Windows", "CurrentVersion", "Run"])
        }
        StartupPlace::PcRun32 => (
            Root::LocalMachine,
            &["Software", "WOW6432Node", "Microsoft", "Windows", "CurrentVersion", "Run"],
        ),
        StartupPlace::UserOnce => {
            (Root::CurrentUser, &["Software", "Microsoft", "Windows", "CurrentVersion", "RunOnce"])
        }
        StartupPlace::PcOnce => {
            (Root::LocalMachine, &["Software", "Microsoft", "Windows", "CurrentVersion", "RunOnce"])
        }
        StartupPlace::PcOnce32 => (
            Root::LocalMachine,
            &["Software", "WOW6432Node", "Microsoft", "Windows", "CurrentVersion", "RunOnce"],
        ),
        StartupPlace::UserPolicy => (
            Root::CurrentUser,
            &["Software", "Microsoft", "Windows", "CurrentVersion", "Policies", "Explorer", "Run"],
        ),
        StartupPlace::PcPolicy => (
            Root::LocalMachine,
            &["Software", "Microsoft", "Windows", "CurrentVersion", "Policies", "Explorer", "Run"],
        ),
        StartupPlace::UserFolder | StartupPlace::PcFolder | StartupPlace::Package => return None,
    };
    Some(key_path(root, segments))
}

fn key_path(root: Root, segments: &[&str]) -> KeyPath {
    KeyPath { root, names: segments.iter().copied().map(Name::from).collect::<Vec<_>>().into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{ServiceName, TaskPath},
        startup::StartupId,
    };

    #[test]
    fn service_maps_to_services_key_without_value() {
        let entry = EntryId::Service(ServiceName("wuauserv".into()));
        let target = of_entry(&entry).unwrap();
        assert_eq!(target.key.text(), r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\wuauserv");
        assert_eq!(target.value, None);
    }

    #[test]
    fn task_has_no_registry_target() {
        let entry = EntryId::Task(TaskPath(r"\Microsoft\Windows\Defrag\ScheduledDefrag".into()));
        assert_eq!(of_entry(&entry), None);
    }

    #[test]
    fn registry_startup_places_map_with_value_and_non_registry_places_return_none() {
        let expected = [
            (StartupPlace::UserRun, Some(r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run")),
            (StartupPlace::UserFolder, None),
            (StartupPlace::Package, None),
            (StartupPlace::PcRun, Some(r"HKEY_LOCAL_MACHINE\Software\Microsoft\Windows\CurrentVersion\Run")),
            (
                StartupPlace::PcRun32,
                Some(r"HKEY_LOCAL_MACHINE\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"),
            ),
            (StartupPlace::PcFolder, None),
            (
                StartupPlace::UserOnce,
                Some(r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\RunOnce"),
            ),
            (
                StartupPlace::PcOnce,
                Some(r"HKEY_LOCAL_MACHINE\Software\Microsoft\Windows\CurrentVersion\RunOnce"),
            ),
            (
                StartupPlace::PcOnce32,
                Some(r"HKEY_LOCAL_MACHINE\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce"),
            ),
            (
                StartupPlace::UserPolicy,
                Some(r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run"),
            ),
            (
                StartupPlace::PcPolicy,
                Some(r"HKEY_LOCAL_MACHINE\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run"),
            ),
        ];

        for (place, expected_key) in expected {
            let entry = EntryId::Startup(StartupId { place, name: "MyApp".into() });
            match expected_key {
                Some(path) => {
                    let target = of_entry(&entry).unwrap_or_else(|| panic!("expected key for {place:?}"));
                    assert_eq!(target.key.text(), path, "{place:?}");
                    assert_eq!(target.value, Some(Name::from("MyApp")), "{place:?}");
                }
                None => assert_eq!(of_entry(&entry), None, "{place:?}"),
            }
        }
    }
}
