//! Logs of Windows, their tree, their events and the trait to read them. No Windows code: everything here is
//! tested on invented data.

use crate::{
    event_filter::{Query, SourceDetails},
    events::{MAX_SENTENCE, clean},
    log_event::EventRead,
    log_properties::LogProperties,
    model::Loadable,
    source::{Problem, SourceError},
    text::fold,
    time::LocalTime,
};
use serde::{Deserialize, Serialize};
use std::{any::Any, borrow::Cow, cmp::Ordering, collections::HashMap, fmt, sync::Arc};

/// Keyword bits written by Windows on audit events.
pub const AUDIT_SUCCESS: u64 = 0x0020_0000_0000_0000;
pub const AUDIT_FAILURE: u64 = 0x0010_0000_0000_0000;

/// The main logs of Windows, shown first and in this order.
const WINDOWS_LOGS: [&str; 5] = ["Application", "Security", "Setup", "System", "ForwardedEvents"];

/// Where the Task Scheduler writes the history of the tasks.
pub const TASK_HISTORY: &str = "Microsoft-Windows-TaskScheduler/Operational";

pub const WINDOWS_FOLDER: &str = "Windows logs";
pub const APPS_FOLDER: &str = "Applications and services";

/// How Windows itself names a file where a log is expected.
const FILE_PREFIX: &str = "file://";
const VIEW_PREFIX: &str = "view:";

/// Something with events that can be opened: a log, with its full name as Windows knows it, such as `System` or
/// `Microsoft-Windows-TaskScheduler/Operational`; or a file, or a view ([`Self::place`]). No log can be called like the
/// last two: Windows does not accept `:` in a name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LogName(pub Arc<str>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place<'a> {
    Log(&'a str),
    /// A saved log, with its full path.
    File(&'a str),
    /// Events of several logs, with the identifier of the view. What it asks is always in the [`Query`] it is opened with.
    View(&'a str),
}

impl LogName {
    pub fn file(path: &str) -> Self {
        Self(format!("{FILE_PREFIX}{path}").into())
    }

    pub fn view(id: &str) -> Self {
        Self(format!("{VIEW_PREFIX}{id}").into())
    }

    pub fn place(&self) -> Place<'_> {
        if let Some(path) = strip_prefix_ci(&self.0, FILE_PREFIX) {
            Place::File(path)
        } else if let Some(id) = self.0.strip_prefix(VIEW_PREFIX) {
            Place::View(id)
        } else {
            Place::Log(&self.0)
        }
    }

    pub fn is_log(&self) -> bool {
        matches!(self.place(), Place::Log(_))
    }
}

impl fmt::Display for LogName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LogKind {
    Admin,
    Operational,
    Analytic,
    Debug,
}

impl LogKind {
    /// Analytic and debug logs are hidden until asked and can only be read from the oldest event.
    pub fn is_direct(self) -> bool {
        matches!(self, Self::Analytic | Self::Debug)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogInfo {
    pub kind: LogKind,
    pub is_on: bool,
    /// `Denied` where Windows refuses to open the log.
    pub events: Loadable<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Log {
    pub name: LogName,
    pub info: Loadable<LogInfo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    Critical,
    Error,
    Warning,
    Information,
    Verbose,
    AuditSuccess,
    AuditFailure,
    Other(u8),
}

impl Level {
    pub fn from_raw(level: u8, keywords: u64) -> Self {
        if keywords & AUDIT_FAILURE != 0 {
            return Self::AuditFailure;
        }
        if keywords & AUDIT_SUCCESS != 0 {
            return Self::AuditSuccess;
        }
        match level {
            1 => Self::Critical,
            2 => Self::Error,
            3 => Self::Warning,
            0 | 4 => Self::Information,
            5 => Self::Verbose,
            other => Self::Other(other),
        }
    }

    pub fn label(self) -> Cow<'static, str> {
        match self {
            Self::Critical => Cow::Borrowed("Critical"),
            Self::Error => Cow::Borrowed("Error"),
            Self::Warning => Cow::Borrowed("Warning"),
            Self::Information => Cow::Borrowed("Information"),
            Self::Verbose => Cow::Borrowed("Verbose"),
            Self::AuditSuccess => Cow::Borrowed("Audit success"),
            Self::AuditFailure => Cow::Borrowed("Audit failure"),
            Self::Other(n) => Cow::Owned(format!("Level {n}")),
        }
    }

    /// Goes next to the label, so that the level never depends on color alone. Avoids characters that Windows
    /// draws as color emoji.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Critical => "◆",
            Self::Error => "✕",
            Self::Warning => "▲",
            Self::Information => "○",
            Self::Verbose => "·",
            Self::AuditSuccess => "✓",
            Self::AuditFailure => "✕",
            Self::Other(_) => "?",
        }
    }
}

/// Extra fields of an event line, read only when a column beyond the default five is visible, ordered or
/// grouped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoreFields {
    pub keywords: Option<Arc<str>>,
    pub task: Option<Arc<str>>,
    pub user: Option<Arc<str>>,
    pub opcode: Option<Arc<str>>,
    pub log: Option<Arc<str>>,
    pub computer: Option<Arc<str>>,
    pub process_id: Option<u32>,
    pub thread_id: Option<u32>,
    pub processor_id: Option<u32>,
    pub session_id: Option<u32>,
    pub kernel_time: Option<u64>,
    pub user_time: Option<u64>,
    pub processor_time: Option<u64>,
    pub correlation_id: Option<u128>,
    pub relative_correlation_id: Option<u128>,
    pub event_source_name: Option<Arc<str>>,
}

