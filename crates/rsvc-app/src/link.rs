//! What connects the window to the engine. The tests replace it with invented data.

use async_channel::Receiver;
use rsvc_core::{model::Snapshot, source::Problem};
use rsvc_engine::{
    Engine, LogReader, LogRequest, LogUpdate, Request, Router, Sources, Timing, history::HistoryFile,
};
use rsvc_platform::{
    browser::{self, Page},
    helper::Helper,
    replacement::{self, Consoles, Replacement},
};
use rsvc_tasks::WindowsTasks;
use std::{path::PathBuf, rc::Rc, sync::Arc};

/// Reading several tasks at the same time takes about half the time; more than this gains little
/// (`docs/windows-apis.md`). One of them is busy with the names at first.
const TASK_WORKERS: usize = 3;

/// Reads whether the app opens in place of the Windows consoles, after changing it if the argument says which. It may wait
/// for the user.
pub type Replace = Arc<dyn Fn(Option<Consoles>) -> Result<Replacement, Problem> + Send + Sync>;

/// Opens a fixed Microsoft help address in the user's browser. May wait for the shell, so never call on the UI thread.
pub type OpenPage = Arc<dyn Fn(Page) -> Result<(), Problem> + Send + Sync>;

/// Loads the saved Event logs columns text, if present and within size limits. Never call on the UI thread.
pub type LoadColumns = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Saves the Event logs columns text; errors are ignored. Never call on the UI thread.
pub type SaveColumns = Arc<dyn Fn(String) + Send + Sync>;

pub struct Link {
    pub snapshots: Receiver<Snapshot>,
    /// Never waits.
    pub send: Rc<dyn Fn(Request)>,
    pub log_updates: Receiver<LogUpdate>,
    /// Never waits.
    pub send_log: Rc<dyn Fn(LogRequest)>,
    pub open_page: OpenPage,
    pub load_columns: LoadColumns,
    pub save_columns: SaveColumns,
    /// Otherwise the changes can only be previewed.
    pub can_change: bool,
    pub replace: Replace,
}

/// `%LOCALAPPDATA%\RustyServices`. Without that variable the path is not valid, and the history says so.
fn data_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("RustyServices")
}

impl Link {
    pub fn to_windows() -> Self {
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
            log_updates,
            send_log: Rc::new(move |request| logs.send(request)),
            open_page: Arc::new(browser::open),
            load_columns: Arc::new(move || crate::event_logs::columns::read_file(&columns_folder)),
            save_columns: Arc::new(move |text| crate::event_logs::columns::write_file(&save_folder, &text)),
            can_change: cfg!(feature = "changes"),
            replace: Arc::new(|wanted| wanted.map_or_else(replacement::read, replacement::ask)),
        }
    }
}
