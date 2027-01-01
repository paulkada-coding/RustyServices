//! The folders where the program with administrator rights writes copies of the logs, and where the file of a log can go. A
//! normal program can write in many places: where it can, it could put something else in place of what is written there.

use crate::{
    error::{file_error, source_error},
    origin::failure,
    pipe::random_name,
    safety::{self, FOLDER_RIGHTS, REPLACE},
};
use rsvc_core::{log_change::PathFlaw, source::SourceError};
use std::{
    ffi::OsString,
    fs, io,
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime},
};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::{
            ACL,
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
                SetNamedSecurityInfoW,
            },
            DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::CreateDirectoryW,
        UI::Shell::{FOLDERID_ProgramData, FOLDERID_Windows},
    },
    core::{BOOL, HSTRING},
};

/// Everybody can go through it and see the names; what is made inside is only for administrators, until it is given to others.
const OUR_FOLDER: &str = "O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200a9;;;BU)";

/// The account of the service that writes the logs.
const EVENT_LOG: &str = "S-1-5-80-880578595-1860270145-482643319-2788375705-1540778122";

/// After it, a copy to read that nobody took away is deleted.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copies {
    /// What was in the logs before clearing them. They stay until somebody deletes them.
    Cleared,
    /// What the user of the app asked to read. The app deletes them.
    Reading,
}

impl Copies {
    /// Without looking whether it is there.
    pub fn path(self) -> Result<PathBuf, SourceError> {
        let data = safety::known_folder(&FOLDERID_ProgramData);
        let data = data.ok_or_else(|| failure("Windows does not say where ProgramData is.".into()))?;
        Ok(data.join("RustyWinAdmin").join(match self {
            Self::Cleared => "Cleared logs",
            Self::Reading => "Reading",
        }))
    }

    /// Makes it if it is not there. An error if somebody else could write in it.
    pub fn folder(self) -> Result<PathBuf, SourceError> {
        let path = self.path()?;
        let ours = path.parent().unwrap_or(&path);
        let data = ours.parent().unwrap_or(ours);
        // Everybody can add folders to it, but nobody can take away those of others.
        if !safety::is_closed_to(data, REPLACE)? {
            return Err(not_ours(data));
        }
        for folder in [ours, &path] {
            make(folder, OUR_FOLDER)?;
        }
        Ok(path)
    }

    /// A file that is not there yet. Nobody can guess its name, nor make it first.
    pub fn new_file(self) -> Result<PathBuf, SourceError> {
        let name = random_name().map_err(|error| file_error(&error))?;
        Ok(self.folder()?.join(format!("{name}.evtx")))
    }
}

fn not_ours(folder: &Path) -> SourceError {
    failure(format!(
        "The folder {} can be changed by programs without administrator rights, so nothing is written there. Delete it, or rename it, and try again.",
        folder.display()
    ))
}

/// A folder with these permissions, or one that is already there and that only administrators can change.
fn make(folder: &Path, rules: &str) -> Result<(), SourceError> {
    match create(folder, rules) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        result => result.map_err(|error| file_error(&error))?,
    }
    // It does not follow links: the target could be changed.
    let metadata = fs::symlink_metadata(folder).map_err(|error| file_error(&error))?;
    if metadata.is_dir() && safety::is_closed_to(folder, FOLDER_RIGHTS)? {
        Ok(())
    } else {
        Err(not_ours(folder))
    }
}

/// The permissions are there from the beginning. An error if there is already something with this name.
fn create(folder: &Path, rules: &str) -> io::Result<()> {
    let rules = Rules::new(rules)?;
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rules.0.0,
        bInheritHandle: false.into(),
    };
    // SAFETY: the path and the permissions live until the end of the call.
    Ok(unsafe { CreateDirectoryW(&HSTRING::from(folder), Some(&security)) }?)
}

struct Rules(PSECURITY_DESCRIPTOR);

