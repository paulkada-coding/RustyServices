//! Understands a definition well enough to change it. A draft is made only if it says exactly what the definition says:
//! anything unknown among the starts, the actions and the account is a reason not to touch the task.
//!
//! What is missing has the default of the Task Scheduler, which leaves out what is equal to it.

use crate::definition::{DAYS, MONTHS, child, elements};
use roxmltree::Node;
use rsvc_core::{
    task_draft::{
        IfRunning, Moment, Program, Repeat, RunAs, Schedule, Start, TaskDraft, TaskOptions, USUAL_TIME_LIMIT,
        Uneditable,
    },
    task_event::{EventQuestion, EventStart, EventValue},
    time::parse_duration,
};

type Reading<T> = Result<T, Uneditable>;

/// The settings that a draft says.
const DRAFTED: [&str; 6] = [
    "Enabled",
    "StartWhenAvailable",
    "DisallowStartIfOnBatteries",
    "StopIfGoingOnBatteries",
    "ExecutionTimeLimit",
    "MultipleInstancesPolicy",
];
/// What every start can have.
const COMMON: [&str; 5] = ["Enabled", "StartBoundary", "EndBoundary", "Repetition", "ExecutionTimeLimit"];

/// Needed to recognize who a task runs as, however it is written.
pub struct Accounts<'a> {
    /// The identifier of the user of the app.
    pub me: &'a str,
    /// The identifier of an account from its name. `None`: there is no such account, or nobody knows.
    pub find: &'a dyn Fn(&str) -> Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Who {
    Me,
    System,
    LocalService,
    NetworkService,
    Other,
}

impl Accounts<'_> {
    fn who(&self, account: &str) -> Who {
        let account = account.trim().to_ascii_uppercase();
        let found = match account.strip_prefix(r"NT AUTHORITY\").unwrap_or(&account) {
            "SYSTEM" | "LOCAL SYSTEM" => return Who::System,
            "LOCAL SERVICE" => return Who::LocalService,
            "NETWORK SERVICE" => return Who::NetworkService,
            identifier if identifier.starts_with("S-1-") => Some(identifier.to_owned()),
            _ => (self.find)(&account),
        };
        match found.as_deref() {
            Some("S-1-5-18") => Who::System,
            Some("S-1-5-19") => Who::LocalService,
            Some("S-1-5-20") => Who::NetworkService,
            Some(identifier) if identifier.eq_ignore_ascii_case(self.me) => Who::Me,
            _ => Who::Other,
        }
    }
}

fn unknown(name: &str) -> Uneditable {
    Uneditable::UnknownPart(name.into())
}

/// The elements inside another one.
struct Fields<'a, 'input>(Vec<Node<'a, 'input>>);

impl<'a, 'input> Fields<'a, 'input> {
    /// Whatever is there.
    fn any(node: Option<Node<'a, 'input>>) -> Self {
        Self(node.into_iter().flat_map(elements).collect())
    }

    /// Only these, each at most once.
    fn only(node: Node<'a, 'input>, known: &[&str], attributes: &[&str]) -> Reading<Self> {
        has_only(node, attributes)?;
        let fields = Self::any(Some(node));
        for (ix, field) in fields.0.iter().enumerate() {
            let name = field.tag_name().name();
            let is_repeated = fields.0[..ix].iter().any(|other| other.tag_name().name() == name);
            let is_foreign = field.tag_name().namespace() != node.tag_name().namespace();
            if !known.contains(&name) || is_repeated || is_foreign {
                return Err(unknown(name));
            }
        }
        Ok(fields)
    }

    fn node(&self, name: &str) -> Option<Node<'a, 'input>> {
        self.0.iter().copied().find(|node| node.tag_name().name() == name)
    }

    fn text(&self, name: &str) -> Reading<Option<String>> {
        self.node(name).map(content).transpose()
    }

    /// For everything that is not a free text: the spaces around do not count.
    fn word(&self, name: &str) -> Reading<Option<String>> {
        Ok(self.text(name)?.map(|text| text.trim().to_owned()))
    }

