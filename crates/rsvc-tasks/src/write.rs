//! Writes the definition of a new task, or changes an existing one by touching only what differs: everything else, also
//! what this app does not know, stays as it is, byte for byte.

use crate::{
    definition::{DAYS, MONTHS, child, document, elements},
    draft::{self, Accounts},
};
use roxmltree::Node;
use rsvc_core::{
    source::{Problem, SourceError},
    task_draft::{Flaw, IfRunning, Repeat, RunAs, Schedule, Start, TaskDraft},
    task_event::EventValue,
};
use std::ops::Range;

type Outcome<T> = Result<T, SourceError>;

/// The oldest version that has everything that a draft can say.
const TASK: &str = r#"Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task""#;
/// Joins the account and the action.
const PRINCIPAL: &str = "Author";

const TASK_PARTS: [&str; 6] = ["RegistrationInfo", "Triggers", "Principals", "Settings", "Data", "Actions"];
const PROGRAM_PARTS: [&str; 3] = ["Command", "Arguments", "WorkingDirectory"];
/// Windows wants what is common to all the starts before what belongs to some.
const START_PARTS: [&str; 13] = [
    "Enabled",
    "StartBoundary",
    "EndBoundary",
    "Repetition",
    "ExecutionTimeLimit",
    "UserId",
    "Subscription",
    "Delay",
    "ValueQueries",
    "RandomDelay",
    "ScheduleByDay",
    "ScheduleByWeek",
    "ScheduleByMonth",
];

/// An element to be written.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    /// The name, with the attributes if there are any.
    tag: String,
    content: Content,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Content {
    Text(String),
    Parts(Vec<Part>),
}

