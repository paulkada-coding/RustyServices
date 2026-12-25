//! Reads the XML that describes a task.

use crate::draft::{self, Accounts};
use roxmltree::{Document, Node};
use rsvc_core::{
    model::{Action, Calendar, TaskDefinition, Trigger, TriggerKind},
    source::{Problem, SourceError},
    time::{LocalTime, parse_duration},
};

/// As Windows calls them. The position is the number used in the rest of the app, except that January is 1.
pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `resolve` replaces the texts that are only a reference to a library, such as `$(@%SystemRoot%\\a.dll,-1)`.
/// `offset` tells how many minutes the PC is ahead of UTC at a given UTC time.
pub fn parse(
    xml: &str,
    resolve: impl Fn(&str) -> String,
    offset: &dyn Fn(LocalTime) -> Option<i32>,
    accounts: &Accounts,
) -> Result<TaskDefinition, SourceError> {
    let document = document(xml)?;
    let task = document.root_element();
    let information = child(task, "RegistrationInfo");
    let text = |name| information.and_then(|node| child_text(node, name)).map_or_else(String::new, &resolve);
    let settings = child(task, "Settings");
    let mut triggers: Vec<Trigger> = child(task, "Triggers")
        .into_iter()
        .flat_map(|node| node.children().filter(Node::is_element))
        .map(|node| trigger(node, offset))
        .collect();
    // Windows runs these tasks during its maintenance, usually at night: a start that is not among the triggers.
    if settings.and_then(|node| child(node, "MaintenanceSettings")).is_some() {
        triggers.push(Trigger::new(TriggerKind::Maintenance));
    }
    let actions = child(task, "Actions");
    let (account, elevated) = principal(task, actions.and_then(|node| node.attribute("Context")));
    Ok(TaskDefinition {
        description: text("Description"),
        author: text("Author"),
        hidden: settings.and_then(|node| child_text(node, "Hidden")) == Some("true"),
        account,
        elevated,
        triggers,
        actions: actions
            .into_iter()
            .flat_map(|node| node.children().filter(Node::is_element))
            .map(action)
            .collect(),
        draft: draft::draft(task, accounts),
        kept: draft::kept(task),
        is_ordinary: draft::is_ordinary(task, accounts),
        xml: xml.into(),
    })
}

pub fn document(xml: &str) -> Result<Document<'_>, SourceError> {
    Document::parse(xml).map_err(|error| {
        SourceError::Failed(Problem {
            code: 13, // "the data is invalid"
            message: format!("The definition cannot be understood: {error}").into(),
        })
    })
}

/// The account a task runs with. A task can list more than one, and its actions say which one they use.
fn principal(task: Node, context: Option<&str>) -> (String, bool) {
    let principals =
        || child(task, "Principals").into_iter().flat_map(|node| node.children().filter(Node::is_element));
    let Some(principal) =
        principals().find(|node| node.attribute("id") == context).or_else(|| principals().next())
    else {
        return (String::new(), false);
    };
    let account = child_text(principal, "UserId").or_else(|| child_text(principal, "GroupId"));
    let elevated = child_text(principal, "RunLevel") == Some("HighestAvailable");
    (account.unwrap_or_default().into(), elevated)
}

fn action(node: Node) -> Action {
    let text = |name| child_text(node, name).unwrap_or_default().to_owned();
    match node.tag_name().name() {
        "Exec" => Action::Program { command: text("Command"), arguments: text("Arguments") },
        "ComHandler" => Action::Component { class: text("ClassId") },
        "SendEmail" => Action::Retired("Send an e-mail".into()),
        "ShowMessage" => Action::Retired("Show a message".into()),
        other => Action::Retired(other.into()),
    }
}

fn trigger(node: Node, offset: &dyn Fn(LocalTime) -> Option<i32>) -> Trigger {
    let kind = kind(node);
    let time = |name| {
        let (time, zone) = LocalTime::parse(child_text(node, name)?)?;
        match zone {
            None => Some(time),
            Some(zone) => {
                let utc = time.plus_minutes(-zone);
                Some(utc.plus_minutes(offset(utc)?))
            }
        }
    };
    let duration = |parent: Option<Node>, name| parse_duration(child_text(parent?, name)?);
    Trigger {
        kind,
        enabled: child_text(node, "Enabled") != Some("false"),
        calendar: calendar(node),
        start: time("StartBoundary"),
        end: time("EndBoundary"),
        repeat: duration(child(node, "Repetition"), "Interval"),
        delay: duration(Some(node), "Delay"),
        user: child_text(node, "UserId").filter(|user| !user.is_empty()).map(Into::into),
        detail: match kind {
            TriggerKind::Event => child_text(node, "Subscription").and_then(event_log),
            TriggerKind::Session => child_text(node, "StateChange").map(|change| session(change).into()),
            _ => None,
        },
    }
}