    fn flag(&self, name: &str, usual: bool) -> Reading<bool> {
        match self.word(name)?.as_deref() {
            None => Ok(usual),
            Some("true" | "1") => Ok(true),
            Some("false" | "0") => Ok(false),
            Some(_) => Err(unknown(name)),
        }
    }

    fn seconds(&self, name: &str) -> Reading<Option<u64>> {
        let seconds = |text: String| {
            // Windows writes "none" as `PT0S`.
            let is_zero = text.starts_with('P')
                && text.contains('0')
                && text.chars().all(|c| c == '0' || "PDTHMS".contains(c));
            let seconds = if is_zero { Some(0) } else { parse_duration(&text) };
            seconds.ok_or_else(|| unknown(name))
        };
        self.word(name)?.map(seconds).transpose()
    }

    fn moment(&self, name: &str) -> Reading<Option<Moment>> {
        self.word(name)?.map(|text| Moment::parse(&text).ok_or_else(|| unknown(name))).transpose()
    }

    fn number(&self, name: &str) -> Reading<u16> {
        self.word(name)?.map_or(Ok(1), |text| text.parse().map_err(|_| unknown(name)))
    }
}

fn has_only(node: Node, attributes: &[&str]) -> Reading<()> {
    match node.attributes().find(|found| found.namespace().is_some() || !attributes.contains(&found.name())) {
        Some(other) => Err(unknown(other.name())),
        None => Ok(()),
    }
}

/// The text of an element that has nothing else.
fn content(node: Node) -> Reading<String> {
    has_only(node, &[])?;
    match elements(node).next() {
        Some(other) => Err(unknown(other.tag_name().name())),
        None => Ok(text_of(node)),
    }
}

/// A comment can divide it in parts.
fn text_of(node: Node) -> String {
    node.children().filter(Node::is_text).filter_map(|part| part.text()).collect()
}

pub fn draft(task: Node, accounts: &Accounts) -> Reading<TaskDraft> {
    let run_as = run_as(task, accounts)?;
    let program = program(task)?;
    let settings = Fields::any(child(task, "Settings"));
    // Windows starts these also during its maintenance: a start that is not among the others.
    if settings.node("MaintenanceSettings").is_some() {
        return Err(Uneditable::OtherStart);
    }
    let starts = starts(task, accounts)?;
    let description = Fields::any(child(task, "RegistrationInfo")).text("Description")?.unwrap_or_default();
    Ok(TaskDraft {
        // As it is written, also if it is only a reference to a library: writing back what the reference says would lose it.
        description,
        enabled: settings.flag("Enabled", true)?,
        run_as,
        starts,
        program,
        options: TaskOptions {
            run_if_missed: settings.flag("StartWhenAvailable", false)?,
            start_on_battery: !settings.flag("DisallowStartIfOnBatteries", true)?,
            keep_on_battery: !settings.flag("StopIfGoingOnBatteries", true)?,
            time_limit: match settings.seconds("ExecutionTimeLimit")? {
                None => Some(USUAL_TIME_LIMIT),
                Some(0) => None,
                limit => limit,
            },
            if_running: match settings.word("MultipleInstancesPolicy")?.as_deref() {
                None | Some("IgnoreNew") => IfRunning::Ignore,
                Some("Parallel") => IfRunning::Parallel,
                Some("Queue") => IfRunning::Queue,
                Some("StopExisting") => IfRunning::StopExisting,
                Some(_) => return Err(unknown("MultipleInstancesPolicy")),
            },
        },
    })
}

/// It runs as the user of the app, only while signed in, with normal rights.
pub fn is_ordinary(task: Node, accounts: &Accounts) -> bool {
    run_as(task, accounts) == Ok(RunAs::Me)
}