/// What an element can contain and what it has now: `None` for what is not written.
type Fields = Vec<(&'static str, Option<Content>)>;

impl Part {
    fn new(tag: impl Into<String>, content: Content) -> Self {
        Self { tag: tag.into(), content }
    }

    fn name(&self) -> &str {
        self.tag.split(' ').next().unwrap_or_default()
    }

    /// `line` is what comes before the element: a new line and the spaces, or nothing if all is on one line.
    fn write(&self, line: &str) -> String {
        let content = match &self.content {
            Content::Text(text) => escape(text),
            Content::Parts(parts) if parts.is_empty() => String::new(),
            Content::Parts(parts) => {
                let inner = deeper(line);
                let parts: String =
                    parts.iter().map(|part| format!("{inner}{}", part.write(&inner))).collect();
                format!("{parts}{line}")
            }
        };
        if content.is_empty() {
            format!("<{} />", self.tag)
        } else {
            format!("<{}>{content}</{}>", self.tag, self.name())
        }
    }
}

fn deeper(line: &str) -> String {
    if line.is_empty() { String::new() } else { format!("{line}  ") }
}

fn text(text: impl ToString) -> Option<Content> {
    Some(Content::Text(text.to_string()))
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            // As it is, it would be read back as a new line.
            '\r' => escaped.push_str("&#xD;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// Characters that cannot be in a definition in any way.
fn is_writable(draft: &TaskDraft) -> bool {
    let is_allowed =
        |c| matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..);
    let program = &draft.program;
    [&draft.description, &program.command, &program.arguments, &program.folder]
        .into_iter()
        .all(|text| text.chars().all(is_allowed))
        && draft.questions().all(|question| question.text().is_ok_and(|text| text.chars().all(is_allowed)))
}

fn duration(seconds: u64) -> String {
    let mut text = "P".to_owned();
    if seconds >= 86_400 {
        text += &format!("{}D", seconds / 86_400);
    }
    let rest = seconds % 86_400;
    if rest > 0 || seconds == 0 {
        text.push('T');
    }
    for (value, unit) in [(rest / 3600, 'H'), (rest / 60 % 60, 'M'), (rest % 60, 'S')] {
        if value > 0 || seconds == 0 && unit == 'S' {
            text += &format!("{value}{unit}");
        }
    }
    text
}

fn information(draft: &TaskDraft) -> Fields {
    vec![("Description", text(&draft.description).filter(|_| !draft.description.is_empty()))]
}

fn settings(draft: &TaskDraft) -> Fields {
    let options = &draft.options;
    let if_running = match options.if_running {
        IfRunning::Ignore => "IgnoreNew",
        IfRunning::Parallel => "Parallel",
        IfRunning::Queue => "Queue",
        IfRunning::StopExisting => "StopExisting",
    };
    vec![
        ("Enabled", text(draft.enabled)),
        ("StartWhenAvailable", text(options.run_if_missed)),
        ("DisallowStartIfOnBatteries", text(!options.start_on_battery)),
        ("StopIfGoingOnBatteries", text(!options.keep_on_battery)),
        // Without the element the limit would be 3 days.
        ("ExecutionTimeLimit", text(duration(options.time_limit.unwrap_or(0)))),
        ("MultipleInstancesPolicy", text(if_running)),
    ]
}

fn program(draft: &TaskDraft) -> Fields {
    let program = &draft.program;
    let or_none = |value: &String| text(value).filter(|_| !value.is_empty());
    vec![
        ("Command", text(&program.command)),
        ("Arguments", or_none(&program.arguments)),
        ("WorkingDirectory", or_none(&program.folder)),
    ]
}

/// Every element that this kind of start can have.
fn start(start: &Start, me: &str) -> Fields {
    let seconds = |time: Option<u64>| time.map(|seconds| Content::Text(duration(seconds)));
    let mut fields: Fields = vec![
        ("Enabled", text(false).filter(|_| !start.enabled)),
        ("StartBoundary", start.from.and_then(text)),
        ("EndBoundary", start.until.and_then(text)),
        ("Repetition", start.repeat.map(repetition)),
        ("ExecutionTimeLimit", seconds(start.time_limit)),
    ];
    match &start.schedule {
        Schedule::Once => fields.push(("RandomDelay", seconds(start.random_delay))),
        Schedule::SignIn { anyone } => {
            fields.push(("UserId", text(me).filter(|_| !anyone)));
            fields.push(("Delay", seconds(start.delay)));
        }
        Schedule::Startup => fields.push(("Delay", seconds(start.delay))),
        // The values for the program are not among them: they are never written.
        Schedule::Event(event) => {
            fields.push(("Subscription", event.question.text().ok().map(Content::Text)));
            fields.push(("Delay", seconds(start.delay)));
        }
        Schedule::Daily { .. } | Schedule::Weekly { .. } | Schedule::Monthly { .. } => {
            fields.push(("RandomDelay", seconds(start.random_delay)));
            let (kind, schedule) = calendar(&start.schedule);
            for name in ["ScheduleByDay", "ScheduleByWeek", "ScheduleByMonth"] {
                fields.push((name, (name == kind).then(|| schedule.clone())));
            }
        }
    }
    fields
}

fn start_tag(schedule: &Schedule) -> &'static str {
    match schedule {
        Schedule::Once => "TimeTrigger",
        Schedule::Daily { .. } | Schedule::Weekly { .. } | Schedule::Monthly { .. } => "CalendarTrigger",
        Schedule::SignIn { .. } => "LogonTrigger",
        Schedule::Startup => "BootTrigger",
        Schedule::Event(_) => "EventTrigger",
    }
}

fn repetition(repeat: Repeat) -> Content {
    parts(vec![
        ("Interval", text(duration(repeat.every))),
        ("Duration", repeat.lasting.map(|seconds| Content::Text(duration(seconds)))),
        ("StopAtDurationEnd", text(true).filter(|_| repeat.stop_at_end)),
    ])
}

fn calendar(schedule: &Schedule) -> (&'static str, Content) {
    let name = |name: &str| Part::new(name, Content::Parts(Vec::new()));
    let names = |all: &[&str], chosen: &[u8], first: u8| {
        let chosen = chosen.iter().filter_map(|number| all.get(usize::from(number.checked_sub(first)?)));
        Some(Content::Parts(chosen.map(|chosen| name(chosen)).collect()))
    };
    match schedule {
        Schedule::Weekly { every, weekdays } => (
            "ScheduleByWeek",
            parts(vec![("WeeksInterval", text(every)), ("DaysOfWeek", names(&DAYS, weekdays, 0))]),
        ),
        Schedule::Monthly { days, last, months } => {
            let days = days.iter().map(ToString::to_string).chain(last.then(|| "Last".to_owned()));
            let days = days.map(|day| Part::new("Day", Content::Text(day))).collect();
            (
                "ScheduleByMonth",
                parts(vec![
                    ("DaysOfMonth", Some(Content::Parts(days))),
                    ("Months", names(&MONTHS, months, 1)),
                ]),
            )
        }
        Schedule::Daily { every } => ("ScheduleByDay", parts(vec![("DaysInterval", text(every))])),
        // Not in a calendar.
        Schedule::Once | Schedule::SignIn { .. } | Schedule::Startup | Schedule::Event(_) => {
            ("", parts(Vec::new()))
        }
    }
}

fn parts(fields: Fields) -> Content {
    let written = fields.into_iter().filter_map(|(name, content)| Some(Part::new(name, content?)));
    Content::Parts(written.collect())
}

fn start_part(start: &Start, me: &str) -> Part {
    Part::new(start_tag(&start.schedule), parts(self::start(start, me)))
}

fn principal(run_as: RunAs, me: &str) -> Content {
    let is_user = !run_as.is_service_account();
    let user = match run_as {
        RunAs::Me | RunAs::MeWithFullRights => me,
        RunAs::System => "S-1-5-18",
        RunAs::LocalService => "S-1-5-19",
        RunAs::NetworkService => "S-1-5-20",
    };
    let level = if run_as == RunAs::MeWithFullRights { "HighestAvailable" } else { "LeastPrivilege" };
    parts(vec![
        ("UserId", text(user)),
        // For the accounts of Windows neither has a meaning.
        ("LogonType", text("InteractiveToken").filter(|_| is_user)),
        ("RunLevel", text(level).filter(|_| is_user)),
    ])
}

/// The definition of a new task. `me` is the identifier of the user of the app.
pub fn new(draft: &TaskDraft, me: &str) -> Outcome<String> {
    if !is_writable(draft) {
        return Err(not_writable());
    } else if draft.starts.iter().any(|start| !values(start).is_empty()) {
        return Err(failure(&Flaw::EventValues.to_string()));
    }
    let starts = draft.starts.iter().map(|start| start_part(start, me)).collect();
    let principal = Part::new(format!(r#"Principal id="{PRINCIPAL}""#), principal(draft.run_as, me));
    let task = Part::new(
        TASK,
        Content::Parts(vec![
            Part::new("RegistrationInfo", parts(information(draft))),
            Part::new("Triggers", Content::Parts(starts)),
            Part::new("Principals", Content::Parts(vec![principal])),
            Part::new("Settings", parts(settings(draft))),
            Part::new(
                format!(r#"Actions Context="{PRINCIPAL}""#),
                Content::Parts(vec![Part::new("Exec", parts(program(draft)))]),
            ),
        ]),
    );
    let line = "\r\n";
    Ok(format!(r#"<?xml version="1.0" encoding="UTF-16"?>{line}{}"#, task.write(line)))
}

/// The same definition, saying what `to` says. The text is identical if there is nothing to change.
pub fn edit(xml: &str, to: &TaskDraft, accounts: &Accounts) -> Outcome<String> {
    let from = {
        let document = document(xml)?;
        let task = document.root_element();
        if !xml[task.range()].starts_with("<Task") {
            return Err(failure("The definition is written in a way that this app does not know."));
        }
        draft::draft(task, accounts)
            .map_err(|reason| failure(&format!("The task cannot be edited from here. {reason}")))?
    };
    if from.run_as != to.run_as {
        return Err(failure("The account of a task cannot be changed from here."));
    }
    if !is_writable(to) {
        return Err(not_writable());
    }
    let mut new = xml.to_owned();
    set_all(&mut new, Place::Information, information(&from), information(to))?;
    set_all(&mut new, Place::Settings, settings(&from), settings(to))?;
    set_starts(&mut new, &from.starts, &to.starts, accounts.me)?;
    set_all(&mut new, Place::Program, program(&from), program(to))?;
    // It is not trusted: what comes out has to say what was asked, and to have everything that was there.
    match lost(xml, &new, to, accounts)? {
        None => Ok(new),
        Some(part) => Err(failure(&format!("This part of the definition would not stay as it is: {part}."))),
    }
}

/// What is not as it should be in `after`: the name of a part of `before` that is not there any more, or the draft itself.
pub fn lost(before: &str, after: &str, wanted: &TaskDraft, accounts: &Accounts) -> Outcome<Option<String>> {
    let (before, after) = (document(before)?, document(after)?);
    let (before, after) = (before.root_element(), after.root_element());
    match draft::draft(after, accounts) {
        Ok(draft) if draft.is_same(wanted) => {}
        Ok(_) => return Ok(Some("what was asked".into())),
        Err(reason) => return Ok(Some(reason.to_string())),
    }
    let mut there: Vec<String> = draft::kept_parts(after).map(canonical).collect();
    for part in draft::kept_parts(before) {
        match there.iter().position(|other| *other == canonical(part)) {
            Some(found) => drop(there.swap_remove(found)),
            None => return Ok(Some(part.tag_name().name().into())),
        }
    }
    Ok(None)
}

/// The same text for elements that say the same, whatever the order and the spaces.
fn canonical(node: Node) -> String {
    let mut attributes: Vec<String> =
        node.attributes().map(|attribute| format!("{}={:?}", attribute.name(), attribute.value())).collect();
    attributes.sort_unstable();
    let mut inner: Vec<String> = elements(node).map(canonical).collect();
    inner.sort_unstable();
    let text: String = node.children().filter(Node::is_text).filter_map(|part| part.text()).collect();
    format!("{}{attributes:?}{:?}{inner:?}", node.tag_name().name(), text.trim())
}

#[derive(Clone, Copy)]
enum Place {
    Information,
    Settings,
    Program,
    Start(usize),
}

impl Place {
    fn find<'a, 'input>(self, task: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
        match self {
            Self::Information => child(task, "RegistrationInfo"),
            Self::Settings => child(task, "Settings"),
            Self::Program => child(child(task, "Actions")?, "Exec"),
            Self::Start(ix) => elements(child(task, "Triggers")?).nth(ix),
        }
    }

    /// The order of what is inside. Empty if it does not matter.
    fn order(self) -> &'static [&'static str] {
        match self {
            Self::Information | Self::Settings => &[],
            Self::Program => &PROGRAM_PARTS,
            Self::Start(_) => &START_PARTS,
        }
    }
}

/// A piece of the text and what to put in its place.
type Change = (Range<usize>, String);

/// Every change is made on its own and the text is read again after it, so the positions are always the right ones.
fn apply(xml: &mut String, change: impl FnOnce(&str, Node) -> Outcome<Change>) -> Outcome<()> {
    let (range, text) = {
        let document = document(xml)?;
        change(xml, document.root_element())?
    };
    xml.replace_range(range, &text);
    Ok(())
}

/// Writes only what differs.
fn set_all(xml: &mut String, place: Place, from: Fields, to: Fields) -> Outcome<()> {
    for ((name, old), (_, new)) in from.into_iter().zip(to) {
        if old != new {
            apply(xml, |xml, task| set(xml, task, place, name, new))?;
        }
    }
    Ok(())
}

fn set(xml: &str, task: Node, place: Place, name: &'static str, new: Option<Content>) -> Outcome<Change> {
    let Some(parent) = place.find(task) else {
        let part = Part::new(name, new.ok_or_else(missing)?);
        let parent = match place {
            Place::Information => "RegistrationInfo",
            Place::Settings => "Settings",
            Place::Program | Place::Start(_) => return Err(missing()),
        };
        return Ok(insert_in_order(xml, task, &TASK_PARTS, &Part::new(parent, Content::Parts(vec![part]))));
    };
    match (child(parent, name), new) {
        (Some(node), Some(content)) => Ok(replace(xml, node, content)),
        (Some(node), None) => Ok(remove(xml, node)),
        (None, Some(content)) => Ok(insert_in_order(xml, parent, place.order(), &Part::new(name, content))),
        (None, None) => Err(missing()),
    }
}

/// What the event gives to the program.
fn values(start: &Start) -> &[EventValue] {
    match &start.schedule {
        Schedule::Event(event) => &event.values,
        _ => &[],
    }
}

/// The starts with values stay where they are, whatever else changes: this app cannot write them again. Those between two of them
/// change on their own.
fn set_starts(xml: &mut String, from: &[Start], to: &[Start], me: &str) -> Outcome<()> {
    let mut parts = Vec::new();
    let (mut old, mut new) = (0, 0);
    for (ix, start) in to.iter().enumerate().filter(|(_, start)| !values(start).is_empty()) {
        let found = from[old..].iter().position(|other| values(other) == values(start));
        let found = old + found.ok_or_else(|| failure(&Flaw::EventValues.to_string()))?;
        parts.extend([(old..found, new..ix), (found..found + 1, ix..ix + 1)]);
        (old, new) = (found + 1, ix + 1);
    }
    parts.push((old..from.len(), new..to.len()));
    // From the last, so the places of the others stay the same.
    for (old, new) in parts.into_iter().rev() {
        set_some_starts(xml, old.start, &from[old], &to[new], me)?;
    }
    Ok(())
}

/// Those that begin at the place `offset`. The starts before and after those that differ are not touched. The others are taken in
/// pairs.
fn set_some_starts(xml: &mut String, offset: usize, from: &[Start], to: &[Start], me: &str) -> Outcome<()> {
    let first = from.iter().zip(to).take_while(|(old, new)| old == new).count();
    let (old, new) = (&from[first..], &to[first..]);
    let last = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[..old.len() - last], &new[..new.len() - last]);
    let both = old.len().min(new.len());
    let first = offset + first;
    for (ix, (old, new)) in old.iter().zip(new).enumerate() {
        let place = Place::Start(first + ix);
        if start_tag(&old.schedule) == start_tag(&new.schedule) && values(old) == values(new) {
            set_all(xml, place, start(old, me), start(new, me))?;
        } else {
            apply(xml, |xml, task| {
                let node = place.find(task).ok_or_else(missing)?;
                Ok((node.range(), start_part(new, me).write(line(xml, node))))
            })?;
        }
    }
    for ix in (both..old.len()).rev() {
        apply(xml, |xml, task| Ok(remove(xml, Place::Start(first + ix).find(task).ok_or_else(missing)?)))?;
    }
    for (ix, new) in new.iter().enumerate().skip(both) {
        let part = start_part(new, me);
        apply(xml, |xml, task| {
            Ok(match child(task, "Triggers") {
                Some(triggers) => insert(xml, triggers, elements(triggers).nth(first + ix), &part),
                None => {
                    let triggers = Part::new("Triggers", Content::Parts(vec![part]));
                    insert_in_order(xml, task, &TASK_PARTS, &triggers)
                }
            })
        })?;
    }
    Ok(())
}

/// The new line and the spaces before an element. Empty if it is on the same line as what comes before.
fn line<'a>(xml: &'a str, node: Node) -> &'a str {
    let before = &xml[..node.range().start];
    let space = &before[before.trim_end_matches([' ', '\t', '\r', '\n']).len()..];
    match space.rfind('\n') {
        Some(end) if space[..end].ends_with('\r') => &space[end - 1..],
        Some(end) => &space[end..],
        None => "",
    }
}

fn replace(xml: &str, node: Node, content: Content) -> Change {
    if let (Content::Text(text), Some(first)) = (&content, node.first_child())
        && let Some(end) = closing_tag(xml, node)
    {
        return (first.range().start..end, escape(text));
    }
    (node.range(), Part::new(node.tag_name().name(), content).write(line(xml, node)))
}

fn remove(xml: &str, node: Node) -> Change {
    let range = node.range();
    (range.start - line(xml, node).len()..range.end, String::new())
}

fn insert_in_order(xml: &str, parent: Node, order: &[&str], part: &Part) -> Change {
    let position = |name: &str| order.iter().position(|known| *known == name).unwrap_or(order.len());
    let next = elements(parent).find(|node| position(node.tag_name().name()) > position(part.name()));
    insert(xml, parent, next, part)
}

/// Before `next`, or at the end.
fn insert(xml: &str, parent: Node, next: Option<Node>, part: &Part) -> Change {
    if let Some(next) = next {
        let (start, line) = (next.range().start, line(xml, next));
        return (start..start, format!("{}{line}", part.write(line)));
    }
    if let Some(last) = elements(parent).last() {
        let (end, line) = (last.range().end, line(xml, last));
        return (end..end, format!("{line}{}", part.write(line)));
    }
    let outer = line(xml, parent);
    let inner = deeper(outer);
    let new = format!("{inner}{}", part.write(&inner));
    match closing_tag(xml, parent) {
        Some(end) => {
            let content = &xml[..end];
            let start = content.trim_end_matches([' ', '\t', '\r', '\n']).len();
            let space = if start == end { outer } else { &content[start..] };
            (start..end, format!("{new}{space}"))
        }
        // `<Triggers />`
        None => {
            let whole = &xml[parent.range()];
            let open = whole.strip_suffix("/>").unwrap_or(whole).trim_end();
            (parent.range(), format!("{open}>{new}{outer}</{}>", parent.tag_name().name()))
        }
    }
}

/// Where `</Name>` begins. `None` for `<Name />`.
fn closing_tag(xml: &str, node: Node) -> Option<usize> {
    let range = node.range();
    let whole = &xml[range.clone()];
    // Nothing that is inside can come after it.
    let at = whole.rfind("</").filter(|_| !whole.ends_with("/>"))?;
    Some(range.start + at)
}

fn missing() -> SourceError {
    failure("The definition does not have the parts that were expected.")
}

fn not_writable() -> SourceError {
    failure("One of the texts has characters that Windows does not accept.")
}

pub fn failure(message: &str) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
