//! The files where the Event Viewer keeps the views and the saved logs, read and written here too, so that the two
//! programs show the same list (`docs/events.md`).
//!
//! What a file says is never trusted: it can be cut, huge or made by another program. What cannot be read is told, and what is
//! not understood stays in the file.

use roxmltree::{Document, Node, ParsingOptions};
use rsvc_core::{
    event_filter::{EventIds, Filter, FilterLevel, Logged, normalize_sid, parse_date_time},
    event_library::{
        Folder, ItemId, Library, LibraryChange, SavedLog, SavedLogDraft, Seen, Shelf, View, ViewDraft,
    },
    log_event::{EventTime, clean_inline, clean_multiline},
    logs::LogName,
    source::{Problem, SourceError},
    text::fold,
    time::LocalTime,
};
use rsvc_platform::{clock, error::file_error};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read as _, Write as _},
    ops::Range,
    path::{Component, Path, PathBuf},
};

const VIEWS: &str = "Views";
const SAVED_LOGS: &str = "ExternalLogs";
/// Inside the views: those of the programs. Only read, also when it is among the files of the user.
const PROGRAM_VIEWS: &str = "ApplicationViewsRootNode";
/// As the Event Viewer calls it.
const PROGRAM_VIEWS_LABEL: &str = "Application Views";
const EXTENSION: &str = "xml";
/// The places seen last, one for each line: date, log, name, divided by tabs.
const SEEN_FILE: &str = "event-places.txt";
const MAX_SEEN: usize = 20;

/// The question of a view of every log of a PC, more than 1,000, takes about a quarter.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// From one `<` to the next. The time to read the attributes of one element grows with the square of how many they are.
const MAX_XML_PIECE: usize = 128 * 1024;
const MAX_XML_NODES: u32 = 50_000;
/// For one shelf: files and folders, folders inside folders, bytes.
const MAX_ENTRIES: usize = 5_000;
const MAX_DEPTH: usize = 16;
const MAX_SHELF_BYTES: u64 = 16 * 1024 * 1024;
/// As in the Event Viewer.
const MAX_NAME_CHARS: usize = 100;
/// The Event Viewer does not open a longer path.
const MAX_PATH_CHARS: usize = 259;
const MAX_DESCRIPTION_CHARS: usize = 10_000;
/// Of a file made by others, before it is cut.
const MAX_SHOWN_CHARS: usize = 300;
const MAX_NUMBER: u32 = 100_000;

const NO_LINKS: &str = "It is a link to another place, which is not followed.";

/// The folders of the Event Viewer, and that of the app for the places seen last.
#[derive(Clone, Debug)]
pub struct Shelves {
    /// `%LOCALAPPDATA%\Microsoft\Event Viewer`.
    pub user: PathBuf,
    /// `%ProgramData%\Microsoft\Event Viewer`. Never written.
    pub shared: PathBuf,
    /// `%LOCALAPPDATA%\RustyWinAdmin`.
    pub app: PathBuf,
}

/// The views of the programs are given as shared, in a folder of their own: they can only be read.
pub(crate) fn read(shelves: &Shelves) -> Result<Library, SourceError> {
    let mut library = Library::default();
    for (base, is_shared) in [(&shelves.user, false), (&shelves.shared, true)] {
        for shelf in [Shelf::Views, Shelf::SavedLogs] {
            let root = root(base, shelf);
            if !root.is_absolute() {
                // Windows did not say where it is.
                let problem = ours("The folder of the Event Viewer is not known.");
                library.unreadable.push((shown(&root), problem.into()));
                continue;
            }
            let mut walk =
                Walk { shelf, entries: MAX_ENTRIES, bytes: MAX_SHELF_BYTES, library: &mut library };
            walk.folder(&root, &Folder { is_shared, path: Vec::new() });
        }
    }
    library.views.sort_by_cached_key(|view| (fold(&view.draft.name), view.id.clone()));
    library.saved.sort_by_cached_key(|log| (fold(&log.draft.name), log.id.clone()));
    for folders in [&mut library.view_folders, &mut library.saved_folders] {
        folders.sort();
        folders.dedup();
    }
    match read_seen(shelves) {
        Ok(seen) => library.seen = seen,
        Err(error) => library.unreadable.push((shown(&shelves.app.join(SEEN_FILE)), error.into())),
    }
    Ok(library)
}

pub(crate) fn change(shelves: &Shelves, change: &LibraryChange) -> Result<(), SourceError> {
    match change {
        LibraryChange::SaveView { id, folder, view } => save_item(
            shelves,
            Shelf::Views,
            id.as_ref(),
            folder,
            || new_view(view),
            |text, name| changed_view(text, name, view),
        ),
        LibraryChange::SaveLog { id, folder, log } => save_item(
            shelves,
            Shelf::SavedLogs,
            id.as_ref(),
            folder,
            || new_log(log),
            |text, name| changed_log(text, name, log),
        ),
        LibraryChange::Remove(id) => {
            let (path, shelf) = locate(shelves, id)?;
            // Only a file that is really a view or a saved log.
            check_item(shelf, &read_text(&path)?)?;
            fs::remove_file(&path).map_err(io_error)
        }
        LibraryChange::NewFolder(shelf, folder) => new_folder(shelves, *shelf, folder),
        LibraryChange::RenameFolder(shelf, folder, name) => rename_folder(shelves, *shelf, folder, name),
        LibraryChange::RemoveFolder(shelf, folder) => remove_folder(shelves, *shelf, folder),
        LibraryChange::Seen(seen) => write_seen(shelves, seen),
    }
}

pub(crate) fn read_view(file: &Path) -> Result<ViewDraft, SourceError> {
    let text = read_text(file)?;
    let name = stem(file);
    {
        let document = parse(&text)?;
        let root = document.root_element();
        if is(root, "QueryList") {
            check_query(root)?;
            let xml = text[root.range()].to_owned();
            return Ok(ViewDraft { name, description: String::new(), xml, fields: None });
        }
    }
    view_in(&text, &name)
}

pub(crate) fn write_view(view: &ViewDraft, file: &Path) -> Result<(), SourceError> {
    replace(file, &new_view(view)?)
}

// Reading the folders.

struct Walk<'a> {
    shelf: Shelf,
    /// How many can still be read.
    entries: usize,
    bytes: u64,
    library: &'a mut Library,
}

impl Walk<'_> {
    fn folder(&mut self, place: &Path, folder: &Folder) {
        // Not there: nothing was ever saved.
        let is_missing =
            |error: &io::Error| folder.path.is_empty() && error.kind() == io::ErrorKind::NotFound;
        match fs::symlink_metadata(place) {
            Ok(data) if data.file_type().is_symlink() => return self.unreadable(place, ours(NO_LINKS)),
            Err(error) if is_missing(&error) => return,
            _ => {}
        }
        let entries = match fs::read_dir(place) {
            Ok(entries) => entries,
            Err(error) if is_missing(&error) => return,
            Err(error) => return self.unreadable(place, io_error(error)),
        };
        for entry in entries {
            if self.entries == 0 {
                return self.unreadable(place, ours("There are too many files: some are not in the list."));
            }
            self.entries -= 1;
            match entry {
                Ok(entry) => self.entry(&entry, folder),
                Err(error) => self.unreadable(place, io_error(error)),
            }
        }
    }

    fn entry(&mut self, entry: &fs::DirEntry, folder: &Folder) {
        let path = entry.path();
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(error) => return self.unreadable(&path, io_error(error)),
        };
        if kind.is_symlink() {
            return self.unreadable(&path, ours(NO_LINKS));
        }
        if !kind.is_dir() {
            if has_extension(&path) {
                self.file(&path, folder);
            }
            return;
        }
        let Ok(name) = entry.file_name().into_string() else {
            return self.unreadable(&path, ours("Its name cannot be written."));
        };
        if folder.path.len() == MAX_DEPTH {
            return self.unreadable(&path, ours("There are too many folders one inside the other."));
        }
        if self.shelf == Shelf::Views && folder.path.is_empty() && is_program_views(&name) {
            let before = (self.library.views.len(), self.library.view_folders.len());
            let programs = Folder { is_shared: true, path: vec![PROGRAM_VIEWS_LABEL.into()] };
            self.folder(&path, &programs);
            // Windows makes it on every PC, and it is almost always empty.
            if before != (self.library.views.len(), self.library.view_folders.len()) {
                self.library.view_folders.push(programs);
            }
            return;
        }
        let mut inside = folder.clone();
        inside.path.push(name.into());
        let folders = match self.shelf {
            Shelf::Views => &mut self.library.view_folders,
            Shelf::SavedLogs => &mut self.library.saved_folders,
        };
        folders.push(inside.clone());
        self.folder(&path, &inside);
    }

    fn file(&mut self, path: &Path, folder: &Folder) {
        if let Err(error) = self.item(path, folder) {
            self.unreadable(path, error);
        }
    }

    fn item(&mut self, path: &Path, folder: &Folder) -> Result<(), SourceError> {
        let id = ItemId(path.to_str().ok_or_else(|| ours("Its name cannot be written."))?.into());
        if self.bytes == 0 {
            return Err(ours("There are too many files: this one was not read."));
        }
        let text = read_text(path)?;
        self.bytes = self.bytes.saturating_sub(text.len() as u64);
        let folder = folder.clone();
        match self.shelf {
            Shelf::Views => {
                self.library.views.push(View { id, folder, draft: view_in(&text, &stem(path))? });
            }
            Shelf::SavedLogs => {
                self.library.saved.push(SavedLog { id, folder, draft: log_in(&text, &stem(path))? });
            }
        }
        Ok(())
    }

    fn unreadable(&mut self, place: &Path, error: SourceError) {
        self.library.unreadable.push((shown(place), error.into()));
    }
}

fn root(base: &Path, shelf: Shelf) -> PathBuf {
    base.join(match shelf {
        Shelf::Views => VIEWS,
        Shelf::SavedLogs => SAVED_LOGS,
    })
}

fn is_program_views(name: &str) -> bool {
    name.eq_ignore_ascii_case(PROGRAM_VIEWS)
}

fn has_extension(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

fn stem(path: &Path) -> String {
    clean_inline(&path.file_stem().unwrap_or_default().to_string_lossy(), MAX_SHOWN_CHARS)
}

fn shown(path: &Path) -> std::sync::Arc<str> {
    path.to_string_lossy().into()
}

// Reading a file.

/// Without the mark of its encoding and the first line of the XML: they say how the text was written on the disk.
fn read_text(path: &Path) -> Result<String, SourceError> {
    let file = File::open(path).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err(ours("It is not a file."));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).map_err(io_error)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(ours("It is too large to be a view or a saved log."));
    }
    decode(&bytes).ok_or_else(|| ours("Its text is neither UTF-8 nor UTF-16."))
}

fn decode(bytes: &[u8]) -> Option<String> {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, rest) = bytes.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
        String::from_utf16(&units).ok().filter(|_| rest.is_empty())
    };
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes)?,
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes)?,
        [b'<', 0, ..] => utf16(bytes, u16::from_le_bytes)?,
        [0, b'<', ..] => utf16(bytes, u16::from_be_bytes)?,
        [0xef, 0xbb, 0xbf, rest @ ..] => std::str::from_utf8(rest).ok()?.to_owned(),
        _ => std::str::from_utf8(bytes).ok()?.to_owned(),
    };
    Some(without_declaration(&text).to_owned())
}

fn without_declaration(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let is_declared =
        text.strip_prefix("<?xml").is_some_and(|rest| rest.starts_with([' ', '\t', '\r', '\n']));
    match text.split_once("?>") {
        Some((_, rest)) if is_declared => rest.trim_start(),
        _ => text,
    }
}