fn run_as(task: Node, accounts: &Accounts) -> Reading<RunAs> {
    let principals = Fields::only(
        child(task, "Principals").ok_or_else(|| unknown("Principals"))?,
        // More than one is refused because it would be repeated.
        &["Principal"],
        &[],
    )?;
    let principal = principals.node("Principal").ok_or_else(|| unknown("Principals"))?;
    if child(principal, "GroupId").is_some() {
        return Err(Uneditable::OtherAccount);
    }
    let fields = Fields::only(principal, &["DisplayName", "UserId", "LogonType", "RunLevel"], &["id"])?;
    let who = accounts.who(&fields.word("UserId")?.ok_or_else(|| unknown("UserId"))?);
    if who == Who::Other {
        return Err(Uneditable::OtherAccount);
    }
    let context = child(task, "Actions").and_then(|actions| actions.attribute("Context"));
    if context.is_some_and(|context| principal.attribute("id") != Some(context)) {
        return Err(unknown("Context"));
    }
    let logon = fields.word("LogonType")?;
    if let Some(logon) = &logon
        && !["InteractiveToken", "InteractiveTokenOrPassword", "Password", "S4U"].contains(&logon.as_str())
    {
        return Err(unknown("LogonType"));
    }
    let has_full_rights = match fields.word("RunLevel")?.as_deref() {
        None | Some("LeastPrivilege") => false,
        Some("HighestAvailable") => true,
        Some(_) => return Err(unknown("RunLevel")),
    };
    // For the accounts of Windows there is only one way to run, whatever these two say.
    Ok(match who {
        Who::System => RunAs::System,
        Who::LocalService => RunAs::LocalService,
        Who::NetworkService => RunAs::NetworkService,
        Who::Me | Who::Other => match logon.as_deref() {
            Some("InteractiveToken") if has_full_rights => RunAs::MeWithFullRights,
            Some("InteractiveToken") => RunAs::Me,
            Some(_) => return Err(Uneditable::Password),
            None => return Err(unknown("LogonType")),
        },
    })
}

fn program(task: Node) -> Reading<Program> {
    let actions = child(task, "Actions").ok_or_else(|| unknown("Actions"))?;
    has_only(actions, &["Context"])?;
    let mut all = elements(actions);
    let action = all.next().ok_or_else(|| unknown("Actions"))?;
    if all.next().is_some() {
        return Err(Uneditable::SeveralActions);
    }
    if action.tag_name().name() != "Exec" {
        return Err(Uneditable::OtherAction);
    }
    let fields = Fields::only(action, &["Command", "Arguments", "WorkingDirectory"], &["id"])?;
    let command = fields.text("Command")?.ok_or_else(|| unknown("Command"))?;
    let bare = command.trim().strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
    Ok(Program {
        command: bare.filter(|bare| !bare.contains('"')).map(str::to_owned).unwrap_or(command),
        arguments: fields.text("Arguments")?.unwrap_or_default(),
        folder: fields.text("WorkingDirectory")?.unwrap_or_default(),
    })
}

fn starts(task: Node, accounts: &Accounts) -> Reading<Vec<Start>> {
    let Some(triggers) = child(task, "Triggers") else { return Ok(Vec::new()) };
    has_only(triggers, &[])?;
    elements(triggers).map(|trigger| start(trigger, accounts)).collect()
}

fn start(trigger: Node, accounts: &Accounts) -> Reading<Start> {
    let kind = trigger.tag_name().name();
    let own: &[&str] = match kind {
        "TimeTrigger" => &["RandomDelay"],
        "CalendarTrigger" => {
            &["RandomDelay", "ScheduleByDay", "ScheduleByWeek", "ScheduleByMonth", "ScheduleByMonthDayOfWeek"]
        }
        "LogonTrigger" => &["UserId", "Delay"],
        "BootTrigger" => &["Delay"],
        // Not those that need several events: no tool of Windows writes them.
        "EventTrigger" => &["Subscription", "Delay", "ValueQueries"],
        _ => return Err(Uneditable::OtherStart),
    };
    let fields = Fields::only(trigger, &[&COMMON[..], own].concat(), &["id"])?;
    let schedule = match kind {
        "TimeTrigger" => Schedule::Once,
        "BootTrigger" => Schedule::Startup,
        "EventTrigger" => Schedule::Event(event(&fields)?),
        "LogonTrigger" => match fields.word("UserId")? {
            None => Schedule::SignIn { anyone: true },
            Some(user) if accounts.who(&user) == Who::Me => Schedule::SignIn { anyone: false },
            Some(_) => return Err(Uneditable::OtherStart),
        },
        _ => calendar(&fields)?,
    };
    let from = fields.moment("StartBoundary")?;
    if schedule.has_time() && from.is_none() {
        return Err(unknown(kind));
    }
    let time_limit = fields.seconds("ExecutionTimeLimit")?;
    if time_limit == Some(0) {
        return Err(unknown("ExecutionTimeLimit"));
    }
    Ok(Start {
        schedule,
        enabled: fields.flag("Enabled", true)?,
        from,
        until: fields.moment("EndBoundary")?,
        repeat: fields.node("Repetition").map(repeat).transpose()?,
        delay: fields.seconds("Delay")?.filter(|delay| *delay > 0),
        random_delay: fields.seconds("RandomDelay")?.filter(|delay| *delay > 0),
        time_limit,
    })
}