impl Rules {
    fn new(text: &str) -> Result<Self, windows::core::Error> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: Windows allocates the descriptor, which is freed once on drop.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(text),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Rules {
    fn drop(&mut self) {
        // SAFETY: Windows allocated it, and nobody else frees it.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Decides again who can do what with a file, in the language of Windows (SDDL). Its owner stays the same.
pub fn give(file: &Path, rules: &str) -> Result<(), SourceError> {
    let rules = Rules::new(rules).map_err(source_error)?;
    let (mut is_there, mut is_default) = (BOOL::default(), BOOL::default());
    let mut list: *mut ACL = std::ptr::null_mut();
    // SAFETY: the list is inside the descriptor, which lives until the end of the function, as the path.
    unsafe {
        GetSecurityDescriptorDacl(rules.0, &mut is_there, &mut list, &mut is_default)
            .map_err(source_error)?;
        // Without a list, everybody could do everything.
        if !is_there.as_bool() || list.is_null() {
            return Err(failure("The permissions are not valid.".into()));
        }
        SetNamedSecurityInfoW(
            &HSTRING::from(file),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(list),
            None,
        )
        .ok()
        .map_err(source_error)
    }
}

/// Lets one user, given by its identifier, read a file and delete it. Of the others, only administrators.
pub fn give_to_reader(file: &Path, user: &str) -> Result<(), SourceError> {
    give(file, &format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x130089;;;{user})"))
}

/// Deletes the copies that were left in a folder. What cannot be deleted stays for the next time.
pub fn remove_old(folder: &Path) {
    let now = SystemTime::now();
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let is_old = file
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|written| now.duration_since(written).is_ok_and(|age| age > OLD));
        if is_old && file.path().extension().is_some_and(|extension| extension == "evtx") {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// For the app: deletes the copies that this user asked to read, or only one of them. Those of others stay.
pub fn forget_read(only: Option<&str>) {
    let Ok(folder) = Copies::Reading.path() else { return };
    for file in fs::read_dir(&folder).into_iter().flatten().flatten() {
        if only.is_none_or(|only| file.path() == Path::new(only)) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Whether the file of a log can go there. The text is a complete path, already checked.
pub fn place(path: &str) -> Result<Result<(), PathFlaw>, SourceError> {
    let Some(file) = safety::complete(path).filter(|file| file.as_os_str() == path) else {
        return Ok(Err(PathFlaw::NotComplete));
    };
    let Some(folder) = file.parent() else { return Ok(Err(PathFlaw::NotComplete)) };
    let windows = safety::known_folder(&FOLDERID_Windows);
    if windows.is_none_or(|windows| safety::is_in(&path.to_lowercase(), &windows)) {
        return Ok(Err(PathFlaw::OfWindows));
    }
    let is_there = match look(folder)? {
        Ok(is_there) => is_there,
        Err(flaw) => return Ok(Err(flaw)),
    };
    if !is_there {
        return Ok(Ok(()));
    }
    match fs::symlink_metadata(&file) {
        Ok(_) => Ok(Err(PathFlaw::Taken)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let is_writable = safety::lets_write(folder, &[EVENT_LOG, "S-1-5-80-0"])?;
            Ok(if is_writable { Ok(()) } else { Err(PathFlaw::NotWritable) })
        }
        Err(error) => Err(file_error(&error)),
    }
}

/// Goes down from the drive one folder at a time: whoever can change one of them decides what is at the end. `false`: only the
/// last one is not there.
fn look(folder: &Path) -> Result<Result<bool, PathFlaw>, SourceError> {
    let mut here: PathBuf = folder.components().take(2).collect();
    // Asked before anything else: looking at a drive that is another computer would identify the user to it.
    if !safety::is_fixed(&here) {
        return Ok(Err(PathFlaw::NotOnThisPc));
    }
    let names: Vec<OsString> = folder
        .components()
        .filter_map(|part| if let Component::Normal(name) = part { Some(name.to_owned()) } else { None })
        .collect();
    // Nobody can delete the root itself, but on a second disk everybody has the right to.
    const DELETE: u32 = 0x1_0000;
    let rights = if names.is_empty() { FOLDER_RIGHTS } else { REPLACE & !DELETE };
    if !safety::is_closed_to(&here, rights)? {
        return Ok(Err(PathFlaw::Replaceable));
    }
    for (ix, name) in names.iter().enumerate() {
        let is_last = ix + 1 == names.len();
        here.push(name);
        let metadata = match fs::symlink_metadata(&here) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(if is_last { Ok(false) } else { Err(PathFlaw::NoFolder) });
            }
            Err(error) => return Err(file_error(&error)),
        };
        // A link too: it leads somewhere else than what is written.
        if !metadata.is_dir() || !safety::is_closed_to(&here, if is_last { FOLDER_RIGHTS } else { REPLACE })?
        {
            return Ok(Err(PathFlaw::Replaceable));
        }
    }
    // A short name (`PROGRA~1`), or a drive that is only another name of a folder.
    let real = fs::canonicalize(folder).map_err(|error| file_error(&error))?;
    let real = real.to_string_lossy().to_lowercase();
    let is_real = real.strip_prefix(r"\\?\").unwrap_or(&real) == folder.to_string_lossy().to_lowercase();
    Ok(if is_real { Ok(true) } else { Err(PathFlaw::NotComplete) })
}

/// The folder of the file of a log, after [`place`]. If it is not there it makes it, for the administrators and the service
/// that writes the logs. `true`: it was made now.
pub fn prepare(file: &str) -> Result<bool, SourceError> {
    let folder = Path::new(file).parent().ok_or(SourceError::NotFound)?;
    let rules = format!("O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{EVENT_LOG})");
    match create(folder, &rules) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(file_error(&error)),
    }
}

/// They use only the temporary folder of the user, and look at some folders of Windows.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::current_user;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("rsvc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_folder_that_others_can_change_is_refused() {
        let path = folder("ours");
        fs::create_dir(&path).unwrap();
        let error = make(&path, OUR_FOLDER).unwrap_err();
        assert!(
            matches!(&error, SourceError::Failed(problem) if problem.message.contains("rsvc-ours")),
            "{error:?}"
        );
        fs::remove_dir(&path).unwrap();
    }

    #[test]
    fn a_folder_has_its_permissions_from_the_beginning() {
        let path = folder("rules");
        let user = current_user().unwrap();
        create(&path, &format!("O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)")).unwrap();
        assert!(!safety::lets_write(&path, &["S-1-1-0", EVENT_LOG]).unwrap());
        assert!(safety::lets_write(&path, &[&user]).unwrap());
        let error = create(&path, OUR_FOLDER).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        fs::remove_dir(&path).unwrap();
    }

    #[test]
    fn a_file_is_given_to_who_can_read_it() {
        let path = folder("file");
        fs::write(&path, "x").unwrap();
        let user = current_user().unwrap();
        give(&path, &rsvc_core::log_change::copy_permissions(&format!("O:BAG:SYD:(A;;0x1;;;{user})")))
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"x");
        // The tests on GitHub run as administrator, who can write.
        let is_administrator = fs::write(&path, "x").is_ok();
        assert!(!safety::lets_write(&path, &[&user, "S-1-1-0"]).unwrap(), "only administrators write");
        // The owner can always give it back.
        give(&path, &format!("D:P(A;;FA;;;{user})")).unwrap();
        give_to_reader(&path, &user).unwrap();
        assert!(!safety::lets_write(&path, &[&user, "S-1-1-0"]).unwrap());
        assert_eq!(fs::write(&path, "y").is_ok(), is_administrator);
        fs::remove_file(&path).unwrap();
        assert!(give(Path::new(r"C:\rsvc-nothing"), "D:P(A;;FA;;;SY)").is_err());
        assert!(give(&path, "O:SY").is_err() && give(&path, "nonsense").is_err());
    }

    #[test]
    fn only_old_copies_are_removed() {
        let path = folder("old");
        fs::create_dir(&path).unwrap();
        let old = SystemTime::now() - 2 * OLD;
        for (name, time) in [("new.evtx", None), ("old.evtx", Some(old)), ("old.txt", Some(old))] {
            let file = fs::File::create(path.join(name)).unwrap();
            if let Some(time) = time {
                file.set_modified(time).unwrap();
            }
        }
        remove_old(&path);
        assert!(path.join("new.evtx").exists() && path.join("old.txt").exists());
        assert!(!path.join("old.evtx").exists());
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn where_the_file_of_a_log_can_go() {
        let temp = std::env::temp_dir().join("Chat.evtx");
        let cases = [
            (temp.to_str().unwrap(), PathFlaw::Replaceable),
            (r"C:\Windows\System32\winevt\Logs\Chat.evtx", PathFlaw::OfWindows),
            (r"C:\WINDOWS\Chat.evtx", PathFlaw::OfWindows),
            (r"C:\rsvc-nothing\more\Chat.evtx", PathFlaw::NoFolder),
            (r"C:\Program Files\Chat.evtx", PathFlaw::NotWritable),
            (r"C:\Documents and Settings\Chat.evtx", PathFlaw::Replaceable),
            (r"\\server\share\Chat.evtx", PathFlaw::NotComplete),
            (r"C:\a\..\Chat.evtx", PathFlaw::NotComplete),
            (r"C:/a/Chat.evtx", PathFlaw::NotComplete),
        ];
        for (path, flaw) in cases {
            assert_eq!(place(path).unwrap(), Err(flaw), "{path}");
        }
        assert_eq!(place(r"C:\Program Files\rsvc-nothing\Chat.evtx").unwrap(), Ok(()));
        // No PC has all the letters.
        let letters = ('D'..='Z').map(|letter| format!(r"{letter}:\rsvc-nothing\Chat.evtx"));
        let mut answers = letters.map(|path| place(&path));
        assert!(answers.any(|answer| answer == Ok(Err(PathFlaw::NotOnThisPc))));
    }
}
