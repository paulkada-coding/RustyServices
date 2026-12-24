use rsvc_core::{
    model::{Dependency, Loadable, Service, Snapshot, Task},
    row::Rows,
    source::{ProcessSource as _, ServiceSource as _, TaskSource as _},
    words,
};
use rsvc_platform::process::WindowsProcesses;
use rsvc_services::WindowsServices;
use rsvc_tasks::WindowsTasks;
use std::sync::Arc;

/// One line for each process: number and memory in bytes.
pub fn print_processes() {
    match WindowsProcesses::default().processes() {
        Ok(processes) => processes.iter().for_each(|(pid, usage)| println!("{pid}\t{}", usage.memory)),
        Err(error) => eprintln!("processes: {error:?}"),
    }
}

/// One line for each entry: kind, identity, state and start as the app shows them, then what a service needs or what a
/// task does, separated by tabs.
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
                Arc::new(Service { status, config, provenance: Loadable::Pending })
            })
            .collect(),
        tasks: paths
            .into_iter()
            .map(|path| {
                let status = Loadable::from(tasks.status(&path));
                let definition = Loadable::from(tasks.definition(&path));
                Arc::new(Task { path, status, definition, provenance: Loadable::Pending })
            })
            .collect(),
        ..Default::default()
    };
    let mut rows = Rows::default();
    rows.update(&snapshot);
    let services = snapshot.services.iter().map(|service| {
        let needs = service.config.map(|config| {
            let names = config.depends_on.iter().filter_map(|dependency| match dependency {
                Dependency::Service(name) => Some(name.to_string()),
                Dependency::Group(_) => None,
            });
            names.collect::<Vec<_>>().join(";")
        });
        needs.ready().cloned().unwrap_or_else(|| "Denied".into())
    });
    let tasks = snapshot.tasks.iter().map(|task| {
        let actions = task.definition.map(|definition| {
            definition
                .actions
                .iter()
                .map(words::action)
                .collect::<Vec<_>>()
                .join(";")
                .replace(['\n', '\t'], " ")
        });
        actions.ready().cloned().unwrap_or_else(|| "Denied".into())
    });
    // The rows are in the order of the snapshot.
    for (row, more) in rows.list().iter().zip(services.chain(tasks)) {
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
        println!("{}\t{id}\t{state}\t{starts}\t{more}", row.id.kind().label());
    }
}
