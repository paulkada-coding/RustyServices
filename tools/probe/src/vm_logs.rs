//! What the tab "Event logs" reads, saves and keeps, for `tools/vm/logs.ps1`, which compares it with Windows. It reads the logs,
//! and writes only the files that it is asked for. ONLY FOR A VIRTUAL MACHINE.
//!
//! `--vm-logs <request> <answer>`: both are files in UTF-8, so that no shell changes a name. The request is a line `key=value`
//! for each thing, some keys more than once. `do` says what to do: `read`, `order`, `save`, `save-view`, `read-view` or
//! `library`. The answer is a line for each thing, its parts divided by tabs; a line `error` says why it could not be done.

use crate::vm;
use rsvc_core::{
    event_about::About,
    event_filter::{self, EventIds, Filter, FilterLevel, Logged, Query},
    event_library::{Folder, LibraryChange, ViewDraft},
    event_save::{SaveFormat, SaveRequest},
    event_view::{self, EventColumn, EventSort},
    event_work::LogWork,
    log_event::{EventRead, EventTime},
    logs::{EventLine, LogKind, LogName, LogSource as _, Sentence},
};
use rsvc_events::{library::Shelves, logs::WindowsLogs, work::WindowsLogWork};
use std::{
    fmt::{Debug, Write as _},
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The lines of the request.
struct Request(Vec<(String, String)>);

impl Request {
    fn read(file: &str) -> Result<Self, String> {
        let text = text_of(file)?;
        let lines = text.lines().filter_map(|line| line.split_once('='));
        Ok(Self(lines.map(|(key, value)| (key.to_owned(), value.to_owned())).collect()))
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str())
    }

    fn all(&self, key: &str) -> Vec<String> {
        self.0.iter().filter(|(name, _)| name == key).map(|(_, value)| value.clone()).collect()
    }

    fn need(&self, key: &str) -> Result<&str, String> {
        self.get(key).ok_or_else(|| format!("the request has no {key}"))
    }
}

pub fn run(request: &str, answer: &str) -> u32 {
    if !vm::is_virtual_machine() {
        eprintln!("only in a virtual machine");
        return 1;
    }
    let mut out = String::new();
    if let Err(error) = Request::read(request).and_then(|request| answer_to(&request, &mut out)) {
        let _ = writeln!(out, "error\t{}", flat(&error));
    }
    match std::fs::write(answer, out) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("the answer cannot be written: {error}");
            1
        }
    }
}

fn answer_to(request: &Request, out: &mut String) -> Result<(), String> {
    let mut work = WindowsLogWork::new(shelves(request)?);
    match request.need("do")? {
        "read" => read(request, &mut work, out),
        "order" => order(request, &mut work, out),
        "save" => save(request, &mut work, out),
        "save-view" => save_view(request, &mut work, out),
        "read-view" => read_view(request, &mut work, out),
        "library" => library(&mut work, out),
        other => Err(format!("nothing is called {other}")),
    }
}

fn text_of(file: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))?;
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

/// In one line, and without the sign that divides the parts.
fn flat(text: &str) -> String {
    text.replace(['\r', '\n', '\t'], " ")
}

fn said(error: impl Debug) -> String {
    format!("{error:?}")
}

/// Those of the folder `shelves` of the request, or else the real ones.
fn shelves(request: &Request) -> Result<Shelves, String> {
    if let Some(folder) = request.get("shelves") {
        let folder = Path::new(folder);
        return Ok(Shelves {
            user: folder.join("user"),
            shared: folder.join("shared"),
            app: folder.join("app"),
        });
    }
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from).ok_or_else(|| format!("no {name}"));
    let local = variable("LOCALAPPDATA")?;
    Ok(Shelves {
        user: local.join(r"Microsoft\Event Viewer"),
        shared: variable("ProgramData")?.join(r"Microsoft\Event Viewer"),
        app: local.join("RustyWinAdmin"),
    })
}

