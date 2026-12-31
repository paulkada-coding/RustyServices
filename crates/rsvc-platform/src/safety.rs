//! Whether a program without administrator rights could replace what a task with full rights runs, after the user said yes.
//! When in doubt the answer is that it could.

use crate::{
    account::identifier,
    origin::{failure, problem_of, windows_folder},
};
use rsvc_core::{
    command::{self, Host, Target},
    source::{Safety, SourceError},
    task_draft::Program,
};
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt as _, io::AsRawHandle as _},
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE, ACL,
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT, SE_OBJECT_TYPE},
            DACL_SECURITY_INFORMATION, GetAce, INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, PSID,
        },
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, GetDriveTypeW, READ_CONTROL,
        },
        System::{Com::CoTaskMemFree, WindowsProgramming::DRIVE_FIXED},
        UI::Shell::{
            FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_Windows,
            KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        },
    },
    core::{Error, GUID, HSTRING},
};

type Answer<T> = Result<T, SourceError>;

/// Checks the program, the folder where it starts and the files that its arguments name. Nothing is expanded: a text such as
/// `%windir%` means something different for each program.
pub fn of(program: &Program) -> Answer<Safety> {
    let replaceable = |text: &str| Ok(Safety::Replaceable(text.into()));
    let system = Path::new(&windows_folder()).join("System32");
    let start = match program.folder.as_str() {
        "" => system.clone(),
        folder => match complete(folder) {
            None => return replaceable(folder),
            Some(path) => match look(&path, Wanted::Folder)? {
                Found::Open => return replaceable(folder),
                Found::Missing => return Err(failure(format!("The folder does not exist: {folder}."))),
                Found::Closed => path,
            },
        },
    };

    let Some(path) = complete(&program.command) else { return replaceable(&program.command) };
    let mut is_there = false;
    for path in candidates(path) {
        match look(&path, Wanted::File)? {
            Found::Open => return replaceable(&program.command),
            Found::Missing => {}
            Found::Closed => {
                is_there = true;
                break;
            }
        }
    }
    if !is_there {
        return Err(failure(format!("The file does not exist: {}.", program.command)));
    }

    let target = command::target(&program.command, &program.arguments);
    for file in files(&program.arguments, &target) {
        let is_safe = if is_relative(&file) {
            // It is looked for where the program starts and in the folder of Windows. In the end also in those listed in
            // `PATH`, and any program can add one for its user.
            let mut found = Found::Missing;
            for folder in [&start, &system] {
                if found == Found::Missing
                    && let Some(path) = complete(&folder.join(&file).to_string_lossy())
                {
                    found = look(&path, Wanted::File)?;
                }
            }
            // For other programs it can be anything, such as the name of a site that ends with `.com`.
            found == Found::Closed || found == Found::Missing && target.host == Host::No
        } else {
            match complete(&file) {
                // If it does not exist, only an administrator can make it.
                Some(path) => look(&path, Wanted::File)? != Found::Open,
                None => false,
            }
        };
        if !is_safe {
            return replaceable(&file);
        }
    }

    // A document is opened by another program, and a script can run whatever it wants.
    let is_program = Path::new(&program.command)
        .extension()
        .is_none_or(|kind| kind.eq_ignore_ascii_case("exe") || kind.eq_ignore_ascii_case("com"));
    let runs_commands = match target.host {
        Host::Shell => true,
        Host::Launcher => target.more || target.files.is_empty(),
        Host::No => !is_program,
    };
    Ok(if runs_commands { Safety::Commands } else { Safety::Safe })
}

