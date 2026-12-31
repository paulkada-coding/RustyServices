//! What Windows recorded about the selected entry, in its details. The words are here and not in `text.rs`, because no other
//! part of the window uses them.

use crate::{look, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    label::Label,
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    event_about::About,
    events::{Group, LogState, Records, What},
    logs::TASK_HISTORY,
    model::{LastResult, Loadable, Service, Snapshot},
    row::EntryId,
    source::Problem,
    task_event::{EventKind, SERVICE_MANAGER, Subject, TASK_SCHEDULER},
    time::LocalTime,
};
use std::sync::Arc;

const TITLE: &str = "Recorded by Windows";
const TURNED_OFF: &str = "Not known: Windows is not keeping the history of the tasks. It can be turned on in the tab Event logs: open the history of the task and choose “Turn on”.";
/// How a summary begins that says why there is no answer.
const NOT_KNOWN: &str = "Not known";
const EMPTY: &str = "Not known: the log is empty.";
const ACCORDING_TO: &str =
    "Why the program crashed is according to the Application log, where every program can write.";
const LATE_HISTORY: &str = "The history starts after the last run.";
const OTHER_COPIES: &str =
    "Windows makes this service again at each sign-in: some of these can be about another user.";
const SHOW_TIMES: &str = "Show when";
const HIDE_TIMES: &str = "Hide when";
/// Opens the form of a new task.
const DO_SOMETHING: &str = "Do something when it happens again";
const DO_SOMETHING_HINT: &str = "Make a task that starts when Windows records it again";
const HISTORY_OFF: &str = "Windows is not keeping the history of the tasks, so nothing would start";
const OTHER_NAME_LATER: &str = "At the next sign-in this service will have another name";
const NAME_NOT_POSSIBLE: &str = "Windows cannot look for events with this name";
const SHOW_LOGS: &str = "Show in Event logs";
const SHOW_SERVICE_HINT: &str = "every event of the service manager about this service";
const SHOW_ALL: &str = "Show all that was recorded";
const SHOW_LESS: &str = "Show only the summary";
const NO_EVENTS_HINT: &str = "Windows recorded nothing about it";
const SHOW_TASK_HINT: &str = "the history of this task, every step of every run";

/// The others are only counted.
const MOST_GROUPS: usize = 5;
const MOST_TIMES: usize = 20;

/// The kind of problem whose times are shown, and of which entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    entry: EntryId,
    what: What,
    why: Option<Problem>,
    crash: Option<Problem>,
}

impl Open {
    fn new(entry: &EntryId, group: &Group) -> Self {
        let Group { what, why, crash, .. } = group.clone();
        Self { entry: entry.clone(), what, why, crash }
    }
}

/// The events that "Show in Event logs" shows. `None`: Windows records nothing about such an entry.
pub fn about(snapshot: &Snapshot, entry: &EntryId) -> Option<About> {
    match entry {
        EntryId::Service(name) => {
            let folded = |service: &Service| service.windows_name().to_lowercase();
            let service = snapshot.services.iter().find(|service| service.status.name == *name);
            // With the name of another service there would be its events too.
            let is_only = |service: &&Arc<Service>| {
                snapshot.services.iter().filter(|other| folded(other) == folded(service)).count() == 1
            };
            let display_name = service.filter(is_only).map(|service| service.windows_name().clone());
            Some(About::Service { name: name.0.clone(), display_name })
        }
        EntryId::Task(path) => Some(About::Task(path.0.clone())),
        EntryId::Startup(_) | EntryId::Log(_) => None,
    }
}

/// Whether there is something to show in the event logs. `None`: it is being read.
pub fn has_events(snapshot: &Snapshot, entry: &EntryId) -> Option<bool> {
    let recorded = snapshot.recorded.as_ref().filter(|recorded| recorded.entry == *entry)?;
    match &recorded.records {
        Loadable::Pending => None,
        records => Some(records.ready().is_none_or(|records| !records.no_events)),
    }
}

