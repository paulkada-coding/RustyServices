//! Cost of reading the programs that start when the user signs in, for the design in `docs/startup.md`. It only reads. With
//! `--startup` it also prints them, one line each: place, name, state, what runs.

use crate::{Costs, milliseconds};
use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant};
use windows::{
    ApplicationModel::{Package, PackageSignatureKind},
    Management::Deployment::PackageManager,
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            IPersistFile, STGM_READ,
        },
        UI::Shell::{
            FOLDERID_CommonStartup, FOLDERID_Startup, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
            SLGP_RAWPATH, ShellLink,
        },
    },
    core::{GUID, HSTRING, Interface as _, Result},
};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};

const CURRENT_VERSION: &str = r"Software\Microsoft\Windows\CurrentVersion";
const CURRENT_VERSION_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion";
const PACKAGES: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const FILE_NOT_FOUND: i32 = 0x8007_0002_u32 as i32;

struct Entry {
    place: &'static str,
    name: String,
    state: String,
    runs: String,
}

/// What Windows writes when the user turns an entry off, or on again. Not documented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Approval {
    On,
    Off,
    Unknown,
}

impl Approval {
    fn of(value: Option<&[u8]>) -> Self {
        match value {
            None => Self::On,
            Some(&[kind @ 0..=7, 0, 0, 0, ref time @ ..]) if time.len() == 8 => {
                if kind & 1 == 0 {
                    Self::On
                } else {
                    Self::Off
                }
            }
            Some(_) => Self::Unknown,
        }
    }
}

pub fn measure(print: bool) {
    // SAFETY: no pointers. If COM is already in use here in another way, that one is good too.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    println!("Startup apps");
    // The first round pays for what is not in memory yet, the second is the cost of a refresh.
    for round in ["first", "again"] {
        let mut costs = Costs::default();
        let mut problems = Vec::new();
        let start = Instant::now();
        let mut entries = costs.measure("registry", || registry(&mut problems));
        entries.extend(costs.measure("folders", || folders(&mut problems)));
        let quick = milliseconds(start);
        entries.extend(packages(&mut costs, &mut problems));
        println!(
            "  {round}: {} entries, {quick:.1} ms without the packages, {:.1} ms in all",
            entries.len(),
            milliseconds(start)
        );
        costs.print();
        for problem in problems {
            println!("  problem: {problem}");
        }
        if round == "again" {
            summarize(&entries);
            if print {
                for Entry { place, name, state, runs } in &entries {
                    println!("{place}\t{name}\t{state}\t{runs}");
                }
            }
        }
    }
}

fn summarize(entries: &[Entry]) {
    let mut kinds: BTreeMap<(&str, &str), u32> = BTreeMap::new();
    for entry in entries {
        *kinds.entry((entry.place, &entry.state)).or_default() += 1;
    }
    for ((place, state), count) in kinds {
        println!("  {place:24} {state:16} {count}");
    }
}

fn open(root: &Key, path: &str, problems: &mut Vec<String>) -> Option<Key> {
    match root.open(path) {
        Ok(key) => Some(key),
        Err(error) if error.code().0 == FILE_NOT_FOUND => None,
        Err(error) => {
            problems.push(format!("{path}: {error}"));
            None
        }
    }
}

/// `list`: where the entries turned off are written. `None`: they cannot be.
fn approvals(root: &Key, list: Option<&str>, problems: &mut Vec<String>) -> BTreeMap<String, Vec<u8>> {
    let Some(list) = list else { return BTreeMap::new() };
    let path = format!(r"{CURRENT_VERSION}\Explorer\StartupApproved\{list}");
    let Some(key) = open(root, &path, problems) else { return BTreeMap::new() };
    match key.values() {
        // Windows does not distinguish capital letters in the names.
        Ok(values) => values.map(|(name, value)| (name.to_lowercase(), value.to_vec())).collect(),
        Err(error) => {
            problems.push(format!("{path}: {error}"));
            BTreeMap::new()
        }
    }
}

fn state(approvals: &mut BTreeMap<String, Vec<u8>>, name: &str) -> String {
    format!("{:?}", Approval::of(approvals.remove(&name.to_lowercase()).as_deref()))
}

