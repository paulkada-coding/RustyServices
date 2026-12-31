use rsvc_core::{
    change,
    model::{Dependency, Loadable, Service, Snapshot, Task},
    row::{EntryId, Rows},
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

/// One line for each entry: kind, identity, what the app offers to change, and why the rest is refused. For the services
/// also those that depend on them. Nothing is changed: the plans are only computed.
pub fn print_plans() {
    let snapshot = read();
    let services = snapshot.services.iter().map(|service| EntryId::Service(service.status.name.clone()));
    let tasks = snapshot.tasks.iter().map(|task| EntryId::Task(task.path.clone()));
    for entry in services.chain(tasks) {
        let offers = change::offers(&snapshot, &entry);
        let possible: Vec<&str> = offers.possible.iter().map(|change| change.label()).collect();
        let refused: Vec<String> = offers.refused.iter().map(ToString::to_string).collect();
        let dependents = match &entry {
            EntryId::Service(name) => change::dependents(&snapshot, name),
            EntryId::Task(_) | EntryId::Startup(_) | EntryId::Log(_) => Vec::new(),
        };
        let dependents: Vec<String> = dependents.iter().map(ToString::to_string).collect();
        println!(
            "{}\t{}\t{}\t{}\t{}",
            entry.kind().unwrap_or_default().label(),
            identity(&entry),
            possible.join(";"),
            refused.join(" "),
            dependents.join(";")
        );
    }
}

fn identity(entry: &EntryId) -> String {
    match entry {
        EntryId::Service(name) => name.to_string(),
        EntryId::Task(path) => path.to_string(),
        EntryId::Startup(id) => id.to_string(),
        EntryId::Log(name) => name.to_string(),
    }
}

/// One line for each entry: kind, identity, state and start as the app shows them, then what a service needs or what a
/// task does, separated by tabs.
pub fn print() {
    let snapshot = read();
    print_rows(&snapshot);
}

fn read() -> Snapshot {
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
    Snapshot {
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
    }
}

fn print_rows(snapshot: &Snapshot) {
    let mut rows = Rows::default();
    rows.update(snapshot);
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
        let id = identity(&row.id);
        let state = match &row.state {
            Loadable::Ready(state) => state.label().into(),
            other => format!("{other:?}"),
        };
        let starts = match &row.starts {
            Loadable::Ready(starts) => starts.to_string(),
            other => format!("{other:?}"),
        };
        println!("{}\t{id}\t{state}\t{starts}\t{more}", row.id.kind().unwrap_or_default().label());
    }
}