/// Whether there is more than what the summary says. `None`: it is being read.
pub fn has_more(snapshot: &Snapshot, entry: &EntryId) -> Option<bool> {
    let section = Section::new(snapshot, entry).filter(|section| !section.summary.is_empty())?;
    // A reason can be longer than the line.
    let is_reason = section.summary.starts_with(NOT_KNOWN);
    Some(is_reason || !section.problems.is_empty() || !section.notes.is_empty())
}

/// Everything that is written, before it is drawn.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Section {
    /// How many problems and since when, or why it is not known. Empty while it is being read.
    summary: String,
    problems: Vec<Kind>,
    /// What limits the answer.
    notes: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Kind {
    what: String,
    /// The error, and the reason of the crash.
    why: Vec<String>,
    /// How many times, and the last one.
    count: String,
    /// `None`: there is nothing more to show.
    times: Option<Vec<String>>,
    /// The event to wait for, or why it is not possible.
    again: Result<EventKind, &'static str>,
    open: Open,
}

impl Section {
    /// `None`: Windows records nothing about such an entry.
    pub fn new(snapshot: &Snapshot, entry: &EntryId) -> Option<Self> {
        let records = match entry {
            EntryId::Startup(_) | EntryId::Log(_) => return None,
            // Of the entry that was selected before: the answer about this one has not arrived.
            _ => match snapshot.recorded.as_ref().filter(|recorded| recorded.entry == *entry) {
                Some(recorded) => &recorded.records,
                None => &Loadable::Pending,
            },
        };
        let subject = subject(snapshot, entry);
        let last_run = match entry {
            EntryId::Task(path) => snapshot.tasks.iter().find(|task| task.path == *path),
            _ => None,
        };
        let last_run = last_run.and_then(|task| task.status.ready()?.last_run);
        Some(match records {
            // Lines that pulse are drawn in its place.
            Loadable::Pending => Self::default(),
            Loadable::Ready(records) => Self::ready(records, entry, &subject, last_run),
            unreadable => {
                let why = text::loadable(unreadable, |_| String::new());
                Self { summary: format!("Not known: {why}"), ..Default::default() }
            }
        })
    }

    fn ready(
        records: &Records,
        entry: &EntryId,
        subject: &Result<Subject, &'static str>,
        last_run: Option<LocalTime>,
    ) -> Self {
        let mut notes = Vec::new();
        let is_off = matches!(records.log, LogState::Off { .. });
        let summary = match (records.count(), records.since) {
            (0, None) => {
                return Self {
                    summary: if is_off { TURNED_OFF } else { EMPTY }.into(),
                    ..Default::default()
                };
            }
            (0, Some(since)) => format!("No problem recorded since {}", date(since)),
            (1, since) => format!("1 problem{}", since.map(since_when).unwrap_or_default()),
            (count, since) => format!("{count} problems{}", since.map(since_when).unwrap_or_default()),
        };
        if let LogState::Off { last } = records.log {
            let after = last.map_or_else(|| "now".into(), |last| format!("after {}", date(last)));
            notes.push(format!("The log is turned off: what happens {after} is not known."));
        }
        if records.too_many {
            notes.push("There are too many events: the older ones were not read.".into());
        }
        if let Some(problem) = &records.incomplete {
            notes.push(format!("The rest could not be read: {problem}"));
        }
        match records.unreadable {
            0 => {}
            1 => notes.push("1 event makes no sense, and was left out.".into()),
            count => notes.push(format!("{count} events make no sense, and were left out.")),
        }
        if let (Some(since), Some(last_run)) = (records.since, last_run)
            && since > last_run
        {
            notes.push(LATE_HISTORY.into());
        }
        if let Some(problem) = &records.crashes_unknown {
            notes.push(format!("Why the program crashed could not be read: {problem}"));
        }
        if records.other_copies {
            notes.push(OTHER_COPIES.into());
        }
        let shown = &records.groups[..records.groups.len().min(MOST_GROUPS)];
        if shown.iter().any(|group| group.crash.is_some()) {
            notes.push(ACCORDING_TO.into());
        }
        match records.groups.len() - shown.len() {
            0 => {}
            1 => notes.insert(0, "And 1 other kind of problem.".into()),
            others => notes.insert(0, format!("And {others} other kinds of problem.")),
        }
        let again = |group| if is_off { Err(HISTORY_OFF) } else { again(subject.clone()?, group) };
        let problems = shown.iter().map(|group| Kind::new(group, entry, again(group))).collect();
        Self { summary, problems, notes }
    }
}

