//! Saves the events of a log, a view or a file in one of the four formats of the Event Viewer. `.evtx` is written by Windows,
//! the others here, a block of events at a time.
//!
//! Everything is prepared in a new folder next to the target, and put in its place only when it is complete.

use crate::{
    logs::{WindowsLogs, query_xml},
    xml,
};
use rsvc_core::{
    event_save::{self, SaveFormat, SaveRequest, Saved},
    event_work::Progress,
    log_event::EventRead,
    logs::{LogName, LogSource as _, Place},
    source::{Problem, SourceError},
};
use rsvc_platform::{
    error::file_error,
    event_export::{self, ExportFrom},
    event_lines,
};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, BufWriter, Write as _},
    path::{Path, PathBuf, absolute},
    sync::atomic::{AtomicU32, Ordering},
};

/// How many events are read at a time. It is also how often it can be stopped.
const TOGETHER: usize = 100;
/// Conditions in one `Select`. Windows accepts 23, but its documentation promises 20.
const CONDITIONS: usize = 20;
/// `Select` in one question to Windows. Each goes through the log: so many take 3 to 6 s on 58,000 events, and it cannot be
/// stopped before.
const SELECTS: usize = 50;
/// Beyond this it would take many minutes.
const MOST_SELECTS: usize = 1_000;
/// Where Windows keeps the sentences of a saved log, next to it.
const SENTENCES_FOLDER: &str = "LocaleMetaData";

/// `Ok(None)`: stopped by the user.
pub(crate) fn save(request: &SaveRequest, progress: Progress) -> Result<Option<Saved>, SourceError> {
    if request.numbers.as_ref().is_some_and(Vec::is_empty) {
        return Err(ours("No event was chosen."));
    }
    let target = absolute(&request.target).map_err(|error| file_error(&error))?;
    let names = names(request)?;
    if names.iter().any(|name| is_same_file(name, &target)) {
        return Err(ours("This is the file that is being read: choose another name."));
    }
    let work = Work::new(&target)?;
    let file = work.file();
    if progress(0).is_break() {
        return Ok(None);
    }
    let saved = match request.format {
        SaveFormat::Evtx => write_evtx(request, &names, &work, progress)?,
        SaveFormat::Xml | SaveFormat::Text | SaveFormat::Csv => write_text(request, &file, progress)?,
    };
    let Some(Written { events, unreadable, refused }) = saved else { return Ok(None) };
    let wants_sentences = request.format == SaveFormat::Evtx && request.with_sentences;
    // On some PCs Windows always refuses: the events are worth more than their sentences.
    let without_sentences =
        if wants_sentences { event_export::add_sentences(&file).err().map(Problem::from) } else { None };
    if wants_sentences && progress(events.unwrap_or(0)).is_break() {
        return Ok(None);
    }
    let bytes = fs::metadata(&file).map_err(|error| file_error(&error))?.len();
    let has_sentences = wants_sentences && without_sentences.is_none();
    work.put_in_place(has_sentences).map_err(|error| file_error(&error))?;
    Ok(Some(Saved { events, unreadable, refused, bytes, without_sentences }))
}

fn ours(message: &str) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

/// The logs and the files to read, in the order that the numbers of their events follow.
fn names(request: &SaveRequest) -> Result<Vec<String>, SourceError> {
    match request.log.place() {
        Place::Log(_) | Place::File(_) => Ok(vec![request.log.0.to_string()]),
        Place::View(_) => {
            let query = query_xml(&request.log, request.query.as_deref())?;
            Ok(query.map(|query| xml::query_paths(&query)).unwrap_or_default())
        }
    }
}

/// Also when they are written in two ways. If one of them is not there they are not the same.
fn is_same_file(name: &str, target: &Path) -> bool {
    let name = LogName(name.into());
    let Place::File(path) = name.place() else { return false };
    matches!((fs::canonicalize(path), fs::canonicalize(target)), (Ok(a), Ok(b)) if a == b)
}

struct Written {
    /// If known.
    events: Option<u64>,
    /// Those that could not be read.
    unreadable: u64,
    /// Not told for chosen events: they were on the screen, so their logs were read.
    refused: Vec<(LogName, Problem)>,
}

