//! What the packaged apps start. The list comes from what they declare: the registry has only the states, also of entries
//! that are gone.

use crate::{command, failure, registry::in_local_time};
use roxmltree::{Document, Node};
use rsvc_core::{
    model::{Loadable, Provenance},
    source::SourceError,
    startup::{
        StartupEntry, StartupId, StartupList, StartupPlace, StartupState, UnreadablePlace, package_state,
    },
};
use rsvc_platform::{
    error::{file_error, source_error},
    package::{InstalledPackage, installed},
};
use std::{fs, path::Path, sync::Arc};
use windows_registry::Key;

const STATES: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const SINCE: &str = "LastDisabledTime";

/// `family`: only the packages with this one.
pub fn read(user: &Key, family: Option<&str>) -> StartupList {
    let mut list = StartupList::default();
    let place = StartupPlace::Package;
    let packages = match installed() {
        Ok(packages) => packages,
        Err(error) => {
            list.unreadable.push(UnreadablePlace { place, name: "".into(), error });
            return list;
        }
    };
    let is_wanted = |package: &InstalledPackage| {
        family.is_none_or(|family| package.family().is_ok_and(|found| found == family))
    };
    for package in packages.iter().filter(|package| is_wanted(package)) {
        match entries(package, user) {
            Ok(entries) => list.entries.extend(entries),
            Err(error) => {
                let name = package.family().or_else(|_| package.full_name());
                let name = name.unwrap_or_else(|_| "A packaged app".into()).into();
                list.unreadable.push(UnreadablePlace { place, name, error });
            }
        }
    }
    list
}

fn entries(package: &InstalledPackage, user: &Key) -> Result<Vec<StartupEntry>, SourceError> {
    let folder = package.folder()?;
    let manifest = fs::read(folder.join("AppxManifest.xml")).map_err(|error| file_error(&error))?;
    let declared = declared(&String::from_utf8_lossy(&manifest))?;
    // The rest is slow, and most of the packages start nothing.
    if declared.is_empty() {
        return Ok(Vec::new());
    }
    let family = package.family()?;
    let name = package.display_name();
    let origin = package.origin();
    let entries = declared.into_iter().map(|declared| {
        let id =
            StartupId { place: StartupPlace::Package, name: format!(r"{family}\{}", declared.id).into() };
        let title = declared.title.or_else(|| name.clone().ok().filter(|name| !name.is_empty()));
        let program = declared.program.map(|program| folder.join(program));
        let file: Arc<str> = program.as_deref().unwrap_or(&folder).to_string_lossy().into();
        let origin = origin.clone().map(|origin| Provenance { origin, file });
        StartupEntry {
            title: title.unwrap_or(declared.id).into(),
            runs: runs(program.as_deref(), &declared.parameters).into(),
            state: state(user, &id.name),
            provenance: origin.into(),
            id,
        }
    });
    Ok(entries.collect())
}

fn runs(program: Option<&Path>, parameters: &str) -> Result<Arc<str>, SourceError> {
    let program = program.ok_or_else(|| failure("The app does not say which program it starts."))?;
    Ok(command(&program.to_string_lossy(), parameters))
}

/// Not documented, unlike the meaning of its numbers.
fn state(user: &Key, name: &str) -> Loadable<StartupState> {
    let read = user.open(format!(r"{STATES}\{name}")).and_then(|key| {
        // Not always there, also when it is off.
        Ok((key.get_u32("State")?, key.get_u64(SINCE).ok()))
    });
    match read.map_err(source_error) {
        Ok((state, since)) => Loadable::Ready(in_local_time(StartupState::from_package(Some(state), since))),
        Err(SourceError::NotFound) => Loadable::Ready(StartupState::from_package(None, None)),
        Err(error) => Loadable::from(Err(error)),
    }
}

/// `now`: seconds from 1970. A state that Windows did not write is not known, so it is never made here.
pub fn set(user: &Key, name: &str, on: bool, now: u64) -> Result<(), SourceError> {
    let write = || {
        let key = user.options().read().write().open(format!(r"{STATES}\{name}"))?;
        if !on {
            key.set_u64(SINCE, now)?;
        }
        // The last: it is the one that counts.
        key.set_u32("State", package_state(on))
    };
    write().map_err(source_error)
}

#[derive(Debug, PartialEq, Eq)]
struct Declared {
    id: String,
    /// `None` when it is only a reference to the texts of the package.
    title: Option<String>,
    /// Inside the folder of the package.
    program: Option<String>,
    parameters: String,
}