impl Kind {
    fn new(group: &Group, entry: &EntryId, again: Result<EventKind, &'static str>) -> Self {
        let why = group.why.iter().map(ToString::to_string);
        let crash = group.crash.iter().map(|crash| format!("The program crashed. {crash}"));
        let times = &group.times;
        let count = match &times[..] {
            [only] => format!("Once, {only}"),
            [last, ..] => format!("{} times, the last {last}", times.len()),
            [] => String::new(),
        };
        let mut all: Vec<String> = times.iter().take(MOST_TIMES).map(ToString::to_string).collect();
        if times.len() > MOST_TIMES {
            all.push(format!("and {} before", times.len() - MOST_TIMES));
        }
        Self {
            what: group.what.words(),
            why: why.chain(crash).collect(),
            count,
            times: (times.len() > 1).then_some(all),
            again,
            open: Open::new(entry, group),
        }
    }
}

/// Whose events to wait for: Windows uses the same numbers for every service, and for every task.
fn subject(snapshot: &Snapshot, entry: &EntryId) -> Result<Subject, &'static str> {
    match entry {
        EntryId::Service(name) => {
            let service = snapshot.services.iter().find(|service| service.status.name == *name);
            if service.is_some_and(|service| service.status.is_user_copy) {
                return Err(OTHER_NAME_LATER);
            }
            // Most of these events have only the name that is shown. If another service has the same, its events count too: there
            // is no way to tell them apart.
            let display_name = service.map_or(&name.0, |service| service.windows_name());
            Ok(Subject::Service { name: name.to_string(), display_name: display_name.to_string() })
        }
        EntryId::Task(path) => Ok(Subject::Task(path.to_string())),
        EntryId::Startup(_) | EntryId::Log(_) => Err(NO_EVENTS_HINT),
    }
}

/// The event to wait for, to know that it happened again.
fn again(subject: Subject, group: &Group) -> Result<EventKind, &'static str> {
    let id = u16::try_from(group.event).ok();
    let kind = match subject {
        Subject::Service { .. } => {
            EventKind { about: Some(subject), ..EventKind::new("System", SERVICE_MANAGER, id) }
        }
        Subject::Task(path) | Subject::TaskWithError(path) => {
            // Windows writes this one also when a task ends well.
            let about = if group.event == 201 { Subject::TaskWithError(path) } else { Subject::Task(path) };
            EventKind { about: Some(about), ..EventKind::new(TASK_HISTORY, TASK_SCHEDULER, id) }
        }
    };
    // Without a number it would be any event.
    if id.is_some() && kind.text().is_ok() { Ok(kind) } else { Err(NAME_NOT_POSSIBLE) }
}

fn since_when(since: LocalTime) -> String {
    format!(" since {}", date(since))
}

fn date(time: LocalTime) -> String {
    let LocalTime { year, month, day, .. } = time;
    format!("{year:04}-{month:02}-{day:02}")
}