fn registry(problems: &mut Vec<String>) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (place, root, version, key, list) in [
        ("user", CURRENT_USER, CURRENT_VERSION, "Run", Some("Run")),
        ("PC", LOCAL_MACHINE, CURRENT_VERSION, "Run", Some("Run")),
        ("PC 32 bit", LOCAL_MACHINE, CURRENT_VERSION_32, "Run", Some("Run32")),
        ("user once", CURRENT_USER, CURRENT_VERSION, "RunOnce", None),
        ("PC once", LOCAL_MACHINE, CURRENT_VERSION, "RunOnce", None),
        ("PC 32 bit once", LOCAL_MACHINE, CURRENT_VERSION_32, "RunOnce", None),
        ("user policy", CURRENT_USER, CURRENT_VERSION, r"Policies\Explorer\Run", None),
        ("PC policy", LOCAL_MACHINE, CURRENT_VERSION, r"Policies\Explorer\Run", None),
    ] {
        let path = format!(r"{version}\{key}");
        let mut approvals = approvals(root, list, problems);
        let Some(key) = open(root, &path, problems) else { continue };
        let values = match key.values() {
            Ok(values) => values,
            Err(error) => {
                problems.push(format!("{path}: {error}"));
                continue;
            }
        };
        for (name, value) in values {
            let runs = match value.ty() {
                Type::String | Type::ExpandString => String::from_utf16_lossy(value.as_wide()),
                other => format!("({other:?})"),
            };
            let runs = runs.trim_end_matches('\0').to_string();
            entries.push(Entry { place, state: state(&mut approvals, &name), name, runs });
        }
        if !approvals.is_empty() {
            println!("  left behind by entries that are gone, {place}: {}", approvals.len());
        }
    }
    entries
}

fn folders(problems: &mut Vec<String>) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (place, root, folder) in [
        ("user folder", CURRENT_USER, FOLDERID_Startup),
        ("PC folder", LOCAL_MACHINE, FOLDERID_CommonStartup),
    ] {
        let mut approvals = approvals(root, Some("StartupFolder"), problems);
        let files = known_folder(&folder).map_err(|error| error.to_string());
        let files = match files.and_then(|path| fs::read_dir(path).map_err(|error| error.to_string())) {
            Ok(files) => files,
            Err(error) => {
                problems.push(format!("{place}: {error}"));
                continue;
            }
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let path = file.path();
            let is_link = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"));
            let runs = if is_link {
                target(&path).unwrap_or_else(|error| {
                    problems.push(format!("{name}: {error}"));
                    String::new()
                })
            } else {
                path.to_string_lossy().into_owned()
            };
            entries.push(Entry { place, state: state(&mut approvals, &name), name, runs });
        }
    }
    entries
}

fn known_folder(folder: &GUID) -> Result<PathBuf> {
    // SAFETY: Windows gives a text that ends with a zero and that we have to free, also after an error.
    unsafe {
        let path = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None)?;
        let result = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(result?))
    }
}

/// Reads the file only. `Resolve` is not called: it would look for a missing target, also in the network.
fn target(path: &std::path::Path) -> Result<String> {
    // SAFETY: the buffers are valid until the end of the calls, which are told their length.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?.Load(&HSTRING::from(path), STGM_READ)?;
        let (mut program, mut arguments) = (vec![0; 1024], vec![0; 1024]);
        link.GetPath(&mut program, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        link.GetArguments(&mut arguments)?;
        Ok(format!("{} {}", text(&program), text(&arguments)).trim_end().into())
    }
}

fn text(buffer: &[u16]) -> String {
    String::from_utf16_lossy(buffer.split(|&unit| unit == 0).next().unwrap_or_default())
}

/// What starts is declared by the packages. The registry has only the states, also some left behind by older versions.
fn packages(costs: &mut Costs, problems: &mut Vec<String>) -> Vec<Entry> {
    let list = || PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new());
    let all: Vec<Package> =
        match costs.measure("packages: list", || list().map(|all| all.into_iter().collect())) {
            Ok(all) => all,
            Err(error) => {
                problems.push(format!("packages: {error}"));
                return Vec::new();
            }
        };
    let mut entries = Vec::new();
    let mut declared = Vec::new();
    for package in &all {
        let tasks = match costs.measure("packages: manifest", || manifest(package)) {
            Ok(text) => startup_tasks(&text),
            Err(error) => {
                let name = package.Id().and_then(|id| id.FullName()).map(|name| name.to_string_lossy());
                problems.push(format!("manifest of {}: {error}", name.unwrap_or_default()));
                continue;
            }
        };
        if tasks.is_empty() {
            continue;
        }
        let about = costs.measure("packages: name and signature", || about(package));
        let family = package.Id().and_then(|id| id.FamilyName()).map(|name| name.to_string_lossy());
        for task in tasks {
            let state = match &family {
                Ok(family) => costs.measure("packages: state", || package_state(family, &task)),
                Err(_) => "Unknown".into(),
            };
            declared.push(format!(r"{}\{task}", family.as_deref().unwrap_or_default()).to_lowercase());
            entries.push(Entry { place: "package", name: about.clone(), state, runs: task });
        }
    }
    println!("  {} packages", all.len());
    for state in all_package_states(problems) {
        if !declared.contains(&state.to_lowercase()) {
            println!("  state of something that is not declared any more: {state}");
        }
    }
    entries
}

