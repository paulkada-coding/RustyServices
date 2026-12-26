//! How long it takes to read from the logs what went wrong with one entry, and what the app would show. It changes nothing.

use crate::{milliseconds, vm::report};
use rsvc_core::{
    events::{LogState, Records, ServiceInLogs},
    model::{Loadable, ServiceStatus, TaskPath},
    source::{EventSource, Problem, ServiceSource, SourceError, TaskSource},
};
use rsvc_events::WindowsEvents;
use rsvc_platform::event_log::{Log, is_on};
use rsvc_services::WindowsServices;
use rsvc_tasks::WindowsTasks;
use std::time::Instant;

/// As the app names it when it asks for its records.
fn in_logs(status: &ServiceStatus, list: &[ServiceStatus], services: &mut WindowsServices) -> ServiceInLogs {
    let is_only = list.iter().filter(|other| other.display_name == status.display_name).count() == 1;
    let config = Loadable::from(services.config(&status.name));
    ServiceInLogs {
        name: status.name.clone(),
        display_name: is_only.then(|| status.display_name.clone()),
        command: config.ready().map(|config| config.command.as_str().into()),
        is_user_copy: status.is_user_copy,
    }
}

/// For `tools/vm/events.ps1`: writes in `answer` what the app would show about the entries whose names are in a file, one in each
/// line, such as `service:Spooler` or `task:\Folder\Name`.
pub fn write_records(entries: &str, answer: &str) {
    let entries = std::fs::read_to_string(entries).expect("the names of the entries can be read");
    std::fs::write(answer, records_of(entries.lines())).expect("the answer can be written");
}

/// Reads again the entries of an answer of [`write_records`] by another user, who has to see the same. Returns the number of those that
/// are different.
pub fn compare_records(file: &str) -> usize {
    let expected = std::fs::read_to_string(file).expect("the first answer can be read");
    let parts = |text: &str| text.split("= ").skip(1).map(str::to_owned).collect::<Vec<_>>();
    let found = records_of(expected.lines().filter_map(|line| line.strip_prefix("= ")));
    let (expected, found) = (parts(&expected), parts(&found));
    let mut failed = usize::from(expected.is_empty() || expected.len() != found.len());
    report("all of them were read", failed == 0, (expected.len(), found.len()));
    for (expected, found) in expected.iter().zip(&found) {
        let is_same = expected == found;
        failed += usize::from(!is_same);
        report(expected.lines().next().unwrap_or_default(), is_same, (expected, found));
    }
    failed
}

/// For each entry a line with its name, one about the log, and one for each problem: times, what, why, reason of the crash, last time.
fn records_of<'a>(entries: impl Iterator<Item = &'a str>) -> String {
    let mut events = WindowsEvents;
    let mut services = WindowsServices::default();
    let list = services.list().expect("the services can be listed");
    let mut text = String::new();
    for entry in entries {
        text += &format!("= {entry}\n");
        let records = match entry.split_once(':') {
            Some(("service", name)) => match list.iter().find(|status| &*status.name.0 == name) {
                Some(status) => events.service(&in_logs(status, &list, &mut services)),
                None => Err(SourceError::NotFound),
            },
            Some(("task", path)) => events.task(&TaskPath(path.into())),
            _ => panic!("what is {entry}?"),
        };
        match records {
            Err(error) => text += &format!("error {error:?}\n"),
            Ok(records) => text += &lines(&records),
        }
    }
    text
}

fn lines(records: &Records) -> String {
    let mut text = match records.log {
        LogState::On => "on".to_owned(),
        LogState::Off { last: None } => "off".into(),
        LogState::Off { last: Some(last) } => format!("off, last {last}"),
    };
    text += &records.since.map_or(", empty".into(), |since| format!(", since {since}"));
    if records.too_many
        || records.incomplete.is_some()
        || records.unreadable > 0
        || records.crashes_unknown.is_some()
    {
        text += &format!(", not all: {records:?}");
    }
    text.push('\n');
    for group in &records.groups {
        let shown =
            |problem: &Option<Problem>| problem.as_ref().map(|it| format!("{it} ")).unwrap_or_default();
        let (why, crash) = (shown(&group.why), shown(&group.crash));
        text +=
            &format!("{} | {} | {why}| {crash}| {}\n", group.times.len(), group.what.words(), group.times[0]);
    }
    text
}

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
        let service = in_logs(status, &list, &mut services);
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
