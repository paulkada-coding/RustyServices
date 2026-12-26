//! Reads the programs that start when the user signs in, and turns them on and off. The places, and what is known about them, are in
//! `docs/startup.md`.

mod package;
mod registry;

use registry::Registry;
use rsvc_core::{
    model::Loadable,
    source::{Problem, SourceError, StartupControl, StartupSource},
    startup::{StartupEntry, StartupId, StartupList, StartupPlace, UnreadablePlace, file_time},
};
use rsvc_platform::{
    error::file_error,
    shell::{Shortcuts, startup_folder},
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

/// The entries of this PC, as the user of this process sees them. It must stay in the thread that uses it.
#[derive(Default)]
pub struct WindowsStartup {
    shortcuts: Option<Shortcuts>,
    only_everyone: bool,
}

impl StartupSource for WindowsStartup {
    fn places(&mut self) -> StartupList {
        let registry = self.registry();
        let mut list = StartupList::default();
        registry.read(&mut list);
        self.folders(&registry, &mut list);
        list
    }

    fn packages(&mut self) -> StartupList {
        if self.only_everyone { StartupList::default() } else { package::read(CURRENT_USER, None) }
    }
}

impl StartupControl for WindowsStartup {
    fn entry(&mut self, id: &StartupId) -> Result<StartupEntry, SourceError> {
        let list = match id.name.rsplit_once('\\') {
            Some((family, _)) if id.place == StartupPlace::Package && !self.only_everyone => {
                package::read(CURRENT_USER, Some(family))
            }
            _ => self.places(),
        };
        if let Some(entry) = list.entries.into_iter().find(|entry| entry.id == *id) {
            return Ok(entry);
        }
        let unreadable = list.unreadable.into_iter().find(|place| place.covers(id));
        Err(unreadable.map_or(SourceError::NotFound, |place| place.error))
    }

    fn set(&mut self, id: &StartupId, on: bool) -> Result<(), SourceError> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        if id.place != StartupPlace::Package {
            return self.registry().set(id, on, file_time(now).unwrap_or(0));
        } else if self.only_everyone {
            return Err(failure("This startup app belongs to a user."));
        }
        package::set(CURRENT_USER, &id.name, on, now)
    }
}

impl WindowsStartup {
    /// For the program with administrator rights, which can run as another user: only what starts for everyone.
    pub fn for_everyone() -> Self {
        Self { shortcuts: None, only_everyone: true }
    }

    fn registry(&self) -> Registry<'static> {
        Registry { user: (!self.only_everyone).then_some(CURRENT_USER), pc: LOCAL_MACHINE }
    }

    fn folders(&mut self, registry: &Registry, list: &mut StartupList) {
        // Those of the user, which come first.
        let mut namesakes = HashSet::new();
        for place in [StartupPlace::UserFolder, StartupPlace::PcFolder] {
            let Some(approvals) = registry.approvals(place) else { continue };
            let mut unreadable = |name, error| list.unreadable.push(UnreadablePlace { place, name, error });
            let folder = match startup_folder(place.is_for_everyone()) {
                Ok(folder) => folder,
                Err(SourceError::NotFound) => continue,
                Err(error) => {
                    unreadable("Startup".into(), error);
                    continue;
                }
            };
            let files = match files(&folder) {
                Ok(files) => files,
                Err(SourceError::NotFound) => continue,
                Err(error) => {
                    unreadable(folder.to_string_lossy().into(), error);
                    continue;
                }
            };
            for path in files {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let state = approvals.state(&name, namesakes.contains(&name.to_lowercase()));
                if place == StartupPlace::UserFolder {
                    namesakes.insert(name.to_lowercase());
                }
                let name: Arc<str> = name.into();
                list.entries.push(StartupEntry {
                    id: StartupId { place, name: name.clone() },
                    title: name,
                    runs: self.runs(&path).into(),
                    state,
                    provenance: Loadable::Pending,
                });
            }
        }
    }

    fn runs(&mut self, path: &Path) -> Result<Arc<str>, SourceError> {
        if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lnk")) {
            return Ok(command(&path.to_string_lossy(), ""));
        }
        let shortcuts = match self.shortcuts.take() {
            Some(shortcuts) => shortcuts,
            None => Shortcuts::new()?,
        };
        let shortcut = shortcuts.read(path);
        self.shortcuts = Some(shortcuts);
        let shortcut = shortcut?;
        if shortcut.target.is_empty() {
            return Err(failure("The shortcut does not say which file it opens."));
        }
        Ok(command(&shortcut.target, &shortcut.arguments))
    }
}

/// `desktop.ini` is how Windows gives the folder its name and its icon: it does not start.
fn files(folder: &Path) -> Result<Vec<PathBuf>, SourceError> {
    let mut files = Vec::new();
    for file in fs::read_dir(folder).map_err(|error| file_error(&error))? {
        let file = file.map_err(|error| file_error(&error))?;
        if !file.file_name().eq_ignore_ascii_case("desktop.ini") {
            files.push(file.path());
        }
    }
    Ok(files)
}

/// As it would be written in the registry.
fn command(program: &str, arguments: &str) -> Arc<str> {
    let program = if program.contains(' ') { format!("\"{program}\"") } else { program.into() };
    format!("{program} {}", arguments.trim()).trim_end().into()
}

fn failure(message: &str) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of our own. Removed also if the test fails.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn commands() {
        assert_eq!(&*command(r"C:\a\b.exe", ""), r"C:\a\b.exe");
        assert_eq!(&*command(r"C:\a b\c.exe", " --x "), r#""C:\a b\c.exe" --x"#);
    }

    #[test]
    fn every_file_counts_but_the_one_of_the_folder() {
        let scratch = Scratch(std::env::temp_dir().join(format!("rsvc-test-files-{}", std::process::id())));
        fs::create_dir_all(&scratch.0).unwrap();
        for name in ["Desktop.ini", "a.lnk", "b.txt"] {
            fs::write(scratch.0.join(name), "").unwrap();
        }
        let mut names: Vec<_> = files(&scratch.0).unwrap();
        names.sort();
        assert_eq!(names, [scratch.0.join("a.lnk"), scratch.0.join("b.txt")]);
        assert_eq!(files(&scratch.0.join("none")), Err(SourceError::NotFound));
    }

    /// It only reads, so it is safe on any PC.
    #[test]
    fn the_real_entries_have_a_name_each() {
        let mut startup = WindowsStartup::default();
        let entries = [startup.places().entries, startup.packages().entries].concat();
        let names: HashSet<_> = entries.iter().map(|entry| &entry.id).collect();
        assert_eq!(names.len(), entries.len());
        assert!(entries.iter().all(|entry| !entry.title.is_empty() && !entry.state.is_pending()));
        for entry in &entries {
            assert_eq!(startup.entry(&entry.id).as_ref(), Ok(entry));
        }
        let everyone = WindowsStartup::for_everyone().places().entries;
        assert!(everyone.iter().all(|entry| entry.id.place.is_for_everyone()));
        let missing = StartupId { place: StartupPlace::UserRun, name: "rsvc-no-such-entry".into() };
        assert_eq!(startup.entry(&missing), Err(SourceError::NotFound));
    }
}