/// The files named in the arguments. In those of a shell they can be attached to other signs, as in `/c "C:\a.bat"&C:\b.bat`,
/// so they are looked for in three ways. It cannot find them all: this is why a shell always gets a warning.
fn files(arguments: &str, target: &Target) -> Vec<String> {
    if target.host != Host::Shell {
        return target.files.clone();
    }
    let ends = |c: char| "\"'`&|;<>{}".contains(c);
    let also_ends = |c: char| ends(c) || "(),=".contains(c);
    let is_complete = |file: &String| complete(file).is_some();
    let whole = target.files.iter().filter(|file| !file.contains(ends) || is_complete(file)).cloned();
    // Between two signs, spaces included: `-Command "& 'C:\My Files\a.ps1'"`.
    let quoted = arguments
        .split(ends)
        .flat_map(|piece| command::target("", &format!("\"{}\"", piece.trim())).files)
        .filter(is_complete);
    // Between two spaces. Of a path that contains one, only the second half would be found: it says nothing.
    let single = command::target("", &arguments.replace(also_ends, " "))
        .files
        .into_iter()
        .filter(|file| is_complete(file) || file.starts_with(r"\\") || file.contains('%'));
    let mut files: Vec<String> = Vec::new();
    for file in whole.chain(quoted).chain(single) {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    files
}

fn is_relative(file: &str) -> bool {
    !file.starts_with(['\\', '/']) && !file.contains([':', '%'])
}

/// A path on a drive letter, without `..`. `None` for everything else: the network, variables, names alone, other streams of a file.
pub(crate) fn complete(text: &str) -> Option<PathBuf> {
    let text = text.trim().replace('/', r"\");
    let (drive, rest) = text.split_once(r":\")?;
    let is_drive = |drive: &str| drive.len() == 1 && drive.chars().all(|c| c.is_ascii_alphabetic());
    if !is_drive(drive) || rest.contains(|c: char| c.is_control() || r#"%:*?"<>|"#.contains(c)) {
        return None;
    }
    // It only works on the text, as Windows does with every path. A name such as `NUL` becomes something else.
    let path = std::path::absolute(&text).ok()?;
    let start = path.to_str()?.split_once(r":\")?.0;
    is_drive(start).then_some(path)
}

/// Without an extension, Windows adds that of the programs.
fn candidates(path: PathBuf) -> Vec<PathBuf> {
    if path.extension().is_some() {
        return vec![path];
    }
    let mut other = path.clone().into_os_string();
    other.push(".exe");
    vec![other.into(), path]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    File,
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    /// A program without administrator rights could put something else there, or it is in a place that this app does not trust.
    Open,
    /// It is not there, and only an administrator can make it.
    Missing,
    Closed,
}

/// More links than these one after the other are not followed.
const MAX_LINKS: usize = 16;

/// Goes down from the drive one folder at a time. Whoever can change one of them, or a link, decides what is at the end.
fn look(path: &Path, wanted: Wanted) -> Answer<Found> {
    let mut path = path.to_owned();
    for _ in 0..MAX_LINKS {
        let names: Vec<OsString> = path
            .components()
            .filter_map(|part| if let Component::Normal(name) = part { Some(name.to_owned()) } else { None })
            .collect();
        let mut here: PathBuf = path.components().take(2).collect();
        // Asked before anything else: looking at a drive that is another computer would identify the user to it.
        if !is_fixed(&here) || !is_closed(&here, names.len() == 1 && wanted == Wanted::File)? {
            return Ok(Found::Open);
        }
        let mut link = None;
        for (ix, name) in names.iter().enumerate() {
            let parent = here.clone();
            here.push(name);
            // It does not follow links.
            let metadata = match fs::symlink_metadata(&here) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let is_missing = is_closed(&parent, true)? && is_trusted_place(&parent)?;
                    return Ok(if is_missing { Found::Missing } else { Found::Open });
                }
                Err(error) => return Err(problem_of(error.raw_os_error())),
            };
            let left = names.len() - ix - 1;
            // In the folder of a program nobody else can add files: it loads libraries from there.
            let nothing_new = left == 0 || left == 1 && wanted == Wanted::File;
            if !is_closed(&here, nothing_new)? {
                return Ok(Found::Open);
            }
            if metadata.file_type().is_symlink() {
                let Some(mut target) = target_of(&here, &parent) else { return Ok(Found::Open) };
                target.extend(&names[ix + 1..]);
                link = Some(target);
                break;
            }
        }
        match link {
            Some(target) => path = target,
            None => return Ok(if is_trusted_place(&here)? { Found::Closed } else { Found::Open }),
        }
    }
    Ok(Found::Open)
}

fn target_of(link: &Path, parent: &Path) -> Option<PathBuf> {
    let target = parent.join(fs::read_link(link).ok()?);
    let target = target.to_str()?;
    complete(target.strip_prefix(r"\\?\").unwrap_or(target))
}

pub(crate) fn is_fixed(drive: &Path) -> bool {
    // SAFETY: the text is valid until the end of the call. It does not contact the drive.
    unsafe { GetDriveTypeW(&HSTRING::from(drive.as_os_str())) == DRIVE_FIXED }
}

/// `path` exists and has no links. The name that Windows gives back is the real one also if it was written in the short form
/// (`PROGRA~1`), or if its drive is only another name of a folder.
fn is_trusted_place(path: &Path) -> Answer<bool> {
    let real = fs::canonicalize(path).map_err(|error| problem_of(error.raw_os_error()))?;
    let (real, path) = (real.to_string_lossy(), path.to_string_lossy());
    let real = real.strip_prefix(r"\\?\").unwrap_or(&real).to_lowercase();
    let is_same_drive = path.get(..1).is_some_and(|drive| real.starts_with(&drive.to_lowercase()));
    Ok(is_same_drive && protected_folders().iter().any(|folder| is_in(&real, folder)))
}

/// Whether a path in lower case is that folder or is inside it.
pub(crate) fn is_in(path: &str, folder: &Path) -> bool {
    let folder = folder.to_string_lossy().to_lowercase();
    path.strip_prefix(&*folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Where Windows and the installed programs are. Asked to Windows: any program can change the variables of its user.
pub(crate) fn protected_folders() -> &'static [PathBuf] {
    static FOLDERS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    FOLDERS.get_or_init(|| {
        let defender =
            known_folder(&FOLDERID_ProgramData).map(|data| data.join(r"Microsoft\Windows Defender"));
        [&FOLDERID_Windows, &FOLDERID_ProgramFiles, &FOLDERID_ProgramFilesX86]
            .into_iter()
            .filter_map(known_folder)
            .chain(defender)
            .collect()
    })
}

pub(crate) fn known_folder(which: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows gives a text that ends with a zero, and it is released once, after copying it.
    unsafe {
        let path = SHGetKnownFolderPath(which, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_hstring();
        CoTaskMemFree(Some(path.0.cast()));
        Some(PathBuf::from(text.to_os_string())).filter(|path| path.is_absolute())
    }
}

/// To write in a file, or to add one to a folder.
const WRITE: u32 = 0x2 | 0x4;
/// To delete what is in a folder; to delete the thing itself, change who can do what or become its owner; everything.
pub(crate) const REPLACE: u32 = 0x40 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;

/// To put something in a folder, or something else in its place.
pub(crate) const FOLDER_RIGHTS: u32 = WRITE | REPLACE;

/// Whether only administrators can replace a file or a folder. With `nothing_new`, also write in it.
fn is_closed(path: &Path, nothing_new: bool) -> Answer<bool> {
    is_closed_to(path, if nothing_new { FOLDER_RIGHTS } else { REPLACE })
}

/// Whether only administrators have any of these rights on a file or a folder.
pub(crate) fn is_closed_to(path: &Path, rights: u32) -> Answer<bool> {
    Ok(permissions_of(path)?.are_closed(rights))
}

/// Whether one of these, given by their identifiers, can add files to a folder. The groups they are in are not looked at.
pub(crate) fn lets_write(folder: &Path, who: &[&str]) -> Answer<bool> {
    let allowed = permissions_of(folder)?.allowed;
    let is_enough = |(mask, one): &(u32, String)| mask & WRITE == WRITE && who.contains(&one.as_str());
    Ok(allowed.is_none_or(|allowed| allowed.iter().any(is_enough)))
}

fn permissions_of(path: &Path) -> Answer<Permissions> {
    let file = OpenOptions::new()
        .access_mode(READ_CONTROL.0)
        // The link itself, not where it leads; folders can be opened only with the other one.
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)
        .map_err(|error| problem_of(error.raw_os_error()))?;
    // SAFETY: the file is open until the end of the call.
    unsafe { permissions(HANDLE(file.as_raw_handle()), SE_FILE_OBJECT) }.map_err(crate::error::source_error)
}

/// Whether only administrators can write in a folder or replace it. The folders above are not looked at.
pub(crate) fn only_administrators_write(folder: &Path) -> bool {
    is_closed(folder, true).unwrap_or(false)
}

struct Permissions {
    /// An owner can always change the rest.
    owner: String,
    /// What is allowed, and to whom. `None`: everything to everybody.
    allowed: Option<Vec<(u32, String)>>,
}

impl Permissions {
    /// What is denied does not count: it can only make the answer more careful than needed.
    fn are_closed(&self, rights: u32) -> bool {
        is_administrator(&self.owner)
            && self.allowed.as_ref().is_some_and(|allowed| {
                allowed.iter().all(|(mask, who)| mask & rights == 0 || is_administrator(who))
            })
    }
}

/// Windows, the administrators and the accounts of the services, which only an administrator can make.
fn is_administrator(identifier: &str) -> bool {
    const OWNER: &str = "S-1-3-"; // whoever is the owner, checked on its own
    ["S-1-5-18", "S-1-5-32-544"].contains(&identifier)
        || identifier.starts_with("S-1-5-80-")
        || identifier.starts_with(OWNER)
}

/// The identifier of the owner of something that is open.
///
/// # Safety
/// The handle must be open, of that kind, and allowed to read the permissions.
pub(crate) unsafe fn owner(handle: HANDLE, kind: SE_OBJECT_TYPE) -> Result<String, Error> {
    // SAFETY: the caller answers for the handle.
    unsafe { permissions(handle, kind) }.map(|permissions| permissions.owner)
}

/// # Safety
/// See [`owner`].
unsafe fn permissions(handle: HANDLE, kind: SE_OBJECT_TYPE) -> Result<Permissions, Error> {
    let (mut owner, mut list) = (PSID::default(), std::ptr::null_mut());
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the caller answers for the handle. The owner and the list are inside the descriptor, which Windows allocates and
    // which is freed once, after its last use.
    unsafe {
        GetSecurityInfo(
            handle,
            kind,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut list),
            None,
            Some(&mut descriptor),
        )
        .ok()?;
        let owner = identifier(owner);
        let allowed = if list.is_null() { Ok(None) } else { allowed(list).map(Some) };
        LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(Permissions { owner: owner?, allowed: allowed? })
    }
}

/// # Safety
/// The list must be a valid one.
pub(crate) unsafe fn allowed(list: *const ACL) -> Result<Vec<(u32, String)>, Error> {
    const ALLOWED: u8 = 0;
    const ALLOWED_WITH_CONDITION: u8 = 9;
    const DENIED: u8 = 1;
    const DENIED_WITH_CONDITION: u8 = 10;
    let mut found = Vec::new();
    // SAFETY: the caller answers for the list. Every entry begins with its kind, and those that allow something without
    // naming a kind of object have the same shape: the identifier begins where `SidStart` is.
    unsafe {
        for ix in 0..u32::from((*list).AceCount) {
            let mut entry = std::ptr::null_mut();
            GetAce(list, ix, &mut entry)?;
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            let header = (*entry).Header;
            // Only for what will be made inside the folder.
            let is_for_others = u32::from(header.AceFlags) & INHERIT_ONLY_ACE.0 != 0;
            match header.AceType {
                _ if is_for_others => {}
                DENIED | DENIED_WITH_CONDITION => {}
                ALLOWED | ALLOWED_WITH_CONDITION => {
                    let who = identifier(PSID((&raw mut (*entry).SidStart).cast()))?;
                    found.push(((*entry).Mask, who));
                }
                // Not seen on files: whatever it says, it is not understood.
                _ => found.push((u32::MAX, String::new())),
            }
        }
    }
    Ok(found)
}

/// They only read, so they are safe on any PC.
#[cfg(test)]
mod tests {
    use super::*;

    fn system(name: &str) -> String {
        format!(r"{}\System32\{name}", windows_folder())
    }

    fn check(command: &str, arguments: &str, folder: &str) -> Answer<Safety> {
        of(&Program { command: command.into(), arguments: arguments.into(), folder: folder.into() })
    }

    /// The program of the tests, which is where the user compiles.
    fn ours() -> String {
        std::env::current_exe().unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn programs_of_windows() {
        assert_eq!(check(&system("ping.exe"), "example.com", ""), Ok(Safety::Safe));
        assert_eq!(check(&system("ping"), "", &windows_folder()), Ok(Safety::Safe));
        assert_eq!(check(&system(r"..\System32\ping.exe"), "", ""), Ok(Safety::Safe));
        assert_eq!(check(&system("rundll32.exe"), "shell32.dll,Control_RunDLL", ""), Ok(Safety::Safe));
        assert!(matches!(check(&system("rsvc-no-such.exe"), "", ""), Err(SourceError::Failed(_))));
    }

    #[test]
    fn what_can_run_anything() {
        for (program, arguments) in [
            ("cmd.exe", "/c dir"),
            (r"WindowsPowerShell\v1.0\powershell.exe", "-Command Get-Date"),
            ("rundll32.exe", ""),
            ("services.msc", ""),
        ] {
            assert_eq!(check(&system(program), arguments, ""), Ok(Safety::Commands), "{program}");
        }
    }

    #[test]
    fn what_other_programs_can_replace() {
        let replaceable = |text: &str| Ok(Safety::Replaceable(text.into()));
        for program in [
            ours().as_str(),
            "ping.exe",
            r"%windir%\System32\ping.exe",
            r"\\server\share\a.exe",
            r"C:\a.exe:other.exe",
            r"\Windows\System32\ping.exe",
        ] {
            assert_eq!(check(program, "", ""), replaceable(program), "{program}");
        }
        let temporary = std::env::temp_dir().to_string_lossy().into_owned();
        assert_eq!(check(&system("ping.exe"), "", &temporary), replaceable(&temporary));
        for file in [ours().as_str(), r"\\server\share\a.dll", "rsvc-no-such.dll"] {
            let arguments = format!("/s \"{file}\"");
            assert_eq!(check(&system("regsvr32.exe"), &arguments, ""), replaceable(file), "{file}");
        }
    }

    #[test]
    fn files_attached_to_other_signs() {
        let files = |arguments| files(arguments, &command::target("cmd.exe", arguments));
        assert_eq!(files(r"/c echo&C:\a.bat&&D:\b.cmd"), [r"C:\a.bat", r"D:\b.cmd"]);
        assert_eq!(files(r#"-Command "& 'C:\My Files\a.ps1' -x""#), [r"C:\My Files\a.ps1"]);
        assert_eq!(files(r#"-File "C:\Tools (x86)\a.ps1" -x"#), [r"C:\Tools (x86)\a.ps1"]);
        assert_eq!(files(r"/c echo&%TEMP%\a.bat"), [r"%TEMP%\a.bat"]);
        assert_eq!(files(r"-File a.ps1"), ["a.ps1"]);
        assert!(files(r"/c dir").is_empty());
    }

    #[test]
    fn complete_paths() {
        let complete = |text| complete(text).map(|path| path.to_string_lossy().into_owned());
        assert_eq!(complete(r"C:\a\..\b.exe").as_deref(), Some(r"C:\b.exe"));
        assert_eq!(complete("C:/a/b.exe").as_deref(), Some(r"C:\a\b.exe"));
        for other in ["", "a.exe", r"C:a.exe", r"\a.exe", r"\\?\C:\a.exe", r"C:\a|b", r"CC:\a.exe"] {
            assert_eq!(complete(other), None, "{other}");
        }
    }

    #[test]
    fn who_can_replace_a_file() {
        let permissions = |owner: &str, allowed: &[(u32, &str)]| Permissions {
            owner: owner.into(),
            allowed: Some(allowed.iter().map(|(mask, who)| (*mask, (*who).to_owned())).collect()),
        };
        let (all, read, append) = (0x1F_01FF, 0x12_00A9, 0x10_0004);
        let users = "S-1-5-32-545";
        let closed = [(all, "S-1-5-18"), (all, "S-1-5-32-544"), (read, users)];
        assert!(permissions("S-1-5-32-544", &closed).are_closed(WRITE | REPLACE));
        assert!(!permissions("S-1-5-21-1", &closed).are_closed(REPLACE), "the owner can change the rest");
        // As in the root of the drive of Windows.
        let root = permissions("S-1-5-18", &[(append, "S-1-5-11")]);
        assert!(root.are_closed(REPLACE) && !root.are_closed(WRITE | REPLACE));
        assert!(!permissions("S-1-5-18", &[(all, users)]).are_closed(REPLACE));
        assert!(!Permissions { owner: "S-1-5-18".into(), allowed: None }.are_closed(REPLACE));
    }
}
