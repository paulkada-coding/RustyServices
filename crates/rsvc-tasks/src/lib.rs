//! Reads and changes the scheduled tasks through the Task Scheduler.

#![allow(unsafe_code)] // it exists to call Windows directly

mod definition;
mod draft;
mod question;
mod write;

pub use question::is_question;

use draft::Accounts;
use rsvc_core::{
    model::{LastResult, TaskDefinition, TaskPath, TaskState, TaskStatus},
    source::{Problem, Safety, SourceError, TaskControl, TaskSource, UnreadableFolder},
    task_draft::{Flaw, Program, RunAs, TaskDraft},
    task_event::{EventQuestion, WatchedLog},
    time::LocalTime,
};
use rsvc_platform::{
    account::{account_name, current_user, find_identifier},
    approval,
    clock::utc_offset,
    error::{message, problem, source_error},
    log_access, safety,
};
use std::marker::PhantomData;
use windows::{
    Win32::{
        Foundation::RPC_E_DISCONNECTED,
        System::{Com::*, TaskScheduler::*, Variant::VARIANT},
        UI::Shell::SHLoadIndirectString,
    },
    core::{BSTR, Error, HRESULT, HSTRING, Result},
};

/// The tasks of this PC that the user is allowed to see. It must stay in the thread that uses it.
#[derive(Default)]
pub struct WindowsTasks {
    connection: Option<Connection>,
    /// The identifier of the user of the app. `None`: not asked yet, it is the one of this process.
    user: Option<String>,
}

/// The part of the permissions that says who can do what (`DACL_SECURITY_INFORMATION`).
const PERMISSIONS: i32 = 4;

struct Connection {
    // Declared before `_com`, so they are released before it.
    root: ITaskFolder,
    scheduler: ITaskService,
    _com: Com,
}

/// Use of COM by the current thread.
struct Com(PhantomData<*const ()>);

impl Com {
    fn new() -> Result<Self> {
        // SAFETY: paired with the call in `drop`, in the same thread, because this type cannot move to another.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: see `new`.
        unsafe { CoUninitialize() };
    }
}

impl Connection {
    fn new() -> Result<Self> {
        let com = Com::new()?;
        let none = VARIANT::default();
        // SAFETY: COM is ready in this thread, and empty values mean this PC and the current user.
        unsafe {
            let scheduler: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            scheduler.Connect(&none, &none, &none, &none)?;
            Ok(Self { root: scheduler.GetFolder(&BSTR::from("\\"))?, scheduler, _com: com })
        }
    }

    fn task(&self, path: &TaskPath) -> Result<IRegisteredTask> {
        // SAFETY: a normal COM call.
        unsafe { self.root.GetTask(&BSTR::from(&*path.0)) }
    }

    fn walk(
        &self,
        folder: &ITaskFolder,
        found: &mut dyn FnMut(TaskPath),
        unreadable: &mut Vec<UnreadableFolder>,
    ) -> Result<()> {
        // SAFETY: normal COM calls. Collections of the Task Scheduler start at 1.
        let (tasks, folders) = unsafe {
            let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0).and_then(|tasks| {
                for ix in 1..=tasks.Count()? {
                    found(TaskPath(string(&tasks.get_Item(&VARIANT::from(ix))?.Path()?).into()));
                }
                Ok(())
            });
            let folders = folder.GetFolders(0).and_then(|children| {
                (1..=children.Count()?)
                    .map(|ix| children.get_Item(&VARIANT::from(ix)))
                    .collect::<Result<Vec<_>>>()
            });
            (tasks, folders)
        };
        let (error, children) = match (tasks, folders) {
            (Ok(()), Ok(children)) => (None, children),
            (Err(error), children) => (Some(error), children.unwrap_or_default()),
            (Ok(()), Err(error)) => (Some(error), Vec::new()),
        };
        if let Some(error) = error {
            if is_disconnected(&error) {
                return Err(error);
            }
            // SAFETY: a normal COM call.
            let path = TaskPath(string(&unsafe { folder.Path()? }).into());
            unreadable.push(UnreadableFolder { path, error: source_error(error) });
        }
        children.iter().try_for_each(|child| self.walk(child, found, unreadable))
    }

    /// The folder of a task, and its name there.
    fn folder<'a>(&self, path: &'a TaskPath) -> Result<(ITaskFolder, &'a str)> {
        let (folder, name) = path.0.rsplit_once('\\').unwrap_or(("", &*path.0));
        let folder = if folder.is_empty() { "\\" } else { folder };
        // SAFETY: a normal COM call.
        Ok((unsafe { self.scheduler.GetFolder(&BSTR::from(folder))? }, name))
    }

    /// `permissions`: `None` leaves those of an existing task as they are; a new one takes those of its folder.
    fn register(
        &self,
        path: &TaskPath,
        xml: &str,
        run_as: RunAs,
        how: TASK_CREATION,
        permissions: Option<&str>,
    ) -> Result<()> {
        let (folder, name) = self.folder(path)?;
        let logon = if run_as.is_service_account() {
            TASK_LOGON_SERVICE_ACCOUNT
        } else {
            TASK_LOGON_INTERACTIVE_TOKEN
        };
        // Windows must not start the task because it was written, nor give rights on it to the account it runs as.
        let flags = how.0 | TASK_IGNORE_REGISTRATION_TRIGGERS.0 | TASK_DONT_ADD_PRINCIPAL_ACE.0;
        let none = VARIANT::default();
        let permissions = permissions.map_or_else(VARIANT::default, VARIANT::from);
        // SAFETY: a normal COM call. Without a user, the one written in the definition counts.
        unsafe {
            let (name, xml) = (BSTR::from(name), BSTR::from(xml));
            folder.RegisterTask(&name, &xml, flags, &none, &none, logon, &permissions).map(|_| ())
        }
    }

    /// The definition, and who can do what with the task.
    fn written(&self, path: &TaskPath) -> Result<(String, String)> {
        // SAFETY: normal COM calls.
        unsafe {
            let task = self.task(path)?;
            Ok((string(&task.Xml()?), string(&task.GetSecurityDescriptor(PERMISSIONS)?)))
        }
    }
}

