//! What connects the window to the engine. The tests replace it with invented data.

use async_channel::Receiver;
use rsvc_core::model::Snapshot;
use rsvc_engine::{Engine, Request, Sources, Timing, history::HistoryFile};
use std::{path::PathBuf, rc::Rc, sync::Arc};

/// Reading several tasks at the same time takes about half the time; more than this gains little
/// (`docs/windows-apis.md`). One of them is busy with the names at first.
const TASK_WORKERS: usize = 3;

pub struct Link {
    pub snapshots: Receiver<Snapshot>,
    /// Never waits.
    pub send: Rc<dyn Fn(Request)>,
    /// Otherwise the changes can only be previewed.
    pub can_change: bool,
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
            origins: Box::new(|| Box::new(rsvc_platform::origin::WindowsOrigins::default())),
            changes: Box::new(|| Box::new(rsvc_platform::helper::Helper::default())),
            history: Box::new(|| Box::new(HistoryFile::new(&data_folder()))),
            clock: rsvc_platform::clock::now,
            tasks: Arc::new(|| Box::new(rsvc_tasks::WindowsTasks::default())),
            task_workers: TASK_WORKERS,
        };
        let engine = Engine::start(sources, Timing::default(), move |snapshot| {
            // It fails only when the window is already closed.
            let _ = sender.try_send(snapshot);
        });
        Self {
            snapshots,
            send: Rc::new(move |request| engine.send(request)),
            can_change: cfg!(feature = "changes"),
        }
    }
}