fn calendar(trigger: Node) -> Calendar {
    let schedules = ["ScheduleByDay", "ScheduleByWeek", "ScheduleByMonthDayOfWeek", "ScheduleByMonth"];
    let Some(schedule) = schedules.iter().find_map(|name| child(trigger, name)) else {
        return Calendar::default();
    };
    let list =
        |name| child(schedule, name).into_iter().flat_map(|node| node.children()).filter(Node::is_element);
    let texts = |name| list(name).filter_map(|node| node.text()).map(|text| text.trim().to_owned()).collect();
    // The elements are called like the days and the months: `<Monday/>`.
    let position = |names: &[&str], node: Node| names.iter().position(|name| *name == node.tag_name().name());
    Calendar {
        every: ["DaysInterval", "WeeksInterval"]
            .iter()
            .find_map(|name| child_text(schedule, name)?.parse().ok())
            .unwrap_or(1),
        weekdays: list("DaysOfWeek").filter_map(|node| Some(position(&DAYS, node)? as u8)).collect(),
        weeks: texts("Weeks"),
        days: texts("DaysOfMonth"),
        months: list("Months").filter_map(|node| Some(position(&MONTHS, node)? as u8 + 1)).collect(),
    }
}

/// The log an event trigger watches. The rest of the subscription is a query that says little to a person.
fn event_log(subscription: &str) -> Option<String> {
    let document = Document::parse(subscription).ok()?;
    let mut logs: Vec<&str> = document.descendants().filter_map(|node| node.attribute("Path")).collect();
    logs.sort_unstable();
    logs.dedup();
    (!logs.is_empty()).then(|| logs.join(", "))
}

fn session(change: &str) -> &str {
    match change {
        "ConsoleConnect" => "connection from this PC",
        "ConsoleDisconnect" => "disconnection from this PC",
        "RemoteConnect" => "connection from another PC",
        "RemoteDisconnect" => "disconnection from another PC",
        "SessionLock" => "lock",
        "SessionUnlock" => "unlock",
        other => other,
    }
}

fn kind(trigger: Node) -> TriggerKind {
    match trigger.tag_name().name() {
        "TimeTrigger" => TriggerKind::Once,
        "CalendarTrigger" => {
            let has = |name| child(trigger, name).is_some();
            if has("ScheduleByDay") {
                TriggerKind::Daily
            } else if has("ScheduleByWeek") {
                TriggerKind::Weekly
            } else {
                TriggerKind::Monthly
            }
        }
        "LogonTrigger" => TriggerKind::SignIn,
        "BootTrigger" => TriggerKind::Startup,
        "IdleTrigger" => TriggerKind::Idle,
        "EventTrigger" => TriggerKind::Event,
        "SessionStateChangeTrigger" => TriggerKind::Session,
        "RegistrationTrigger" => TriggerKind::Registration,
        _ => TriggerKind::Other,
    }
}

pub fn elements<'a, 'b>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children().filter(Node::is_element)
}

pub fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|child| child.is_element() && child.tag_name().name() == name)
}

fn child_text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name)?.text().map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>Contoso</Author><Description>$(@a.dll,-1)</Description></RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>PC\Ann</UserId><Delay>PT30S</Delay></LogonTrigger>
    <CalendarTrigger><StartBoundary>2026-01-01T02:00:00</StartBoundary>
      <Repetition><Interval>PT1H</Interval></Repetition>
      <ScheduleByWeek><WeeksInterval>2</WeeksInterval>
      <DaysOfWeek><Monday/><Friday/></DaysOfWeek></ScheduleByWeek></CalendarTrigger>
    <TimeTrigger><StartBoundary>2026-07-01T23:30:00Z</StartBoundary><Enabled>false</Enabled></TimeTrigger>
    <WnfStateChangeTrigger/>
  </Triggers>
  <Settings><Hidden>true</Hidden><MaintenanceSettings><Period>P1D</Period></MaintenanceSettings></Settings>
  <Principals>
    <Principal id="Other"><UserId>S-1-5-18</UserId></Principal>
    <Principal id="Author"><GroupId>S-1-5-32-545</GroupId><RunLevel>HighestAvailable</RunLevel></Principal>
  </Principals>
  <Actions Context="Author">
    <Exec><Command>%windir%\a.exe</Command><Arguments>/x "y"</Arguments></Exec>
    <ComHandler><ClassId>{0}</ClassId></ComHandler>
  </Actions>
