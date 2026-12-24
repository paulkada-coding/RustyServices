use rsvc_core::{
    model::{Loadable, Service, Snapshot, Task},
    row::Rows,
    source::{ServiceSource as _, TaskSource as _},
};
use rsvc_services::WindowsServices;
use rsvc_tasks::WindowsTasks;
use std::sync::Arc;

/// One line for each entry: kind, identity, state and start as the app shows them, separated by tabs.
pub fn print() {
    let mut services = WindowsServices::default();
    let mut tasks = WindowsTasks::default();
    let mut paths = Vec::new();
    match tasks.paths(&mut |path| paths.push(path)) {
        Ok(unreadable) => unreadable.iter().for_each(|folder| eprintln!("unreadable: {folder:?}")),
        Err(error) => eprintln!("tasks: {error:?}"),
    }
    let list = services.list().unwrap_or_else(|error| {
        eprintln!("services: {error:?}");
        Vec::new()
    });
    let snapshot = Snapshot {
        services: list
            .into_iter()
            .map(|status| {
                let config = Loadable::from(services.config(&status.name));
                Arc::new(Service { status, config })
            })
            .collect(),
        tasks: paths
            .into_iter()
            .map(|path| {
                let status = Loadable::from(tasks.status(&path));
                let definition = Loadable::from(tasks.definition(&path));
                Arc::new(Task { path, status, definition })
            })
            .collect(),
        ..Default::default()
    };
    let mut rows = Rows::default();
    rows.update(&snapshot);
    for row in rows.list() {
        let id = match &row.id {
            rsvc_core::row::EntryId::Service(name) => name.to_string(),
            rsvc_core::row::EntryId::Task(path) => path.to_string(),
        };
        let state = match &row.state {
            Loadable::Ready(state) => state.label().into(),
            other => format!("{other:?}"),
        };
        let starts = match &row.starts {
            Loadable::Ready(starts) => starts.to_string(),
            other => format!("{other:?}"),
        };
        println!("{}\t{id}\t{state}\t{starts}", row.id.kind().label());
    }
}
