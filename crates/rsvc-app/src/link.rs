//! What connects the window to the engine. The tests replace it with invented data.

use async_channel::Receiver;
use rsvc_core::update::{Package, Reply, Seal};
use rsvc_core::{
    model::Snapshot,
    registry::remembered::Remembered,
    source::{Problem, SourceError},
};
use rsvc_engine::{
    Engine, LogAnswer, LogJob, LogReader, LogRequest, LogUpdate, LogWorker, Request, Router, Sources, Timing,
    history::HistoryFile,
    registry::{Answer as RegistryAnswer, Ask as RegistryAsk, Reader},
    registry_long::{Job as RegistryJob, Long, LongAnswer, LongSource, PrintTarget},
    registry_remembered::{RememberedCommand, RememberedEvent, RememberedFile, RememberedStore},
    updates::{self, Ask, Rhythm, UpdateSource, Updates},
};
use rsvc_events::{change::WindowsLogStates, library::Shelves, work::WindowsLogWork};
use rsvc_platform::{
    browser::{self, Page},
    helper::Helper,
    print::{self as platform_print, Printer},
    registry::{WindowsRegistry, local_file_time, to_code_page},
    replacement::{self, Consoles, Replacement},
    update::{self, WindowsUpdates},
};
use rsvc_tasks::WindowsTasks;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, OnceLock},
};

/// Reading several tasks at the same time takes about half the time; more than this gains little
/// (`docs/windows-apis.md`). One of them is busy with the names at first.
const TASK_WORKERS: usize = 3;

/// Reads whether the app opens in place of the Windows consoles, after changing it if the argument says which. It may wait
/// for the user.
pub type Replace = Arc<dyn Fn(Option<Consoles>) -> Result<Replacement, Problem> + Send + Sync>;

/// One independent set of Registry channels backed by its own `Reader` and `Long` workers.
pub struct RegistryLink {
    pub answers: Receiver<RegistryAnswer>,
    /// Never waits.
    pub ask: Rc<dyn Fn(RegistryAsk)>,
    pub long_answers: Receiver<LongAnswer>,
    /// Never waits.
    pub ask_long: Rc<dyn Fn(RegistryJob)>,
}

/// The long or occasional work of the tab "Event logs": views, saved logs, saving, summary.
pub struct LogWorkLink {
    pub answers: Receiver<LogAnswer>,
    /// Never waits.
    pub ask: Rc<dyn Fn(LogJob)>,
}

impl LogWorkLink {
    fn to_windows() -> Self {
        let folder =
            |name| Path::new(&std::env::var_os(name).unwrap_or_default()).join(r"Microsoft\Event Viewer");
        let shelves =
            Shelves { user: folder("LOCALAPPDATA"), shared: folder("ProgramData"), app: data_folder() };
        let (sender, answers) = async_channel::unbounded();
        let worker = LogWorker::start(
            Arc::new(move || Box::new(WindowsLogWork::new(shelves.clone()))),
            move |answer| {
                // It fails only when the window is already closed.
                let _ = sender.try_send(answer);
            },
        );
        Self { answers, ask: Rc::new(move |job| worker.ask(job)) }
    }

    /// Never answers.
    #[cfg(test)]
    pub fn none() -> Self {
        Self { answers: async_channel::unbounded().1, ask: Rc::new(|_| {}) }
    }
}

/// Triggers an immediate flush of `registry.json` and returns a receiver signaled when written.
pub type RememberedFlush = Rc<dyn Fn(Option<Remembered>) -> std::sync::mpsc::Receiver<()>>;

/// Channels for lazy background persistence of `registry.json` (used only by the main window).
pub struct RememberedLink {
    pub events: Receiver<RememberedEvent>,
    /// Never waits.
    pub send: Rc<dyn Fn(RememberedCommand)>,
    /// Never waits; the returned receiver signals once the background thread finishes writing.
    pub flush: RememberedFlush,
}

