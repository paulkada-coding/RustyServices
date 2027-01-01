//! A task that starts when Windows writes an event in a log. Windows wants a question about the events, in XML: the app writes it
//! from a log, a source and a number, and recognizes only the questions that it would write in the same way, letter by letter.
//! Any other one is kept as it is.

use crate::{
    event_about::About,
    event_filter::{escape_xml_text, xpath_literal},
    logs::TASK_HISTORY,
    model::TaskPath,
    task_draft::{Flaw, is_hidden},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Who writes the events about the services, in the log `System`.
pub const SERVICE_MANAGER: &str = "Service Control Manager";
/// Who writes the history of the tasks.
pub const TASK_SCHEDULER: &str = "Microsoft-Windows-TaskScheduler";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventStart {
    pub question: EventQuestion,
    /// Read from a task that has them, and kept: this app never writes them.
    pub values: Vec<EventValue>,
}

/// A part of the event that Windows gives to the program, as `$(Name)` in its arguments. Whoever writes the event chooses what it
/// says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventValue {
    pub name: String,
    /// Where it is in the event, such as `Event/System/EventRecordID`.
    pub query: String,
}

/// Which events start the task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventQuestion {
    Kind(EventKind),
    /// Any other question, in XML, as somebody wrote it.
    Written(String),
}

/// The events of one kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventKind {
    /// Its full name, such as `Microsoft-Windows-TaskScheduler/Operational`.
    pub log: String,
    /// Empty: any.
    pub source: String,
    /// `None`: any.
    pub id: Option<u16>,
    /// `None`: whatever they are about.
    pub about: Option<Subject>,
}

/// What of this PC the events are about: the same number says that any service failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Subject {
    /// Some events have only one of the two names.
    Service { name: String, display_name: String },
    /// Its path.
    Task(String),
    /// The same, but not when it ended well: Windows uses one number for both.
    TaskWithError(String),
}

/// Who can write in a log, and so start the tasks that wait for its events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogWriters {
    /// Also a program without administrator rights.
    Everybody,
    /// Only Windows, its services and the administrators.
    Protected,
    Unknown,
}

/// One of the logs named in a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchedLog {
    pub name: String,
    pub writers: LogWriters,
}

/// Windows accepts no longer names.
const MAX_NAME: usize = 255;

const START: &str = r#"<QueryList><Query Id="0" Path=""#;
const END: &str = "</Select></Query></QueryList>";

impl Subject {
    fn condition(&self) -> Result<String, Flaw> {
        let about = match self {
            Self::Service { name, display_name } => {
                literal(name)?;
                literal(display_name)?;
                About::Service {
                    name: name.as_str().into(),
                    display_name: Some(display_name.as_str().into()),
                }
            }
            Self::Task(path) => {
                literal(path)?;
                About::Task(path.as_str().into())
            }
            Self::TaskWithError(path) => {
                let path = literal(path)?;
                return Ok(format!(
                    "EventData[Data[@Name='TaskName']={path} and Data[@Name='ResultCode']!='0']"
                ));
            }
        };
        about.condition().map_err(|_| Flaw::EventName)
    }

    /// Completes "only ...".
    pub fn words(&self) -> String {
        match self {
            Self::Service { name, display_name } if name == display_name => {
                format!("about the service “{}”", visible(name))
            }
            Self::Service { name, display_name } => {
                format!("about the service “{}” ({})", visible(display_name), visible(name))
            }
            Self::Task(path) => format!("about the task “{}”", visible(path)),
            Self::TaskWithError(path) => format!("when the task “{}” ends with an error", visible(path)),
        }
    }

    fn texts(&self) -> [&str; 2] {
        match self {
            Self::Service { name, display_name } => [name, display_name],
            Self::Task(path) | Self::TaskWithError(path) => [path, ""],
        }
    }
}

impl EventKind {
    /// Of the event that is open somewhere in the app.
    pub fn new(log: &str, source: &str, id: Option<u16>) -> Self {
        Self { log: log.into(), source: source.into(), id, about: None }
    }

