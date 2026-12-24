//! Reads and changes the scheduled tasks through the Task Scheduler.

#![allow(unsafe_code)] // it exists to call Windows directly

mod definition;

use rsvc_core::{
    model::{LastResult, TaskDefinition, TaskPath, TaskState, TaskStatus},
    source::{SourceError, TaskControl, TaskSource, UnreadableFolder},
    time::LocalTime,
};
use rsvc_platform::{
    account::account_name,
    clock::utc_offset,
    error::{message, source_error},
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
}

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
}

impl WindowsTasks {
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
        let mut definition = definition::parse(&string(&xml), resolve, &utc_offset)?;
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