/// `None`: stopped.
fn write_text(
    request: &SaveRequest,
    file: &Path,
    progress: Progress,
) -> Result<Option<Written>, SourceError> {
    let io = |error: io::Error| file_error(&error);
    let (format, columns) = (request.format, &request.columns[..]);
    let mut logs = WindowsLogs::default();
    logs.open_query(&request.log, request.kind, false, request.query.as_deref())?;
    let refused = if request.numbers.is_none() { logs.refused() } else { Vec::new() };
    let mut out = BufWriter::with_capacity(256 * 1024, File::create_new(file).map_err(io)?);
    out.write_all(event_save::start(format, columns).as_bytes()).map_err(io)?;

    let mut chosen = request.numbers.as_ref().map(|numbers| numbers.chunks(TOGETHER));
    let (mut written, mut unreadable) = (0, 0);
    loop {
        let (numbers, is_end) = match &mut chosen {
            Some(chosen) => match chosen.next() {
                Some(numbers) => (numbers.to_vec(), false),
                None => break,
            },
            None => {
                let block = logs.next(TOGETHER)?;
                unreadable += block.unreadable as u64;
                (block.lines.iter().map(|line| line.number).collect(), block.is_end)
            }
        };
        for (_, read) in logs.events(&numbers)? {
            match read {
                EventRead::Ready(event) => {
                    let text = event_save::event(format, columns, &event);
                    out.write_all(text.as_bytes()).map_err(io)?;
                    written += 1;
                }
                EventRead::Gone | EventRead::Failed(_) => unreadable += 1,
            }
        }
        if progress(written + unreadable).is_break() {
            return Ok(None);
        }
        if is_end {
            break;
        }
    }
    out.write_all(event_save::end(format).as_bytes()).map_err(io)?;
    // On the disk before it takes the place of another file.
    out.into_inner().map_err(|error| io(error.into_error()))?.sync_all().map_err(io)?;
    Ok(Some(Written { events: Some(written), unreadable, refused }))
}

fn write_evtx(
    request: &SaveRequest,
    names: &[String],
    work: &Work,
    progress: Progress,
) -> Result<Option<Written>, SourceError> {
    // The export says little about what is wrong, and writes an empty file for a view where everything is refused.
    let mut logs = WindowsLogs::default();
    logs.open_query(&request.log, request.kind, false, request.query.as_deref())?;
    let file = work.file();
    let from = match request.log.place() {
        Place::Log(name) => ExportFrom::Log(name),
        Place::File(path) => ExportFrom::File(path),
        Place::View(_) => ExportFrom::View,
    };
    let result = match &request.numbers {
        None => {
            let query = query_xml(&request.log, request.query.as_deref())?;
            event_export::export(from, query.as_deref(), &file)?;
            let events = event_lines::file_events(&file.to_string_lossy()).ok();
            Written { events, unreadable: 0, refused: logs.refused() }
        }
        Some(numbers) => {
            let Some((written, missing)) = write_chosen(request, names, numbers, work, progress)? else {
                return Ok(None);
            };
            Written { events: Some(written), unreadable: missing, refused: Vec::new() }
        }
    };
    // Windows cannot be stopped while it writes, only before and after.
    if progress(result.events.unwrap_or(0)).is_break() {
        return Ok(None);
    }
    Ok(Some(result))
}

/// How many were written, and how many of those asked are missing. `None`: stopped.
fn write_chosen(
    request: &SaveRequest,
    names: &[String],
    numbers: &[u64],
    work: &Work,
    progress: Progress,
) -> Result<Option<(u64, u64)>, SourceError> {
    let place = request.log.place();
    let selects = selects(names, place, numbers);
    if selects.len() > MOST_SELECTS {
        return Err(ours(
            "The chosen events are too many and too far apart for an .evtx file. \
             Choose fewer, save them all, or use another format.",
        ));
    }
    let asked = numbers.iter().collect::<HashSet<_>>().len() as u64;
    let file = work.file();
    let from = match place {
        Place::File(path) => ExportFrom::File(path),
        Place::Log(_) | Place::View(_) => ExportFrom::Exactly,
    };
    let questions: Vec<String> = selects.chunks(SELECTS).map(question).collect();
    match &questions[..] {
        [] => return Err(ours("None of the chosen events can be saved.")),
        [one] => event_export::export(from, Some(one), &file)?,
        many => {
            let folder = work.folder_for_parts()?;
            let mut parts = Vec::with_capacity(many.len());
            for (ix, question) in many.iter().enumerate() {
                let part = folder.join(format!("part{ix}.evtx"));
                event_export::export(from, Some(question), &part)?;
                parts.push(part);
                let done = asked * (ix as u64 + 1) / (many.len() as u64 + 1);
                if progress(done).is_break() {
                    return Ok(None);
                }
            }
            event_export::export(ExportFrom::Exactly, Some(&question_of_parts(&parts)), &file)?;
        }
    }
    let written = event_lines::file_events(&file.to_string_lossy())?;
    if written > asked {
        // In a merged file the same number can be of more events, and Windows only knows them by it.
        return Err(ours(
            "Other events of this file have the same numbers as the chosen ones, so Windows would save those too. \
             Save them all, or use another format.",
        ));
    }
    Ok(Some((written, asked - written)))
}