fn declared(manifest: &str) -> Result<Vec<Declared>, SourceError> {
    // Almost none has one, and there are more than a hundred.
    if !manifest.contains("StartupTask") {
        return Ok(Vec::new());
    }
    let document = Document::parse(manifest.trim_start_matches('\u{feff}'))
        .map_err(|error| failure(&format!("The manifest cannot be understood: {error}")))?;
    let tasks = document.descendants().filter(|node| node.tag_name().name() == "StartupTask");
    let declared = tasks.filter_map(|task| {
        let above = |name: &str| task.ancestors().find(|node| node.tag_name().name() == name);
        let extension = above("Extension");
        // An extension without a program of its own starts that of the app.
        let program = extension
            .and_then(|node| attribute(node, "Executable"))
            .or_else(|| attribute(above("Application")?, "Executable"));
        let title = attribute(task, "DisplayName")
            .filter(|title| !title.is_empty() && !title.to_ascii_lowercase().starts_with("ms-resource:"));
        Some(Declared {
            id: attribute(task, "TaskId")?.into(),
            title: title.map(Into::into),
            program: program.map(Into::into),
            parameters: extension.and_then(|node| attribute(node, "Parameters")).unwrap_or_default().into(),
        })
    });
    Ok(declared.collect())
}

/// Whatever its namespace: `Parameters` was added later, with one of its own.
fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes().find(|attribute| attribute.name() == name).map(|attribute| attribute.value())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"<?xml version="1.0" encoding="utf-8"?>
        <Package xmlns="urn:a" xmlns:desktop="urn:b" xmlns:uap5="urn:c" xmlns:uap10="urn:d">
          <Applications>
            <Application Id="App" Executable="Main.exe">
              <Extensions>
                <desktop:Extension Category="windows.startupTask" Executable="app\Tray.exe" uap10:Parameters="--startup">
                  <desktop:StartupTask TaskId="Tray" Enabled="true" DisplayName="Example tray" />
                </desktop:Extension>
                <uap5:Extension Category="windows.startupTask">
                  <uap5:StartupTask TaskId="Main" Enabled="false" DisplayName="ms-resource:AppName" />
                </uap5:Extension>
                <uap5:Extension Category="windows.other" Executable="Other.exe" />
              </Extensions>
            </Application>
          </Applications>
        </Package>"#;

    #[test]
    fn what_a_package_declares() {
        let tray = Declared {
            id: "Tray".into(),
            title: Some("Example tray".into()),
            program: Some(r"app\Tray.exe".into()),
            parameters: "--startup".into(),
        };
        let main = Declared {
            id: "Main".into(),
            title: None,
            program: Some("Main.exe".into()),
            parameters: String::new(),
        };
        assert_eq!(declared(MANIFEST).unwrap(), [tray, main]);
        assert_eq!(declared(&format!("\u{feff}{MANIFEST}")).unwrap().len(), 2);
    }

    #[test]
    fn a_manifest_that_is_broken_is_not_an_empty_one() {
        assert!(declared("<Package>").unwrap().is_empty(), "it starts nothing, however it goes on");
        assert!(declared("<Package><StartupTask TaskId=").is_err());
    }

    #[test]
    #[cfg_attr(not(on_github), ignore = "it writes in the registry")]
    fn what_is_turned_off_is_read_back() {
        let path = format!(r"Software\rsvc-test-package-{}", std::process::id());
        let user = windows_registry::CURRENT_USER.create(&path).unwrap();
        let name = r"Example_1a\Tray";
        let unknown = state(&user, name);
        let not_made = set(&user, name, false, 1_798_216_259);
        user.create(format!(r"{STATES}\{name}")).unwrap().set_u32("State", 2).unwrap();
        let on = state(&user, name);
        let result = set(&user, name, false, 1_798_216_259);
        let off = state(&user, name);
        let again = set(&user, name, true, 0).map(|()| state(&user, name));
        windows_registry::CURRENT_USER.remove_tree(&path).unwrap();

        assert_eq!(unknown, Loadable::Ready(StartupState::Unknown));
        assert_eq!(not_made, Err(SourceError::NotFound));
        assert_eq!((on, result), (Loadable::Ready(StartupState::On), Ok(())));
        assert!(matches!(off, Loadable::Ready(StartupState::Off { since: Some(_) })), "{off:?}");
        assert_eq!(again, Ok(Loadable::Ready(StartupState::On)));
    }

    #[test]
    fn what_starts() {
        let program = Path::new(r"C:\Program Files\App\a.exe");
        assert_eq!(&*runs(Some(program), "-x").unwrap(), r#""C:\Program Files\App\a.exe" -x"#);
        assert!(runs(None, "").is_err());
    }
}
