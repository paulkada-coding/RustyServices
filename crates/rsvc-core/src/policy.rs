//! Which services and tasks must not be touched, and which need a warning. The rules are applied twice: by the app, to explain
//! them, and by the program that makes the changes, to enforce them. They are part of the code on purpose: a file could
//! be changed by any program.

use crate::model::{ServiceName, TaskPath};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Windows does not work without it: it cannot be stopped, and how it starts cannot be changed.
    Essential,
    /// It can be changed, after saying what may stop working.
    Sensitive(&'static str),
    Other,
}

/// In lower case. Without these there may be no way to sign in, or to undo the change.
const ESSENTIAL: [&str; 16] = [
    "brokerinfrastructure",
    "coremessagingregistrar",
    "dcomlaunch",
    "gpsvc",
    "lsm",
    "plugplay",
    "power",
    "profsvc",
    "rpceptmapper",
    "rpcss",
    "samss",
    "schedule",
    "staterepository",
    "systemeventsbroker",
    "trustedinstaller",
    "usermanager",
];

/// In lower case, with what depends on them. Each text completes "Without it, ...".
const SENSITIVE: [(&[&str], &str); 13] = [
    (&["bfe", "mpssvc"], "the firewall does not protect the PC, and network connections can stop working"),
    (
        &["securityhealthservice", "wdnissvc", "windefend", "wscsvc"],
        "the PC can lose its protection against malicious programs, or not say that it is lost",
    ),
    (
        &["bits", "dosvc", "usosvc", "waasmedicsvc", "wuauserv"],
        "Windows can stop receiving updates, including security ones",
    ),
    (&["eventlog"], "Windows does not record errors any more, and other services can stop working"),
    (
        &[
            "dhcp",
            "dnscache",
            "iphlpsvc",
            "netman",
            "netprofm",
            "nlasvc",
            "nsi",
            "winhttpautoproxysvc",
            "wlansvc",
            "wwansvc",
        ],
        "the PC can lose its network connection",
    ),
    (&["lanmanserver", "lanmanworkstation"], "shared folders and printers cannot be reached"),
    (&["audioendpointbuilder", "audiosrv"], "there is no sound"),
    (
        &["cryptsvc"],
        "Windows cannot check the signatures of programs, and updates and installations can fail",
    ),
    (
        &["keyiso", "ngcctnrsvc", "ngcsvc", "vaultsvc"],
        "signing in with a PIN, a fingerprint or the face can stop working, and so can saved passwords",
    ),
    (&["bdesvc"], "encrypted drives cannot be unlocked"),
    (&["bthserv"], "Bluetooth mice, keyboards and headphones do not work"),
    (&["hidserv", "textinputmanagementservice"], "typing can stop working in parts of Windows"),
    (&["eventsystem", "winmgmt"], "many programs and parts of Windows can stop working"),
];

pub fn service(name: &ServiceName) -> Class {
    let name = name.0.to_lowercase();
    if ESSENTIAL.contains(&name.as_str()) {
        return Class::Essential;
    }
    let found = SENSITIVE.iter().find(|(names, _)| names.contains(&name.as_str()));
    found.map_or(Class::Other, |(_, consequence)| Class::Sensitive(consequence))
}

/// Whose a task is, according to its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskClass {
    /// Part of Windows: it cannot be created, edited or deleted from here.
    Windows,
    /// Of another program of Microsoft: it can be changed, after a warning.
    Microsoft,
    Other,
}

/// Paths that Windows would never write, with empty names or names such as `..`, count as those of Windows: it is not certain
/// where they lead.
pub fn task(path: &TaskPath) -> TaskClass {
    let lower = path.0.to_lowercase();
    let mut names = lower.strip_prefix('\\').unwrap_or(&lower).split('\\');
    let is_strange = |name: &str| name.is_empty() || name.contains('/') || name.ends_with(['.', ' ']);
    if names.clone().any(is_strange) {
        return TaskClass::Windows;
    }
    match (names.next(), names.next(), names.next()) {
        (Some("microsoft"), Some("windows"), Some(_)) => TaskClass::Windows,
        (Some("microsoft"), Some(_), _) => TaskClass::Microsoft,
        _ => TaskClass::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn upper_and_lower_case_do_not_matter() {
        let class = |name: &str| service(&ServiceName(name.into()));
        assert_eq!(class("RpcSs"), Class::Essential);
        assert_eq!(class("RPCSS"), Class::Essential);
        assert!(matches!(class("Dhcp"), Class::Sensitive(_)));
        assert_eq!(class("ExampleUpdater"), Class::Other);
    }

    #[test]
    fn the_folder_says_whose_a_task_is() {
        let class = |path: &str| task(&TaskPath(path.into()));
        for windows in [
            r"\Microsoft\Windows\Defrag\ScheduledDefrag",
            r"\MICROSOFT\windows\X",
            r"\Microsoft\Windows\A\B",
            // Not written as Windows does: in doubt, nothing is touched.
            r"\Microsoft\.\Windows\X",
            r"\Other\..\Microsoft\Windows\X",
            r"\Microsoft\\Windows\X",
            r"\Microsoft \Windows\X",
            r"\Microsoft/Windows/X",
            r"\",
            "",
        ] {
            assert_eq!(class(windows), TaskClass::Windows, "{windows}");
        }
        for microsoft in
            [r"\Microsoft\Office\Update", r"\microsoft\X", r"\Microsoft\Windows", r"\Microsoft\WindowsApps\X"]
        {
            assert_eq!(class(microsoft), TaskClass::Microsoft, "{microsoft}");
        }
        for other in [r"\Report", r"\Microsoft", r"\Contoso\Microsoft\Windows\X", r"\MicrosoftEdgeUpdate"] {
            assert_eq!(class(other), TaskClass::Other, "{other}");
        }
    }

    #[test]
    fn the_lists_are_written_correctly() {
        let names: Vec<&str> =
            ESSENTIAL.iter().chain(SENSITIVE.iter().flat_map(|(names, _)| names.iter())).copied().collect();
        assert!(names.iter().all(|name| *name == name.to_lowercase()), "or they would never be found");
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len(), "each one only once");
    }
}