fn event(trigger: &Fields) -> Reading<EventStart> {
    let question = trigger.text("Subscription")?.ok_or_else(|| unknown("Subscription"))?;
    let value = |node: Node| {
        if node.tag_name().name() != "Value" {
            return Err(unknown(node.tag_name().name()));
        }
        has_only(node, &["name"])?;
        match elements(node).next() {
            Some(other) => Err(unknown(other.tag_name().name())),
            None => Ok(EventValue {
                name: node.attribute("name").ok_or_else(|| unknown("Value"))?.into(),
                query: text_of(node),
            }),
        }
    };
    let values = match trigger.node("ValueQueries") {
        Some(values) => {
            has_only(values, &[])?;
            elements(values).map(value).collect::<Reading<Vec<_>>>()?
        }
        None => Vec::new(),
    };
    Ok(EventStart { question: EventQuestion::read(&question), values })
}

fn repeat(repetition: Node) -> Reading<Repeat> {
    let fields = Fields::only(repetition, &["Interval", "Duration", "StopAtDurationEnd"], &[])?;
    let (every, lasting) = (fields.seconds("Interval")?, fields.seconds("Duration")?);
    if lasting == Some(0) {
        return Err(unknown("Duration"));
    }
    Ok(Repeat {
        every: every.filter(|every| *every > 0).ok_or_else(|| unknown("Interval"))?,
        lasting,
        stop_at_end: fields.flag("StopAtDurationEnd", false)?,
    })
}

fn calendar(trigger: &Fields) -> Reading<Schedule> {
    let schedules: Vec<Node> =
        trigger.0.iter().copied().filter(|node| node.tag_name().name().starts_with("ScheduleBy")).collect();
    let [schedule] = schedules[..] else { return Err(unknown("CalendarTrigger")) };
    let fields = |known: &[&str]| Fields::only(schedule, known, &[]);
    match schedule.tag_name().name() {
        "ScheduleByDay" => Ok(Schedule::Daily { every: fields(&["DaysInterval"])?.number("DaysInterval")? }),
        "ScheduleByWeek" => {
            let fields = fields(&["WeeksInterval", "DaysOfWeek"])?;
            let weekdays = fields.node("DaysOfWeek").ok_or_else(|| unknown("DaysOfWeek"))?;
            Ok(Schedule::Weekly { every: fields.number("WeeksInterval")?, weekdays: names(weekdays, &DAYS)? })
        }
        "ScheduleByMonth" => {
            let fields = fields(&["DaysOfMonth", "Months"])?;
            let (days, last) =
                days_of_month(fields.node("DaysOfMonth").ok_or_else(|| unknown("DaysOfMonth"))?)?;
            let months = match fields.node("Months") {
                Some(months) => names(months, &MONTHS)?.into_iter().map(|month| month + 1).collect(),
                // Every month, says the documentation.
                None => (1..=12).collect(),
            };
            Ok(Schedule::Monthly { days, last, months })
        }
        // Such as the second Tuesday of the month.
        _ => Err(Uneditable::OtherStart),
    }
}

/// The positions of elements such as `<Monday/>`, in order.
fn names(list: Node, all: &[&str]) -> Reading<Vec<u8>> {
    has_only(list, &[])?;
    let mut found = Vec::new();
    for node in elements(list) {
        let name = node.tag_name().name();
        let position = all.iter().position(|known| *known == name).ok_or_else(|| unknown(name))?;
        if !content(node)?.trim().is_empty() {
            return Err(unknown(name));
        }
        found.push(position as u8);
    }
    found.sort_unstable();
    found.dedup();
    if found.is_empty() { Err(unknown(list.tag_name().name())) } else { Ok(found) }
}