/// One event in the list, without its sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventLine {
    /// Names the event among those of the open place, and is the same when it is opened again with the same query. In a log
    /// it is the number that Windows gave to it. In a view and in a file more events can have that number, so this one is
    /// made to be different: the real one is in [`crate::log_event::FullEvent`].
    pub number: u64,
    pub time: LocalTime,
    pub second: u8,
    pub level: Level,
    /// Shared across events of the same source.
    pub source: Arc<str>,
    pub id: u32,
    /// Read only when asked so the default list stays compact.
    pub more: Option<Box<MoreFields>>,
}

/// Untrusted text of an event: one line, hidden characters replaced with `?`, at most 1,000 characters then `…`.
pub fn clean_sentence(text: &str) -> Arc<str> {
    clean(text, MAX_SENTENCE).into()
}

/// A folder or a log in the tree of logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Folder { id: String, label: String, children: Vec<Node> },
    Leaf { label: String, log: LogName },
}

/// Organizes logs into "Windows logs" and "Applications and services". No log is ever lost, unless it is an
/// analytic or debug log and `show_direct` is false.
pub fn tree(logs: &[Log], show_direct: bool) -> Vec<Node> {
    let mut windows_buckets: [Vec<Node>; WINDOWS_LOGS.len()] = Default::default();
    let mut apps = FolderBuilder::default();

    for log in logs {
        if !show_direct && log.info.ready().is_some_and(|info| info.kind.is_direct()) {
            continue;
        }
        if let Some(ix) = WINDOWS_LOGS.iter().position(|known| log.name.0.eq_ignore_ascii_case(known)) {
            windows_buckets[ix].push(Node::Leaf { label: log.name.0.to_string(), log: log.name.clone() });
        } else {
            let (folders, leaf) = split_path(&log.name.0);
            apps.insert(&folders, leaf.to_owned(), log.name.clone());
        }
    }

    let mut roots = Vec::new();
    let windows: Vec<Node> = windows_buckets.into_iter().flatten().collect();
    if !windows.is_empty() {
        roots.push(Node::Folder {
            id: WINDOWS_FOLDER.into(),
            label: WINDOWS_FOLDER.into(),
            children: windows,
        });
    }
    let app_children = apps.build(APPS_FOLDER);
    if !app_children.is_empty() {
        roots.push(Node::Folder {
            id: APPS_FOLDER.into(),
            label: APPS_FOLDER.into(),
            children: app_children,
        });
    }
    roots
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &text[prefix.len()..])
}

/// Splits a log name under "Applications and services" into its folder segments and its leaf label.
fn split_path(name: &str) -> (Vec<&str>, &str) {
    let mut parts = name.split('/');
    let first = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        if let Some(leaf) = strip_prefix_ci(first, "Microsoft-Windows-").filter(|s| !s.is_empty()) {
            return (vec!["Microsoft", "Windows"], leaf);
        }
        if let Some(leaf) = strip_prefix_ci(first, "Microsoft-").filter(|s| !s.is_empty()) {
            return (vec!["Microsoft"], leaf);
        }
        return (Vec::new(), name);
    }

    let mut folders = Vec::new();
    if let Some(tail) = strip_prefix_ci(first, "Microsoft-Windows-") {
        folders.push("Microsoft");
        folders.push("Windows");
        if !tail.is_empty() {
            folders.push(tail);
        }
    } else if let Some(tail) = strip_prefix_ci(first, "Microsoft-") {
        folders.push("Microsoft");
        if !tail.is_empty() {
            folders.push(tail);
        }
    } else if !first.is_empty() {
        folders.push(first);
    }

    let (leaf, middle) = rest.split_last().map_or(("", &[][..]), |(last, mid)| (*last, mid));
    for part in middle {
        if !part.is_empty() {
            folders.push(part);
        }
    }
    let label = if leaf.is_empty() { name } else { leaf };
    (folders, label)
}