impl WindowsTasks {
    /// `sid` is the identifier of the user of the app, which can be another one than who runs this program.
    pub fn for_user(sid: String) -> Self {
        Self { connection: None, user: Some(sid) }
    }

    fn user(&mut self) -> std::result::Result<String, SourceError> {
        if let Some(user) = &self.user {
            return Ok(user.clone());
        }
        let user = current_user().map_err(|error| match error.raw_os_error() {
            Some(code) => SourceError::Failed(problem(code as u32)),
            None => write::failure(&error.to_string()),
        })?;
        Ok(self.user.insert(user).clone())
    }

    /// What is not as it should be after an edit.
    fn lost(
        &mut self,
        path: &TaskPath,
        expected: &str,
        permissions: &str,
        to: &TaskDraft,
        accounts: &Accounts,
    ) -> std::result::Result<Option<String>, SourceError> {
        let (xml, found) = self.with(|connection| connection.written(path))?;
        if let Some(part) = write::lost(expected, &xml, to, accounts)? {
            return Ok(Some(part));
        }
        if entries(&found) == entries(permissions) {
            return Ok(None);
        }
        // SAFETY: a normal COM call.
        self.with(|connection| unsafe {
            let flags = TASK_DONT_ADD_PRINCIPAL_ACE.0;
            connection.task(path)?.SetSecurityDescriptor(&BSTR::from(permissions), flags)
        })?;
        let (_, found) = self.with(|connection| connection.written(path))?;
        Ok((entries(&found) != entries(permissions)).then(|| "who can change the task".into()))
    }

    /// Connects if needed. If the connection turns out to be broken, the next call makes a new one.
    fn with<R>(
        &mut self,
        read: impl FnOnce(&Connection) -> Result<R>,
    ) -> std::result::Result<R, SourceError> {
        let connection = match self.connection.take() {
            Some(connection) => connection,
            None => Connection::new().map_err(source_error)?,
        };
        let result = read(&connection);
        if !result.as_ref().is_err_and(is_disconnected) {
            self.connection = Some(connection);
        }
        result.map_err(source_error)
    }
}

impl TaskSource for WindowsTasks {
    fn paths(
        &mut self,
        found: &mut dyn FnMut(TaskPath),
    ) -> std::result::Result<Vec<UnreadableFolder>, SourceError> {
        self.with(|connection| {
            let mut unreadable = Vec::new();
            connection.walk(&connection.root, found, &mut unreadable)?;
            Ok(unreadable)
        })
    }

    fn running(&mut self) -> std::result::Result<Vec<TaskPath>, SourceError> {
        // SAFETY: normal COM calls.
        self.with(|connection| unsafe {
            let tasks = connection.scheduler.GetRunningTasks(TASK_ENUM_HIDDEN.0)?;
            // A task can end while the list is being read: it is simply not running any more.
            Ok((1..=tasks.Count()?)
                .filter_map(|ix| tasks.get_Item(&VARIANT::from(ix)).and_then(|task| task.Path()).ok())
                .map(|path| TaskPath(string(&path).into()))
                .collect())
        })
    }