/// It refuses the entities, so a small file cannot become a huge one.
fn parse(text: &str) -> Result<Document<'_>, SourceError> {
    if text.split('<').any(|piece| piece.len() > MAX_XML_PIECE) {
        return Err(ours("A part of its XML is too long."));
    }
    let options = ParsingOptions { nodes_limit: MAX_XML_NODES, ..Default::default() };
    Document::parse_with_options(text, options).map_err(|_| ours("It is not valid XML."))
}

fn is(node: Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

fn elements<'a, 'b: 'a>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children().filter(|child| child.is_element())
}

fn child<'a, 'b: 'a>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|child| is(*child, name))
}

/// `None`: there is more than a text.
fn only_content(node: Node) -> Option<String> {
    elements(node).next().is_none().then(|| content(node))
}

fn content(node: Node) -> String {
    node.children().filter(|child| child.is_text()).filter_map(|child| child.text()).collect()
}

/// The parts of a view that this app knows.
struct ViewParts<'a, 'b> {
    params: Option<Node<'a, 'b>>,
    /// `<QueryNode>`, which has the next ones inside.
    node: Node<'a, 'b>,
    name: Option<Node<'a, 'b>>,
    description: Option<Node<'a, 'b>>,
    list: Node<'a, 'b>,
}

impl<'a, 'b: 'a> ViewParts<'a, 'b> {
    fn find(root: Node<'a, 'b>) -> Result<Self, SourceError> {
        let found = || {
            let config = Some(root).filter(|root| is(*root, "ViewerConfig"))?;
            let config = child(config, "QueryConfig")?;
            let node = child(config, "QueryNode")?;
            Some(Self {
                params: child(config, "QueryParams"),
                node,
                name: child(node, "Name"),
                description: child(node, "Description"),
                list: child(node, "QueryList")?,
            })
        };
        let parts = found().ok_or_else(|| ours("It is not a view of the Event Viewer."))?;
        check_query(parts.list)?;
        Ok(parts)
    }
}

fn check_query(list: Node) -> Result<(), SourceError> {
    let asks =
        elements(list).filter(|query| is(*query, "Query")).any(|query| child(query, "Select").is_some());
    if asks { Ok(()) } else { Err(ours("The question of this view does not choose any event.")) }
}

/// `name`: for a view that does not have one.
fn view_in(text: &str, name: &str) -> Result<ViewDraft, SourceError> {
    let document = parse(text)?;
    let parts = ViewParts::find(document.root_element())?;
    Ok(ViewDraft {
        name: name_of(parts.name, name),
        description: description_of(parts.description),
        xml: text[parts.list.range()].to_owned(),
        fields: fields_of(parts.params, parts.list),
    })
}

/// The text of the node, then the one that is the same in every language. `ResourceId` names a text inside a library of
/// Windows, which is not looked for here.
fn label(node: Option<Node>) -> String {
    let Some(node) = node else { return String::new() };
    let text = content(node);
    if text.trim().is_empty() {
        node.attribute("LanguageNeutralValue").unwrap_or_default().to_owned()
    } else {
        text
    }
}

fn name_of(node: Option<Node>, otherwise: &str) -> String {
    let name = clean_inline(&label(node), MAX_SHOWN_CHARS);
    if name.is_empty() { otherwise.to_owned() } else { name }
}

fn description_of(node: Option<Node>) -> String {
    clean_multiline(&label(node), MAX_DESCRIPTION_CHARS)
}

struct LogParts<'a, 'b> {
    node: Node<'a, 'b>,
    name: Option<Node<'a, 'b>>,
    description: Option<Node<'a, 'b>>,
    file: Node<'a, 'b>,
}

impl<'a, 'b: 'a> LogParts<'a, 'b> {
    /// The Event Viewer writes `<ExternalLog>` directly in the root. Another place is accepted too.
    fn find(root: Node<'a, 'b>) -> Result<Self, SourceError> {
        let node = Some(root)
            .filter(|root| is(*root, "ViewerConfig"))
            .and_then(|root| root.descendants().find(|node| is(*node, "ExternalLog")));
        let parts = node.and_then(|node| {
            Some(Self {
                node,
                name: child(node, "Name"),
                description: child(node, "Description"),
                file: child(node, "FilePath")?,
            })
        });
        parts.ok_or_else(|| ours("It is not a saved log of the Event Viewer."))
    }
}

fn log_in(text: &str, name: &str) -> Result<SavedLogDraft, SourceError> {
    let document = parse(text)?;
    let parts = LogParts::find(document.root_element())?;
    let file = content(parts.file);
    let file = file.trim();
    if file.is_empty() || file.chars().any(char::is_control) {
        return Err(ours("It does not say which file has the events."));
    }
    Ok(SavedLogDraft {
        name: name_of(parts.name, name),
        description: description_of(parts.description),
        file: file.into(),
    })
}

fn check_item(shelf: Shelf, text: &str) -> Result<(), SourceError> {
    match shelf {
        Shelf::Views => view_in(text, "").map(drop),
        Shelf::SavedLogs => log_in(text, "").map(drop),
    }
}

// What a view asks, as fields.

/// `<Simple>`, only if the question made from it means the same as the one that Windows gets.
fn fields_of(params: Option<Node>, list: Node) -> Option<Filter> {
    let question = Question::read(list)?;
    let mut params = elements(params?);
    let simple = params.next().filter(|simple| is(*simple, "Simple"))?;
    if params.next().is_some() {
        return None;
    }
    let mut filter = Filter::default();
    let mut levels = Vec::new();
    let mut tasks = Vec::new();
    for field in elements(simple) {
        let value = only_content(field)?;
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match field.tag_name().name() {
            // Only which of the two lists the Event Viewer shows first, and the dates that are already in the question.
            "BySource" | "FromDate" | "ToDate" => {}
            "Channel" => filter.logs = items(value).map(|name| LogName(name.into())).collect(),
            "Level" => {
                for level in items(value) {
                    levels.push(match level {
                        "1" => FilterLevel::Critical,
                        "2" => FilterLevel::Error,
                        "3" => FilterLevel::Warning,
                        "4" | "0" => FilterLevel::Information,
                        "5" => FilterLevel::Verbose,
                        _ => return None,
                    });
                }
            }
            "Source" => filter.sources = items(value).map(str::to_owned).collect(),
            "Computer" => filter.computers = items(value).map(str::to_owned).collect(),
            "User" => filter.users = items(value).map(str::to_owned).collect(),
            "Task" => tasks = items(value).map(|task| task.parse::<u32>().ok()).collect::<Option<_>>()?,
            "EventId" => filter.event_ids = EventIds::parse(value).ok()?,
            "KeyWords" => filter.keywords = value.parse().ok()?,
            "RelativeTimeInfo" => {
                filter.logged = match value.parse::<u32>().ok()? {
                    0 => Logged::Any,
                    1 => Logged::LastHour,
                    2 => Logged::Last12Hours,
                    3 => Logged::Last24Hours,
                    4 => Logged::Last7Days,
                    5 => Logged::Last30Days,
                    _ => question.dates()?,
                }
            }
            _ => return None,
        }
    }
    filter.levels = FilterLevel::ALL.into_iter().filter(|level| levels.contains(level)).collect();
    if filter.sources.len() == 1 {
        filter.tasks = tasks;
    }
    let first = filter.logs.first()?;
    let xml = filter.to_xml_resolved(first, to_utc, |user| Ok(user.to_owned())).ok()?;
    let document = parse(&xml).ok()?;
    let is_same = Question::read(document.root_element())? == question;
    is_same.then_some(filter)
}

fn items(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').map(str::trim).filter(|item| !item.is_empty())
}

fn to_utc(local: EventTime) -> EventTime {
    EventTime { time: clock::local_to_utc(local.time), second: local.second }
}

/// What a `<QueryList>` asks, so that two of them can be compared by what they mean: neither the order nor the spaces count.
#[derive(Debug, PartialEq, Eq)]
struct Question {
    /// Log, in small letters, and condition.
    select: BTreeSet<(String, Condition)>,
    suppress: BTreeSet<(String, Condition)>,
}

impl Question {
    /// `None`: there is something that is not understood.
    fn read(list: Node) -> Option<Self> {
        let mut question = Self { select: BTreeSet::new(), suppress: BTreeSet::new() };
        let mut queries = 0;
        for query in elements(list) {
            queries += 1;
            if !is(query, "Query") || !query.attributes().all(|a| matches!(a.name(), "Id" | "Path")) {
                return None;
            }
            for part in elements(query) {
                let set = match part.tag_name().name() {
                    "Select" => &mut question.select,
                    "Suppress" => &mut question.suppress,
                    _ => return None,
                };
                if !part.attributes().all(|attribute| attribute.name() == "Path") {
                    return None;
                }
                let path = part.attribute("Path").or(query.attribute("Path"))?;
                set.insert((path.trim().to_lowercase(), Condition::parse(&only_content(part)?)?));
            }
        }
        // What is taken away is taken away only from the same query.
        let is_clear = !question.select.is_empty() && (question.suppress.is_empty() || queries == 1);
        is_clear.then_some(question)
    }

    /// The values that an attribute is compared with.
    fn values(&self, attribute: &str, sign: &str) -> BTreeSet<&str> {
        let mut found = BTreeSet::new();
        for (_, condition) in &self.select {
            condition.values(attribute, sign, &mut found);
        }
        found
    }

    /// Local, from those written in the question, which are in UTC.
    fn dates(&self) -> Option<Logged> {
        let date = |sign| {
            let mut dates = self.values("@SystemTime", sign).into_iter();
            match (dates.next(), dates.next()) {
                (None, _) => Some(None),
                (Some(date), None) => to_local(date).map(Some),
                _ => None,
            }
        };
        Some(Logged::Custom { from: date(">=")?, to: date("<=")? })
    }
}

fn to_local(utc: &str) -> Option<EventTime> {
    let (time, zone) = LocalTime::parse(utc)?;
    let second = utc.trim().get(17..19)?.parse::<u8>().ok().filter(|second| *second < 60)?;
    let time = time.plus_minutes(clock::utc_offset(time).filter(|_| zone == Some(0))?);
    Some(EventTime { time, second })
}

/// The part of XPath that Windows understands.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Condition {
    Any(BTreeSet<Condition>),
    All(BTreeSet<Condition>),
    Compare(Box<Condition>, &'static str, Box<Condition>),
    /// Each step with its conditions: `*[System[Level=2]]` is one step with one condition.
    Path(Vec<(String, Vec<Condition>)>),
    Call(String, Vec<Condition>),
    Text(String),
    Number(u64),
}

impl Condition {
    fn parse(text: &str) -> Option<Self> {
        let mut reader = Reader { tokens: tokens(text)?, at: 0, depth: 0 };
        let condition = reader.any()?;
        (reader.at == reader.tokens.len()).then_some(condition)
    }

    /// Several joined by `or` or by `and`. The parentheses that do not change the meaning disappear.
    fn joined(parts: Vec<Self>, is_any: bool) -> Self {
        let mut set = BTreeSet::new();
        for part in parts {
            match part {
                Self::Any(inside) if is_any => set.extend(inside),
                Self::All(inside) if !is_any => set.extend(inside),
                other => {
                    set.insert(other);
                }
            }
        }
        match set.pop_first() {
            Some(only) if set.is_empty() => only,
            first => {
                set.extend(first);
                if is_any { Self::Any(set) } else { Self::All(set) }
            }
        }
    }