type Fields = Vec<(&'static str, String)>;

/// What of the details goes above this section, and what below. Only the last result of a failed task goes above, while the history
/// is turned off: it is all that is known about why.
pub fn around(fields: Fields, snapshot: &Snapshot, entry: &EntryId) -> (Fields, Fields) {
    let recorded = snapshot.recorded.as_ref().filter(|recorded| recorded.entry == *entry);
    let is_off = recorded
        .and_then(|recorded| recorded.records.ready())
        .is_some_and(|records| matches!(records.log, LogState::Off { .. }));
    let has_failed = snapshot.tasks.iter().any(|task| {
        let last = task.status.ready().map(|status| &status.last_result);
        matches!(entry, EntryId::Task(path) if *path == task.path)
            && matches!(last, Some(LastResult::Failed(_)))
    });
    let is_above = |name: &str| is_off && has_failed && name == text::FIELD_LAST_RESULT;
    fields.into_iter().partition(|(name, _)| is_above(name))
}

/// What the user can do with the section, and how it is.
pub struct Shown<'a> {
    /// The kind of problem whose times are in sight.
    pub open: Option<&'a Open>,
    pub is_task: bool,
    pub has_events: bool,
    pub has_more: bool,
    /// Only the summary, in a line, or everything.
    pub is_open: bool,
}