    fn status(&mut self, path: &TaskPath) -> std::result::Result<TaskStatus, SourceError> {
        // SAFETY: normal COM calls.
        self.with(|connection| unsafe {
            let task = connection.task(path)?;
            Ok(TaskStatus {
                state: match task.State()? {
                    TASK_STATE_DISABLED => TaskState::Disabled,
                    TASK_STATE_QUEUED => TaskState::Queued,
                    TASK_STATE_READY => TaskState::Ready,
                    TASK_STATE_RUNNING => TaskState::Running,
                    _ => TaskState::Unknown,
                },
                last_run: LocalTime::from_ole_date(task.LastRunTime()?),
                last_result: LastResult::from_code(task.LastTaskResult()? as u32, message),
                next_run: LocalTime::from_ole_date(task.NextRunTime()?),
            })
        })
    }

    fn definition(&mut self, path: &TaskPath) -> std::result::Result<TaskDefinition, SourceError> {
        // SAFETY: a normal COM call.
        let xml = self.with(|connection| unsafe { connection.task(path)?.Xml() })?;
        let user = self.user()?;
        let accounts = Accounts { me: &user, find: &find_identifier };
        let mut definition = definition::parse(&string(&xml), resolve, &utc_offset, &accounts)?;
        definition.account = account_name(&definition.account);
        for trigger in &mut definition.triggers {
            trigger.user = trigger.user.as_deref().map(account_name);
        }
        Ok(definition)
    }
}

/// Many tasks can be changed only with administrator rights.
impl TaskControl for WindowsTasks {
    fn set_enabled(&mut self, path: &TaskPath, enabled: bool) -> std::result::Result<(), SourceError> {
        // SAFETY: a normal COM call.
        self.with(|connection| unsafe { connection.task(path)?.SetEnabled(enabled.into()) })
    }

    fn run(&mut self, path: &TaskPath) -> std::result::Result<(), SourceError> {
        // SAFETY: a normal COM call. An empty value means that there are no parameters.
        self.with(|connection| unsafe { connection.task(path)?.Run(&VARIANT::default()).map(|_| ()) })
    }

    fn stop(&mut self, path: &TaskPath) -> std::result::Result<(), SourceError> {
        // SAFETY: a normal COM call. The value is reserved.
        self.with(|connection| unsafe { connection.task(path)?.Stop(0) })
    }

    fn create(&mut self, path: &TaskPath, draft: &TaskDraft) -> std::result::Result<(), SourceError> {
        let user = self.user()?;
        let xml = write::new(draft, &user)?;
        let permissions = draft.run_as.has_full_rights().then(|| only_administrators(&user));
        self.with(|connection| {
            connection.register(path, &xml, draft.run_as, TASK_CREATE, permissions.as_deref())
        })
    }

    fn edit(&mut self, path: &TaskPath, to: &TaskDraft) -> std::result::Result<(), SourceError> {
        let user = self.user()?;
        let accounts = Accounts { me: &user, find: &find_identifier };
        let (before, permissions) = self.with(|connection| connection.written(path))?;
        let after = write::edit(&before, to, &accounts)?;
        if after == before {
            return Ok(());
        }
        self.with(|connection| connection.register(path, &after, to.run_as, TASK_UPDATE, None))?;
        let lost = match self.lost(path, &after, &permissions, to, &accounts) {
            Ok(None) => return Ok(()),
            Ok(Some(part)) => part,
            // Not knowing how it went is not a reason to leave it.
            Err(error) => Problem::from(error).to_string(),
        };
        let back = self.with(|connection| {
            connection.register(path, &before, to.run_as, TASK_UPDATE, Some(&permissions))
        });
        let end = match back {
            Ok(()) => "The previous definition was put back.".to_owned(),
            Err(error) => format!("The previous definition could not be put back: {}", Problem::from(error)),
        };
        Err(write::failure(&format!("Windows did not write everything as it had to ({lost}). {end}")))
    }

    fn delete(&mut self, path: &TaskPath) -> std::result::Result<(), SourceError> {
        self.with(|connection| {
            let (folder, name) = connection.folder(path)?;
            // SAFETY: a normal COM call. The number is reserved.
            unsafe { folder.DeleteTask(&BSTR::from(name), 0) }
        })
    }

    fn restore(&mut self, path: &TaskPath, xml: &str) -> std::result::Result<(), SourceError> {
        let user = self.user()?;
        let accounts = Accounts { me: &user, find: &find_identifier };
        // The text comes from a file that any program of the user can write.
        if !draft::is_ordinary(definition::document(xml)?.root_element(), &accounts) {
            return Err(write::failure("Only a task with the normal rights of its user can be put back."));
        }
        self.with(|connection| connection.register(path, xml, RunAs::Me, TASK_CREATE, None))
    }