/// The fields of the filter, as the window of the filter would fill them.
fn filter(request: &Request) -> Result<Filter, String> {
    let mut filter = Filter {
        logs: request.all("in").into_iter().map(|name| LogName(name.into())).collect(),
        sources: request.all("source"),
        users: request.all("user"),
        computers: request.all("computer"),
        ..Default::default()
    };
    if let Some(levels) = request.get("levels") {
        for name in levels.split(',') {
            let level = FilterLevel::ALL.into_iter().find(|level| level.label() == name);
            filter.levels.push(level.ok_or_else(|| format!("there is no level {name}"))?);
        }
    }
    if let Some(ids) = request.get("ids") {
        filter.event_ids = EventIds::parse(ids).map_err(|error| error.to_string())?;
    }
    for task in request.all("task") {
        filter.tasks.push(task.parse().map_err(|_| format!("there is no task {task}"))?);
    }
    if let Some(keywords) = request.get("keywords") {
        filter.keywords = keywords.parse().map_err(|_| format!("there are no keywords {keywords}"))?;
    }
    filter.logged = match request.get("logged") {
        Some("hour") => Logged::LastHour,
        Some("12hours") => Logged::Last12Hours,
        Some("24hours") => Logged::Last24Hours,
        Some("7days") => Logged::Last7Days,
        Some("30days") => Logged::Last30Days,
        Some(other) => return Err(format!("there is no time {other}")),
        None => Logged::Custom { from: time(request, "from")?, to: time(request, "to")? },
    };
    if let Some(path) = request.get("about-task") {
        filter.about = Some(About::Task(path.into()));
    } else if let Some(name) = request.get("about-service") {
        let display_name = request.get("about-display").map(Into::into);
        filter.about = Some(About::Service { name: name.into(), display_name });
    }
    Ok(filter)
}

/// `2026-12-24 14:05:00`, local.
fn time(request: &Request, key: &str) -> Result<Option<EventTime>, String> {
    let Some(text) = request.get(key) else { return Ok(None) };
    let (date, clock) = text.split_once(' ').ok_or_else(|| format!("{key} is not a date and a time"))?;
    event_filter::parse_date_time(date, clock).map(Some).map_err(|error| error.to_string())
}

/// The filter of the request: the XML of the file `xml`, or the fields.
fn query(request: &Request) -> Result<Option<Query>, String> {
    if let Some(file) = request.get("xml") {
        return Ok(Some(Query::Xml(text_of(file)?.trim().to_owned())));
    }
    let filter = filter(request)?;
    Ok((!filter.is_empty()).then_some(Query::Fields(filter)))
}

/// A log, a saved log or a view, with what is asked about it.
fn place(request: &Request, work: &mut WindowsLogWork) -> Result<(LogName, Option<Query>), String> {
    if let Some(file) = request.get("file") {
        return Ok((LogName::file(file), query(request)?));
    }
    if let Some(id) = request.get("view-id") {
        let views = work.library().map_err(said)?.views;
        let view = views.into_iter().find(|view| &*view.id.0 == id);
        let view = view.ok_or_else(|| format!("there is no view {id}"))?;
        return Ok((view.log_name(), Some(Query::Xml(view.draft.xml))));
    }
    Ok((LogName(request.need("log")?.into()), query(request)?))
}

/// Opens it as the tab does, and reads every line.
fn lines(
    logs: &mut WindowsLogs,
    log: &LogName,
    query: Option<&Query>,
) -> Result<(Vec<EventLine>, usize), String> {
    let kind = logs.info(log).map_or(LogKind::Operational, |info| info.kind);
    logs.open_query(log, kind, false, query).map_err(said)?;
    let (mut lines, mut unreadable) = (Vec::new(), 0);
    loop {
        let block = logs.next(2_000).map_err(said)?;
        lines.extend(block.lines);
        unreadable += block.unreadable;
        if block.is_end {
            return Ok((lines, unreadable));
        }
    }
}

/// The number of each line. With `full=yes`, instead, every event whole.
fn read(request: &Request, work: &mut WindowsLogWork, out: &mut String) -> Result<(), String> {
    let (log, query) = place(request, work)?;
    let mut logs = WindowsLogs::default();
    let (lines, unreadable) = lines(&mut logs, &log, query.as_ref())?;
    let _ = writeln!(out, "count\t{}", lines.len());
    let _ = writeln!(out, "unreadable\t{unreadable}");
    for (refused, problem) in logs.refused() {
        let _ = writeln!(out, "refused\t{refused}\t{problem}");
    }
    let numbers: Vec<u64> = lines.iter().map(|line| line.number).collect();
    if request.get("full") != Some("yes") {
        for number in numbers {
            let _ = writeln!(out, "line\t{number}");
        }
        return Ok(());
    }
    for group in numbers.chunks(200) {
        for (number, event) in logs.events(group).map_err(said)? {
            write_event(out, number, event);
        }
    }
    Ok(())
}

fn write_event(out: &mut String, number: u64, event: EventRead) {
    let event = match event {
        EventRead::Ready(event) => event,
        EventRead::Gone => {
            let _ = writeln!(out, "gone\t{number}");
            return;
        }
        EventRead::Failed(problem) => {
            let _ = writeln!(out, "failed\t{number}\t{}", flat(&problem.to_string()));
            return;
        }
    };
    let record = event.record_number.value().map(ToString::to_string).unwrap_or_default();
    let time = event.time.value().map(|time| time.format()).unwrap_or_default();
    let _ = writeln!(
        out,
        "event\t{number}\t{}\t{record}\t{time}\t{}\t{}\t{}",
        flat(&event.log),
        event.id,
        flat(&event.source),
        event.level_raw
    );
    let values: Vec<String> = event.values.iter().map(|value| flat(&value.value)).collect();
    let _ = writeln!(out, "values\t{number}\t{}", values.join("|"));
    if let Sentence::Text(text) = &event.sentence {
        let _ = writeln!(out, "text\t{number}\t{}", flat(text));
    }
}