/// It is as high for every entry, so that nothing moves from one to the other: a line, or all the room that it is given.
/// `toggle` shows or hides the times of a kind of problem; `show_logs` opens the tab with these events, if there are any; `wait_for`
/// opens the form of a task that starts when a problem happens again. The title and its button stay in sight while the rest scrolls.
pub fn render(
    section: Section,
    toggle: impl Fn(Open, &mut Window, &mut App) + Clone + 'static,
    show_logs: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    turn: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    wait_for: impl Fn(EventKind, &mut Window, &mut App) + Clone + 'static,
    shown: Shown,
    cx: &App,
) -> AnyElement {
    let Shown { open, is_task, has_events, has_more, is_open: is_all } = shown;
    let muted = cx.theme().muted_foreground;
    // Labels made in a loop need an id each, or a screen reader finds only the first one.
    let label = |name: &str, ix: usize, value: String| {
        Label::new(value).id(SharedString::from(format!("record-{name}-{ix}"))).selectable(true).text_sm()
    };
    let problems = section.problems.into_iter().enumerate().map(|(ix, kind)| {
        let is_open = open == Some(&kind.open);
        let why = kind.why.join("\n");
        let what = kind.what.clone();
        let button = kind.times.is_some().then(|| {
            let toggle = toggle.clone();
            let label = if is_open { HIDE_TIMES } else { SHOW_TIMES };
            Button::new(("record-times", ix))
                .debug_selector(move || format!("record-times-{ix}"))
                .ghost()
                .xsmall()
                .label(label)
                .accessibility_label(format!("{label}: {what}"))
                .on_click(move |_, window, cx| toggle(kind.open.clone(), window, cx))
        });
        let times = kind.times.filter(|_| is_open).map(|times| times.join("\n"));
        let reason = kind.again.as_ref().err().map_or(DO_SOMETHING_HINT, |reason| *reason);
        let event = kind.again.ok();
        let wait_for = wait_for.clone();
        let do_something = Button::new(("record-again", ix))
            .debug_selector(move || format!("record-again-{ix}"))
            .ghost()
            .xsmall()
            .label(DO_SOMETHING)
            .disabled(event.is_none())
            .tooltip(reason)
            .accessibility_label(format!("{DO_SOMETHING}: {}", kind.what))
            .on_click(move |_, window, cx| {
                if let Some(event) = event.clone() {
                    wait_for(event, window, cx);
                }
            });
        let buttons = h_flex().flex_wrap().gap_1().children(button).child(do_something);
        v_flex()
            .items_start()
            .gap_0p5()
            .child(label("what", ix, kind.what))
            .children((!why.is_empty()).then(|| label("why", ix, why)))
            .child(label("count", ix, kind.count).text_color(muted))
            .children(times.map(|times| label("times", ix, times).text_color(muted)))
            .child(buttons)
    });
    let notes = section.notes.into_iter().enumerate().map(|(ix, note)| {
        Label::new(note).id(("record-note", ix)).selectable(true).text_xs().text_color(muted)
    });
    let hint = match (has_events, is_task) {
        (false, _) => NO_EVENTS_HINT,
        (true, true) => SHOW_TASK_HINT,
        (true, false) => SHOW_SERVICE_HINT,
    };
    let show = Button::new("show-in-event-logs")
        .debug_selector(|| "show-in-event-logs".into())
        .ghost()
        .icon(Icon::new(IconName::Search))
        .disabled(!has_events)
        .accessibility_label(SHOW_LOGS)
        .tooltip(format!("{SHOW_LOGS}: {hint}"))
        .on_click(show_logs);
    let title = Label::new(TITLE).id("record-title").text_xs().text_color(muted);
    let (icon, name) =
        if is_all { (IconName::ChevronDown, SHOW_LESS) } else { (IconName::ChevronUp, SHOW_ALL) };
    let turn = Button::new("records-turn")
        .debug_selector(|| "records-turn".into())
        .ghost()
        .icon(Icon::new(icon))
        .disabled(!has_more && !is_all)
        .accessibility_label(name)
        .tooltip(name)
        .on_click(turn);
    let head = h_flex().w_full().flex_none().child(title).child(div().flex_1()).child(turn).child(show);
    let summary = match section.summary.is_empty() {
        // Being read.
        true => look::text_skeleton(is_all.then_some(2)).into_any_element(),
        false if is_all => label("summary", 0, section.summary).into_any_element(),
        false => label("summary", 0, section.summary).w_full().truncate().into_any_element(),
    };
    if !is_all {
        // Of its own height, whatever is in it.
        return v_flex()
            .w_full()
            .child(head)
            .child(h_flex().w_full().h_6().child(summary))
            .into_any_element();
    }
    v_flex()
        .size_full()
        .min_h_0()
        .child(head)
        .child(
            v_flex()
                .id("records-scroll")
                .w_full()
                .flex_1()
                .min_h_0()
                .items_start()
                .gap_2()
                .overflow_y_scroll()
                .child(summary)
                .children(problems)
                .children(notes),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{
        ACCORDING_TO, EMPTY, HISTORY_OFF, LATE_HISTORY, NAME_NOT_POSSIBLE, OTHER_NAME_LATER, Section,
        TURNED_OFF, around,
    };
    use crate::text;
    use rsvc_core::{
        demo::Demo,
        events::{Group, LogState, Records, What},
        model::{LastResult, Loadable, Recorded, ServiceName, Snapshot, TaskPath},
        row::EntryId,
        source::Problem,
        startup::{StartupId, StartupPlace},
        task_draft::{Schedule, Start},
        task_event::{EventKind, EventQuestion, EventStart, Subject},
        time::LocalTime,
    };
    use std::sync::Arc;

    fn time(day: u32) -> LocalTime {
        LocalTime { year: 2026, month: 12, day, hour: 9, minute: 5 }
    }

    /// As the form shows it.
    fn words_of(question: EventQuestion) -> String {
        rsvc_core::words::start(&Start {
            schedule: Schedule::Event(EventStart::new(question)),
            enabled: true,
            from: None,
            until: None,
            repeat: None,
            delay: None,
            random_delay: None,
            time_limit: None,
        })
    }

    fn entry() -> EntryId {
        EntryId::Service(ServiceName("A".into()))
    }

    fn group(what: What, days: &[u32]) -> Group {
        let times = days.iter().map(|day| time(*day)).collect();
        Group { what, why: None, crash: None, times, event: 7034 }
    }

    fn section(records: Records) -> Section {
        let subject = super::subject(&Snapshot::default(), &entry());
        Section::ready(&records, &entry(), &subject, None)
    }

    fn of(records: Loadable<Arc<Records>>) -> String {
        let recorded = Some(Recorded { entry: entry(), records });
        Section::new(&Snapshot { recorded, ..Default::default() }, &entry()).unwrap().summary
    }

    #[test]
    fn what_is_not_known_is_never_no_problem() {
        assert_eq!(of(Loadable::Pending), "");
        assert_eq!(of(Loadable::Denied), "Not known: Access denied");
        let broken = Problem { code: 1722, message: "No answer.".into() };
        assert!(of(Loadable::Failed(broken.clone())).starts_with("Not known: "));
        let off = |last| Records { log: LogState::Off { last }, ..Default::default() };
        assert_eq!(section(off(None)).summary, TURNED_OFF);
        assert_eq!(section(Records::default()).summary, EMPTY);
        let since = Some(time(1));
        assert_eq!(
            of(Loadable::Ready(Arc::new(Records { since, ..Default::default() }))),
            "No problem recorded since 2026-12-01"
        );
        let old = section(Records { since, ..off(Some(time(9))) });
        assert_eq!(old.notes, ["The log is turned off: what happens after 2026-12-09 is not known."]);
        let partial =
            Records { since, incomplete: Some(broken), unreadable: 2, too_many: true, ..Default::default() };
        let notes = section(partial).notes;
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(notes[1].contains("No answer. (error 1722)") && notes[2].starts_with("2 events"));
    }

    #[test]
    fn the_answer_about_another_entry_is_not_shown() {
        let other = EntryId::Service(ServiceName("B".into()));
        let records = Loadable::Ready(Arc::new(Records::default()));
        let snapshot = Snapshot { recorded: Some(Recorded { entry: other, records }), ..Default::default() };
        assert_eq!(Section::new(&snapshot, &entry()).unwrap().summary, "");
        let startup = EntryId::Startup(StartupId { place: StartupPlace::UserRun, name: "a".into() });
        assert_eq!(Section::new(&snapshot, &startup), None);
    }

    #[test]
    fn problems_with_how_many_times_and_why() {
        let mut crashed = group(What::StoppedByItself, &[9, 7]);
        crashed.crash = Some(Problem { code: 0xC000_0005, message: "Bad memory.".into() });
        let mut refused = group(What::NotStarted, &[8]);
        refused.why = Some(Problem { code: 2, message: "Not there.".into() });
        let records = Records { groups: vec![crashed, refused], since: Some(time(1)), ..Default::default() };
        let section = section(records);
        assert_eq!(section.summary, "3 problems since 2026-12-01");
        let [crashed, refused] = &section.problems[..] else { panic!() };
        assert_eq!(crashed.why, ["The program crashed. Bad memory. (0xC0000005)"]);
        assert_eq!(crashed.count, "2 times, the last 2026-12-09 09:05");
        assert_eq!(crashed.times.as_deref().unwrap(), ["2026-12-09 09:05", "2026-12-07 09:05"]);
        assert_eq!((&*refused.why[0], &*refused.count), ("Not there. (error 2)", "Once, 2026-12-08 09:05"));
        assert_eq!(refused.times, None);
        assert_eq!(section.notes, [ACCORDING_TO]);
    }

    #[test]
    fn what_to_wait_for() {
        let mut snapshot = Demo::new(1, 1, 1).snapshot();
        let mut wait_for = |entry: &EntryId, event, log| {
            let groups = vec![Group { event, ..group(What::NotStarted, &[3]) }];
            let records = Records { groups, since: Some(time(1)), log, ..Default::default() };
            snapshot.recorded =
                Some(Recorded { entry: entry.clone(), records: Loadable::Ready(Arc::new(records)) });
            Section::new(&snapshot, entry).unwrap().problems.remove(0).again
        };
        let task = |path: &str| EntryId::Task(TaskPath(path.into()));
        let words = |kind: EventKind| words_of(EventQuestion::Kind(kind));
        assert_eq!(
            wait_for(&entry(), 7034, LogState::On).map(words).unwrap(),
            "On an event of the log “System”, source “Service Control Manager”, number 7034, only about the service “A”"
        );
        let history = "On an event of the log “Microsoft-Windows-TaskScheduler/Operational”, source “Microsoft-Windows-TaskScheduler”";
        assert_eq!(
            wait_for(&task(r"\A"), 101, LogState::On).map(words).unwrap(),
            format!(r"{history}, number 101, only about the task “\A”")
        );
        assert_eq!(
            wait_for(&task(r"\A"), 201, LogState::On).map(words).unwrap(),
            format!(r"{history}, number 201, only when the task “\A” ends with an error")
        );
        // It would never start, and nothing would say it.
        assert_eq!(wait_for(&task(r"\A"), 101, LogState::Off { last: None }), Err(HISTORY_OFF));
        assert_eq!(wait_for(&task(r"\Bob's & Ann's"), 101, LogState::On), Err(NAME_NOT_POSSIBLE));
        assert_eq!(wait_for(&entry(), 70_000, LogState::On), Err(NAME_NOT_POSSIBLE));

        let mut snapshot = Demo::new(1, 0, 0).snapshot();
        let service = Arc::make_mut(&mut snapshot.services[0]);
        let entry = EntryId::Service(service.status.name.clone());
        let expected = Subject::Service {
            name: service.status.name.to_string(),
            display_name: service.windows_name().to_string(),
        };
        service.status.is_user_copy = false;
        assert_eq!(super::subject(&snapshot, &entry), Ok(expected));
        Arc::make_mut(&mut snapshot.services[0]).status.is_user_copy = true;
        assert_eq!(super::subject(&snapshot, &entry), Err(OTHER_NAME_LATER));
    }

    #[test]
    fn long_lists_are_cut_and_say_so() {
        let mut groups: Vec<Group> =
            (0..7).map(|ix| group(What::NeedsMissing(format!("{ix}").into()), &[3])).collect();
        groups[0].times = vec![time(5); 25];
        let section = section(Records { groups, since: Some(time(1)), ..Default::default() });
        assert_eq!(section.summary, "31 problems since 2026-12-01");
        assert_eq!((section.problems.len(), &*section.notes[0]), (5, "And 2 other kinds of problem."));
        let times = section.problems[0].times.as_ref().unwrap();
        assert_eq!((times.len(), &**times.last().unwrap()), (21, "and 5 before"));
    }

    #[test]
    fn a_history_that_starts_after_the_last_run() {
        let mut snapshot = Demo::new(0, 1, 1).snapshot();
        let task = Arc::make_mut(&mut snapshot.tasks[0]);
        let Loadable::Ready(status) = &mut task.status else { panic!() };
        status.last_run = Some(time(5));
        let entry = EntryId::Task(snapshot.tasks[0].path.clone());
        let mut notes = |since| {
            let records = Loadable::Ready(Arc::new(Records { since: Some(since), ..Default::default() }));
            snapshot.recorded = Some(Recorded { entry: entry.clone(), records });
            Section::new(&snapshot, &entry).unwrap().notes
        };
        assert_eq!(notes(time(6)), [LATE_HISTORY]);
        assert_eq!(notes(time(5)), [] as [&str; 0]);
    }

    #[test]
    fn the_last_result_goes_first_only_if_nothing_else_says_why() {
        let failed = LastResult::Failed(Problem { code: 2, message: "Not there.".into() });
        let (on, off) = (LogState::On, LogState::Off { last: None });
        for (result, log, expected) in
            [(failed.clone(), off.clone(), true), (failed, on, false), (LastResult::Success, off, false)]
        {
            let mut snapshot = Demo::new(0, 1, 1).snapshot();
            let Loadable::Ready(status) = &mut Arc::make_mut(&mut snapshot.tasks[0]).status else { panic!() };
            status.last_result = result;
            let entry = EntryId::Task(snapshot.tasks[0].path.clone());
            let names = |snapshot: &Snapshot| {
                let fields = [text::FIELD_PATH, text::FIELD_LAST_RESULT, text::FIELD_AUTHOR];
                let fields = fields.map(|name| (name, String::new())).to_vec();
                let (above, below) = around(fields, snapshot, &entry);
                assert_eq!(above.len() + below.len(), 3);
                above.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
            };
            assert_eq!(names(&snapshot), [] as [&str; 0], "nothing has arrived yet");
            let records = Loadable::Ready(Arc::new(Records { log, ..Default::default() }));
            snapshot.recorded = Some(Recorded { entry: entry.clone(), records });
            assert_eq!(names(&snapshot), [text::FIELD_LAST_RESULT].repeat(usize::from(expected)));
        }
    }
}