/// Creates a fresh pair of Registry workers (`Reader` and `Long`) and their channels.
/// Used by the main window and by each secondary Registry window.
pub fn registry_link() -> RegistryLink {
    let (registry_sender, answers) = async_channel::unbounded();
    let reader = Reader::start(Box::new(|| Box::new(WindowsRegistry)), move |answer| {
        // It fails only when the window is already closed.
        let _ = registry_sender.try_send(answer);
    });
    let (long_sender, long_answers) = async_channel::unbounded();
    let long_source = LongSource {
        source: Arc::new(|| Box::new(WindowsRegistry)),
        to_code_page: Arc::new(to_code_page),
        format_time: Arc::new(local_file_time),
        choose_printer: Arc::new(|owner| {
            platform_print::choose(owner)
                .map(|opt| opt.map(|p| Box::new(WindowsPrinter(p)) as Box<dyn PrintTarget>))
        }),
    };
    let long = Long::start(long_source, move |answer| {
        // It fails only when the window is already closed.
        let _ = long_sender.try_send(answer);
    });
    RegistryLink {
        answers,
        ask: Rc::new(move |ask| reader.ask(ask)),
        long_answers,
        ask_long: Rc::new(move |job| long.ask(job)),
    }
}

/// Creates a lazy background store for `%LOCALAPPDATA%\RustyWinAdmin\registry.json`.
pub fn remembered_link() -> RememberedLink {
    let (sender, events) = async_channel::unbounded();
    let folder = data_folder();
    let store = Arc::new(RememberedStore::new(
        move || Box::new(RememberedFile::new(&folder)),
        move |event| {
            let _ = sender.try_send(event);
        },
    ));
    let send_store = Arc::clone(&store);
    RememberedLink {
        events,
        send: Rc::new(move |cmd| send_store.send(cmd)),
        flush: Rc::new(move |state| store.flush_ack(state)),
    }
}

/// Opens a fixed Microsoft help address in the user's browser. May wait for the shell, so never call on the UI thread.
pub type OpenPage = Arc<dyn Fn(Page) -> Result<(), Problem> + Send + Sync>;

/// Loads the saved Event logs columns text, if present and within size limits. Never call on the UI thread.
pub type LoadColumns = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Saves the Event logs columns text; errors are ignored. Never call on the UI thread.
pub type SaveColumns = Arc<dyn Fn(String) + Send + Sync>;

/// Remembers whether the services are in English; errors are ignored. Never call on the UI thread.
pub type SaveEnglish = Arc<dyn Fn(bool) + Send + Sync>;

/// It is there while the services are in English.
const ENGLISH_FILE: &str = "services-in-english";

pub struct Link {
    pub snapshots: Receiver<Snapshot>,
    /// Never waits.
    pub send: Rc<dyn Fn(Request)>,
    pub registry_answers: Receiver<RegistryAnswer>,
    /// Never waits.
    pub ask_registry: Rc<dyn Fn(RegistryAsk)>,
    pub registry_long_answers: Receiver<LongAnswer>,
    /// Never waits.
    pub ask_registry_long: Rc<dyn Fn(RegistryJob)>,
    /// Lazy persistence for `registry.json` (`None` in tests that do not test persistence).
    pub registry_remembered: Option<RememberedLink>,
    /// Factory for "New window" in the Registry tab (`None` in tests that do not open extra windows).
    pub new_registry: Option<Rc<dyn Fn() -> RegistryLink>>,
    pub log_updates: Receiver<LogUpdate>,
    /// Never waits.
    pub send_log: Rc<dyn Fn(LogRequest)>,
    pub log_work: LogWorkLink,
    pub open_page: OpenPage,
    pub load_columns: LoadColumns,
    pub save_columns: SaveColumns,
    /// The services were in English when the app was closed.
    pub english: bool,
    pub save_english: SaveEnglish,
    /// Otherwise the changes can only be previewed.
    pub can_change: bool,
    pub replace: Replace,
    /// `None`: this copy cannot be updated, because it was not installed.
    pub updates: Option<UpdateLink>,
    /// This version has just taken the place of the previous one.
    pub is_new: bool,
}

pub struct UpdateLink {
    pub states: Receiver<Updates>,
    /// Never waits.
    pub ask: Rc<dyn Fn(Ask)>,
    /// Opens the version that was just installed, and waits for its window.
    pub open_new: Arc<dyn Fn() -> Result<(), Problem> + Send + Sync>,
}

