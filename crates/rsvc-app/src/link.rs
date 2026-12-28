//! What connects the window to the engine. The tests replace it with invented data.

use async_channel::Receiver;
use rsvc_core::update::{Package, Reply, Seal};
use rsvc_core::{
    model::Snapshot,
    source::{Problem, SourceError},
};
use rsvc_engine::{
    Engine, Request, Router, Sources, Timing,
    history::HistoryFile,
    registry::{Answer as RegistryAnswer, Ask as RegistryAsk, Reader},
    registry_long::{Job as RegistryJob, Long, LongAnswer, LongSource, PrintTarget},
    updates::{self, Ask, Rhythm, UpdateSource, Updates},
};
use rsvc_platform::{
    helper::Helper,
    print::{self as platform_print, Printer},
    registry::{WindowsRegistry, local_file_time, to_code_page},
    replacement::{self, Consoles, Replacement},
    update::{self, WindowsUpdates},
};
use rsvc_tasks::WindowsTasks;
use std::{path::PathBuf, rc::Rc, sync::Arc};

/// Reading several tasks at the same time takes about half the time; more than this gains little
/// (`docs/windows-apis.md`). One of them is busy with the names at first.
const TASK_WORKERS: usize = 3;

/// Reads whether the app opens in place of the Windows consoles, after changing it if the argument says which. It may wait
/// for the user.
pub type Replace = Arc<dyn Fn(Option<Consoles>) -> Result<Replacement, Problem> + Send + Sync>;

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

/// `%LOCALAPPDATA%\RustyServices`. Without that variable the path is not valid, and the history says so.
fn data_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("RustyServices")
}

impl Link {
    pub fn to_windows(is_new: bool) -> Self {
        let (sender, snapshots) = async_channel::unbounded();
        let sources = Sources {
            services: Box::new(|| Box::new(rsvc_services::WindowsServices::default())),
            processes: Box::new(|| Box::new(rsvc_platform::process::WindowsProcesses::default())),
            startup: Box::new(|| Box::new(rsvc_startup::WindowsStartup::default())),
            origins: Box::new(|| Box::new(rsvc_platform::origin::WindowsOrigins::default())),
            events: Box::new(|| Box::new(rsvc_events::WindowsEvents)),
            changes: Box::new(|announce| {
                let startup = rsvc_startup::WindowsStartup::default();
                Box::new(Router::new(WindowsTasks::default(), startup, Helper::new(announce)))
            }),
            history: Box::new(|| Box::new(HistoryFile::new(&data_folder()))),
            clock: rsvc_platform::clock::now,
            tasks: Arc::new(|| Box::new(WindowsTasks::default())),
            task_workers: TASK_WORKERS,
        };
        let engine = Engine::start(sources, Timing::default(), move |snapshot| {
            // It fails only when the window is already closed.
            let _ = sender.try_send(snapshot);
        });
        let (registry_sender, registry_answers) = async_channel::unbounded();
        let reader = Reader::start(Box::new(|| Box::new(WindowsRegistry)), move |answer| {
            // It fails only when the window is already closed.
            let _ = registry_sender.try_send(answer);
        });
        let (long_sender, registry_long_answers) = async_channel::unbounded();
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
        Self {
            snapshots,
            send: Rc::new(move |request| engine.send(request)),
            registry_answers,
            ask_registry: Rc::new(move |ask| reader.ask(ask)),
            registry_long_answers,
            ask_registry_long: Rc::new(move |job| long.ask(job)),
            can_change: cfg!(feature = "changes"),
            replace: Arc::new(|wanted| wanted.map_or_else(replacement::read, replacement::ask)),
            updates: update::is_possible().then(UpdateLink::to_windows),
            is_new,
        }
    }
}
