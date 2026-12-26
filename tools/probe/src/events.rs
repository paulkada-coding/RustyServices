//! How long it takes to read from the logs what went wrong with one entry, and what the app would show. It changes nothing.

use crate::milliseconds;
use rsvc_core::{
    events::{Records, ServiceInLogs},
    model::Loadable,
    source::{EventSource, ServiceSource, SourceError, TaskSource},
};
use rsvc_events::WindowsEvents;
use rsvc_platform::event_log::{Log, is_on};
use rsvc_services::WindowsServices;
use rsvc_tasks::WindowsTasks;
use std::time::Instant;

/// Reads one service after the other, so it takes some seconds.
pub fn measure() {
    println!("\nLogs");
    for log in [Log::System, Log::Application, Log::Tasks] {
        let start = Instant::now();
        println!("  {log:?}: on {:?}  {:.1} ms", is_on(log), milliseconds(start));
    }
    let mut events = WindowsEvents;
    let mut services = WindowsServices::default();
    let list = services.list().unwrap_or_else(|error| {
        eprintln!("services: {error:?}");
        Vec::new()
    });
    let mut times = Vec::new();
    println!("\nServices with a recorded problem");
    for status in &list {
        let is_only = list.iter().filter(|other| other.display_name == status.display_name).count() == 1;
        let config = Loadable::from(services.config(&status.name));
        let service = ServiceInLogs {
            name: status.name.clone(),
            display_name: is_only.then(|| status.display_name.clone()),
            command: config.ready().map(|config| config.command.as_str().into()),
            is_user_copy: status.is_user_copy,
        };
        let start = Instant::now();
        let records = events.service(&service);
        times.push(milliseconds(start));
        print(&status.name.0, &records);
    }
    print_times("services", times);

    let mut paths = Vec::new();
    if let Err(error) = WindowsTasks::default().paths(&mut |path| paths.push(path)) {
        eprintln!("tasks: {error:?}");
    }
    let mut times = Vec::new();
    println!("\nTasks with a recorded problem");
    for path in &paths {
        let start = Instant::now();
        let records = events.task(path);
        times.push(milliseconds(start));
        print(&path.0, &records);
    }
    print_times("tasks", times);
}

fn print(name: &str, records: &Result<Records, SourceError>) {
    let records = match records {
        Ok(records) if records.count() == 0 => return,
        Ok(records) => records,
        Err(error) => return println!("  {name}: {error:?}"),
    };
    println!("  {name}: {} since {:?}", records.count(), records.since.map(|since| since.to_string()));
    for group in &records.groups {
        let why: Vec<String> = group.why.iter().chain(&group.crash).map(ToString::to_string).collect();
        println!(
            "    {} x {}, last {}  {}",
            group.times.len(),
            group.what.words(),
            group.times[0],
            why.join(" / ")
        );
    }
}

fn print_times(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    if let [first, .., last] = &times[..] {
        let middle = times[times.len() / 2];
        println!("  {} {what}: from {first:.1} to {last:.1} ms each, half under {middle:.1} ms", times.len());
    }
}