impl UpdateLink {
    fn to_windows() -> Self {
        let (sender, states) = async_channel::unbounded();
        let source = Source(WindowsUpdates::default());
        let ask = updates::start(
            source,
            &data_folder(),
            update::installed_version(),
            Rhythm::default(),
            move |state| {
                // It fails only when the window is already closed.
                let _ = sender.try_send(state);
            },
        );
        let ask = Rc::new(move |what| {
            // It fails only after an update, when there is nothing more to ask.
            let _ = ask.send(what);
        });
        Self { states, ask, open_new: Arc::new(update::open_new) }
    }
}

/// The engine does not know Windows, and Windows does not know the engine.
struct Source(WindowsUpdates);

impl Seal for Source {
    fn is_ours(&self, text: &[u8], signature: &[u8]) -> bool {
        self.0.is_ours(text, signature)
    }

    fn sha256(&self, bytes: &[u8]) -> Option<[u8; 32]> {
        self.0.sha256(bytes)
    }
}

impl UpdateSource for Source {
    fn fetch(&mut self, address: &str, limit: usize) -> Result<Vec<u8>, Problem> {
        self.0.fetch(address, limit)
    }

    fn install(&mut self, package: &Package) -> Result<Option<Reply>, Problem> {
        self.0.install(package)
    }
}

/// Adapts `rsvc_platform::print::Printer` to `rsvc_engine`'s `PrintTarget` trait.
struct WindowsPrinter(Printer);

impl PrintTarget for WindowsPrinter {
    fn size(&self) -> (usize, usize) {
        self.0.size()
    }

    fn start(&mut self, title: &str) -> Result<(), SourceError> {
        self.0.start(title)
    }

    fn page(&mut self, lines: &[String]) -> Result<(), SourceError> {
        self.0.page(lines)
    }

    fn end(&mut self) -> Result<(), SourceError> {
        self.0.end()
    }

    fn abort(&mut self) {
        self.0.abort();
    }
}

/// The copies of the logs that only administrators can read, made for this user.
pub fn delete_copies() {
    rsvc_platform::log_folder::forget_read(None);
}

/// `%LOCALAPPDATA%\RustyWinAdmin`. Without that variable the path is not valid, and the history says so.
fn data_folder() -> PathBuf {
    // Decided once: everything has to stay in the same folder, also if the move succeeds only at the next start.
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER
        .get_or_init(|| data_folder_in(Path::new(&std::env::var_os("LOCALAPPDATA").unwrap_or_default())))
        .clone()
}

/// Up to 0.2.0 the app was called RustyServices: what it kept, first of all the history needed to undo, moves to the new
/// name. If it cannot be moved now, for example because the old app is open, it is used where it is.
fn data_folder_in(parent: &Path) -> PathBuf {
    let (folder, old) = (parent.join("RustyWinAdmin"), parent.join("RustyServices"));
    // Another copy of the app may move it at the same time: so the new folder is looked for again.
    if folder.exists() || !old.is_dir() || std::fs::rename(&old, &folder).is_ok() || folder.exists() {
        folder
    } else {
        old
    }
}

