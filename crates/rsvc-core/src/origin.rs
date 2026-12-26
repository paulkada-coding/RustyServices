//! Decides who made an entry from the files it runs. It never trusts what the entry says about itself.
//!
//! The answer matters because "Hide Windows" hides what belongs to Windows: when something is not certain, the entry
//! must not be called that.

use crate::{
    command::{self, Host},
    model::{Action, Origin, Provenance, ServiceName, TaskPath},
    source::{Problem, SourceError},
    startup::StartupPlace,
};

type Answer<T> = Result<T, SourceError>;

/// What has to be asked to Windows.
pub trait Lookup {
    /// Replaces `%SystemRoot%` and the like.
    fn expand(&self, text: &str) -> String;
    /// The complete path of a file that exists. A name alone is looked for in the folders of Windows.
    fn locate(&self, file: &str) -> Answer<String>;
    /// Never `Through`.
    fn signer(&mut self, path: &str) -> Answer<Origin>;
    fn registry(&self, root: Root, key: &str, value: &str) -> Answer<Option<String>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    Machine,
    User,
}

pub fn service(lookup: &mut impl Lookup, name: &ServiceName, command: &str) -> Answer<Provenance> {
    let command = lookup.expand(command);
    let (program, arguments) = command::split(&command, &|path| lookup.locate(path).is_ok());
    let mut result = run(lookup, &program, &arguments)?;
    // The service itself can be a library, and the program only its host.
    let is_svchost =
        command::file_name(&result.program).to_ascii_lowercase().trim_end_matches(".exe") == "svchost";
    match library(lookup, &name.0)? {
        Some(library) => {
            let path = lookup.locate(&lookup.expand(&library))?;
            result.add(lookup.signer(&path)?, path);
        }
        None if is_svchost || result.more && result.found.origin == Origin::Windows => result.pass_through(),
        None => {}
    }
    Ok(result.found)
}

fn library(lookup: &impl Lookup, name: &str) -> Answer<Option<String>> {
    let read = |name: &str| {
        let key = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
        match lookup.registry(Root::Machine, &format!(r"{key}\Parameters"), "ServiceDll")? {
            Some(library) => Ok(Some(library)),
            None => lookup.registry(Root::Machine, &key, "ServiceDll"),
        }
    };
    if let Some(library) = read(name)? {
        return Ok(Some(library));
    }
    // `CDPUserSvc_1a2b3c` is the copy of `CDPUserSvc` made for a user who signed in.
    match name.rsplit_once('_') {
        Some((model, copy)) if !copy.is_empty() && copy.chars().all(|c| c.is_ascii_hexdigit()) => read(model),
        _ => Ok(None),
    }
}