/// The `TaskId` of each `StartupTask` in a manifest. Good enough for a measurement: the app will read it as XML.
fn startup_tasks(manifest: &str) -> Vec<String> {
    let elements = manifest.split('<').filter(|element| {
        let name = element.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or_default();
        name.rsplit(':').next() == Some("StartupTask")
    });
    elements
        .filter_map(|element| Some(element.split_once("TaskId=\"")?.1.split_once('"')?.0.into()))
        .collect()
}

fn package_state(family: &str, task: &str) -> String {
    match CURRENT_USER.open(format!(r"{PACKAGES}\{family}\{task}")).and_then(|key| key.get_u32("State")) {
        Ok(0) => "Off".into(),
        Ok(1) => "Off by the user".into(),
        Ok(2) => "On".into(),
        Ok(3) => "Off by policy".into(),
        Ok(4) => "On by policy".into(),
        Ok(other) => format!("Unknown {other}"),
        Err(error) if error.code().0 == FILE_NOT_FOUND => "No state".into(),
        Err(error) => format!("Unknown ({error})"),
    }
}

/// Only to compare.
fn all_package_states(problems: &mut Vec<String>) -> Vec<String> {
    let Some(key) = open(CURRENT_USER, PACKAGES, problems) else { return Vec::new() };
    let Ok(families) = key.keys() else { return Vec::new() };
    let mut states = Vec::new();
    for family in families {
        let Ok(package) = key.open(&family) else { continue };
        let Ok(tasks) = package.keys() else { continue };
        states.extend(
            tasks
                .filter(|task| package.open(task).is_ok_and(|task| task.get_u32("State").is_ok()))
                .map(|task| format!(r"{family}\{task}")),
        );
    }
    states
}

fn manifest(package: &Package) -> Result<String> {
    let path = PathBuf::from(package.InstalledPath()?.to_string_lossy()).join("AppxManifest.xml");
    Ok(String::from_utf8_lossy(&fs::read(path)?).into_owned())
}

fn about(package: &Package) -> String {
    let name = package.DisplayName().map(|name| name.to_string_lossy()).unwrap_or_default();
    let publisher = package.PublisherDisplayName().map(|name| name.to_string_lossy()).unwrap_or_default();
    let signature = match package.SignatureKind() {
        Ok(PackageSignatureKind::System) => "System",
        Ok(PackageSignatureKind::Store) => "Store",
        Ok(PackageSignatureKind::Enterprise) => "Enterprise",
        Ok(PackageSignatureKind::Developer) => "Developer",
        Ok(_) => "None",
        Err(_) => "?",
    };
    format!("{name} [{publisher}, {signature}]")
}

#[cfg(test)]
mod tests {
    use super::{Approval, startup_tasks};

    #[test]
    fn the_lowest_bit_turns_an_entry_off() {
        let value = |kind: u8| [&[kind, 0, 0, 0][..], &[7; 8]].concat();
        for (kind, expected) in [(0, Approval::On), (2, Approval::On), (4, Approval::On), (6, Approval::On)] {
            assert_eq!(Approval::of(Some(&value(kind))), expected);
            assert_eq!(Approval::of(Some(&value(kind + 1))), Approval::Off);
        }
        assert_eq!(Approval::of(None), Approval::On);
    }

    #[test]
    fn what_is_not_recognized_is_not_guessed() {
        for value in [&[][..], &[3], &[3; 12], &[8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[2, 0, 0, 0]] {
            assert_eq!(Approval::of(Some(value)), Approval::Unknown);
        }
    }

    #[test]
    fn the_startup_tasks_of_a_manifest() {
        let manifest = r#"<desktop:Extension Category="windows.startupTask" Executable="a.exe">
            <desktop:StartupTask TaskId="First" Enabled="true" DisplayName="A" /></desktop:Extension>
            <uap5:StartupTask Enabled="false" TaskId="Second"/><Other TaskId="Third" />"#;
        assert_eq!(startup_tasks(manifest), ["First", "Second"]);
        assert!(startup_tasks("").is_empty());
    }
}