impl Link {
    pub fn to_windows(is_new: bool) -> Self {
        let (sender, snapshots) = async_channel::unbounded();
        let sources = Sources {
            services: Box::new(|| Box::new(rsvc_services::WindowsServices::with_english())),
            processes: Box::new(|| Box::new(rsvc_platform::process::WindowsProcesses::default())),
            startup: Box::new(|| Box::new(rsvc_startup::WindowsStartup::default())),
            origins: Box::new(|| Box::new(rsvc_platform::origin::WindowsOrigins::default())),
            events: Box::new(|| Box::new(rsvc_events::WindowsEvents)),
            logs: Box::new(|| Box::new(WindowsLogStates)),
            changes: Box::new(|announce| {
                let startup = rsvc_startup::WindowsStartup::default();
                Box::new(Router::new(
                    WindowsTasks::default(),
                    startup,
                    WindowsLogStates,
                    Helper::new(announce),
                ))
            }),
            history: Box::new(|| Box::new(HistoryFile::new(&data_folder()))),
            clock: rsvc_platform::clock::now,
            tasks: Arc::new(|| Box::new(WindowsTasks::default())),
            task_workers: TASK_WORKERS,
        };
        // Those that a crash left.
        std::thread::spawn(delete_copies);
        let engine = Engine::start(sources, Timing::default(), move |snapshot| {
            // It fails only when the window is already closed.
            let _ = sender.try_send(snapshot);
        });
        let reg = registry_link();
        let (log_sender, log_updates) = async_channel::unbounded();
        let logs = LogReader::start(
            Box::new(|| Box::new(rsvc_events::logs::WindowsLogs::default())),
            move |update| {
                let _ = log_sender.try_send(update);
            },
        );
        let columns_folder = data_folder();
        let save_folder = columns_folder.clone();
        Self {
            snapshots,
            send: Rc::new(move |request| engine.send(request)),
            registry_answers: reg.answers,
            ask_registry: reg.ask,
            registry_long_answers: reg.long_answers,
            ask_registry_long: reg.ask_long,
            registry_remembered: Some(remembered_link()),
            new_registry: Some(Rc::new(registry_link)),
            log_updates,
            send_log: Rc::new(move |request| logs.send(request)),
            log_work: LogWorkLink::to_windows(),
            open_page: Arc::new(browser::open),
            load_columns: Arc::new(move || crate::event_logs::columns::read_file(&columns_folder)),
            save_columns: Arc::new(move |text| crate::event_logs::columns::write_file(&save_folder, &text)),
            english: data_folder().join(ENGLISH_FILE).exists(),
            save_english: Arc::new(|english| {
                let file = data_folder().join(ENGLISH_FILE);
                // At worst, the next time it has to be chosen again.
                let _ = match english {
                    true => std::fs::create_dir_all(data_folder()).and_then(|()| std::fs::write(file, "")),
                    false => std::fs::remove_file(file),
                };
            }),
            can_change: cfg!(feature = "changes"),
            replace: Arc::new(|wanted| wanted.map_or_else(replacement::read, replacement::ask)),
            updates: update::is_possible().then(UpdateLink::to_windows),
            is_new,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Removed also if the test fails.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("rsvc-test-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, folder: &str, text: &str) {
            fs::create_dir_all(self.0.join(folder)).unwrap();
            fs::write(self.0.join(folder).join("history.jsonl"), text).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_was_kept_with_the_old_name_moves_to_the_new_one() {
        let scratch = Scratch::new("move");
        scratch.write("RustyServices", "old");
        let folder = data_folder_in(&scratch.0);
        assert_eq!(folder, scratch.0.join("RustyWinAdmin"));
        assert_eq!(fs::read_to_string(folder.join("history.jsonl")).unwrap(), "old");
        assert!(!scratch.0.join("RustyServices").exists());
    }

    #[test]
    fn a_folder_with_the_new_name_is_never_replaced() {
        let scratch = Scratch::new("keep");
        scratch.write("RustyServices", "old");
        scratch.write("RustyWinAdmin", "new");
        let folder = data_folder_in(&scratch.0);
        assert_eq!(fs::read_to_string(folder.join("history.jsonl")).unwrap(), "new");
        assert!(scratch.0.join("RustyServices").exists());
    }

    #[test]
    fn a_folder_that_cannot_be_moved_is_used_where_it_is() {
        let scratch = Scratch::new("busy");
        scratch.write("RustyServices", "old");
        // Windows does not rename a folder with an open file.
        let _open = fs::File::open(scratch.0.join("RustyServices").join("history.jsonl")).unwrap();
        assert_eq!(data_folder_in(&scratch.0), scratch.0.join("RustyServices"));
    }

    #[test]
    fn the_first_time_nothing_is_made() {
        let scratch = Scratch::new("first");
        assert_eq!(data_folder_in(&scratch.0), scratch.0.join("RustyWinAdmin"));
        assert!(!scratch.0.join("RustyWinAdmin").exists());
    }
}