    /// The question for Windows. The names go between quotes, so they cannot change it: if there is no way to write one, it is an
    /// error.
    pub fn text(&self) -> Result<String, Flaw> {
        let log = self.log.trim();
        // Windows does not accept these in the name of a log. Without them it needs nothing to be written in XML, and it is
        // never a file.
        if log.is_empty() {
            return Err(Flaw::NoLog);
        } else if log.contains(['<', '>', '&', '"', '\'', '|', '\\', ':', '?', '*']) {
            return Err(Flaw::EventName);
        }
        let source = match self.source.trim() {
            "" => None,
            source => Some(format!("Provider[@Name={}]", literal(source)?)),
        };
        let system: Vec<String> =
            source.into_iter().chain(self.id.map(|id| format!("EventID={id}"))).collect();
        let system = (!system.is_empty()).then(|| format!("System[{}]", system.join(" and ")));
        let about = self.about.as_ref().map(Subject::condition).transpose()?;
        let parts: Vec<String> = system.into_iter().chain(about).collect();
        let condition = if parts.is_empty() { "*".into() } else { format!("*[{}]", parts.join(" and ")) };
        Ok(format!(r#"{START}{log}"><Select Path="{log}">{}{END}"#, escape_xml_text(&condition)))
    }

    fn check(&self) -> Result<(), Flaw> {
        let about = self.about.as_ref().map_or([""; 2], Subject::texts);
        for text in [self.log.as_str(), &self.source].into_iter().chain(about) {
            if text.chars().any(is_hidden) {
                return Err(Flaw::HiddenCharacter);
            } else if text.chars().count() > MAX_NAME {
                return Err(Flaw::TooLong);
            }
        }
        self.text().map(drop)
    }

    fn words(&self) -> String {
        let mut text = match (self.source.trim(), self.id) {
            ("", None) if self.about.is_none() => format!("On any event of the log “{}”", visible(&self.log)),
            _ => format!("On an event of the log “{}”", visible(&self.log)),
        };
        if !self.source.trim().is_empty() {
            text += &format!(", source “{}”", visible(&self.source));
        }
        if let Some(id) = self.id {
            text += &format!(", number {id}");
        }
        if let Some(about) = &self.about {
            text += &format!(", only {}", about.words());
        }
        text
    }

    /// Whether everything that is written in the log starts the task.
    pub(crate) fn is_any(&self) -> bool {
        self.source.trim().is_empty() && self.id.is_none() && self.about.is_none()
    }

    /// The kind that would be written with this very text. Whatever is misunderstood here gives another text.
    fn read(text: &str) -> Option<Self> {
        let (log, rest) = text.strip_prefix(START)?.split_once('"')?;
        let rest = rest.strip_prefix(&format!(r#"><Select Path="{log}">"#))?;
        let condition = rest.strip_suffix(END)?;
        let condition = condition.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
        let mut kind = Self::new(log, "", None);
        if condition != "*" {
            let mut rest = condition.strip_prefix("*[")?.strip_suffix(']')?;
            if let Some(system) = rest.strip_prefix("System[") {
                rest = system;
                if let Some(source) = rest.strip_prefix("Provider[@Name=") {
                    let (source, after) = quoted(source)?;
                    kind.source = source.into();
                    rest = after.strip_prefix(']')?;
                    rest = rest.strip_prefix(" and ").unwrap_or(rest);
                }
                if let Some(id) = rest.strip_prefix("EventID=") {
                    let end = id.find(|c: char| !c.is_ascii_digit())?;
                    kind.id = Some(id[..end].parse().ok()?);
                    rest = &id[end..];
                }
                rest = rest.strip_prefix(']')?;
                rest = rest.strip_prefix(" and ").unwrap_or(rest);
            }
            if !rest.is_empty() {
                kind.about = Some(subject(rest)?);
            }
        }
        (kind.check().is_ok() && kind.text().as_deref() == Ok(text)).then_some(kind)
    }
}

fn subject(condition: &str) -> Option<Subject> {
    let data = condition.strip_prefix("EventData[")?;
    if let Some(task) = data.strip_prefix("Data[@Name='TaskName']=") {
        let (path, rest) = quoted(task)?;
        let is_error = rest.starts_with(" and ");
        return Some(if is_error { Subject::TaskWithError(path.into()) } else { Subject::Task(path.into()) });
    }
    let (name, rest) = quoted(data.strip_prefix("Data=")?)?;
    let display_name = match rest.strip_prefix(" or Data=") {
        Some(other) => quoted(other)?.0,
        None => name,
    };
    Some(Subject::Service { name: name.into(), display_name: display_name.into() })
}

/// Inside XML, Windows loses the spaces after `&amp;`, `&lt;` and `&gt;`: it looks for another text, and does not say it. See
/// "Tests" in `docs/events.md`. The app writes `>` as it is, except where XML does not allow it.
pub fn is_lost_in_xml(text: &str) -> bool {
    let is_before_space = |c: &str| text.split(c).skip(1).any(|rest| rest.starts_with(char::is_whitespace));
    ["&", "<", "]]>"].into_iter().any(is_before_space)
}

/// The text between the quotes, and what comes after them.
fn quoted(text: &str) -> Option<(&str, &str)> {
    let quote = text.chars().next().filter(|c| ['\'', '"'].contains(c))?;
    text[1..].split_once(quote)
}

/// Between quotes. It refuses what Windows would not find.
fn literal(text: &str) -> Result<String, Flaw> {
    let text = text.trim();
    if is_lost_in_xml(text) {
        return Err(Flaw::EventName);
    }
    xpath_literal(text).map_err(|_| Flaw::EventName)
}

impl EventQuestion {
    /// From the definition of a task, or as it was typed.
    pub fn read(text: &str) -> Self {
        EventKind::read(text).map_or_else(|| Self::Written(text.into()), Self::Kind)
    }

    /// As it is written in the definition.
    pub fn text(&self) -> Result<String, Flaw> {
        match self {
            Self::Kind(kind) => kind.text(),
            Self::Written(text) => Ok(text.clone()),
        }
    }

    pub(crate) fn words(&self) -> String {
        match self {
            Self::Kind(kind) => kind.words(),
            Self::Written(text) => {
                format!("On an event chosen by this question: {}", visible(&one_line(text)))
            }
        }
    }

    /// Equal, apart from how the lines are divided: XML does not keep that, and nobody sees it.
    pub fn is_same(&self, other: &Self) -> bool {
        self.as_kept() == other.as_kept()
    }

    pub(crate) fn as_kept(&self) -> Self {
        match self {
            Self::Kind(kind) => Self::Kind(EventKind {
                log: kind.log.trim().into(),
                source: kind.source.trim().into(),
                ..kind.clone()
            }),
            Self::Written(text) => Self::read(&one_line(text)),
        }
    }

    /// Whether it could find also the runs of this task.
    pub(crate) fn finds_task(&self, path: &TaskPath) -> bool {
        match self {
            Self::Kind(kind) => {
                let is_other = match &kind.about {
                    None => false,
                    Some(Subject::Task(other) | Subject::TaskWithError(other)) => {
                        other.to_lowercase() != path.0.to_lowercase()
                    }
                    Some(Subject::Service { .. }) => true,
                };
                kind.log.trim().eq_ignore_ascii_case(TASK_HISTORY) && !is_other
            }
            Self::Written(text) => text.to_ascii_lowercase().contains(&TASK_HISTORY.to_ascii_lowercase()),
        }
    }
}

impl EventStart {
    pub fn new(question: EventQuestion) -> Self {
        Self { question, values: Vec::new() }
    }

    /// Whether Windows could understand it. Only who reads XML knows it for sure: see `rsvc-tasks`.
    pub(crate) fn check(&self, full_rights: bool) -> Result<(), Flaw> {
        match &self.question {
            EventQuestion::Kind(kind) => kind.check()?,
            EventQuestion::Written(text) if text.trim().is_empty() => return Err(Flaw::WrongQuestion),
            EventQuestion::Written(text) => {
                if one_line(text).chars().any(if full_rights { is_hidden } else { char::is_control }) {
                    return Err(Flaw::HiddenCharacter);
                }
            }
        }
        let mut values = self.values.iter().flat_map(|value| [&value.name, &value.query]);
        if full_rights && values.any(|text| text.chars().any(is_hidden)) {
            return Err(Flaw::HiddenCharacter);
        }
        Ok(())
    }

    /// How much there is to read.
    pub(crate) fn length(&self) -> usize {
        let question = self.question.text().map_or(0, |text| text.chars().count());
        let values = self.values.iter();
        question + values.map(|value| value.name.chars().count() + value.query.chars().count()).sum::<usize>()
    }

    pub(crate) fn as_kept(&self) -> Self {
        Self { question: self.question.as_kept(), values: self.values.clone() }
    }

    pub(crate) fn words(&self) -> String {
        let mut text = self.question.words();
        if !self.values.is_empty() {
            text += &format!(", giving these values of the event to its program: {}", self.value_names());
        }
        text
    }

    pub(crate) fn value_names(&self) -> String {
        self.values.iter().map(|value| visible(&value.name)).collect::<Vec<_>>().join(", ")
    }
}

impl EventValue {
    pub(crate) fn words(&self) -> String {
        format!("{}: {}", visible(&self.name), visible(&self.query))
    }
}

/// Without new lines, nor the spaces that begin and end each line.
fn one_line(text: &str) -> String {
    let text = text.replace('\t', " ");
    let lines: Vec<&str> = text.split(['\r', '\n']).map(str::trim).filter(|line| !line.is_empty()).collect();
    lines.join(" ")
}

/// Texts of tasks made by others can have anything. The number says which character it is, so two questions that differ never look
/// the same.
fn visible(text: &str) -> Arc<str> {
    if !text.chars().any(is_hidden) {
        return text.into();
    }
    let show = |c: char| if is_hidden(c) { format!("[U+{:04X}]", u32::from(c)) } else { c.to_string() };
    text.chars().map(show).collect::<String>().into()
}

/// What is usual on every PC, for the preview: only the program with administrator rights reads how it is on this one.
pub(crate) fn usual_writers(log: &str) -> LogWriters {
    let is = |names: &[&str]| names.iter().any(|name| name.eq_ignore_ascii_case(log.trim()));
    if is(&["System", "Security"]) {
        LogWriters::Protected
    } else if is(&["Application", "Setup", TASK_HISTORY]) {
        LogWriters::Everybody
    } else {
        LogWriters::Unknown
    }
}

#[cfg(test)]
#[path = "task_event_tests.rs"]
mod tests;