/// The numbers of the lines in the order of a column.
fn order(request: &Request, work: &mut WindowsLogWork, out: &mut String) -> Result<(), String> {
    let (log, query) = place(request, work)?;
    let column = request.need("column")?;
    let column = EventColumn::from_key(column).ok_or_else(|| format!("there is no column {column}"))?;
    let sort = EventSort { column, descending: request.get("descending") == Some("yes") };
    let (lines, _) = lines(&mut WindowsLogs::default(), &log, query.as_ref())?;
    for index in event_view::arrange(&lines, Some(sort), None).order {
        if let Some(line) = lines.get(index as usize) {
            let _ = writeln!(out, "line\t{}", line.number);
        }
    }
    Ok(())
}

fn save(request: &Request, work: &mut WindowsLogWork, out: &mut String) -> Result<(), String> {
    let (log, query) = place(request, work)?;
    let extension = request.need("format")?;
    let format = SaveFormat::ALL.into_iter().find(|format| format.extension() == extension);
    let format = format.ok_or_else(|| format!("there is no format {extension}"))?;
    let numbers = request
        .get("numbers")
        .map(|numbers| numbers.split(',').map(str::parse::<u64>).collect::<Result<Vec<_>, _>>())
        .transpose()
        .map_err(said)?;
    let kind = WindowsLogs::default().info(&log).map_or(LogKind::Operational, |info| info.kind);
    let columns = request.get("columns").unwrap_or_default().split(',');
    let save = SaveRequest {
        log,
        kind,
        query: query.map(Arc::new),
        numbers,
        format,
        columns: columns.filter_map(EventColumn::from_key).collect(),
        with_sentences: request.get("sentences") == Some("yes"),
        target: PathBuf::from(request.need("target")?),
    };
    match work.save(&save, &mut |_| ControlFlow::Continue(())).map_err(said)? {
        Some(saved) => {
            let events = saved.events.map_or_else(|| "-".to_owned(), |events| events.to_string());
            let _ = writeln!(out, "saved\t{events}\t{}\t{}", saved.unreadable, saved.bytes);
        }
        None => out.push_str("stopped\n"),
    }
    Ok(())
}

/// Makes a view from the fields, or from the XML of the file `xml`, and says where it was kept. With `target` it is also
/// exported there.
fn save_view(request: &Request, work: &mut WindowsLogWork, out: &mut String) -> Result<(), String> {
    let (xml, fields) = match request.get("xml") {
        Some(file) => (text_of(file)?.trim().to_owned(), None),
        None => {
            let filter = filter(request)?;
            (filter.to_xml(&LogName::view("new")), Some(filter))
        }
    };
    let name = request.need("name")?.to_owned();
    let description = request.get("description").unwrap_or_default().to_owned();
    let view = ViewDraft { name, description, xml, fields };
    let path = request.all("folder").into_iter().map(Into::into).collect();
    let folder = Folder { is_shared: false, path };
    let change = LibraryChange::SaveView { id: None, folder: folder.clone(), view: Box::new(view.clone()) };
    work.change(&change).map_err(said)?;
    if let Some(target) = request.get("target") {
        work.write_view(&view, Path::new(target)).map_err(said)?;
    }
    let kept = work.library().map_err(said)?.views;
    let kept = kept.into_iter().find(|kept| kept.folder == folder && kept.draft.name == view.name);
    let kept = kept.ok_or_else(|| "the view that was saved is not in the list".to_owned())?;
    let _ = writeln!(out, "view\t{}", kept.id.0);
    Ok(())
}

fn read_view(request: &Request, work: &mut WindowsLogWork, out: &mut String) -> Result<(), String> {
    let view = work.read_view(Path::new(request.need("target")?)).map_err(said)?;
    let _ = writeln!(out, "name\t{}", flat(&view.name));
    let _ = writeln!(out, "description\t{}", flat(&view.description));
    let _ = writeln!(out, "xml\t{}", flat(&view.xml));
    Ok(())
}

fn library(work: &mut WindowsLogWork, out: &mut String) -> Result<(), String> {
    let library = work.library().map_err(said)?;
    for view in library.views {
        let _ = writeln!(
            out,
            "view\t{}\t{}\t{}\t{}",
            view.id.0,
            view.folder.is_shared,
            view.folder.path.join("/"),
            flat(&view.draft.name)
        );
    }
    for (path, problem) in library.unreadable {
        let _ = writeln!(out, "unreadable\t{path}\t{problem}");
    }
    Ok(())
}