/// One `Select` for each group of chosen events. No event is in two of them.
fn selects(names: &[String], place: Place, numbers: &[u64]) -> Vec<String> {
    let mut by_log: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
    for number in numbers {
        let (log, record) = match place {
            Place::Log(_) => (0, *number),
            Place::File(_) | Place::View(_) => event_lines::origin_and_record(*number, names.len()),
        };
        by_log.entry(log).or_default().push(record);
    }
    let mut selects = Vec::new();
    for (log, records) in by_log {
        let Some(name) = names.get(log) else { continue };
        // The path of a file is given apart.
        let path = match place {
            Place::File(_) => String::new(),
            Place::Log(_) | Place::View(_) => format!(" Path=\"{}\"", path_in_xml(name)),
        };
        for conditions in conditions(records) {
            selects.push(format!("<Select{path}>*[System[{conditions}]]</Select>"));
        }
    }
    selects
}

/// The records as conditions, at most [`CONDITIONS`] in each group. Those one after another are one range, which is two.
fn conditions(mut records: Vec<u64>) -> Vec<String> {
    // Windows refuses a question with a larger number, and no event has one.
    records.retain(|record| *record <= i64::MAX as u64);
    records.sort_unstable();
    records.dedup();
    let mut runs: Vec<(u64, u64)> = Vec::new();
    for record in records {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == record => *last = record,
            _ => runs.push((record, record)),
        }
    }
    let mut groups: Vec<String> = Vec::new();
    let mut free = 0;
    for (first, last) in runs {
        let (count, text) = if first == last {
            (1, format!("EventRecordID={first}"))
        } else {
            (2, format!("(EventRecordID&gt;={first} and EventRecordID&lt;={last})"))
        };
        match groups.last_mut() {
            Some(group) if count <= free => {
                group.push_str(" or ");
                group.push_str(&text);
                free -= count;
            }
            _ => {
                groups.push(text);
                free = CONDITIONS - count;
            }
        }
    }
    groups
}

fn question(selects: &[String]) -> String {
    format!("<QueryList><Query Id=\"0\">{}</Query></QueryList>", selects.concat())
}

/// All the events of these files.
fn question_of_parts(parts: &[PathBuf]) -> String {
    let select = |part: &PathBuf| {
        let path = path_in_xml(&format!("file://{}", part.to_string_lossy()));
        format!("<Select Path=\"{path}\">*</Select>")
    };
    question(&parts.iter().map(select).collect::<Vec<_>>())
}