pub fn task(lookup: &mut impl Lookup, path: &TaskPath, actions: &[Action]) -> Answer<Provenance> {
    // Only an administrator can write there. Elsewhere, anybody can make a task that runs a program of Windows.
    let is_in_windows_folder = path.0.to_lowercase().starts_with(r"\microsoft\windows\");
    let mut worst: Option<Provenance> = None;
    for action in actions {
        let found = match action {
            Action::Program { command, arguments } => {
                let program = lookup.expand(command);
                let arguments = lookup.expand(arguments);
                let mut result = run(lookup, program.trim().trim_matches('"'), &arguments)?;
                if !is_in_windows_folder && result.found.origin == Origin::Windows {
                    result.pass_through();
                }
                result.found
            }
            Action::Component { class } => component(lookup, class)?,
            Action::Retired(kind) => {
                Provenance { origin: Origin::Through(kind.as_str().into()), file: "".into() }
            }
        };
        if worst.as_ref().is_none_or(|worst| found.origin < worst.origin) {
            worst = Some(found);
        }
    }
    worst.ok_or_else(|| failure("The task has no action."))
}

/// What starts when the user signs in: a program or a document, with its arguments.
pub fn startup(lookup: &mut impl Lookup, place: StartupPlace, command: &str) -> Answer<Provenance> {
    let command = lookup.expand(command);
    let (program, arguments) = command::split(&command, &|path| lookup.locate(path).is_ok());
    let mut result = run(lookup, &program, &arguments)?;
    let name = result.program.to_ascii_lowercase();
    if ![".exe", ".com", ".scr"].iter().any(|extension| name.ends_with(extension)) {
        // It is opened by another program, which the user chooses.
        let file = command::file_name(&result.program).into();
        result.found = Provenance { origin: Origin::Through(file), file: result.program.as_str().into() };
    } else if result.found.origin == Origin::Windows
        && (!place.is_for_everyone() || !arguments.trim().is_empty())
    {
        // Any program can write among those of the user, and any installer among the others: a program of Windows can be
        // made to do something else.
        result.pass_through();
    }
    Ok(result.found)
}

/// Code registered under an identifier. The registration of the user comes before that of the PC, but which of the two
/// is used depends on the account of the task: both have to be good.
fn component(lookup: &mut impl Lookup, class: &str) -> Answer<Provenance> {
    let class = class.trim();
    if class.is_empty() || !class.chars().all(|c| c.is_ascii_hexdigit() || "{}-".contains(c)) {
        return Err(failure("The identifier of the component is not valid."));
    }
    let mut worst: Option<Provenance> = None;
    for root in [Root::User, Root::Machine] {
        let key = format!(r"Software\Classes\CLSID\{class}");
        let mut found = if let Some(library) = lookup.registry(root, &format!(r"{key}\InprocServer32"), "")? {
            let library = lookup.expand(&library);
            let path = lookup.locate(library.trim().trim_matches('"'))?;
            let mut result = Run::new(lookup.signer(&path)?, path);
            // The hosts of .NET and of scripts: the code is elsewhere.
            let name = command::file_name(&result.program).to_ascii_lowercase();
            if ["mscoree.dll", "scrobj.dll"].contains(&name.as_str()) {
                result.pass_through();
            }
            result.found
        } else if let Some(command) = lookup.registry(root, &format!(r"{key}\LocalServer32"), "")? {
            let command = lookup.expand(&command);
            let (program, arguments) = command::split(&command, &|path| lookup.locate(path).is_ok());
            run(lookup, &program, &arguments)?.found
        } else if let Some(name) = hosting_service(lookup, root, &key)? {
            let key = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
            let command = lookup.registry(Root::Machine, &key, "ImagePath")?;
            service(lookup, &ServiceName(name.into()), &command.unwrap_or_default())?
        } else {
            continue;
        };
        // Any program can register a component for its user, and choose what a library of Windows does with it.
        if root == Root::User && found.origin == Origin::Windows {
            found.origin = Origin::Through(command::file_name(&found.file).into());
        }
        if worst.as_ref().is_none_or(|worst| found.origin < worst.origin) {
            worst = Some(found);
        }
    }
    worst.ok_or_else(|| failure("The component is not registered in a way this app understands."))
}

/// Some components run inside a service that is always there.
fn hosting_service(lookup: &impl Lookup, root: Root, class_key: &str) -> Answer<Option<String>> {
    let Some(application) = lookup.registry(root, class_key, "AppID")? else {
        return Ok(None);
    };
    lookup.registry(root, &format!(r"Software\Classes\AppID\{}", application.trim()), "LocalService")
}

struct Run {
    program: String,
    found: Provenance,
    /// It received arguments that are neither options nor files.
    more: bool,
}

impl Run {
    fn new(origin: Origin, program: String) -> Self {
        Self { found: Provenance { origin, file: program.as_str().into() }, program, more: false }
    }

    /// The least known of the files decides.
    fn add(&mut self, origin: Origin, file: String) {
        if origin <= self.found.origin {
            self.found = Provenance { origin, file: file.into() };
        }
    }

    fn pass_through(&mut self) {
        let name = command::file_name(&self.program).into();
        self.add(Origin::Through(name), self.program.clone());
    }
}

fn run(lookup: &mut impl Lookup, program: &str, arguments: &str) -> Answer<Run> {
    let target = command::target(program, arguments);
    let path = lookup.locate(&target.program)?;
    let mut result = Run::new(lookup.signer(&path)?, path);
    result.more = target.more;
    if target.host == Host::Shell || target.host == Host::Launcher && (target.more || target.files.is_empty())
    {
        result.pass_through();
    }
    for file in &target.files {
        match lookup.locate(file).and_then(|path| Ok((lookup.signer(&path)?, path))) {
            Ok((origin, path)) => result.add(origin, path),
            // Only an entry that would otherwise be called Windows needs every file to be known.
            Err(error) if result.found.origin == Origin::Windows => return Err(error),
            Err(_) => {}
        }
    }
    Ok(result)
}

fn failure(message: &str) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// An invented PC: the files with their signer, and the registry.
    #[derive(Default)]
    struct Pc {
        files: HashMap<String, Origin>,
        registry: HashMap<String, String>,
        denied: Option<&'static str>,
    }

    impl Lookup for Pc {
        fn expand(&self, text: &str) -> String {
            text.replace("%windir%", r"C:\Windows")
        }

        fn locate(&self, file: &str) -> Answer<String> {
            let paths = [file.to_lowercase(), format!(r"c:\windows\system32\{}", file.to_lowercase())];
            paths.into_iter().find(|path| self.files.contains_key(path)).ok_or(SourceError::NotFound)
        }

        fn signer(&mut self, path: &str) -> Answer<Origin> {
            Ok(self.files[path].clone())
        }

        fn registry(&self, root: Root, key: &str, value: &str) -> Answer<Option<String>> {
            if self.denied.is_some_and(|denied| key.contains(denied)) {
                return Err(SourceError::Denied);
            }
            Ok(self.registry.get(&format!(r"{root:?}\{key}\{value}")).cloned())
        }
    }

    fn contoso() -> Origin {
        Origin::ThirdParty("Contoso".into())
    }

    fn pc() -> Pc {
        let system = [
            "svchost.exe",
            "good.dll",
            "rundll32.exe",
            "cmd.exe",
            "sc.exe",
            "lsass.exe",
            "mscoree.dll",
            "tool.exe",
        ];
        let mut pc = Pc::default();
        for name in system {
            pc.files.insert(format!(r"c:\windows\system32\{name}"), Origin::Windows);
        }
        pc.files.insert(r"c:\contoso\app.exe".into(), contoso());
        pc.files.insert(r"c:\contoso\lib.dll".into(), contoso());
        pc.files.insert(r"c:\contoso\run.bat".into(), Origin::Unsigned);
        pc
    }

    fn with_library(name: &str, library: &str) -> Pc {
        let mut pc = pc();
        let key = format!(r"Machine\SYSTEM\CurrentControlSet\Services\{name}\Parameters\ServiceDll");
        pc.registry.insert(key, library.into());
        pc
    }

    fn origin_of_service(pc: &mut Pc, name: &str, command: &str) -> Answer<Origin> {
        service(pc, &ServiceName(name.into()), command).map(|found| found.origin)
    }

    const SVCHOST: &str = r"%windir%\system32\svchost.exe -k netsvcs -p";

    #[test]
    fn a_library_hosted_by_windows_belongs_to_who_made_the_library() {
        let mut pc = with_library("Good", r"%windir%\system32\good.dll");
        let found = service(&mut pc, &ServiceName("Good".into()), SVCHOST).unwrap();
        assert_eq!(
            found,
            Provenance { origin: Origin::Windows, file: r"c:\windows\system32\good.dll".into() }
        );
        let mut pc = with_library("Theirs", r"C:\Contoso\lib.dll");
        assert_eq!(origin_of_service(&mut pc, "Theirs", SVCHOST), Ok(contoso()));
    }

    #[test]
    fn an_unknown_library_is_never_windows() {
        assert_eq!(origin_of_service(&mut pc(), "X", SVCHOST), Ok(Origin::Through("svchost.exe".into())));
        let mut missing = with_library("X", r"C:\gone.dll");
        assert_eq!(origin_of_service(&mut missing, "X", SVCHOST), Err(SourceError::NotFound));
        let mut denied = Pc { denied: Some(r"\X"), ..pc() };
        assert_eq!(origin_of_service(&mut denied, "X", SVCHOST), Err(SourceError::Denied));
    }

    #[test]
    fn services_made_for_one_user_have_the_library_of_their_model() {
        let mut pc = with_library("UserSvc", "good.dll");
        assert_eq!(origin_of_service(&mut pc, "UserSvc_1a2B", SVCHOST), Ok(Origin::Windows));
        assert_eq!(
            origin_of_service(&mut pc, "UserSvc_other", SVCHOST),
            Ok(Origin::Through("svchost.exe".into()))
        );
    }

    #[test]
    fn services_that_are_programs() {
        assert_eq!(origin_of_service(&mut pc(), "A", r#""C:\Contoso\app.exe" run"#), Ok(contoso()));
        assert_eq!(origin_of_service(&mut pc(), "A", r"%windir%\system32\lsass.exe"), Ok(Origin::Windows));
        let through = Ok(Origin::Through("tool.exe".into()));
        assert_eq!(origin_of_service(&mut pc(), "A", "tool.exe something"), through);
        assert_eq!(origin_of_service(&mut pc(), "A", r"C:\gone.exe"), Err(SourceError::NotFound));
    }

    fn origin_of_task(pc: &mut Pc, path: &str, command: &str, arguments: &str) -> Answer<Origin> {
        let action = Action::Program { command: command.into(), arguments: arguments.into() };
        task(pc, &TaskPath(path.into()), &[action]).map(|found| found.origin)
    }

    const INSIDE: &str = r"\Microsoft\Windows\Example\Task";

    #[test]
    fn a_program_of_windows_does_not_make_a_task_of_windows() {
        let mut pc = pc();
        assert_eq!(origin_of_task(&mut pc, INSIDE, "sc.exe", "start w32time"), Ok(Origin::Windows));
        for path in [r"\Updater", r"\Microsoft\WindowsUpdater\Task", r"\Contoso\Microsoft\Windows\Task"] {
            assert_eq!(
                origin_of_task(&mut pc, path, "sc.exe", "start X"),
                Ok(Origin::Through("sc.exe".into()))
            );
        }
        assert_eq!(origin_of_task(&mut pc, r"\Updater", r#""C:\Contoso\app.exe""#, "/u"), Ok(contoso()));
    }

    #[test]
    fn what_a_launcher_runs_decides() {
        let mut pc = pc();
        let mut rundll =
            |arguments| origin_of_task(&mut pc, INSIDE, r"%windir%\system32\rundll32.exe", arguments);
        assert_eq!(rundll("good.dll,Run"), Ok(Origin::Windows));
        assert_eq!(rundll(r"C:\Contoso\lib.dll,Run"), Ok(contoso()));
        assert_eq!(rundll(""), Ok(Origin::Through("rundll32.exe".into())));
        assert_eq!(rundll("good.dll,Run something"), Ok(Origin::Through("rundll32.exe".into())));
        assert_eq!(rundll("gone.dll,Run"), Err(SourceError::NotFound));
        let mut cmd = |arguments| origin_of_task(&mut pc, INSIDE, "cmd.exe", arguments);
        assert_eq!(cmd("/c good.dll"), Ok(Origin::Through("cmd.exe".into())));
        assert_eq!(cmd(r"/c C:\Contoso\run.bat"), Ok(Origin::Unsigned));
        assert_eq!(cmd("/c gone.exe"), Ok(Origin::Through("cmd.exe".into())));
        assert_eq!(origin_of_task(&mut pc, INSIDE, "tool.exe", r"--run=C:\Contoso\app.exe"), Ok(contoso()));
    }

    #[test]
    fn a_startup_app_is_of_windows_only_if_nobody_could_have_made_it_do_something_else() {
        let origin = |place, command: &str| startup(&mut pc(), place, command).map(|found| found.origin);
        let through = |name: &str| Ok(Origin::Through(name.into()));
        assert_eq!(origin(StartupPlace::PcRun, r"%windir%\system32\tool.exe"), Ok(Origin::Windows));
        assert_eq!(origin(StartupPlace::PcRun, r"%windir%\system32\tool.exe /x"), through("tool.exe"));
        assert_eq!(origin(StartupPlace::UserRun, r"%windir%\system32\tool.exe"), through("tool.exe"));
        assert_eq!(origin(StartupPlace::UserRun, r"C:\Contoso\app.exe --hidden"), Ok(contoso()));
        assert_eq!(origin(StartupPlace::PcFolder, r"C:\Contoso\run.bat"), through("run.bat"));
        assert_eq!(origin(StartupPlace::PcRun, r"C:\Contoso\gone.exe"), Err(SourceError::NotFound));
    }

    #[test]
    fn the_least_known_action_decides() {
        let program = |command: &str| Action::Program { command: command.into(), arguments: String::new() };
        let path = TaskPath(INSIDE.into());
        let actions = [program("tool.exe"), program(r"C:\Contoso\app.exe"), program("tool.exe")];
        assert_eq!(task(&mut pc(), &path, &actions).unwrap().origin, contoso());
        assert!(task(&mut pc(), &path, &[]).is_err());
        assert!(task(&mut pc(), &path, &[program("tool.exe"), program("gone.exe")]).is_err());
    }

    #[test]
    fn components() {
        let class = "{01234567-89AB-CDEF-0123-456789ABCDEF}";
        let mut pc = pc();
        let mut origin = |registry: &[(&str, &str)]| {
            let entry = |(place, value): &(&str, &str)| {
                let (root, server) = place.split_once(' ').unwrap();
                (format!(r"{root}\Software\Classes\CLSID\{class}\{server}\"), (*value).to_owned())
            };
            pc.registry = registry.iter().map(entry).collect();
            let action = Action::Component { class: class.into() };
            task(&mut pc, &TaskPath(r"\Any".into()), &[action]).map(|found| found.origin)
        };
        let good = ("Machine InprocServer32", "good.dll");
        assert_eq!(origin(&[good]), Ok(Origin::Windows));
        assert_eq!(origin(&[good, ("User InprocServer32", r"C:\Contoso\lib.dll")]), Ok(contoso()));
        let through = Ok(Origin::Through("good.dll".into()));
        assert_eq!(origin(&[good, ("User InprocServer32", "good.dll")]), through, "anybody can register it");
        assert_eq!(origin(&[("Machine LocalServer32", r#""C:\Contoso\app.exe" -x"#)]), Ok(contoso()));
        let dotnet = Ok(Origin::Through("mscoree.dll".into()));
        assert_eq!(origin(&[("Machine InprocServer32", "mscoree.dll")]), dotnet);
        assert!(origin(&[]).is_err());
        let mut in_service = with_library("Host", r"C:\Contoso\lib.dll");
        for (key, value) in [
            (format!(r"Machine\Software\Classes\CLSID\{class}\AppID"), "{9}"),
            (r"Machine\Software\Classes\AppID\{9}\LocalService".into(), "Host"),
            (r"Machine\SYSTEM\CurrentControlSet\Services\Host\ImagePath".into(), SVCHOST),
        ] {
            in_service.registry.insert(key, value.into());
        }
        let action = Action::Component { class: class.into() };
        let found = task(&mut in_service, &TaskPath(INSIDE.into()), &[action]);
        assert_eq!(found.map(|found| found.origin), Ok(contoso()));
        let action = Action::Component { class: r"..\{0}".into() };
        assert!(task(&mut self::pc(), &TaskPath(INSIDE.into()), &[action]).is_err());
    }
}