#[derive(Default)]
struct FolderBuilder {
    /// Keyed by folded name so sibling folders differing only in case merge into one.
    folders: HashMap<String, (String, FolderBuilder)>,
    leaves: Vec<(String, LogName)>,
}

impl FolderBuilder {
    fn insert(&mut self, path: &[&str], label: String, log: LogName) {
        let Some((first, rest)) = path.split_first() else {
            self.leaves.push((label, log));
            return;
        };
        let key = fold(first);
        let (_, child) = self.folders.entry(key).or_insert_with(|| ((*first).to_owned(), Self::default()));
        child.insert(rest, label, log);
    }

    fn build(mut self, parent_id: &str) -> Vec<Node> {
        let mut folders: Vec<(String, FolderBuilder)> = self.folders.into_values().collect();
        folders.sort_by(|(a, _), (b, _)| cmp_ci(a, b));
        self.leaves.sort_by(|(a_label, a_log), (b_label, b_log)| {
            cmp_ci(a_label, b_label).then_with(|| a_log.cmp(b_log))
        });

        let mut nodes = Vec::with_capacity(folders.len() + self.leaves.len());
        for (label, child) in folders {
            let id = format!("{parent_id}/{label}");
            let children = child.build(&id);
            nodes.push(Node::Folder { id, label, children });
        }
        for (label, log) in self.leaves {
            nodes.push(Node::Leaf { label, log });
        }
        nodes
    }
}