/// Windows takes the path as it is written: `'` has to stay, and there is no way to write `&`, which no log has in its name.
fn path_in_xml(path: &str) -> String {
    path.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A new folder next to the target, where the file is written with its final name: Windows gives that name to the sentences
/// too. It is deleted at the end, with all that is still inside.
struct Work {
    folder: PathBuf,
    target: PathBuf,
    /// If the parts have to stay somewhere else.
    elsewhere: std::cell::OnceCell<PathBuf>,
}

impl Work {
    fn new(target: &Path) -> Result<Self, SourceError> {
        let (Some(parent), Some(_)) = (target.parent(), target.file_name()) else {
            return Err(ours("This is not the name of a file."));
        };
        if target.is_dir() {
            return Err(ours("There is a folder with this name."));
        }
        let folder = new_folder(parent).map_err(|error| file_error(&error))?;
        Ok(Self { folder, target: target.to_owned(), elsewhere: std::cell::OnceCell::new() })
    }

    /// Where the file has to be written.
    fn file(&self) -> PathBuf {
        self.folder.join(self.target.file_name().unwrap_or_default())
    }

    /// Windows does not understand a question about a file with `&` in its path.
    fn folder_for_parts(&self) -> Result<PathBuf, SourceError> {
        let can_be_asked = |folder: &Path| !folder.to_string_lossy().contains('&');
        if can_be_asked(&self.folder) {
            return Ok(self.folder.clone());
        }
        let temporary = std::env::temp_dir();
        if !can_be_asked(&temporary) {
            return Err(ours("So many events cannot be saved in a folder with “&” in its name."));
        }
        let folder = new_folder(&temporary).map_err(|error| file_error(&error))?;
        Ok(self.elsewhere.get_or_init(|| folder).clone())
    }

    /// Puts the file over the target, and its sentences next to it. If it fails, what was there before is still there.
    /// Without `has_sentences`, what Windows had begun to write of them goes away with the folder.
    fn put_in_place(self, has_sentences: bool) -> io::Result<()> {
        let mut sentences = Vec::new();
        let folder = self.target.with_file_name(SENTENCES_FOLDER);
        let written = self.folder.join(SENTENCES_FOLDER);
        if has_sentences && written.is_dir() {
            for item in fs::read_dir(written)? {
                let item = item?;
                sentences.push((item.path(), folder.join(item.file_name())));
            }
        }
        let is_new = !sentences.is_empty() && !folder.is_dir();
        if is_new {
            fs::create_dir(&folder)?;
        }
        let result = replace(&sentences, &self.folder, || fs::rename(self.file(), &self.target));
        if is_new && result.is_err() {
            // It is empty again. If it stays, it does no harm.
            let _ = fs::remove_dir(&folder);
        }
        result
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        for folder in std::iter::once(&self.folder).chain(self.elsewhere.get()) {
            // Made by `new_folder`, so there is nothing of others inside. If it stays, nothing is lost.
            let _ = fs::remove_dir_all(folder);
        }
    }
}

fn new_folder(parent: &Path) -> io::Result<PathBuf> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    loop {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = parent.join(format!("~rsvc-{}-{number}.tmp", std::process::id()));
        match fs::create_dir(&folder) {
            // Left by a program that had the same number and did not end well.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number < 10_000 => {}
            result => return result.map(|()| folder),
        }
    }
}

/// Moves each file in its place, then does the `last` thing. If something fails it puts back those that were there, kept
/// meanwhile in `aside`.
fn replace(
    moves: &[(PathBuf, PathBuf)],
    aside: &Path,
    last: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let mut undo: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    let go = || -> io::Result<()> {
        for (ix, (from, to)) in moves.iter().enumerate() {
            let mut kept = None;
            if to.exists() {
                let place = aside.join(format!("before{ix}"));
                fs::rename(to, &place)?;
                kept = Some(place);
            }
            undo.push((to.as_path(), kept));
            fs::rename(from, to)?;
        }
        last()
    };
    let result = go();
    if result.is_err() {
        for (to, kept) in undo.into_iter().rev() {
            // It is the first error that has to be told.
            let _ = match kept {
                Some(kept) => fs::rename(kept, to),
                None => fs::remove_file(to),
            };
        }
    }
    result
}