    fn safety(&mut self, program: &Program) -> std::result::Result<Safety, SourceError> {
        safety::of(program)
    }

    fn logs(&mut self, question: &EventQuestion) -> std::result::Result<Vec<WatchedLog>, SourceError> {
        let wrong = |flaw: Flaw| write::failure(&flaw.to_string());
        let text = question.text().map_err(wrong)?;
        let names = question::logs(&text).ok_or_else(|| wrong(Flaw::WrongQuestion))?;
        let logs = names
            .into_iter()
            .map(|name| Ok(WatchedLog { writers: log_access::writers(&name)?, name }))
            .collect::<std::result::Result<_, SourceError>>()?;
        log_access::check_question(&text)?;
        Ok(logs)
    }

    fn confirm(&mut self, question: &str) -> bool {
        approval::confirm(question)
    }

    fn user_name(&mut self) -> String {
        self.user().map_or_else(|_| "a user that is not known".into(), |user| account_name(&user))
    }
}

/// Who can do what, from permissions such as `D:AI(A;ID;FA;;;BA)`. Whether they come from the folder does not count: writing
/// them again can change only that.
fn entries(permissions: &str) -> Vec<String> {
    let entry = |text: &str| {
        let fields = text.trim_end_matches(')').split(';').enumerate();
        let fields = fields.map(|(ix, field)| if ix == 1 { field.replace("ID", "") } else { field.into() });
        fields.collect::<Vec<String>>().join(";")
    };
    let mut entries: Vec<String> = permissions.split('(').skip(1).map(entry).collect();
    entries.sort_unstable();
    entries
}

/// Who can do what with a task with full rights. Its user can only read it: otherwise a program without administrator
/// rights could change what it runs. The owner has to be said too, because an owner can change the rest.
fn only_administrators(user: &str) -> String {
    format!("O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;{user})")
}

fn is_disconnected(error: &Error) -> bool {
    const SERVER_UNAVAILABLE: HRESULT = HRESULT(0x8007_06BA_u32 as i32);
    const CALL_FAILED: HRESULT = HRESULT(0x8007_06BE_u32 as i32);
    [SERVER_UNAVAILABLE, CALL_FAILED, RPC_E_DISCONNECTED].contains(&error.code())
}

fn string(text: &BSTR) -> String {
    String::from_utf16_lossy(text)
}

/// Many tasks of Windows do not contain their description, but the place where it can be read in the language of
/// the user: `$(@%SystemRoot%\system32\a.dll,-1)`. If it cannot be read, the reference is shown as it is.
fn resolve(text: &str) -> String {
    let Some(reference) = local_reference(text) else {
        return text.into();
    };
    let mut buffer = [0u16; 2048];
    // SAFETY: the text and the buffer are valid until the end of the call. The library is opened only as data.
    match unsafe { SHLoadIndirectString(&HSTRING::from(reference), &mut buffer, None) } {
        Ok(()) => {
            let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
            String::from_utf16_lossy(&buffer[..length])
        }
        Err(_) => text.into(),
    }
}

/// Whoever creates a task chooses this text. A path on the network is refused: just looking at the list would
/// contact another computer and identify the user to it.
fn local_reference(text: &str) -> Option<&str> {
    let reference = text.trim().strip_prefix("$(")?.strip_suffix(')')?;
    let path = reference.strip_prefix('@')?;
    (!path.starts_with(['\\', '/'])).then_some(reference)
}