    fn values<'a>(&'a self, attribute: &str, wanted: &str, found: &mut BTreeSet<&'a str>) {
        match self {
            Self::Any(inside) | Self::All(inside) => {
                for condition in inside {
                    condition.values(attribute, wanted, found);
                }
            }
            Self::Path(steps) => {
                for condition in steps.iter().flat_map(|(_, conditions)| conditions) {
                    condition.values(attribute, wanted, found);
                }
            }
            Self::Compare(left, sign, right) => {
                if let (Self::Path(steps), Self::Text(value)) = (&**left, &**right)
                    && *sign == wanted
                    && matches!(&steps[..], [(name, _)] if name == attribute)
                {
                    found.insert(value);
                }
            }
            Self::Call(..) | Self::Text(_) | Self::Number(_) => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Text(&'a str),
    Number(u64),
    Sign(&'static str),
}

const COMPARISONS: [&str; 6] = ["<=", ">=", "!=", "<", ">", "="];
const OTHER_SIGNS: [&str; 8] = ["*", "/", "[", "]", "(", ")", ",", "@"];

fn tokens(text: &str) -> Option<Vec<Token<'_>>> {
    let mut tokens = Vec::new();
    let mut rest = text.trim_start();
    while let Some(first) = rest.chars().next() {
        let sign = COMPARISONS.into_iter().chain(OTHER_SIGNS).find(|sign| rest.starts_with(sign));
        let after = if matches!(first, '"' | '\'') {
            let (text, after) = rest[1..].split_once(first)?;
            tokens.push(Token::Text(text));
            after
        } else if let Some(sign) = sign {
            tokens.push(Token::Sign(sign));
            &rest[sign.len()..]
        } else {
            let is_inside = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':');
            let (word, after) = rest.split_at(rest.find(|c: char| !is_inside(c)).unwrap_or(rest.len()));
            tokens.push(match word.chars().next()? {
                '0'..='9' => Token::Number(word.parse().ok()?),
                _ => Token::Name(word),
            });
            after
        };
        rest = after.trim_start();
    }
    Some(tokens)
}

struct Reader<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn take(&mut self, token: Token) -> bool {
        let is_next = self.tokens.get(self.at) == Some(&token);
        self.at += usize::from(is_next);
        is_next
    }

    fn any(&mut self) -> Option<Condition> {
        const MAX_DEPTH: usize = 32;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let mut parts = vec![self.all()?];
        while self.take(Token::Name("or")) {
            parts.push(self.all()?);
        }
        self.depth -= 1;
        Some(Condition::joined(parts, true))
    }

    fn all(&mut self) -> Option<Condition> {
        let mut parts = vec![self.compare()?];
        while self.take(Token::Name("and")) {
            parts.push(self.compare()?);
        }
        Some(Condition::joined(parts, false))
    }

    fn compare(&mut self) -> Option<Condition> {
        let left = self.value()?;
        for sign in COMPARISONS {
            if self.take(Token::Sign(sign)) {
                return Some(Condition::Compare(Box::new(left), sign, Box::new(self.value()?)));
            }
        }
        Some(left)
    }

    fn value(&mut self) -> Option<Condition> {
        let token = *self.tokens.get(self.at)?;
        match token {
            Token::Text(text) => {
                self.at += 1;
                Some(Condition::Text(text.to_owned()))
            }
            Token::Number(number) => {
                self.at += 1;
                Some(Condition::Number(number))
            }
            Token::Sign("(") => {
                self.at += 1;
                let inside = self.any()?;
                self.take(Token::Sign(")")).then_some(inside)
            }
            Token::Name(name) if self.tokens.get(self.at + 1) == Some(&Token::Sign("(")) => {
                self.at += 2;
                let mut values = vec![self.any()?];
                while self.take(Token::Sign(",")) {
                    values.push(self.any()?);
                }
                self.take(Token::Sign(")")).then(|| Condition::Call(name.to_owned(), values))
            }
            _ => self.path(),
        }
    }

    fn path(&mut self) -> Option<Condition> {
        let mut steps = Vec::new();
        loop {
            let mark = if self.take(Token::Sign("@")) { "@" } else { "" };
            let name = match *self.tokens.get(self.at)? {
                Token::Name(name) => name,
                Token::Sign("*") => "*",
                _ => return None,
            };
            self.at += 1;
            let mut conditions = Vec::new();
            while self.take(Token::Sign("[")) {
                conditions.push(self.any()?);
                if !self.take(Token::Sign("]")) {
                    return None;
                }
            }
            steps.push((format!("{mark}{name}"), conditions));
            if !self.take(Token::Sign("/")) {
                return Some(Condition::Path(steps));
            }
        }
    }
}

// Writing a file.

/// The `<QueryList>` of a view, checked, without what is around it.
fn checked_list(xml: &str) -> Result<String, SourceError> {
    let xml = without_declaration(xml);
    let refused = |reason: &str| SourceError::InvalidQuery(reason.into());
    let document = parse(xml).map_err(|_| refused("The XML of the question is not well formed."))?;
    let root = document.root_element();
    if !is(root, "QueryList") {
        return Err(refused("The root element of the question must be QueryList."));
    }
    check_query(root).map_err(|_| refused("The question does not choose any event."))?;
    Ok(xml[root.range()].to_owned())
}

fn checked_name(name: &str) -> Result<&str, SourceError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ours("Write a name."));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(ours("The name can be at most 100 characters long."));
    }
    if clean_inline(name, MAX_NAME_CHARS) != name {
        return Err(ours("The name has characters that cannot be seen."));
    }
    Ok(name)
}

fn checked_description(text: &str) -> Result<&str, SourceError> {
    if text.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(ours("The description can be at most 10,000 characters long."));
    }
    if text.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')) {
        return Err(ours("The description has characters that cannot be written."));
    }
    Ok(text)
}

fn checked_file(file: &Path) -> Result<&str, SourceError> {
    let text = file.to_str().filter(|text| !text.chars().any(char::is_control));
    let text = text.ok_or_else(|| ours("The name of this file cannot be written."))?;
    if !file.is_absolute() || text.trim() != text {
        return Err(ours("The file of a saved log needs its full path."));
    }
    Ok(text)
}

fn checked_size(text: String) -> Result<String, SourceError> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(ours("This view is too large to be saved."));
    }
    Ok(text)
}

fn element(name: &str, text: &str) -> String {
    format!("<{name}>{}</{name}>", escape(text))
}

fn description_element(text: &str) -> String {
    if text.trim().is_empty() { String::new() } else { element("Description", text) }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // Otherwise who reads it changes it to a new line.
            '\r' => out.push_str("&#xD;"),
            '\u{fffe}' | '\u{ffff}' => out.push('?'),
            c => out.push(c),
        }
    }
    out
}

/// On one line and in the order of the Event Viewer.
fn new_view(view: &ViewDraft) -> Result<String, SourceError> {
    let list = checked_list(&view.xml)?;
    checked_size(format!(
        "<ViewerConfig><QueryConfig><QueryParams>{}</QueryParams><QueryNode>{}{}\
         <SuppressQueryExecutionErrors>1</SuppressQueryExecutionErrors>{list}\
         </QueryNode></QueryConfig></ViewerConfig>",
        params(view.fields.as_ref(), &list, false),
        element("Name", checked_name(&view.name)?),
        description_element(checked_description(&view.description)?),
    ))
}

fn new_log(log: &SavedLogDraft) -> Result<String, SourceError> {
    checked_size(format!(
        "<ViewerConfig><ExternalLog>{}{}{}</ExternalLog></ViewerConfig>",
        element("Name", checked_name(&log.name)?),
        description_element(checked_description(&log.description)?),
        element("FilePath", checked_file(&log.file)?),
    ))
}

/// What the Event Viewer needs to show the fields of a view, if it can say them.
fn params(fields: Option<&Filter>, list: &str, by_source: bool) -> String {
    fields.and_then(|filter| simple(filter, list, by_source)).unwrap_or_else(|| "<UserQuery />".into())
}

fn simple(filter: &Filter, list: &str, by_source: bool) -> Option<String> {
    // The Event Viewer accepts one user, and writes twice a quote that is in a name.
    let has_quote = filter.sources.iter().chain(&filter.computers).any(|name| name.contains('\''));
    if filter.about.is_some() || filter.users.len() > 1 || has_quote {
        return None;
    }
    let list = parse(list).ok()?;
    let question = Question::read(list.root_element())?;
    let joined = |items: Vec<String>| items.join(",");

    let levels: Vec<&str> = FilterLevel::ALL
        .into_iter()
        .filter(|level| filter.levels.contains(level))
        .map(|level| match level {
            FilterLevel::Critical => "1",
            FilterLevel::Error => "2",
            FilterLevel::Warning => "3",
            FilterLevel::Information => "4,0",
            FilterLevel::Verbose => "5",
        })
        .collect();
    let tasks = if filter.sources.len() == 1 { &filter.tasks[..] } else { &[] };
    // In a filter a user can be written by name. In the question there is always the SID, which is what is needed here.
    let user = filter.users.first().map(|user| {
        let users = question.values("@UserID", "=");
        normalize_sid(user).or_else(|| users.first().map(|sid| (*sid).to_owned())).unwrap_or_default()
    });
    let (period, from, to) = match filter.logged {
        Logged::Any | Logged::Custom { from: None, to: None } => (0, None, None),
        Logged::LastHour => (1, None, None),
        Logged::Last12Hours => (2, None, None),
        Logged::Last24Hours => (3, None, None),
        Logged::Last7Days => (4, None, None),
        Logged::Last30Days => (5, None, None),
        Logged::Custom { from, to } => (6, from, to),
    };
    let fields = [
        ("BySource", if by_source { "True" } else { "False" }.to_owned()),
        ("Channel", joined(filter.logs.iter().map(|log| log.0.to_string()).collect())),
        ("Source", filter.sources.join(",")),
        ("Computer", filter.computers.join(",")),
        ("Level", levels.join(",")),
        ("Task", joined(tasks.iter().map(u32::to_string).collect())),
        ("KeyWords", if filter.keywords == 0 { String::new() } else { filter.keywords.to_string() }),
        ("EventId", filter.event_ids.format()),
        ("User", user.unwrap_or_default()),
        ("RelativeTimeInfo", period.to_string()),
        ("FromDate", from.map(|time| ticks(time, 0).to_string()).unwrap_or_default()),
        ("ToDate", to.map(|time| ticks(time, 999).to_string()).unwrap_or_default()),
    ];
    let fields = fields.iter().filter(|(_, value)| !value.is_empty());
    let simple: String = fields.map(|(name, value)| element(name, value)).collect();
    let simple = format!("<Simple>{simple}</Simple>");
    // Read again, it must ask the same: a comma in a name, for example, makes two of it.
    let written = format!("<QueryParams>{simple}</QueryParams>");
    let written = parse(&written).ok()?;
    fields_of(Some(written.root_element()), list.root_element())?;
    Some(simple)
}

/// The local time as .NET counts it: tenths of a microsecond from the year 1.
fn ticks(time: EventTime, millis: i64) -> i64 {
    const FROM_YEAR_1_TO_1970: i64 = 62_135_596_800;
    let seconds = time.time.minutes_from_1970() * 60 + i64::from(time.second) + FROM_YEAR_1_TO_1970;
    seconds * 10_000_000 + millis * 10_000
}

type Edits = Vec<(Range<usize>, String)>;