/// They read the logs of the PC where they run, and write only in a temporary folder.
#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{event_filter::Query, logs::LogKind};
    use std::{ops::ControlFlow, sync::Arc};

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn chosen_events_become_groups_that_windows_accepts() {
        assert_eq!(
            conditions(vec![7, 5, 6, 6, 100, u64::MAX]),
            ["(EventRecordID&gt;=5 and EventRecordID&lt;=7) or EventRecordID=100"]
        );
        assert!(conditions(vec![u64::MAX]).is_empty());
        let count = |group: &String| group.matches("EventRecordID").count();
        // Alone: 20 in a group. In pairs: 10, which are 20 conditions. Mixed: a pair does not fit in the last free place.
        let alone = conditions((0..45).map(|ix| ix * 2).collect());
        assert_eq!(alone.iter().map(count).collect::<Vec<_>>(), [20, 20, 5]);
        let pairs = conditions((0..11).flat_map(|ix| [ix * 5, ix * 5 + 1]).collect());
        assert_eq!(pairs.iter().map(count).collect::<Vec<_>>(), [20, 2]);
        let mixed = conditions((0..19).map(|ix| ix * 2).chain([100, 101, 200]).collect());
        assert_eq!(mixed.iter().map(count).collect::<Vec<_>>(), [19, 3]);
    }

    #[test]
    fn each_log_is_asked_only_for_its_events() {
        let names = strings(&["System", r"file://C:\Bob's.evtx"]);
        let numbers = [(1 << 48) | 5, 9, 5, (3 << 48) | 5];
        assert_eq!(
            selects(&names, Place::View("mine"), &numbers),
            [
                "<Select Path=\"System\">*[System[EventRecordID=5 or EventRecordID=9]]</Select>",
                r#"<Select Path="file://C:\Bob's.evtx">*[System[EventRecordID=5]]</Select>"#,
            ]
        );
        let file = strings(&[r"file://C:\a&b.evtx"]);
        assert_eq!(
            selects(&file, Place::File(r"C:\a&b.evtx"), &[(2 << 48) | 5]),
            ["<Select>*[System[EventRecordID=5]]</Select>"]
        );
        // In one log the number is that of Windows, however large.
        let one = selects(&strings(&["System"]), Place::Log("System"), &[1 << 50]);
        assert_eq!(
            one,
            [format!("<Select Path=\"System\">*[System[EventRecordID={}]]</Select>", 1u64 << 50)]
        );
        let query = question(&selects(&names, Place::View("mine"), &numbers));
        assert_eq!(xml::query_paths(&query), names);
    }

    /// A folder that goes away with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            Self(new_folder(&std::env::temp_dir()).unwrap())
        }

        fn names(&self) -> Vec<String> {
            let items = fs::read_dir(&self.0).unwrap();
            let mut names: Vec<String> =
                items.map(|item| item.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_complete_file_takes_the_place_of_the_one_before() {
        let folder = Folder::new();
        let target = folder.0.join("a.txt");
        fs::write(&target, "before").unwrap();
        let work = Work::new(&target).unwrap();
        fs::write(work.file(), "after").unwrap();
        fs::create_dir(work.folder.join(SENTENCES_FOLDER)).unwrap();
        fs::write(work.folder.join(SENTENCES_FOLDER).join("a_1033.MTA"), "sentences").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "before");
        work.put_in_place(true).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "after");
        assert_eq!(folder.names(), [SENTENCES_FOLDER, "a.txt"]);
        let sentences = folder.0.join(SENTENCES_FOLDER).join("a_1033.MTA");
        assert_eq!(fs::read_to_string(sentences).unwrap(), "sentences");
    }

    #[test]
    fn half_made_sentences_are_not_left_behind() {
        let folder = Folder::new();
        let target = folder.0.join("a.txt");
        let half_made = || {
            let work = Work::new(&target).unwrap();
            fs::create_dir(work.folder.join(SENTENCES_FOLDER)).unwrap();
            fs::write(work.folder.join(SENTENCES_FOLDER).join("a_1033.MTA"), "half").unwrap();
            work
        };
        let work = half_made();
        fs::write(work.file(), "events").unwrap();
        work.put_in_place(false).unwrap();
        assert_eq!(folder.names(), ["a.txt"]);
        // The sentences are good, but the file is not there: the folder made for them goes away.
        assert!(half_made().put_in_place(true).is_err());
        assert_eq!(folder.names(), ["a.txt"]);
        assert_eq!(fs::read_to_string(&target).unwrap(), "events");
    }

    /// Whether Windows can add them depends on the PC.
    #[test]
    fn the_events_are_saved_even_if_windows_refuses_the_sentences() {
        let folder = Folder::new();
        let numbers = newest(3);
        let count = numbers.len() as u64;
        let request = SaveRequest {
            with_sentences: true,
            ..request(folder.0.join("a.evtx"), SaveFormat::Evtx, Some(numbers))
        };
        let saved = save(&request, &mut |_| ControlFlow::Continue(())).unwrap().unwrap();
        assert_eq!((saved.events, saved.unreadable), (Some(count), 0));
        let names = folder.names();
        match saved.without_sentences {
            None => assert_eq!(names, [SENTENCES_FOLDER, "a.evtx"]),
            Some(_) => assert_eq!(names, ["a.evtx"]),
        }
        // They are not asked for the other formats.
        let text = SaveRequest { format: SaveFormat::Xml, target: folder.0.join("a.xml"), ..request };
        let saved = save(&text, &mut |_| ControlFlow::Continue(())).unwrap().unwrap();
        assert_eq!(saved.without_sentences, None);
    }

    #[test]
    fn a_failure_leaves_what_was_there() {
        let folder = Folder::new();
        let path = |name: &str| folder.0.join(name);
        for (name, text) in [("old", "before"), ("new", "after"), ("new2", "after")] {
            fs::write(path(name), text).unwrap();
        }
        fs::create_dir(path("aside")).unwrap();
        let moves = [(path("new"), path("old")), (path("new2"), path("other"))];
        let result = replace(&moves, &path("aside"), || Err(io::Error::other("no")));
        assert_eq!(result.unwrap_err().to_string(), "no");
        assert_eq!(fs::read_to_string(path("old")).unwrap(), "before");
        assert!(!path("other").exists());

        // Without the new file nothing is touched, and the folder goes away.
        let target = path("old");
        let work = Work::new(&target).unwrap();
        assert!(work.put_in_place(true).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "before");
        assert_eq!(folder.names(), ["aside", "old"]);
        assert!(Work::new(&path("aside")).is_err(), "it is a folder");
    }

    /// About the log `System`.
    fn request(target: PathBuf, format: SaveFormat, numbers: Option<Vec<u64>>) -> SaveRequest {
        SaveRequest {
            log: LogName("System".into()),
            kind: LogKind::Admin,
            query: None,
            numbers,
            format,
            columns: Vec::new(),
            with_sentences: false,
            target,
        }
    }

    fn newest(count: usize) -> Vec<u64> {
        let mut logs = WindowsLogs::default();
        logs.open(&LogName("System".into()), LogKind::Admin).unwrap();
        logs.next(count).unwrap().lines.iter().map(|line| line.number).collect()
    }

    #[test]
    fn stopping_leaves_what_was_there() {
        let folder = Folder::new();
        let target = folder.0.join("a.out");
        fs::write(&target, "before").unwrap();
        let numbers = newest(250);
        for format in SaveFormat::ALL {
            for stop_at in [1, 2] {
                let mut calls = 0;
                let request = request(target.clone(), format, Some(numbers.clone()));
                let saved = save(&request, &mut |_| {
                    calls += 1;
                    if calls == stop_at { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
                });
                assert_eq!(saved, Ok(None), "{format:?}");
                assert_eq!(fs::read_to_string(&target).unwrap(), "before");
                assert_eq!(folder.names(), ["a.out"], "{format:?}");
            }
        }
    }

    #[test]
    fn the_chosen_events_are_saved_and_read_again() {
        let folder = Folder::new();
        let target = folder.0.join("Bob's & Ann's.evtx");
        // Far apart, so that there are more conditions than one `Select` can have.
        let mut numbers: Vec<u64> = newest(300).into_iter().step_by(3).collect();
        let request = request(target.clone(), SaveFormat::Evtx, Some(numbers.clone()));
        let saved = save(&request, &mut |_| ControlFlow::Continue(())).unwrap().unwrap();
        assert_eq!((saved.events, saved.unreadable), (Some(numbers.len() as u64), 0));
        assert!(saved.bytes > 0);
        assert_eq!(folder.names(), ["Bob's & Ann's.evtx"]);

        let file = LogName::file(&target.to_string_lossy());
        let mut logs = WindowsLogs::default();
        let info = logs.info(&file).unwrap();
        assert_eq!((info.kind, info.events.ready()), (LogKind::Operational, Some(&(numbers.len() as u64))));
        logs.open(&file, info.kind).unwrap();
        // Before the lines, as when it is opened again with an event already chosen.
        let oldest = *numbers.last().unwrap();
        assert!(matches!(&logs.events(&[oldest]).unwrap()[..], [(_, EventRead::Ready(_))]));
        let mut read: Vec<u64> = logs.next(1_000).unwrap().lines.iter().map(|line| line.number).collect();
        assert!(logs.events(&read).unwrap().iter().all(|(number, event)| {
            matches!(event, EventRead::Ready(event)
                if event.record_number.value() == Some(number) && event.log == "System")
        }));
        read.sort_unstable();
        numbers.sort_unstable();
        assert_eq!(read, numbers);

        // A filter on a file with those characters in its name.
        let path = file.0.replace('&', "&amp;");
        let query = Query::Xml(format!(
            "<QueryList><Query Id=\"0\" Path=\"{path}\"><Select Path=\"{path}\">*[System[EventRecordID={oldest}]]\
             </Select></Query></QueryList>"
        ));
        logs.open_query(&file, info.kind, false, Some(&query)).unwrap();
        let block = logs.next(10).unwrap();
        assert_eq!(block.lines.iter().map(|line| line.number).collect::<Vec<_>>(), [oldest]);
        drop(logs);

        // It cannot be written over itself.
        let itself = SaveRequest {
            log: file,
            kind: info.kind,
            query: Some(Arc::new(query)),
            numbers: None,
            ..request
        };
        assert!(save(&itself, &mut |_| ControlFlow::Continue(())).is_err());
        assert_eq!(event_lines::file_events(&target.to_string_lossy()), Ok(numbers.len() as u64));
    }

    #[test]
    fn a_view_saved_without_one_of_its_logs_says_which() {
        let folder = Folder::new();
        let missing = "rsvc-there-is-no-such-log";
        let record = newest(1)[0];
        let query = Arc::new(Query::Xml(format!(
            "<QueryList><Query Id=\"0\"><Select Path=\"System\">*[System[EventRecordID={record}]]</Select>\
             <Select Path=\"{missing}\">*</Select></Query></QueryList>"
        )));
        for (name, format) in [("a.evtx", SaveFormat::Evtx), ("a.xml", SaveFormat::Xml)] {
            let request = SaveRequest {
                log: LogName::view("mine"),
                query: Some(query.clone()),
                ..request(folder.0.join(name), format, None)
            };
            let saved = save(&request, &mut |_| ControlFlow::Continue(())).unwrap().unwrap();
            assert_eq!(saved.events, Some(1), "{name}");
            let refused: Vec<_> = saved.refused.iter().map(|(log, _)| &*log.0).collect();
            assert_eq!(refused, [missing], "{name}");
        }
    }

    #[test]
    fn the_events_of_a_view_come_from_the_right_logs() {
        let folder = Folder::new();
        let view = LogName::view("mine");
        let query = Arc::new(Query::Xml(
            "<QueryList><Query Id=\"0\"><Select Path=\"System\">*</Select><Select Path=\"Application\">*</Select>\
             </Query></QueryList>"
                .into(),
        ));
        let mut logs = WindowsLogs::default();
        logs.open_query(&view, LogKind::Admin, false, Some(&query)).unwrap();
        let mut numbers: Vec<u64> = logs.next(40).unwrap().lines.iter().map(|line| line.number).collect();
        let mut wanted: Vec<_> = logs.events(&numbers).unwrap().into_iter().map(|(_, read)| read).collect();
        let request = SaveRequest {
            log: view,
            query: Some(query),
            ..request(folder.0.join("a.evtx"), SaveFormat::Evtx, Some(numbers.clone()))
        };
        let saved = save(&request, &mut |_| ControlFlow::Continue(())).unwrap().unwrap();
        assert_eq!((saved.events, saved.unreadable), (Some(numbers.len() as u64), 0));

        let file = LogName::file(&request.target.to_string_lossy());
        logs.open(&file, LogKind::Operational).unwrap();
        numbers = logs.next(100).unwrap().lines.iter().map(|line| line.number).collect();
        let mut read: Vec<_> = logs.events(&numbers).unwrap().into_iter().map(|(_, read)| read).collect();
        let key = |read: &EventRead| match read {
            EventRead::Ready(event) => (event.log.clone(), event.record_number.value().copied(), event.id),
            EventRead::Gone | EventRead::Failed(_) => panic!("{read:?}"),
        };
        wanted.sort_by_key(key);
        read.sort_by_key(key);
        assert!(wanted.iter().map(key).eq(read.iter().map(key)));
    }

    #[test]
    fn nothing_chosen_and_wrong_places_are_errors() {
        let folder = Folder::new();
        let go = |request: &SaveRequest| save(request, &mut |_| ControlFlow::Continue(()));
        assert!(go(&request(folder.0.join("a.csv"), SaveFormat::Csv, Some(Vec::new()))).is_err());
        let missing = folder.0.join("no-such-folder").join("a.csv");
        assert_eq!(go(&request(missing, SaveFormat::Csv, None)), Err(SourceError::NotFound));
        for format in [SaveFormat::Evtx, SaveFormat::Xml] {
            let mut request = request(folder.0.join("a.out"), format, None);
            request.log = LogName("rsvc-there-is-no-such-log".into());
            assert!(go(&request).is_err());
            request.log = LogName::view("without a question");
            assert!(matches!(go(&request), Err(SourceError::InvalidQuery(_))));
        }
        assert!(folder.names().is_empty());
    }
}