/// They only read, so they are safe on any PC.
#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::task_draft::TaskOptions;
    use std::collections::BTreeMap;

    fn all(source: &mut WindowsTasks) -> Vec<TaskPath> {
        let mut paths = Vec::new();
        let unreadable = source.paths(&mut |path| paths.push(path)).unwrap();
        println!("unreadable folders: {unreadable:?}");
        paths
    }

    #[test]
    fn the_real_tasks_can_be_read() {
        let mut source = WindowsTasks::default();
        let paths = all(&mut source);
        assert!(paths.len() > 20, "{} tasks", paths.len());
        assert!(paths.iter().all(|path| path.0.starts_with('\\') && !path.name().is_empty()));
        let read = paths
            .iter()
            .filter(|path| source.status(path).is_ok() && source.definition(path).is_ok())
            .count();
        assert!(read * 10 > paths.len() * 9, "only {read} of {} could be read", paths.len());
        source.running().unwrap();
        let descriptions: Vec<String> =
            paths.iter().filter_map(|path| Some(source.definition(path).ok()?.description)).collect();
        let references = descriptions.iter().filter(|text| text.starts_with("$(")).count();
        println!("{references} of {} descriptions are still references", descriptions.len());
        assert!(references * 10 < descriptions.len(), "{references} descriptions are still references");
    }

    #[test]
    fn a_task_that_does_not_exist() {
        let path = TaskPath("\\rsvc-no-such-task".into());
        let mut source = WindowsTasks::default();
        assert_eq!(source.status(&path), Err(SourceError::NotFound));
        // The only path for which it is safe to call these on a real PC. The rest is tested in a virtual machine.
        assert_eq!(source.set_enabled(&path, false), Err(SourceError::NotFound));
        assert_eq!(source.run(&path), Err(SourceError::NotFound));
        assert_eq!(source.stop(&path), Err(SourceError::NotFound));
        assert_eq!(source.delete(&path), Err(SourceError::NotFound));
        assert_eq!(source.edit(&path, &draft()), Err(SourceError::NotFound));
        // It is refused before asking anything to Windows.
        let mut wrong = draft();
        wrong.program.arguments = "\0".into();
        assert!(matches!(source.create(&path, &wrong), Err(SourceError::Failed(_))));
        let xml = write::new(&TaskDraft { run_as: RunAs::System, ..draft() }, "S-1-5-21-1").unwrap();
        assert!(matches!(source.restore(&path, &xml), Err(SourceError::Failed(_))));
        assert_eq!(source.status(&path), Err(SourceError::NotFound));
    }

    fn draft() -> TaskDraft {
        TaskDraft {
            description: String::new(),
            enabled: false,
            run_as: RunAs::Me,
            starts: Vec::new(),
            program: Program { command: "rsvc-no-such-program".into(), ..Program::default() },
            options: TaskOptions::default(),
        }
    }

    /// Each has either a draft or a reason, and a draft that says the same changes nothing.
    #[test]
    fn the_real_tasks_can_be_understood() {
        let mut source = WindowsTasks::default();
        let user = source.user().unwrap();
        let accounts = Accounts { me: &user, find: &find_identifier };
        let (mut drafts, mut ordinary, mut reasons) = (0, 0, BTreeMap::new());
        for path in all(&mut source) {
            let Ok(task) = source.definition(&path) else { continue };
            ordinary += u32::from(task.is_ordinary);
            match &task.draft {
                Ok(draft) => {
                    drafts += 1;
                    assert_eq!(write::edit(&task.xml, draft, &accounts).as_deref(), Ok(&*task.xml));
                    assert_eq!(task.is_ordinary, draft.run_as == RunAs::Me);
                    // The rest of the text has to survive a real change.
                    let other = TaskDraft { enabled: !draft.enabled, starts: Vec::new(), ..draft.clone() };
                    write::edit(&task.xml, &other, &accounts).unwrap();
                }
                Err(reason) => *reasons.entry(format!("{reason:?}")).or_insert(0) += 1,
            }
        }
        // Numbers only: the names of the tasks say something about the user.
        println!("{drafts} drafts, {ordinary} ordinary, the others: {reasons:?}");
    }

    #[test]
    fn the_same_permissions_written_in_two_ways() {
        let before = "D:AI(A;ID;FA;;;BA)(A;;FR;;;S-1-5-21-1)";
        assert_eq!(entries(before), entries("D:(A;;FR;;;S-1-5-21-1)(A;;FA;;;BA)"));
        for other in ["D:AI(A;ID;FA;;;BA)", "D:AI(A;ID;FA;;;BA)(A;;FA;;;S-1-5-21-1)", ""] {
            assert_ne!(entries(before), entries(other), "{other}");
        }
        assert_eq!(entries(&only_administrators("S-1-5-21-1")).len(), 3);
    }

    #[test]
    fn texts_kept_in_libraries() {
        assert_eq!(resolve("Plain text"), "Plain text");
        let resolved = resolve(r"$(@%SystemRoot%\system32\shell32.dll,-8964)");
        assert!(!resolved.is_empty() && !resolved.contains("shell32"), "{resolved}");
        let missing = r"$(@%SystemRoot%\system32\rsvc-no-such.dll,-1)";
        assert_eq!(resolve(missing), missing);
    }

    #[test]
    fn network_paths_are_never_opened() {
        assert_eq!(local_reference(r"$(@\\server\share\a.dll,-1)"), None);
        assert_eq!(local_reference("$(@//server/share/a.dll,-1)"), None);
        assert_eq!(local_reference(r"$(@C:\a.dll,-1)"), Some(r"@C:\a.dll,-1"));
    }
}