/// The same file with this view. Everything else in it stays: the columns, the order, and what this app does not know.
fn changed_view(text: &str, name: &str, view: &ViewDraft) -> Result<String, SourceError> {
    let old = view_in(text, name)?;
    let list = checked_list(&view.xml)?;
    let document = parse(text)?;
    let parts = ViewParts::find(document.root_element())?;
    let mut edits = label_edits(
        parts.node,
        (parts.name, parts.description),
        (&old.name, &old.description),
        (&view.name, &view.description),
    )?;
    if old.xml != list || old.fields != view.fields {
        let by_source = parts.params.and_then(|params| child(child(params, "Simple")?, "BySource"));
        let by_source = by_source.is_some_and(|node| content(node).trim().eq_ignore_ascii_case("true"));
        let mut new = Some(params(view.fields.as_ref(), &list, by_source));
        if let Some(old) = parts.params {
            for node in elements(old).filter(|node| is(*node, "Simple") || is(*node, "UserQuery")) {
                edits.push((node.range(), new.take().unwrap_or_default()));
            }
        }
        if let Some(new) = new {
            let others = parts.params.into_iter().flat_map(elements);
            let others: String = others.map(|node| &text[node.range()]).collect();
            let at =
                parts.params.map_or(parts.node.range().start..parts.node.range().start, |old| old.range());
            edits.push((at, format!("<QueryParams>{new}{others}</QueryParams>")));
        }
        edits.push((parts.list.range(), list.clone()));
    }
    let new = checked_size(edited(text, edits))?;
    match view_in(&new, name) {
        Ok(read) if read.xml == list => Ok(new),
        _ => Err(ours("This view cannot be changed without damaging its file.")),
    }
}

fn changed_log(text: &str, name: &str, log: &SavedLogDraft) -> Result<String, SourceError> {
    let old = log_in(text, name)?;
    let document = parse(text)?;
    let parts = LogParts::find(document.root_element())?;
    let mut edits = label_edits(
        parts.node,
        (parts.name, parts.description),
        (&old.name, &old.description),
        (&log.name, &log.description),
    )?;
    if old.file != log.file {
        edits.push((parts.file.range(), element("FilePath", checked_file(&log.file)?)));
    }
    let new = checked_size(edited(text, edits))?;
    match log_in(&new, name) {
        Ok(read) if read.file == log.file => Ok(new),
        _ => Err(ours("This saved log cannot be changed without damaging its file.")),
    }
}

/// Name and description. One that did not change keeps its translations, which would hide a new one.
fn label_edits(
    parent: Node,
    (name, description): (Option<Node>, Option<Node>),
    old: (&str, &str),
    new: (&str, &str),
) -> Result<Edits, SourceError> {
    let mut edits = Edits::new();
    let start = parent.first_element_child().map_or(parent.range().end, |first| first.range().start);
    let after_name = name.map_or(start, |name| name.range().end);
    let mut at_start = String::new();
    if old.0 != new.0 {
        let text = element("Name", checked_name(new.0)?);
        match name {
            Some(node) => edits.push((node.range(), text)),
            None => at_start = text,
        }
    }
    // Only other ends of the lines are not a change.
    if old.1 != new.1.replace("\r\n", "\n").replace('\r', "\n") {
        let text = description_element(checked_description(new.1)?);
        match description {
            Some(node) => edits.push((node.range(), text)),
            None if name.is_some() => edits.push((after_name..after_name, text)),
            None => at_start.push_str(&text),
        }
    }
    edits.push((start..start, at_start));
    Ok(edits)
}

/// From the last one, so that the places of the others stay good. Something that goes where another part begins is put before it.
fn edited(text: &str, mut edits: Edits) -> String {
    edits.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    let mut text = text.to_owned();
    for (range, new) in edits {
        text.replace_range(range, &new);
    }
    text
}

// Changing the folders.

fn save_item(
    shelves: &Shelves,
    shelf: Shelf,
    id: Option<&ItemId>,
    folder: &Folder,
    new: impl FnOnce() -> Result<String, SourceError>,
    changed: impl FnOnce(&str, &str) -> Result<String, SourceError>,
) -> Result<(), SourceError> {
    let place = folder_place(shelves, shelf, folder)?;
    let Some(id) = id else {
        let text = new()?;
        ensure_folder(&place, folder)?;
        return create(&place, shelf, &text).map(drop);
    };
    let (path, found) = locate(shelves, id)?;
    if found != shelf {
        return Err(not_ours());
    }
    let old = read_text(&path)?;
    if path.parent().is_some_and(|parent| is_same_path(parent, &place)) {
        let text = changed(&old, &stem(&path))?;
        return if old == text { Ok(()) } else { replace(&path, &text) };
    }
    // There the file has another name: an item that was called like its file gets a name of its own.
    let text = changed(&old, "")?;
    ensure_folder(&place, folder)?;
    let copy = create(&place, shelf, &text)?;
    fs::remove_file(&path).map_err(|error| {
        // Better in the old place than twice.
        let _ = fs::remove_file(&copy);
        io_error(error)
    })
}

fn is_same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// The file of an item of the user. Everything that is not one of them is refused.
fn locate(shelves: &Shelves, id: &ItemId) -> Result<(PathBuf, Shelf), SourceError> {
    let path = Path::new(&*id.0);
    for shelf in [Shelf::Views, Shelf::SavedLogs] {
        if path.starts_with(root(&shelves.shared, shelf)) {
            return Err(only_read());
        }
        let root = root(&shelves.user, shelf);
        let Ok(inside) = path.strip_prefix(&root) else { continue };
        let mut names = Vec::new();
        for part in inside.components() {
            match part {
                Component::Normal(name) => names.push(name.to_str().ok_or_else(not_ours)?),
                _ => return Err(not_ours()),
            }
        }
        if !root.is_absolute() || names.is_empty() || !names.iter().all(|name| is_safe(name)) {
            return Err(not_ours());
        }
        if shelf == Shelf::Views && is_program_views(names[0]) {
            return Err(only_read());
        }
        if !has_extension(path) {
            return Err(not_ours());
        }
        check_links(&root, &names)?;
        // Built again from the names that were checked.
        let path = names.iter().fold(root, |path, name| path.join(name));
        return Ok((path, shelf));
    }
    Err(not_ours())
}

/// Where a folder of the user is. It can be missing.
fn folder_place(shelves: &Shelves, shelf: Shelf, folder: &Folder) -> Result<PathBuf, SourceError> {
    if folder.is_shared {
        return Err(only_read());
    }
    let root = root(&shelves.user, shelf);
    if !root.is_absolute() {
        return Err(ours("The folder of the Event Viewer is not known."));
    }
    if shelf == Shelf::Views && folder.path.first().is_some_and(|name| is_program_views(name)) {
        return Err(only_read());
    }
    if !folder.path.iter().all(|name| is_safe(name)) {
        return Err(ours("This name of a folder is not valid."));
    }
    let names: Vec<&str> = folder.path.iter().map(|name| &**name).collect();
    check_links(&root, &names)?;
    Ok(names.iter().fold(root, |path, name| path.join(name)))
}