fn days_of_month(list: Node) -> Reading<(Vec<u8>, bool)> {
    has_only(list, &[])?;
    let (mut days, mut last) = (Vec::new(), false);
    for node in elements(list) {
        let text = content(node)?;
        match text.trim() {
            _ if node.tag_name().name() != "Day" => return Err(unknown(node.tag_name().name())),
            "Last" => last = true,
            day => match day.parse::<u8>() {
                Ok(day @ 1..=31) => days.push(day),
                _ => return Err(unknown("Day")),
            },
        }
    }
    days.sort_unstable();
    days.dedup();
    if days.is_empty() && !last { Err(unknown("DaysOfMonth")) } else { Ok((days, last)) }
}

/// Settings that a draft does not say and that are not the usual ones, as Windows calls them.
pub fn kept(task: Node) -> Vec<String> {
    let mut names: Vec<String> = kept_parts(task).map(|part| part.tag_name().name().to_owned()).collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The same, as they are written. An edit must not lose them.
pub fn kept_parts<'a, 'input>(task: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    /// Who made the task, when, and who can change it: not settings.
    const INFORMATION: [&str; 8] =
        ["URI", "SecurityDescriptor", "Source", "Date", "Author", "Version", "Description", "Documentation"];
    const PARTS: [&str; 5] = ["RegistrationInfo", "Triggers", "Principals", "Settings", "Actions"];
    let except = |node: Option<Node<'a, 'input>>, known: &'static [&'static str]| {
        node.into_iter().flat_map(elements).filter(move |node| !known.contains(&node.tag_name().name()))
    };
    let settings = child(task, "Settings");
    let principal = child(task, "Principals").and_then(|principals| child(principals, "Principal"));
    except(Some(task), &PARTS)
        .chain(except(child(task, "RegistrationInfo"), &INFORMATION))
        .chain(except(principal, &["UserId", "GroupId", "LogonType", "RunLevel"]))
        .chain(except(settings, &DRAFTED).filter(move |setting| !is_usual(*setting, settings)))
}

/// Whether a setting says the same as if it were not there. The defaults are those of the documentation of Microsoft.
fn is_usual(setting: Node, settings: Option<Node>) -> bool {
    let flag = |name, usual| Fields::any(settings).flag(name, usual) == Ok(true);
    let has = |usual: &str| {
        content(setting).is_ok_and(|text| {
            let text = text.trim();
            text == usual || text == "1" && usual == "true" || text == "0" && usual == "false"
        })
    };
    match setting.tag_name().name() {
        "AllowStartOnDemand" | "AllowHardTerminate" => has("true"),
        "RunOnlyIfNetworkAvailable"
        | "WakeToRun"
        | "Hidden"
        | "RunOnlyIfIdle"
        | "DisallowStartOnRemoteAppSession"
        | "Volatile" => has("false"),
        "Priority" => has("7"),
        "NetworkProfileName" => has(""),
        // With which of its two engines Windows runs the task: it changes nothing that a person could notice.
        "UseUnifiedSchedulingEngine" => true,
        // Windows writes it in every task, and ignores it if the task does not wait for the PC to be idle.
        "IdleSettings" => {
            !flag("RunOnlyIfIdle", false)
                || Fields::only(setting, &["Duration", "WaitTimeout", "StopOnIdleEnd", "RestartOnIdle"], &[])
                    .is_ok_and(|idle| {
                        matches!(idle.seconds("Duration"), Ok(None | Some(600)))
                            && matches!(idle.seconds("WaitTimeout"), Ok(None | Some(3600)))
                            && idle.flag("StopOnIdleEnd", true) == Ok(true)
                            && idle.flag("RestartOnIdle", false) == Ok(false)
                    })
        }
        "NetworkSettings" => !flag("RunOnlyIfNetworkAvailable", false),
        _ => false,
    }
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