fn cmp_ci(a: &str, b: &str) -> Ordering {
    fold(a).cmp(&fold(b)).then_with(|| a.cmp(b))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub lines: Vec<EventLine>,
    pub unreadable: usize,
    pub is_end: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sentence {
    Text(Arc<str>),
    /// The source has no text for this event (not installed, or missing message).
    Missing(Problem),
    /// The event is no longer in the log.
    Gone,
}

/// The numbers of the events written since a log is watched, or why Windows no longer says it.
pub type Arrived = Box<dyn FnMut(Result<Vec<u64>, SourceError>) + Send>;
/// While it lives, the log is watched.
pub type Watching = Box<dyn Any>;

/// Used by one worker thread of the Event logs tab.
pub trait LogSource {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError>;
    fn info(&mut self, log: &LogName) -> Result<LogInfo, SourceError>;
    /// The settings of a log and of its file.
    fn properties(&mut self, log: &LogName) -> Result<LogProperties, SourceError>;
    /// Starts from the most recent (from the oldest for analytic and debug logs, which Windows gives only in
    /// that order).
    fn open(&mut self, log: &LogName, kind: LogKind) -> Result<(), SourceError>;
    /// Same as [`Self::open`], reading extra columns too when `more` is true.
    fn open_more(&mut self, log: &LogName, kind: LogKind, _more: bool) -> Result<(), SourceError> {
        self.open(log, kind)
    }
    /// Same as [`Self::open_more`], applying an optional filter query.
    fn open_query(
        &mut self,
        log: &LogName,
        kind: LogKind,
        more: bool,
        _query: Option<&Query>,
    ) -> Result<(), SourceError> {
        self.open_more(log, kind, more)
    }
    /// The logs of the open view that Windows refused, so their events are missing, and why.
    fn refused(&mut self) -> Vec<(LogName, Problem)> {
        Vec::new()
    }
    /// The next lines of the open log. Fewer than `count` without `is_end`: the next call says what went wrong.
    fn next(&mut self, count: usize) -> Result<Block, SourceError>;
    /// In the order asked. Never fails as a whole for one event.
    fn sentences(&mut self, numbers: &[u64]) -> Result<Vec<(u64, Sentence)>, SourceError>;
    /// Complete events in the order asked. Never fails as a whole for one event.
    fn events(&mut self, numbers: &[u64]) -> Result<Vec<(u64, EventRead)>, SourceError>;
    /// The whole text of each event, where to find what the user looks for: its sentence, or its values when it has none.
    /// In the order asked, and empty if the event is no longer in the log. `None`: it could not be read.
    fn texts(&mut self, numbers: &[u64]) -> Result<Vec<Option<String>>, SourceError>;
    /// `arrived` is called from another thread, and must not block. It is Windows that says when there is something
    /// new. `Ok(None)`: not possible with this log.
    fn watch(
        &mut self,
        _log: &LogName,
        _kind: LogKind,
        _query: Option<&Query>,
        _arrived: Arrived,
    ) -> Result<Option<Watching>, SourceError> {
        Ok(None)
    }
    /// Every event source registered on this PC, sorted without case, at most 10,000.
    fn publishers(&mut self) -> Result<Vec<Arc<str>>, SourceError> {
        Ok(Vec::new())
    }
    /// Tasks and keywords declared by one event source, at most 1,000 each.
    fn publisher_details(&mut self, _source: &str) -> Result<SourceDetails, SourceError> {
        Ok(SourceDetails::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn log(name: &str, kind: LogKind) -> Log {
        Log {
            name: LogName(name.into()),
            info: Loadable::Ready(LogInfo { kind, is_on: true, events: Loadable::Ready(1) }),
        }
    }

    fn pending(name: &str) -> Log {
        Log { name: LogName(name.into()), info: Loadable::Pending }
    }

    fn collect_leaves(nodes: &[Node], out: &mut Vec<LogName>) {
        for node in nodes {
            match node {
                Node::Folder { children, .. } => collect_leaves(children, out),
                Node::Leaf { log, .. } => out.push(log.clone()),
            }
        }
    }

    fn collect_folder_ids(nodes: &[Node], out: &mut Vec<String>) {
        for node in nodes {
            if let Node::Folder { id, children, .. } = node {
                out.push(id.clone());
                collect_folder_ids(children, out);
            }
        }
    }

    #[test]
    fn a_name_says_what_it_opens() {
        assert_eq!(LogName("System".into()).place(), Place::Log("System"));
        assert_eq!(LogName::file(r"C:\a b.evtx").place(), Place::File(r"C:\a b.evtx"));
        assert_eq!(LogName("FILE://C:/x".into()).place(), Place::File("C:/x"));
        assert_eq!(LogName::view("problems").place(), Place::View("problems"));
        assert!(LogName("Viewer".into()).is_log());
    }

    #[test]
    fn levels_and_audit_keywords() {
        let cases = [
            (1, 0, Level::Critical, "Critical"),
            (2, 0, Level::Error, "Error"),
            (3, 0, Level::Warning, "Warning"),
            (4, 0, Level::Information, "Information"),
            (0, 0, Level::Information, "Information"),
            (5, 0, Level::Verbose, "Verbose"),
            (9, 0, Level::Other(9), "Level 9"),
            (0, AUDIT_SUCCESS, Level::AuditSuccess, "Audit success"),
            (4, AUDIT_FAILURE, Level::AuditFailure, "Audit failure"),
            (0, AUDIT_SUCCESS | AUDIT_FAILURE, Level::AuditFailure, "Audit failure"),
        ];
        for (raw, keywords, expected, label) in cases {
            let level = Level::from_raw(raw, keywords);
            assert_eq!(level, expected);
            assert_eq!(level.label(), label);
            assert!(!level.symbol().is_empty());
        }
    }

    #[test]
    fn clean_sentence_replaces_hidden_and_cuts_long_text() {
        assert_eq!(&*clean_sentence("  line1\r\nline2\t\u{202E}ok\u{0007}  "), "line1  line2 ?ok?");
        assert_eq!(
            &*clean_sentence("on \u{200e}2026\u{200e}-\u{200e}12\u{200e}-\u{200e}16T22:07"),
            "on 2026-12-16T22:07"
        );
        let long = "a".repeat(1200);
        let cleaned = clean_sentence(&long);
        assert_eq!(cleaned.chars().count(), 1001);
        assert!(cleaned.ends_with('…'));
    }

    #[test]
    fn windows_logs_come_first_in_fixed_order() {
        let logs = [
            log("System", LogKind::Admin),
            log("ForwardedEvents", LogKind::Operational),
            log("Application", LogKind::Admin),
            log("Setup", LogKind::Operational),
        ];
        let roots = tree(&logs, false);
        let [Node::Folder { id, label, children }] = &roots[..] else { panic!("{roots:?}") };
        assert_eq!((id.as_str(), label.as_str()), (WINDOWS_FOLDER, WINDOWS_FOLDER));
        let names: Vec<&str> = children
            .iter()
            .map(|node| match node {
                Node::Leaf { label, .. } => label.as_str(),
                _ => panic!("expected leaf"),
            })
            .collect();
        assert_eq!(names, ["Application", "Setup", "System", "ForwardedEvents"]);
    }

    #[test]
    fn applications_and_services_paths_and_sorting() {
        let logs = [
            log("Microsoft-Windows-TaskScheduler/Operational", LogKind::Operational),
            log("Microsoft-Windows-AppLocker", LogKind::Admin),
            log("Microsoft-Office/Alerts", LogKind::Operational),
            log("Zeta/Admin", LogKind::Admin),
            log("alpha/Admin", LogKind::Admin),
            log("Windows PowerShell", LogKind::Admin),
            log("hardwareEvents", LogKind::Admin),
        ];
        let roots = tree(&logs, false);
        let [Node::Folder { label, children, .. }] = &roots[..] else { panic!("{roots:?}") };
        assert_eq!(label, APPS_FOLDER);
        // Folders before leaves, ignoring case.
        let top: Vec<(&str, bool)> = children
            .iter()
            .map(|node| match node {
                Node::Folder { label, .. } => (label.as_str(), true),
                Node::Leaf { label, .. } => (label.as_str(), false),
            })
            .collect();
        assert_eq!(
            top,
            [
                ("alpha", true),
                ("Microsoft", true),
                ("Zeta", true),
                ("hardwareEvents", false),
                ("Windows PowerShell", false),
            ]
        );
        let Node::Folder { children: ms, .. } = &children[1] else { panic!() };
        let ms_names: Vec<&str> = ms
            .iter()
            .map(|n| match n {
                Node::Folder { label, .. } | Node::Leaf { label, .. } => label.as_str(),
            })
            .collect();
        assert_eq!(ms_names, ["Office", "Windows"]);
        let Node::Folder { children: win, .. } = &ms[1] else { panic!() };
        assert!(matches!(&win[0], Node::Folder { label, .. } if label == "TaskScheduler"));
        assert!(matches!(
            &win[1],
            Node::Leaf { label, log } if label == "AppLocker" && &*log.0 == "Microsoft-Windows-AppLocker"
        ));
    }

    #[test]
    fn analytic_and_debug_logs_only_when_asked() {
        let logs = [
            log("System", LogKind::Admin),
            log("A/Operational", LogKind::Operational),
            log("A/Analytic", LogKind::Analytic),
            log("A/Debug", LogKind::Debug),
            pending("B/Unknown"),
        ];
        let mut hidden = Vec::new();
        collect_leaves(&tree(&logs, false), &mut hidden);
        assert_eq!(hidden.len(), 3, "pending is kept, analytic and debug hidden: {hidden:?}");
        assert!(!hidden.iter().any(|l| &*l.0 == "A/Analytic" || &*l.0 == "A/Debug"));

        let mut shown = Vec::new();
        collect_leaves(&tree(&logs, true), &mut shown);
        assert_eq!(shown.len(), 5);
    }

    #[test]
    fn odd_names_are_never_lost_and_folder_ids_are_unique() {
        let odd = [
            "a/b/c",
            "Microsoft-Windows-",
            "Microsoft-Windows-/Operational",
            "Microsoft-",
            "/",
            "//",
            "x//y",
            "/leading",
            "trailing/",
            "",
            "a/b",
            "A/B/d",
        ];
        let logs: Vec<Log> = odd.iter().map(|name| log(name, LogKind::Operational)).collect();
        let roots = tree(&logs, true);
        let mut leaves = Vec::new();
        collect_leaves(&roots, &mut leaves);
        assert_eq!(leaves.len(), odd.len(), "no log may be lost: {leaves:?}");
        for expected in odd {
            assert!(leaves.iter().any(|l| &*l.0 == expected), "missing {expected:?}");
        }
        let mut ids = Vec::new();
        collect_folder_ids(&roots, &mut ids);
        let unique: HashSet<&String> = ids.iter().collect();
        assert_eq!(ids.len(), unique.len(), "duplicate folder id: {ids:?}");
    }
}
