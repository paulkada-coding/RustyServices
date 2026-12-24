//! What connects the window to the engine. The tests replace it with invented data.

use async_channel::Receiver;
use rsvc_core::model::Snapshot;
use rsvc_engine::{Engine, Request, Sources, Timing};
use std::{rc::Rc, sync::Arc};

/// Reading several tasks at the same time takes about half the time; more than this gains little
/// (`docs/windows-apis.md`). One of them is busy with the names at first.
const TASK_WORKERS: usize = 3;

pub struct Link {
    pub snapshots: Receiver<Snapshot>,
    /// Never waits.
    pub send: Rc<dyn Fn(Request)>,
}

impl Link {
    pub fn to_windows() -> Self {
        let (sender, snapshots) = async_channel::unbounded();
        let sources = Sources {
            services: Box::new(|| Box::new(rsvc_services::WindowsServices::default())),
            processes: Box::new(|| Box::new(rsvc_platform::process::WindowsProcesses::default())),
            origins: Box::new(|| Box::new(rsvc_platform::origin::WindowsOrigins::default())),
            tasks: Arc::new(|| Box::new(rsvc_tasks::WindowsTasks::default())),
            task_workers: TASK_WORKERS,
        };
        let engine = Engine::start(sources, Timing::default(), move |snapshot| {
            // It fails only when the window is already closed.
            let _ = sender.try_send(snapshot);
        });
        Self { snapshots, send: Rc::new(move |request| engine.send(request)) }
    }
}