/// A link inside the shelf could lead anywhere, and a short name such as `APPLIC~1` hides which folder it is.
fn check_links(root: &Path, names: &[&str]) -> Result<(), SourceError> {
    let mut place = root.to_owned();
    for name in std::iter::once(None).chain(names.iter().map(Some)) {
        if let Some(name) = name {
            place.push(name);
        }
        match fs::symlink_metadata(&place) {
            Ok(data) if data.file_type().is_symlink() => return Err(ours(NO_LINKS)),
            Ok(_) if name.is_some_and(|name| name.contains('~')) && !is_listed(&place)? => {
                return Err(ours("It is the short name of something else."));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(io_error(error)),
        }
    }
    Ok(())
}

/// Whether this is the name that its folder shows.
fn is_listed(place: &Path) -> Result<bool, SourceError> {
    let (Some(parent), Some(name)) = (place.parent(), place.file_name()) else { return Ok(false) };
    let name = name.to_string_lossy().to_lowercase();
    for entry in fs::read_dir(parent).map_err(io_error)? {
        if entry.map_err(io_error)?.file_name().to_string_lossy().to_lowercase() == name {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether Windows takes it for the name of one file or folder, exactly as it is written.
fn is_safe(name: &str) -> bool {
    let is_wrong =
        |c: char| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    // Windows takes away the last points and spaces, so "..." would be the folder itself.
    let is_plain = !name.is_empty() && !name.ends_with(['.', ' ']) && !name.chars().any(is_wrong);
    is_plain && !is_reserved(name)
}

/// The names of the devices, also with an extension.
fn is_reserved(name: &str) -> bool {
    let name = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    if matches!(&*name, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") {
        return true;
    }
    let number = name.strip_prefix("COM").or_else(|| name.strip_prefix("LPT")).unwrap_or_default();
    let mut number = number.chars();
    matches!((number.next(), number.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
}

fn checked_folder_name(name: &str) -> Result<(), SourceError> {
    if checked_name(name)? != name || !is_safe(name) {
        return Err(ours(
            "The name of a folder cannot begin or end with a space, end with a point, be a name kept by Windows such as CON, \
             or have one of these characters: < > : \" / \\ | ? *",
        ));
    }
    if is_program_views(name) || name.eq_ignore_ascii_case(PROGRAM_VIEWS_LABEL) {
        return Err(ours("This name is kept for the views of the programs."));
    }
    Ok(())
}

fn check_length(place: &Path) -> Result<(), SourceError> {
    const LONGEST_FILE: usize = r"\View_100000.xml".len();
    if place.to_string_lossy().encode_utf16().count() + LONGEST_FILE > MAX_PATH_CHARS {
        return Err(ours("The path of this folder is too long."));
    }
    Ok(())
}

fn ensure_folder(place: &Path, folder: &Folder) -> Result<(), SourceError> {
    check_length(place)?;
    if place.is_dir() {
        return Ok(());
    }
    for name in &folder.path {
        checked_folder_name(name)?;
    }
    if folder.path.len() > MAX_DEPTH {
        return Err(ours("There are too many folders one inside the other."));
    }
    fs::create_dir_all(place).map_err(io_error)
}

fn new_folder(shelves: &Shelves, shelf: Shelf, folder: &Folder) -> Result<(), SourceError> {
    let Some((name, outer)) = folder.path.split_last() else { return Err(ours("Write a name.")) };
    checked_folder_name(name)?;
    if folder.path.len() > MAX_DEPTH {
        return Err(ours("There are too many folders one inside the other."));
    }
    let outer = Folder { is_shared: folder.is_shared, path: outer.to_vec() };
    let parent = folder_place(shelves, shelf, &outer)?;
    let place = folder_place(shelves, shelf, folder)?;
    check_length(&place)?;
    if outer.path.is_empty() {
        ensure_folder(&parent, &outer)?;
    }
    check_free(&parent, name, None)?;
    fs::create_dir(&place).map_err(io_error)
}

fn rename_folder(shelves: &Shelves, shelf: Shelf, folder: &Folder, name: &str) -> Result<(), SourceError> {
    let place = folder_place(shelves, shelf, folder)?;
    let (Some(old), Some(parent)) = (folder.path.last(), place.parent()) else {
        return Err(ours("This folder cannot be renamed."));
    };
    checked_folder_name(name)?;
    let new = parent.join(name);
    check_length(&new)?;
    check_folder(&place)?;
    check_free(parent, name, Some(old))?;
    // Windows can put a folder in the place of an empty one, also found by its short name.
    check_links(parent, &[name])?;
    fs::rename(&place, new).map_err(io_error)
}

fn check_folder(place: &Path) -> Result<(), SourceError> {
    if fs::symlink_metadata(place).map_err(io_error)?.is_dir() { Ok(()) } else { Err(SourceError::NotFound) }
}

/// Windows does not tell capital letters from small ones, but in some folders it can be told to.
fn check_free(parent: &Path, name: &str, except: Option<&str>) -> Result<(), SourceError> {
    for entry in fs::read_dir(parent).map_err(io_error)? {
        let other = entry.map_err(io_error)?.file_name();
        let other = other.to_string_lossy();
        if other.to_lowercase() == name.to_lowercase() && except != Some(&*other) {
            return Err(ours("There is already something with this name."));
        }
    }
    Ok(())
}

fn remove_folder(shelves: &Shelves, shelf: Shelf, folder: &Folder) -> Result<(), SourceError> {
    const MOST_NAMES: usize = 5;
    let place = folder_place(shelves, shelf, folder)?;
    if folder.path.is_empty() {
        return Err(ours("This folder cannot be removed."));
    }
    check_folder(&place)?;
    let mut left = Vec::new();
    empty_folder(&place, shelf, folder.path.len(), &mut left);
    if left.is_empty() {
        return Ok(());
    }
    let names: Vec<String> = left
        .iter()
        .take(MOST_NAMES)
        .map(|path| clean_inline(&path.file_name().unwrap_or_default().to_string_lossy(), MAX_SHOWN_CHARS))
        .collect();
    let more = if left.len() > MOST_NAMES { " and others" } else { "" };
    Err(SourceError::Failed(Problem {
        code: 0,
        message: format!(
            "The folder is still there, with what is not of the Event Viewer or cannot be deleted: {}{more}.",
            names.join(", ")
        )
        .into(),
    }))
}

/// Deletes what is known, and the folder if nothing else is in it. In `left` goes what stays.
fn empty_folder(place: &Path, shelf: Shelf, depth: usize, left: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(place).and_then(|entries| entries.collect::<io::Result<Vec<_>>>());
    let Ok(entries) = entries else { return left.push(place.to_owned()) };
    let before = left.len();
    for entry in entries {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_symlink() => left.push(path),
            Ok(kind) if kind.is_dir() && depth < MAX_DEPTH => empty_folder(&path, shelf, depth + 1, left),
            Ok(kind) if kind.is_file() && has_extension(&path) => {
                let known = read_text(&path).and_then(|text| check_item(shelf, &text));
                if known.is_err() || fs::remove_file(&path).is_err() {
                    left.push(path);
                }
            }
            _ => left.push(path),
        }
    }
    // Windows refuses to delete one that is not empty: nothing that arrived in the meantime is lost.
    if left.len() == before && fs::remove_dir(place).is_err() {
        left.push(place.to_owned());
    }
}

/// With the first free number, as the Event Viewer does.
fn create(place: &Path, shelf: Shelf, text: &str) -> Result<PathBuf, SourceError> {
    let kind = match shelf {
        Shelf::Views => "View",
        Shelf::SavedLogs => "Log",
    };
    let part = write_part(&place.join(format!("{kind}.{EXTENSION}")), text)?;
    let created = reserve(place, kind).and_then(|path| match fs::rename(&part, &path) {
        Ok(()) => Ok(path),
        Err(error) => {
            let _ = fs::remove_file(&path);
            Err(io_error(error))
        }
    });
    if created.is_err() {
        let _ = fs::remove_file(&part);
    }
    created
}

/// Makes an empty file, so that nobody else takes the name before the content is there.
fn reserve(place: &Path, kind: &str) -> Result<PathBuf, SourceError> {
    for number in 0..=MAX_NUMBER {
        let path = place.join(format!("{kind}_{number}.{EXTENSION}"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(error)),
        }
    }
    Err(ours("There are too many files in this folder."))
}

/// Writes next to it and then changes the name, so that there is always a whole file.
fn replace(path: &Path, text: &str) -> Result<(), SourceError> {
    let part = write_part(path, text)?;
    fs::rename(&part, path).map_err(|error| {
        let _ = fs::remove_file(&part);
        io_error(error)
    })
}

/// A new file next to `path`, with almost the same name. Nobody takes it for a view, because of its extension.
fn write_part(path: &Path, text: &str) -> Result<PathBuf, SourceError> {
    const MOST_TRIES: u32 = 1_000;
    for number in 0..MOST_TRIES {
        let mut part = path.as_os_str().to_owned();
        part.push(if number == 0 { String::from(".part") } else { format!(".part{number}") });
        let part = PathBuf::from(part);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&part) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(io_error(error)),
        };
        let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
        // Windows does not rename nor delete an open file.
        drop(file);
        return match written {
            Ok(()) => Ok(part),
            Err(error) => {
                let _ = fs::remove_file(&part);
                Err(io_error(error))
            }
        };
    }
    Err(ours("There are too many files left by a saving that did not end."))
}

// The places seen last.

fn read_seen(shelves: &Shelves) -> Result<Vec<Seen>, SourceError> {
    if !shelves.app.is_absolute() {
        return Err(ours("The folder of the app is not known."));
    }
    let text = match read_text(&shelves.app.join(SEEN_FILE)) {
        Ok(text) => text,
        Err(SourceError::NotFound) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    // A line that makes no sense is skipped: it is only a list of shortcuts.
    Ok(text.lines().filter_map(seen_in).take(MAX_SEEN).collect())
}

fn seen_in(line: &str) -> Option<Seen> {
    let mut parts = line.splitn(3, '\t');
    let (date, time) = parts.next()?.split_once(' ')?;
    let when = parse_date_time(date, time).ok()?;
    let log = parts.next().filter(|log| !log.is_empty())?;
    let name = clean_inline(parts.next()?, MAX_SHOWN_CHARS);
    Some(Seen { log: LogName(log.into()), name: name.into(), when })
}

fn write_seen(shelves: &Shelves, seen: &Seen) -> Result<(), SourceError> {
    if seen.log.0.is_empty() || seen.log.0.chars().any(char::is_control) {
        return Err(ours("The name of this log cannot be written."));
    }
    let mut all = match read_seen(shelves) {
        // Damaged, and nothing in it is worth stopping for.
        Err(SourceError::Failed(Problem { code: 0, .. })) if shelves.app.is_absolute() => Vec::new(),
        other => other?,
    };
    all.retain(|other| !other.log.0.eq_ignore_ascii_case(&seen.log.0));
    all.insert(0, seen.clone());
    all.truncate(MAX_SEEN);
    let written = |all: &[Seen]| -> String {
        let line = |seen: &Seen| {
            let name = clean_inline(&seen.name, MAX_SHOWN_CHARS);
            format!("{}\t{}\t{name}\n", seen.when.format(), seen.log)
        };
        all.iter().map(line).collect()
    };
    let mut text = written(&all);
    while text.len() as u64 > MAX_FILE_BYTES && all.pop().is_some() {
        text = written(&all);
    }
    fs::create_dir_all(&shelves.app).map_err(io_error)?;
    replace(&shelves.app.join(SEEN_FILE), &text)
}

// Errors.

fn ours(message: &str) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

fn not_ours() -> SourceError {
    ours("This is not one of the views or of the saved logs of this user.")
}

fn only_read() -> SourceError {
    ours("It is for every user of this PC, or of a program: here it can only be read.")
}

fn io_error(error: io::Error) -> SourceError {
    file_error(&error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{event_about::About, event_filter::IdRange};
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    /// The three folders, empty, in one that disappears at the end.
    struct Pc {
        base: PathBuf,
        shelves: Shelves,
    }

    impl Pc {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let base = std::env::temp_dir().join(format!("rsvc-library-{}-{number}", std::process::id()));
            fs::create_dir_all(&base).unwrap();
            let folder = |name: &str| base.join(name);
            let shelves = Shelves { user: folder("user"), shared: folder("shared"), app: folder("app") };
            Self { base, shelves }
        }

        fn write(&self, path: &str, content: impl AsRef<[u8]>) -> PathBuf {
            let path = self.base.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }

        fn text(&self, path: &str) -> String {
            fs::read_to_string(self.base.join(path)).unwrap()
        }

        fn has(&self, path: &str) -> bool {
            self.base.join(path).exists()
        }

        fn read(&self) -> Library {
            read(&self.shelves).unwrap()
        }

        fn change(&self, change: LibraryChange) -> Result<(), SourceError> {
            super::change(&self.shelves, &change)
        }

        fn id(&self, path: &str) -> ItemId {
            ItemId(self.base.join(path).to_str().unwrap().into())
        }
    }

    impl Drop for Pc {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn folder(path: &[&str]) -> Folder {
        Folder { is_shared: false, path: path.iter().map(|name| Arc::from(*name)).collect() }
    }

    fn logs(names: &[&str]) -> Vec<LogName> {
        names.iter().map(|name| LogName((*name).into())).collect()
    }

    /// As the page of the views makes it.
    fn draft(name: &str, filter: Filter) -> ViewDraft {
        let xml = filter.to_xml_resolved(&LogName::view("new"), to_utc, |user| Ok(user.into())).unwrap();
        ViewDraft { name: name.into(), description: String::new(), xml, fields: Some(filter) }
    }

    fn save(id: Option<ItemId>, path: &[&str], view: ViewDraft) -> LibraryChange {
        LibraryChange::SaveView { id, folder: folder(path), view: Box::new(view) }
    }

    fn date(day: u32, hour: u32) -> EventTime {
        EventTime { time: LocalTime { year: 2026, month: 12, day, hour, minute: 5 }, second: 9 }
    }

    fn errors() -> Filter {
        let levels = vec![FilterLevel::Critical, FilterLevel::Error, FilterLevel::Warning];
        Filter { logs: logs(&["System", "Application"]), levels, ..Default::default() }
    }

    fn said(result: Result<(), SourceError>) -> String {
        Problem::from(result.unwrap_err()).message.to_string()
    }

    /// That of `docs/events.md`, on one line as the Event Viewer writes it.
    const EXAMPLE: &str = concat!(
        "<ViewerConfig><QueryConfig><QueryParams><Simple><BySource>False</BySource>",
        "<Channel>System</Channel><Level>1,2,3</Level><RelativeTimeInfo>0</RelativeTimeInfo></Simple></QueryParams>",
        "<QueryNode><Name>My view</Name><Description>Words</Description>",
        "<SuppressQueryExecutionErrors>1</SuppressQueryExecutionErrors>",
        "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
        "*[System[(Level=1  or Level=2 or Level=3)]]</Select></Query></QueryList></QueryNode></QueryConfig>",
        "<ResultsConfig><Columns><Column Name=\"Level\" Type=\"System.String\" Path=\"Event/System/Level\" Visible=\"\">",
        "217</Column></Columns></ResultsConfig></ViewerConfig>",
    );

    const EXAMPLE_LOG: &str = concat!(
        "<ViewerConfig><ExternalLog><Name>Old PC</Name><Description>Kept</Description>",
        r"<FilePath>C:\Example\a &amp; b.evtx</FilePath></ExternalLog></ViewerConfig>",
    );

    #[test]
    fn nothing_saved_is_empty_and_not_an_error() {
        assert_eq!(Pc::new().read(), Library::default());
    }

    #[test]
    fn reads_the_examples_of_the_event_viewer() {
        let pc = Pc::new();
        pc.write(r"user\Views\View_0.xml", EXAMPLE);
        pc.write(r"user\ExternalLogs\Kept\Log_0.xml", EXAMPLE_LOG);
        pc.write(r"user\Settings.Xml", "<ViewerConfig/>");
        pc.write(r"user\Views\desktop.ini", "x");
        fs::create_dir_all(pc.base.join(r"user\Views\Empty\Inside")).unwrap();
        let library = pc.read();
        assert!(library.unreadable.is_empty(), "{:?}", library.unreadable);
        assert_eq!(library.view_folders, [folder(&["Empty"]), folder(&["Empty", "Inside"])]);
        assert_eq!(library.saved_folders, [folder(&["Kept"])]);

        let [view] = &library.views[..] else { panic!("{:?}", library.views) };
        assert_eq!((&view.id, &view.folder), (&pc.id(r"user\Views\View_0.xml"), &folder(&[])));
        assert_eq!((&*view.draft.name, &*view.draft.description), ("My view", "Words"));
        assert!(view.draft.xml.starts_with("<QueryList>") && view.draft.xml.ends_with("</QueryList>"));
        let wanted = Filter { logs: logs(&["System"]), ..errors() };
        assert_eq!(view.draft.fields, Some(wanted));

        let [log] = &library.saved[..] else { panic!("{:?}", library.saved) };
        let file = PathBuf::from(r"C:\Example\a & b.evtx");
        let draft = SavedLogDraft { name: "Old PC".into(), description: "Kept".into(), file };
        assert_eq!((&log.folder, &log.draft), (&folder(&["Kept"]), &draft));
    }

    #[test]
    fn a_saved_log_can_be_deeper_in_the_file() {
        let deeper = EXAMPLE_LOG.replace("<ViewerConfig>", "<ViewerConfig><Other>");
        let deeper = deeper.replace("</ViewerConfig>", "</Other></ViewerConfig>");
        assert_eq!(log_in(&deeper, "x"), log_in(EXAMPLE_LOG, "x"));
        for wrong in [
            EXAMPLE,
            "<ExternalLog><FilePath>C:\\a.evtx</FilePath></ExternalLog>",
            "<ViewerConfig><ExternalLog><FilePath> </FilePath></ExternalLog></ViewerConfig>",
            "<ViewerConfig><ExternalLog><Name>x</Name></ExternalLog></ViewerConfig>",
        ] {
            assert!(log_in(wrong, "x").is_err(), "{wrong}");
        }
    }

    #[test]
    fn shared_views_and_those_of_the_programs_can_only_be_read() {
        let pc = Pc::new();
        let shared = pc.write(r"shared\Views\Roles\Web.Events.xml", EXAMPLE);
        pc.write(r"shared\Views\ApplicationViewsRootNode\Example\a.xml", EXAMPLE);
        let program = pc.write(r"user\Views\ApplicationViewsRootNode\b.xml", EXAMPLE);
        let library = pc.read();
        assert_eq!(library.views.len(), 3);
        assert!(library.views.iter().all(|view| view.folder.is_shared));
        let names = |path: &[&str]| Folder { is_shared: true, ..folder(path) };
        let programs = [PROGRAM_VIEWS_LABEL, "Example"];
        assert_eq!(library.view_folders, [names(&programs[..1]), names(&programs), names(&["Roles"])]);

        for path in [&shared, &program] {
            let id = ItemId(path.to_str().unwrap().into());
            assert!(said(pc.change(LibraryChange::Remove(id.clone()))).contains("only be read"));
            assert!(said(pc.change(save(Some(id), &[], draft("x", errors())))).contains("only be read"));
            assert!(path.exists());
        }
        for change in [
            LibraryChange::NewFolder(Shelf::Views, names(&["New"])),
            LibraryChange::RemoveFolder(Shelf::Views, names(&["Roles"])),
            LibraryChange::RenameFolder(Shelf::Views, folder(&["applicationviewsrootnode"]), "x".into()),
            LibraryChange::RemoveFolder(Shelf::Views, folder(&["ApplicationViewsRootNode"])),
        ] {
            assert!(said(pc.change(change)).contains("only be read"));
        }
    }

    #[test]
    fn the_empty_folder_of_the_programs_is_not_shown() {
        let pc = Pc::new();
        fs::create_dir_all(pc.base.join(r"shared\Views\ApplicationViewsRootNode")).unwrap();
        assert_eq!(pc.read(), Library::default());
    }

    #[test]
    fn a_view_written_and_read_again_is_the_same() {
        let all = Filter {
            logs: logs(&["System", "Microsoft-Windows-TaskScheduler/Operational"]),
            logged: Logged::Last7Days,
            levels: vec![FilterLevel::Error, FilterLevel::Information, FilterLevel::Verbose],
            sources: vec!["A & <B>".into()],
            event_ids: EventIds::parse("1, 3, 5-99, -76, -10-20").unwrap(),
            tasks: vec![1, 200],
            keywords: 0x0090_0000_0000_0000,
            users: vec!["S-1-5-18".into()],
            computers: vec!["PC1".into(), "PC2".into()],
            ..Default::default()
        };
        let dates = |from, to| Filter { logged: Logged::Custom { from, to }, ..errors() };
        let filters = [
            Filter { logs: logs(&["System"]), ..Default::default() },
            errors(),
            all,
            dates(Some(date(20, 8)), Some(date(21, 23))),
            dates(None, Some(date(21, 23))),
            dates(Some(date(20, 8)), None),
            Filter { event_ids: EventIds { include: vec![], exclude: vec![IdRange::single(5)] }, ..errors() },
        ];
        for (ix, filter) in filters.into_iter().enumerate() {
            let pc = Pc::new();
            let mut view = draft("Società & <co>", filter);
            view.description = "Two\nlines".into();
            pc.change(save(None, &["A", "B"], view.clone())).unwrap();
            let written = pc.text(r"user\Views\A\B\View_0.xml");
            assert!(
                written.starts_with("<ViewerConfig><QueryConfig><QueryParams><Simple>"),
                "{ix}: {written}"
            );
            let library = pc.read();
            assert!(library.unreadable.is_empty(), "{:?}", library.unreadable);
            assert_eq!((&library.views[0].draft, &library.views[0].folder), (&view, &folder(&["A", "B"])));
        }
    }

    #[test]
    fn the_dates_are_written_as_the_event_viewer_does() {
        // 2026-12-29 12:00:00: 639,341,424,000,000,000 tenths of a microsecond from the year 1.
        let noon = EventTime { time: LocalTime { minute: 0, ..date(29, 12).time }, second: 0 };
        assert_eq!(ticks(noon, 0), 639_341_424_000_000_000);
        assert_eq!(ticks(noon, 999) - ticks(noon, 0), 9_990_000);
        let first = LocalTime { year: 1970, month: 1, day: 1, hour: 0, minute: 0 };
        assert_eq!(ticks(EventTime { time: first, second: 0 }, 0), 621_355_968_000_000_000);

        let filter = Filter { logged: Logged::Custom { from: Some(noon), to: Some(noon) }, ..errors() };
        let written = new_view(&draft("x", filter)).unwrap();
        for part in [
            "<Channel>System,Application</Channel>",
            "<RelativeTimeInfo>6</RelativeTimeInfo>",
            "<FromDate>639341424000000000</FromDate>",
            "<ToDate>639341424009990000</ToDate>",
        ] {
            assert!(written.contains(part), "{part}: {written}");
        }
        let information = Filter { levels: vec![FilterLevel::Information], ..errors() };
        assert!(new_view(&draft("x", information)).unwrap().contains("<Level>4,0</Level>"));
    }

    #[test]
    fn what_the_event_viewer_cannot_say_with_fields_is_a_question() {
        let about = About::Service { name: "Example".into(), display_name: None };
        for filter in [
            Filter { about: Some(about), ..errors() },
            Filter { sources: vec!["a, b".into()], ..errors() },
            Filter { sources: vec!["it's".into()], ..errors() },
            Filter { users: vec!["S-1-5-18".into(), "S-1-5-19".into()], ..errors() },
        ] {
            let view = draft("x", filter);
            let written = new_view(&view).unwrap();
            assert!(written.contains("<QueryParams><UserQuery /></QueryParams>"), "{written}");
            let read = view_in(&written, "y").unwrap();
            assert_eq!((read.xml, read.fields), (view.xml, None));
        }
        // By name in the field, by number in the question.
        let mut view = draft("x", Filter { users: vec!["S-1-5-18".into()], ..errors() });
        view.fields.as_mut().unwrap().users = vec!["SYSTEM".into()];
        assert!(new_view(&view).unwrap().contains("<User>S-1-5-18</User>"));
        // A question that was changed by hand after.
        let mut view = draft("x", errors());
        view.xml = view.xml.replace("Level=1", "Level=4");
        assert!(new_view(&view).unwrap().contains("<UserQuery />"));
    }

    #[test]
    fn fields_that_do_not_say_everything_are_not_given() {
        let fields = |text: &str| view_in(text, "x").unwrap().fields;
        assert!(fields(EXAMPLE).is_some());
        for (old, new) in [
            ("Level=3)", "Level=3 or Level=5)"),
            ("Level=3)", "Level=3) and (EventID=7)"),
            ("<Level>1,2,3</Level>", "<Level>1,2,3</Level><Task>4</Task><Source>a</Source>"),
            ("<Level>1,2,3</Level>", "<Level>1,2,3</Level><New>x</New>"),
            ("<Level>1,2,3</Level>", "<Level>1,2,3,9</Level>"),
            ("<Channel>System</Channel>", "<Channel>System,Setup</Channel>"),
            ("<Channel>System</Channel>", ""),
            ("Select Path=\"System\"", "Select Path=\"Setup\""),
            ("</Select>", "</Select><Suppress Path=\"System\">*[System[EventID=1]]</Suppress>"),
            ("</Select>", "</Select><Other/>"),
            ("</Select>", "<b>[x]</b></Select>"),
            ("<Level>1,2,3</Level>", "<Level>1,2,3<b>5</b></Level>"),
            ("</Simple>", "</Simple><More>x</More>"),
            ("<RelativeTimeInfo>0", "<RelativeTimeInfo>1"),
            ("<RelativeTimeInfo>0", "<RelativeTimeInfo>x"),
            ("*[System[", "*[System["),
        ] {
            let text = EXAMPLE.replace(old, new);
            assert_eq!(fields(&text).is_some(), old == new, "{new}");
        }
        // The same question, written in another way.
        for (old, new) in [
            ("(Level=1  or Level=2 or Level=3)", "Level = 3 or ((Level=2) or Level=1 or Level=1)"),
            ("Select Path=\"System\"", "Select"),
            ("Select Path=\"System\"", "Select Path=\"SYSTEM\""),
            ("<Query Id=\"0\" Path=\"System\">", "\n<Query><!-- x -->\n"),
        ] {
            assert!(fields(&EXAMPLE.replace(old, new)).is_some(), "{new}");
        }
        // Written by hand.
        let start = EXAMPLE.find("<Simple>").unwrap();
        let end = EXAMPLE.find("</Simple>").unwrap() + "</Simple>".len();
        assert_eq!(fields(&EXAMPLE.replace(&EXAMPLE[start..end], "<UserQuery/>")), None);
    }

    #[test]
    fn conditions_are_compared_by_their_meaning() {
        let same = |a: &str, b: &str| Condition::parse(a).unwrap() == Condition::parse(b).unwrap();
        assert!(same("*[System[(A=1 or A=2) and B='x']]", "* [ System[ B=\"x\" and ((A=2 or (A=1))) ] ]"));
        assert!(same("a and (b and c)", "c and b and a"));
        assert!(!same("a and b", "a or b"));
        assert!(!same("a and b or c", "a and (b or c)"));
        assert!(!same("A='1'", "A=1"));
        assert!(!same("A<1", "A<=1"));
        assert!(!same("x/y", "x[y]"));
        assert!(same("band(Keywords,16)", "( band( Keywords , 16 ) )"));
        let deep = format!("{}a{}", "(".repeat(40), ")".repeat(40));
        for wrong in
            ["", "*[", "a=", "a b", "a]", "'a", "a or", "#", "f(", "f()", "99999999999999999999=1", &deep]
        {
            assert_eq!(Condition::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn names_in_other_languages_and_other_encodings() {
        let named =
            |name: &str| view_in(&EXAMPLE.replace("<Name>My view</Name>", name), "View_3").unwrap().name;
        let from_library = "ResourceId=\"%windir%\\a.dll,-3\"";
        assert_eq!(named(&format!("<Name {from_library}>Web</Name>")), "Web");
        assert_eq!(named(&format!("<Name {from_library} LanguageNeutralValue=\"Same\"/>")), "Same");
        assert_eq!(named(&format!("<Name {from_library}/>")), "View_3");
        assert_eq!(named(""), "View_3");
        assert_eq!(named("<Name>a\u{202e}b\nc</Name>"), "a?b c");

        let text = EXAMPLE.replace("My view", "Società");
        let wanted = view_in(&text, "x").unwrap();
        let utf16 = |text: &str, unit: fn(u16) -> [u8; 2]| -> Vec<u8> {
            text.encode_utf16().flat_map(unit).collect()
        };
        let declared = format!("<?xml version=\"1.0\" encoding=\"utf-16\"?>\r\n{text}");
        for bytes in [
            text.clone().into_bytes(),
            format!("\u{feff}{text}").into_bytes(),
            format!("\u{feff}<?xml version=\"1.0\"?>\n{text}").into_bytes(),
            utf16(&format!("\u{feff}{declared}"), u16::to_le_bytes),
            utf16(&format!("\u{feff}{declared}"), u16::to_be_bytes),
            utf16(&declared, u16::to_le_bytes),
            utf16(&declared, u16::to_be_bytes),
        ] {
            assert_eq!(view_in(&decode(&bytes).unwrap(), "x"), Ok(wanted.clone()));
        }
        assert_eq!(decode(b"<a>\xe0</a>"), None);
        assert_eq!(decode(&[0xff, 0xfe, b'<']), None);
        assert_eq!(decode(b""), Some(String::new()));
    }

    #[test]
    fn damaged_files_are_told_and_do_not_hide_the_others() {
        let pc = Pc::new();
        pc.write(r"user\Views\View_0.xml", EXAMPLE);
        pc.write(r"user\Views\View_1.xml", &EXAMPLE[..EXAMPLE.len() / 2]);
        pc.write(r"user\Views\View_2.xml", vec![b' '; MAX_FILE_BYTES as usize + 1]);
        pc.write(r"user\Views\View_3.xml", "");
        pc.write(r"user\Views\View_4.xml", EXAMPLE_LOG);
        pc.write(r"user\Views\View_5.xml", b"<a>\xe0</a>");
        let bomb = "<!DOCTYPE a [<!ENTITY b \"bbbb\">]><ViewerConfig>&b;</ViewerConfig>";
        pc.write(r"user\Views\View_6.xml", bomb);
        pc.write(r"user\Views\View_7.xml", "<a>".repeat(50_000));
        pc.write(r"user\ExternalLogs\Log_0.xml", EXAMPLE);
        let library = pc.read();
        assert_eq!((library.views.len(), library.saved.len()), (1, 0));
        let mut names: Vec<_> = library.unreadable.iter().map(|(path, _)| stem(Path::new(&**path))).collect();
        names.sort();
        assert_eq!(names, ["Log_0", "View_1", "View_2", "View_3", "View_4", "View_5", "View_6", "View_7"]);
        assert!(library.unreadable.iter().all(|(_, problem)| !problem.message.is_empty()));
        // They cannot be removed as if they were views, either.
        assert!(pc.change(LibraryChange::Remove(pc.id(r"user\Views\View_1.xml"))).is_err());
        assert!(pc.has(r"user\Views\View_1.xml"));
    }

    #[test]
    fn too_many_folders_do_not_block() {
        let pc = Pc::new();
        let deep = (0..MAX_DEPTH + 2).fold(pc.base.join(r"user\Views"), |path, _| path.join("a"));
        fs::create_dir_all(deep).unwrap();
        let library = pc.read();
        assert_eq!((library.view_folders.len(), library.unreadable.len()), (MAX_DEPTH, 1));

        let mut library = Library::default();
        let mut walk = Walk { shelf: Shelf::Views, entries: 3, bytes: 1, library: &mut library };
        walk.folder(&pc.base.join(r"user\Views"), &folder(&[]));
        assert_eq!((library.view_folders.len(), library.unreadable.len()), (3, 1));

        pc.write(r"many\View_0.xml", EXAMPLE);
        pc.write(r"many\View_1.xml", EXAMPLE);
        let mut library = Library::default();
        let mut walk = Walk { shelf: Shelf::Views, entries: 9, bytes: 1, library: &mut library };
        walk.folder(&pc.base.join("many"), &folder(&[]));
        assert_eq!((library.views.len(), library.unreadable.len()), (1, 1));
    }

    #[test]
    fn a_folder_that_is_not_known_is_not_the_current_one() {
        let shelves = Shelves { user: r"Microsoft\Event Viewer".into(), shared: "".into(), app: "".into() };
        let library = read(&shelves).unwrap();
        assert_eq!(library.unreadable.len(), 5);
        let new = LibraryChange::NewFolder(Shelf::Views, folder(&["a"]));
        assert!(said(super::change(&shelves, &new)).contains("not known"));
        assert!(super::change(&shelves, &save(None, &[], draft("x", errors()))).is_err());
    }

    #[test]
    fn a_change_keeps_what_the_file_already_had() {
        let pc = Pc::new();
        let path = r"user\Views\View_0.xml";
        let old = EXAMPLE
            .replace("<Name>", "<Name ResourceId=\"a.dll,-1\" LanguageNeutralValue=\"My view\">")
            .replace("<QueryList>", "<SortConfig Asc=\"1\"><Column Name=\"x\"/></SortConfig><QueryList>")
            .replace("<QueryNode>", "<Unknown a='1'/><QueryNode>")
            .replace(">False<", ">True<");
        pc.write(path, format!("\u{feff}<?xml version=\"1.0\"?>{old}"));
        let id = Some(pc.id(path));
        let mut view = pc.read().views[0].draft.clone();

        // Nothing to change, so not even the mark at the beginning.
        pc.change(save(id.clone(), &[], view.clone())).unwrap();
        assert!(pc.text(path).starts_with('\u{feff}'));

        view.description = "New & old".into();
        pc.change(save(id.clone(), &[], view.clone())).unwrap();
        assert_eq!(pc.text(path), old.replace("Words", "New &amp; old"));

        let mut other = draft("Other name", Filter { levels: vec![FilterLevel::Error], ..errors() });
        other.description = String::new();
        pc.change(save(id.clone(), &[], other.clone())).unwrap();
        let text = pc.text(path);
        for kept in
            ["<SortConfig Asc=\"1\"><Column Name=\"x\"/></SortConfig>", "<Unknown a='1'/>", "<ResultsConfig>"]
        {
            assert!(text.contains(kept), "{kept}: {text}");
        }
        assert!(text.contains("<Name>Other name</Name>") && !text.contains("Description"), "{text}");
        assert!(text.contains("<BySource>True</BySource>") && text.contains("<Level>2</Level>"), "{text}");
        assert_eq!(pc.read().views[0].draft, other);

        other.fields = None;
        pc.change(save(id, &[], other.clone())).unwrap();
        assert!(pc.text(path).contains("<QueryParams><UserQuery /></QueryParams>"));
        assert_eq!(pc.read().views[0].draft, other);
        assert_eq!(fs::read_dir(pc.base.join(r"user\Views")).unwrap().count(), 1);
    }

    #[test]
    fn parts_that_were_missing_are_added() {
        let list = "<QueryList><Query Path=\"System\"><Select>*</Select></Query></QueryList>";
        let bare =
            format!("<ViewerConfig><QueryConfig><QueryNode>{list}</QueryNode></QueryConfig></ViewerConfig>");
        let mut view = draft("Name", errors());
        view.description = "Words".into();
        for text in [
            bare.clone(),
            bare.replace("<QueryNode>", "<QueryParams/><QueryNode>"),
            bare.replace("<QueryNode>", "<QueryNode><Name/>"),
            bare.replace("<QueryNode>", "<QueryNode><Description/>"),
        ] {
            let new = changed_view(&text, "View_0", &view).unwrap();
            assert_eq!(view_in(&new, "View_0"), Ok(view.clone()), "{new}");
        }
        let kept = bare.replace("<QueryNode>", "<QueryParams><Other>x</Other></QueryParams><QueryNode>");
        assert!(changed_view(&kept, "View_0", &view).unwrap().contains("<Other>x</Other>"));

        let log =
            "<ViewerConfig><ExternalLog><FilePath>C:\\a.evtx</FilePath><X/></ExternalLog></ViewerConfig>";
        let new = SavedLogDraft { name: "N".into(), description: "D".into(), file: r"C:\b&c.evtx".into() };
        let written = changed_log(log, "Log_0", &new).unwrap();
        assert_eq!(log_in(&written, "Log_0"), Ok(new));
        assert!(
            written.contains("<Name>N</Name><Description>D</Description><FilePath>")
                && written.contains("<X/>")
        );
    }

    #[test]
    fn a_new_file_takes_the_first_free_number() {
        let pc = Pc::new();
        pc.write(r"user\Views\View_0.xml", EXAMPLE);
        pc.write(r"user\Views\view_2.XML", EXAMPLE);
        for name in ["one", "two"] {
            pc.change(save(None, &[], draft(name, errors()))).unwrap();
        }
        assert!(pc.text(r"user\Views\View_1.xml").contains("<Name>one</Name>"));
        assert!(pc.text(r"user\Views\View_3.xml").contains("<Name>two</Name>"));

        let file = PathBuf::from(r"D:\Example\x.evtx");
        let log = SavedLogDraft { name: "Log".into(), description: "".into(), file };
        let new = LibraryChange::SaveLog { id: None, folder: folder(&["Old"]), log: log.clone() };
        pc.change(new).unwrap();
        assert_eq!(
            pc.text(r"user\ExternalLogs\Old\Log_0.xml"),
            "<ViewerConfig><ExternalLog><Name>Log</Name><FilePath>D:\\Example\\x.evtx</FilePath></ExternalLog></ViewerConfig>"
        );
        assert_eq!(pc.read().saved[0].draft, log);
    }

    #[test]
    fn a_view_can_be_moved_to_another_folder() {
        let pc = Pc::new();
        pc.write(r"user\Views\View_0.xml", EXAMPLE);
        pc.write(r"user\Views\There\View_0.xml", EXAMPLE);
        let view = pc.read().views[0].draft.clone();
        pc.change(save(Some(pc.id(r"user\Views\View_0.xml")), &["There"], view)).unwrap();
        assert!(!pc.has(r"user\Views\View_0.xml"));
        assert_eq!(pc.text(r"user\Views\There\View_1.xml"), EXAMPLE);
    }

    #[test]
    fn a_moved_view_does_not_lose_the_name_it_had_from_its_file() {
        let pc = Pc::new();
        let path = r"user\Views\Night checks.xml";
        pc.write(path, EXAMPLE.replace("<Name>My view</Name>", ""));
        let view = pc.read().views[0].draft.clone();
        assert_eq!(view.name, "Night checks");
        pc.change(save(Some(pc.id(path)), &["There"], view.clone())).unwrap();
        assert!(!pc.has(path) && pc.has(r"user\Views\There\View_0.xml"));
        assert_eq!(pc.read().views[0].draft, view);
    }

    #[test]
    fn a_description_that_is_too_long_stays_if_it_is_not_changed() {
        let text = EXAMPLE.replace("Words", &"w".repeat(MAX_DESCRIPTION_CHARS + 1));
        let mut view = view_in(&text, "x").unwrap();
        view.name = "Other".into();
        assert_eq!(changed_view(&text, "x", &view), Ok(text.replace("My view", "Other")));
        view.description.push('w');
        assert!(changed_view(&text, "x", &view).is_err());
    }

    #[test]
    fn a_view_of_every_log_can_be_kept() {
        let names =
            (0..1_500).map(|number| format!("Microsoft-Windows-Example-Of-A-Long-Name-{number}/Operational"));
        let logs = names.map(|name| LogName(name.as_str().into())).collect();
        let pc = Pc::new();
        let view = draft("Everything", Filter { logs, ..errors() });
        pc.change(save(None, &[], view.clone())).unwrap();
        let library = pc.read();
        assert!(library.unreadable.is_empty(), "{:?}", library.unreadable);
        assert!(library.views[0].draft == view);
    }

    #[test]
    fn what_is_not_a_view_is_not_written() {
        let pc = Pc::new();
        let good = draft("x", errors());
        let with = |name: &str, xml: &str| ViewDraft { name: name.into(), xml: xml.into(), ..good.clone() };
        for view in [
            with("", &good.xml),
            with("  ", &good.xml),
            with("a\nb", &good.xml),
            with("a\u{202e}", &good.xml),
            with(&"a".repeat(101), &good.xml),
            with("x", ""),
            with("x", "<QueryList>"),
            with("x", "<QueryList></QueryList>"),
            with("x", "<a/>"),
            with(
                "x",
                &good.xml.replace("<QueryList>", &format!("<QueryList><!--{}-->", "x".repeat(300_000))),
            ),
            ViewDraft { description: "\u{1}".into(), ..good.clone() },
        ] {
            assert!(pc.change(save(None, &["New"], view.clone())).is_err(), "{view:?}");
        }
        let log = SavedLogDraft { name: "x".into(), description: "".into(), file: "x.evtx".into() };
        assert!(pc.change(LibraryChange::SaveLog { id: None, folder: folder(&[]), log }).is_err());
        // Not even the folders were made.
        assert!(!pc.has("user"));
    }

    #[test]
    fn nothing_outside_the_shelves_is_touched() {
        let pc = Pc::new();
        let outside = pc.write(r"user\View_0.xml", EXAMPLE);
        pc.write(r"user\Views\In\View_0.xml", EXAMPLE);
        pc.write(r"user\Views\In\notes.txt", "mine");
        let views = pc.base.join(r"user\Views");
        for id in [
            outside.to_str().unwrap().to_owned(),
            format!(r"{}\..\View_0.xml", views.display()),
            format!(r"{}\In\..\..\View_0.xml", views.display()),
            format!(r"{}\In\notes.txt", views.display()),
            format!(r"{}\In\View_0.xml:stream", views.display()),
            format!(r"{}\In\View_0.xml.", views.display()),
            views.display().to_string(),
            "View_0.xml".into(),
            "problems".into(),
            "".into(),
        ] {
            let id = ItemId(id.as_str().into());
            assert!(pc.change(LibraryChange::Remove(id.clone())).is_err(), "{id:?}");
            assert!(pc.change(save(Some(id.clone()), &[], draft("x", errors()))).is_err(), "{id:?}");
        }
        let odd = [
            "",
            " ",
            ".",
            "..",
            "...",
            "a.",
            "a ",
            " a",
            r"a\b",
            "a/b",
            r"..\x",
            "C:",
            "a:b",
            "a*",
            "a?",
            "a|b",
            "<",
            "\"",
            "a\u{0}b",
            "a\nb",
            "a\u{202e}",
            "CON",
            "con.txt",
            "Com1",
            "lpt9 .x",
            "COM¹",
            "NUL",
        ];
        for name in odd {
            let place = || folder(&["In", name]);
            assert!(pc.change(LibraryChange::NewFolder(Shelf::Views, place())).is_err(), "{name:?}");
            assert!(pc.change(LibraryChange::RemoveFolder(Shelf::Views, place())).is_err(), "{name:?}");
            let rename = LibraryChange::RenameFolder(Shelf::Views, folder(&["In"]), name.into());
            assert!(pc.change(rename).is_err(), "{name:?}");
            let new =
                LibraryChange::SaveView { id: None, folder: place(), view: Box::new(draft("x", errors())) };
            assert!(pc.change(new).is_err(), "{name:?}");
        }
        for name in ["CONSOLE", "COM", "COM10", "a.b", "Società"] {
            assert!(is_safe(name), "{name}");
        }
        assert_eq!(fs::read_dir(&pc.base).unwrap().count(), 1);
        assert_eq!(fs::read_dir(pc.base.join("user")).unwrap().count(), 2);
        assert_eq!(fs::read_dir(views.join("In")).unwrap().count(), 2);
        assert_eq!(fs::read_to_string(outside).unwrap(), EXAMPLE);
    }

    #[test]
    fn a_short_name_is_not_another_way_in() {
        let pc = Pc::new();
        // One that is really called so.
        pc.change(LibraryChange::NewFolder(Shelf::Views, folder(&["a~1"]))).unwrap();
        pc.change(save(None, &["a~1"], draft("x", errors()))).unwrap();
        pc.change(LibraryChange::RemoveFolder(Shelf::Views, folder(&["a~1"]))).unwrap();
        assert!(!pc.has(r"user\Views\a~1"));

        let program = pc.write(r"user\Views\ApplicationViewsRootNode\b.xml", EXAMPLE);
        // Not every disk has the short names.
        if pc.has(r"user\Views\APPLIC~1") {
            let id = pc.id(r"user\Views\APPLIC~1\b.xml");
            assert!(pc.change(LibraryChange::Remove(id)).is_err());
            let place = || folder(&["APPLIC~1"]);
            assert!(pc.change(LibraryChange::RemoveFolder(Shelf::Views, place())).is_err());
            assert!(pc.change(save(None, &["APPLIC~1"], draft("x", errors()))).is_err());
            pc.change(LibraryChange::NewFolder(Shelf::Views, folder(&["Other"]))).unwrap();
            let rename = LibraryChange::RenameFolder(Shelf::Views, folder(&["Other"]), "APPLIC~1".into());
            assert!(pc.change(rename).is_err());
        }
        assert!(program.exists());
    }

    #[test]
    fn folders_are_made_and_renamed_once() {
        let pc = Pc::new();
        let new = |path: &[&str]| pc.change(LibraryChange::NewFolder(Shelf::Views, folder(path)));
        let rename = |path: &[&str], to: &str| {
            pc.change(LibraryChange::RenameFolder(Shelf::Views, folder(path), to.into()))
        };
        new(&["Work"]).unwrap();
        new(&["Work", "In"]).unwrap();
        new(&["Home"]).unwrap();
        assert!(said(new(&["WORK"])).contains("already"));
        assert!(new(&["Missing", "In"]).is_err());
        assert!(new(&[]).is_err());
        assert!(new(&["applicationviewsrootnode"]).is_err());
        assert!(
            new(&["a".repeat(100).as_str(), "b".repeat(100).as_str(), "c".repeat(100).as_str()]).is_err()
        );

        assert!(said(rename(&["Home"], "work")).contains("already"));
        rename(&["Work"], "work").unwrap();
        rename(&["Home"], "House").unwrap();
        assert!(rename(&["Home"], "Other").is_err());
        assert!(rename(&[], "Other").is_err());
        let wanted = [folder(&["House"]), folder(&["work"]), folder(&["work", "In"])];
        assert_eq!(pc.read().view_folders, wanted);
    }

    #[test]
    fn a_removed_folder_leaves_what_is_not_known() {
        let pc = Pc::new();
        let events = pc.write(r"user\ExternalLogs\A\events.evtx", "the events");
        pc.write(r"user\ExternalLogs\A\Log_0.xml", EXAMPLE_LOG);
        pc.write(r"user\ExternalLogs\A\Log_1.xml", "<half");
        pc.write(r"user\ExternalLogs\A\B\C\Log_0.xml", EXAMPLE_LOG);
        let remove = || pc.change(LibraryChange::RemoveFolder(Shelf::SavedLogs, folder(&["A"])));
        let message = said(remove());
        assert!(message.contains("events.evtx") && message.contains("Log_1.xml"), "{message}");
        assert!(events.exists() && pc.has(r"user\ExternalLogs\A\Log_1.xml"));
        assert!(!pc.has(r"user\ExternalLogs\A\Log_0.xml") && !pc.has(r"user\ExternalLogs\A\B"));

        fs::remove_file(&events).unwrap();
        fs::remove_file(pc.base.join(r"user\ExternalLogs\A\Log_1.xml")).unwrap();
        remove().unwrap();
        assert!(!pc.has(r"user\ExternalLogs\A") && pc.has(r"user\ExternalLogs"));
        assert_eq!(remove(), Err(SourceError::NotFound));
        assert!(pc.change(LibraryChange::RemoveFolder(Shelf::SavedLogs, folder(&[]))).is_err());
    }

    #[test]
    fn removing_a_saved_log_keeps_its_events() {
        let pc = Pc::new();
        let events = pc.write(r"events.evtx", "the events");
        let log = SavedLogDraft { name: "x".into(), description: "".into(), file: events.clone() };
        pc.change(LibraryChange::SaveLog { id: None, folder: folder(&[]), log }).unwrap();
        pc.change(LibraryChange::Remove(pc.read().saved[0].id.clone())).unwrap();
        assert!(events.exists() && pc.read().saved.is_empty());
    }

    #[test]
    fn a_view_goes_out_and_comes_back() {
        let pc = Pc::new();
        let view = draft("Example", errors());
        let file = pc.write("out.xml", "what was there");
        write_view(&view, &file).unwrap();
        assert_eq!(read_view(&file), Ok(view.clone()));

        let bare =
            pc.write("Only the question.xml", format!("<?xml version=\"1.0\"?>\n<!-- x -->\n{}\n", view.xml));
        let wanted = ViewDraft { name: "Only the question".into(), fields: None, ..view.clone() };
        assert_eq!(read_view(&bare), Ok(wanted));

        for wrong in ["", "<a/>", "<QueryList/>", EXAMPLE_LOG] {
            assert!(read_view(&pc.write("wrong.xml", wrong)).is_err(), "{wrong}");
        }
        assert_eq!(read_view(&pc.base.join("missing.xml")), Err(SourceError::NotFound));
        assert!(read_view(&pc.base).is_err());
        assert!(write_view(&ViewDraft { name: "".into(), ..view }, &file).is_err());
        assert!(pc.text("out.xml").contains("Example"));
        assert_eq!(fs::read_dir(&pc.base).unwrap().count(), 3);
    }

    #[test]
    fn the_places_seen_last_are_twenty_and_different() {
        let pc = Pc::new();
        let seen = |log: &str, hour| Seen {
            log: LogName(log.into()),
            name: format!("Name of {log}").as_str().into(),
            when: date(29, hour),
        };
        for number in 0..25 {
            pc.change(LibraryChange::Seen(seen(&format!("Log {number}"), 1))).unwrap();
        }
        pc.change(LibraryChange::Seen(seen("log 10", 2))).unwrap();
        let read = pc.read().seen;
        assert_eq!((read.len(), &read[0], &read[1]), (20, &seen("log 10", 2), &seen("Log 24", 1)));
        assert_eq!(read.iter().filter(|one| one.log.0.eq_ignore_ascii_case("log 10")).count(), 1);
        assert!(!pc.has("user") && !pc.has("shared"));

        let text = pc.text(&format!(r"app\{SEEN_FILE}"));
        pc.write(&format!(r"app\{SEEN_FILE}"), format!("nonsense\n2026-13-01 00:00:00\ta\tb\n\n{text}"));
        assert_eq!(pc.read().seen, read);
        pc.write(&format!(r"app\{SEEN_FILE}"), b"\xff\xff\xff");
        assert_eq!(pc.read().unreadable.len(), 1);
        pc.change(LibraryChange::Seen(seen("System", 3))).unwrap();
        assert_eq!(pc.read().seen, [seen("System", 3)]);
        assert!(pc.change(LibraryChange::Seen(seen("a\tb", 3))).is_err());
    }
}