</Task>"#;

    /// Two hours ahead of UTC.
    fn read(xml: &str) -> Result<TaskDefinition, SourceError> {
        let accounts = Accounts { me: "S-1-5-21-1", find: &|_| None };
        parse(xml, |text| text.replace("$(@a.dll,-1)", "Resolved"), &|_| Some(120), &accounts)
    }

    #[test]
    fn a_complete_definition() {
        let task = read(XML).unwrap();
        assert_eq!((task.author.as_str(), task.description.as_str()), ("Contoso", "Resolved"));
        assert!(task.hidden);
        let triggers: Vec<_> = task.triggers.iter().map(|trigger| (trigger.kind, trigger.enabled)).collect();
        assert_eq!(
            triggers,
            [
                (TriggerKind::SignIn, true),
                (TriggerKind::Weekly, true),
                (TriggerKind::Once, false),
                (TriggerKind::Other, true),
                (TriggerKind::Maintenance, true),
            ]
        );
    }

    #[test]
    fn details_of_the_triggers() {
        let triggers = read(XML).unwrap().triggers;
        let words: Vec<String> = triggers.iter().map(rsvc_core::words::trigger).collect();
        assert_eq!(
            words,
            [
                r"At sign-in, only PC\Ann, after 30 s",
                "Every 2 weeks on Mon, Fri at 02:00, then every 1 h",
                "Once, 2026-07-02 at 01:30 (switched off)",
                "On a Windows signal",
                "During maintenance",
            ]
        );
    }

    #[test]
    fn months_events_and_sessions() {
        let xml = r#"<Task><Triggers>
            <CalendarTrigger><ScheduleByMonth><DaysOfMonth><Day>1</Day><Day>Last</Day></DaysOfMonth>
              <Months><January/><July/></Months></ScheduleByMonth></CalendarTrigger>
            <CalendarTrigger><ScheduleByMonthDayOfWeek><Weeks><Week>2</Week></Weeks>
              <DaysOfWeek><Tuesday/></DaysOfWeek></ScheduleByMonthDayOfWeek></CalendarTrigger>
            <EventTrigger><Subscription>&lt;QueryList&gt;&lt;Query Id="0" Path="System"&gt;&lt;Select
              Path="System"&gt;*&lt;/Select&gt;&lt;/Query&gt;&lt;/QueryList&gt;</Subscription></EventTrigger>
            <SessionStateChangeTrigger><StateChange>SessionUnlock</StateChange></SessionStateChangeTrigger>
            </Triggers></Task>"#;
        let words: Vec<String> = read(xml).unwrap().triggers.iter().map(rsvc_core::words::trigger).collect();
        assert_eq!(
            words,
            [
                "Monthly on day 1, the last in Jan, Jul",
                "Monthly on the second Tue",
                "On an event: System",
                "On lock or unlock: unlock",
            ]
        );
    }

    #[test]
    fn actions_and_account() {
        let task = read(XML).unwrap();
        assert_eq!((task.account.as_str(), task.elevated), ("S-1-5-32-545", true));
        let program = Action::Program { command: r"%windir%\a.exe".into(), arguments: r#"/x "y""#.into() };
        assert_eq!(task.actions, [program, Action::Component { class: "{0}".into() }]);
    }

    #[test]
    fn an_almost_empty_definition() {
        let task = read("<Task><Actions/></Task>").unwrap();
        assert!(!task.hidden && task.triggers.is_empty() && task.description.is_empty());
    }

    #[test]
    fn the_whole_text_is_there() {
        let task = read(XML).unwrap();
        assert_eq!(&*task.xml, XML);
        assert!(task.draft.is_err() && !task.is_ordinary);
        assert_eq!(task.kept, ["Hidden", "MaintenanceSettings"]);
    }

    #[test]
    fn a_broken_definition_is_an_error() {
        assert!(matches!(read("<Task>"), Err(SourceError::Failed(_))));
    }
}
