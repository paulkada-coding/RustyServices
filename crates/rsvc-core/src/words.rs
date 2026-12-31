//! Triggers, actions and recovery options in words.

use crate::{
    account::AccountKind,
    model::{
        Action, Calendar, OnFailure, Origin, Recovery, RecoveryAction, ServiceName, ServiceTriggerKind,
        TaskDefinition, Trigger, TriggerKind,
    },
    task_draft::{IfRunning, Moment, RunAs, Schedule, Start, TaskDraft},
    time::LocalTime,
};

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn trigger_kind(kind: TriggerKind) -> &'static str {
    match kind {
        TriggerKind::Once => "At a set time",
        TriggerKind::Daily => "Daily",
        TriggerKind::Weekly => "Weekly",
        TriggerKind::Monthly => "Monthly",
        TriggerKind::SignIn => "At sign-in",
        TriggerKind::Startup => "At startup",
        TriggerKind::Idle => "When idle",
        TriggerKind::Event => "On an event",
        TriggerKind::Session => "On lock or unlock",
        TriggerKind::Registration => "When registered",
        TriggerKind::Maintenance => "During maintenance",
        TriggerKind::Other => "On a Windows signal",
    }
}

/// For the list: the time if there is one trigger only, otherwise each kind once.
pub fn starts(definition: &TaskDefinition) -> String {
    let enabled: Vec<&Trigger> = definition.triggers.iter().filter(|trigger| trigger.enabled).collect();
    match enabled[..] {
        [] => "On request".into(),
        [trigger] => when(trigger),
        _ => {
            let mut kinds: Vec<&str> = Vec::new();
            for kind in enabled.iter().map(|trigger| trigger_kind(trigger.kind)) {
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
            kinds.join(", ")
        }
    }
}

/// The days and the time, without the conditions.
fn when(trigger: &Trigger) -> String {
    let calendar = &trigger.calendar;
    let every = |unit: &str, one: &str| match calendar.every {
        0 | 1 => one.to_owned(),
        every => format!("Every {every} {unit}"),
    };
    let mut text = match trigger.kind {
        TriggerKind::Once => match (trigger.start, trigger.repeat) {
            // A single start that repeats is how a task runs "every hour".
            (_, Some(seconds)) => return format!("Every {}", duration(seconds)),
            (Some(start), None) => return format!("Once, {}", start_text(start, " at ")),
            (None, None) => return trigger_kind(trigger.kind).into(),
        },
        TriggerKind::Daily => every("days", "Daily"),
        TriggerKind::Weekly => every("weeks", "Weekly"),
        kind => trigger_kind(kind).to_owned(),
    };
    let weekdays = names(&WEEKDAYS, calendar.weekdays.iter().map(|&day| usize::from(day)));
    if !calendar.weeks.is_empty() {
        text += &format!(" on the {} {weekdays}", ordinals(&calendar.weeks));
    } else if !weekdays.is_empty() {
        text += &format!(" on {weekdays}");
    }
    if !calendar.days.is_empty() {
        let days: Vec<String> = calendar.days.iter().map(|day| day.replace("Last", "the last")).collect();
        text += &format!(" on day {}", days.join(", "));
    }
    if !calendar.months.is_empty() && calendar.months.len() < 12 {
        let months = calendar.months.iter().map(|&month| usize::from(month).wrapping_sub(1));
        text += &format!(" in {}", names(&MONTHS, months));
    }
    if let (TriggerKind::Daily | TriggerKind::Weekly | TriggerKind::Monthly, Some(start)) =
        (trigger.kind, trigger.start)
    {
        text += &format!(" at {:02}:{:02}", start.hour, start.minute);
    }
    text
}

/// For the details: everything that is known.
pub fn trigger(trigger: &Trigger) -> String {
    let mut text = when(trigger);
    if let Some(detail) = &trigger.detail {
        text += &format!(": {detail}");
    }
    if let Some(user) = &trigger.user {
        text += &format!(", only {user}");
    }
    if let Some(delay) = trigger.delay {
        text += &format!(", after {}", duration(delay));
    }
    match (trigger.kind, trigger.repeat, trigger.start) {
        (TriggerKind::Once, Some(_), Some(start)) => text += &format!(" from {}", start_text(start, " ")),
        (TriggerKind::Once, ..) | (_, None, _) => {}
        (_, Some(repeat), _) => text += &format!(", then every {}", duration(repeat)),
    }
    if let Some(end) = trigger.end {
        text += &format!(", until {}", start_text(end, " "));
    }
    if !trigger.enabled {
        text += " (switched off)";
    }
    text
}

/// One of the starts of a draft, with everything that it says: two different starts never have the same words.
pub fn start(start: &Start) -> String {
    let is_calendar = start.schedule.has_time() && start.schedule != Schedule::Once;
    let mut text = match &start.schedule {
        Schedule::SignIn { anyone: true } => "At the sign-in of anybody".into(),
        Schedule::Event(event) => event.words(),
        _ => when(&as_trigger(start)),
    };
    if let Some(delay) = start.delay {
        text += &format!(", after {}", duration(delay));
    }
    if let Some(from) = start.from {
        if is_calendar {
            text += &format!(
                "{}, from {:04}-{:02}-{:02}",
                rest(&from),
                from.time.year,
                from.time.month,
                from.time.day
            );
        } else if start.schedule == Schedule::Once && start.repeat.is_none() {
            text += &rest(&from);
        } else {
            text += &format!(", from {}", moment(&from));
        }
    }
    if let Some(repeat) = start.repeat {
        if start.schedule != Schedule::Once {
            text += &format!(", then every {}", duration(repeat.every));
        }
        if let Some(lasting) = repeat.lasting {
            text += &format!(", for {}", duration(lasting));
        }
        if repeat.stop_at_end {
            text += ", when also the run in progress is stopped";
        }
    }
    if let Some(delay) = start.random_delay {
        text += &format!(", up to {} later at random", duration(delay));
    }
    if let Some(limit) = start.time_limit {
        text += &format!(", each run for {} at most", duration(limit));
    }
    if let Some(until) = start.until {
        text += &format!(", until {}", moment(&until));
    }
    if !start.enabled {
        text += " (switched off)";
    }
    text
}

fn moment(moment: &Moment) -> String {
    moment.time.to_string() + &rest(moment)
}

/// What is not in the hour and the minute, and is seldom there.
fn rest(moment: &Moment) -> String {
    let mut text = if moment.second == 0 { String::new() } else { format!(" and {} s", moment.second) };
    match moment.zone {
        None => {}
        Some(0) => text += " UTC",
        Some(zone) => {
            let sign = if zone < 0 { '-' } else { '+' };
            text += &format!(" UTC{sign}{:02}:{:02}", zone.abs() / 60, zone.abs() % 60);
        }
    }
    text
}

/// As if it was read from Windows.
pub(crate) fn as_trigger(start: &Start) -> Trigger {
    let (kind, calendar) = match &start.schedule {
        Schedule::Once => (TriggerKind::Once, Calendar::default()),
        Schedule::Daily { every } => {
            (TriggerKind::Daily, Calendar { every: (*every).into(), ..Default::default() })
        }
        Schedule::Weekly { every, weekdays } => {
            let calendar =
                Calendar { every: (*every).into(), weekdays: weekdays.clone(), ..Default::default() };
            (TriggerKind::Weekly, calendar)
        }
        Schedule::Monthly { days, last, months } => {
            let days = days.iter().map(|day| day.to_string()).chain(last.then(|| "Last".to_owned()));
            let calendar =
                Calendar { every: 1, days: days.collect(), months: months.clone(), ..Default::default() };
            (TriggerKind::Monthly, calendar)
        }
        Schedule::SignIn { .. } => (TriggerKind::SignIn, Calendar::default()),
        Schedule::Startup => (TriggerKind::Startup, Calendar::default()),
        Schedule::Event(_) => (TriggerKind::Event, Calendar::default()),
    };
    Trigger {
        enabled: start.enabled,
        calendar,
        start: start.from.map(|from| from.time),
        end: start.until.map(|until| until.time),
        repeat: start.repeat.map(|repeat| repeat.every),
        delay: start.delay,
        ..Trigger::new(kind)
    }
}

/// For a choice, and for the previews.
pub fn run_as(run_as: RunAs) -> &'static str {
    match run_as {
        RunAs::Me => "You",
        RunAs::MeWithFullRights => "You, with administrator rights",
        RunAs::System => "Local System",
        RunAs::LocalService => "Local Service",
        RunAs::NetworkService => "Network Service",
    }
}

/// Completes "If it is already running: ...".
pub fn if_running(if_running: IfRunning) -> &'static str {
    match if_running {
        IfRunning::Ignore => "it does not start again",
        IfRunning::Parallel => "both run together",
        IfRunning::Queue => "it starts when the other ends",
        IfRunning::StopExisting => "the other is stopped",
    }
}

/// Everything that a draft says, each thing with its name. The names are always the same and in the same order.
pub fn draft(draft: &TaskDraft) -> Vec<(&'static str, String)> {
    let or = |text: &str, empty: &str| if text.is_empty() { empty.to_owned() } else { text.to_owned() };
    let choice = |chosen: bool, yes: &str, no: &str| if chosen { yes.to_owned() } else { no.to_owned() };
    let options = &draft.options;
    let starts: Vec<String> = draft.starts.iter().map(start).collect();
    vec![
        ("Description", or(&draft.description, "none")),
        ("State", choice(draft.enabled, "enabled", "disabled")),
        ("Account", run_as(draft.run_as).into()),
        ("Program", draft.program.command.clone()),
        ("Arguments", or(&draft.program.arguments, "none")),
        ("Start folder", or(&draft.program.folder, "chosen by Windows")),
        ("Starts", or(&starts.join("; "), "only on request")),
        (
            "If the PC was off",
            choice(options.run_if_missed, "it runs as soon as possible", "it waits for the next time"),
        ),
        ("On battery", choice(options.start_on_battery, "it starts", "it does not start")),
        ("When the PC is unplugged", choice(options.keep_on_battery, "it goes on", "it is stopped")),
        ("Time limit", options.time_limit.map_or("none".into(), duration)),
        ("If it is already running", if_running(options.if_running).into()),
    ]
}

fn start_text(time: LocalTime, separator: &str) -> String {
    time.to_string().replacen(' ', separator, 1)
}

fn names(names: &[&str], positions: impl Iterator<Item = usize>) -> String {
    positions.filter_map(|ix| names.get(ix).copied()).collect::<Vec<_>>().join(", ")
}

fn ordinals(weeks: &[String]) -> String {
    let words = weeks.iter().map(|week| match week.as_str() {
        "1" => "first",
        "2" => "second",
        "3" => "third",
        "4" => "fourth",
        _ => "last",
    });
    words.collect::<Vec<_>>().join(", ")
}

/// "15 min", "1 h 30 min".
pub fn duration(seconds: u64) -> String {
    let parts = [
        (seconds / 86_400, if seconds / 86_400 == 1 { "day" } else { "days" }),
        (seconds / 3600 % 24, "h"),
        (seconds / 60 % 60, "min"),
        (seconds % 60, "s"),
    ];
    let parts: Vec<String> =
        parts.iter().filter(|(count, _)| *count > 0).map(|(count, unit)| format!("{count} {unit}")).collect();
    if parts.is_empty() { "0 s".into() } else { parts.join(" ") }
}

pub fn action(action: &Action) -> String {
    match action {
        Action::Program { command, arguments } => format!("{command} {arguments}").trim().into(),
        Action::Component { class } => format!("Component of Windows or of a program: {class}"),
        Action::Retired(kind) => format!("{kind}: Windows does not do this any more"),
    }
}

pub fn service_trigger(kind: ServiceTriggerKind) -> &'static str {
    match kind {
        ServiceTriggerKind::Device => "a device is connected",
        ServiceTriggerKind::Network => "the network appears or disappears",
        ServiceTriggerKind::Domain => "the PC joins or leaves a domain",
        ServiceTriggerKind::Firewall => "a firewall port opens or closes",
        ServiceTriggerKind::GroupPolicy => "a group policy changes",
        ServiceTriggerKind::Request => "a program asks for it",
        ServiceTriggerKind::Signal => "Windows signals it",
        ServiceTriggerKind::Event => "an event is recorded",
        ServiceTriggerKind::Other => "a condition unknown to this app is met",
    }
}

/// One line for each failure.
pub fn recovery(recovery: &Recovery) -> Vec<String> {
    on_failure(&recovery.on_failure, &recovery.command)
}

/// `command` is empty if it is not known.
pub fn on_failure(on_failure: &OnFailure, command: &str) -> Vec<String> {
    let mut actions = on_failure.actions.clone();
    while actions.len() > 1 && actions[actions.len() - 1] == actions[actions.len() - 2] {
        actions.pop();
    }
    if actions.iter().all(|(action, _)| *action == RecoveryAction::Nothing) {
        return vec!["Nothing".into()];
    }
    let count = actions.len();
    let line = |(ix, (action, delay)): (usize, &(RecoveryAction, u32))| {
        let failure = match (ix, count) {
            (_, 1) => "Every time".into(),
            (ix, count) if ix + 1 == count => "Then always".into(),
            (ix, _) => format!("Failure {}", ix + 1),
        };
        let what = match action {
            RecoveryAction::Nothing => return format!("{failure}: nothing"),
            RecoveryAction::RunCommand if !command.is_empty() => format!("run {command}"),
            action => recovery_action(*action).to_lowercase().replace("pc", "PC"),
        };
        if *delay < 1000 {
            format!("{failure}: {what}")
        } else {
            format!("{failure}: {what} after {}", duration(u64::from(*delay / 1000)))
        }
    };
    actions.iter().enumerate().map(line).collect()
}

/// Short names for those of Windows, and the name itself for the others.
pub fn account(account: &str, service: &ServiceName) -> String {
    match AccountKind::of(account, service) {
        Some(AccountKind::System) => "Local System".into(),
        Some(AccountKind::LocalService) => "Local Service".into(),
        Some(AccountKind::NetworkService) => "Network Service".into(),
        Some(AccountKind::Own) => "its own account".into(),
        Some(AccountKind::User) | None => account.into(),
    }
}

/// For a choice.
pub fn recovery_action(action: RecoveryAction) -> &'static str {
    match action {
        RecoveryAction::Nothing => "Nothing",
        RecoveryAction::Restart | RecoveryAction::OwnRestart => "Restart it",
        RecoveryAction::RestartPc => "Restart the PC",
        RecoveryAction::RunCommand => "Run its command",
        RecoveryAction::Unknown => "Something this app does not know",
    }
}

pub fn origin(origin: &Origin) -> String {
    match origin {
        Origin::Windows => "Windows".into(),
        Origin::Microsoft => "Microsoft".into(),
        Origin::ThirdParty(name) => name.to_string(),
        Origin::Unsigned => "Unknown: no valid signature".into(),
        Origin::Through(program) => format!("Unknown: it runs something through {program}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_draft::{Program, Repeat, TaskOptions};

    fn at(kind: TriggerKind, calendar: Calendar) -> Trigger {
        let start = LocalTime::parse("2026-12-24T09:05:00").map(|(time, _)| time);
        Trigger { calendar, start, ..Trigger::new(kind) }
    }

    #[test]
    fn calendars() {
        let daily = |every| trigger(&at(TriggerKind::Daily, Calendar { every, ..Default::default() }));
        assert_eq!(daily(1), "Daily at 09:05");
        assert_eq!(daily(3), "Every 3 days at 09:05");
        let calendar = Calendar { every: 1, weekdays: vec![1, 5], ..Default::default() };
        assert_eq!(trigger(&at(TriggerKind::Weekly, calendar)), "Weekly on Mon, Fri at 09:05");
        let calendar =
            Calendar { days: vec!["1".into(), "Last".into()], months: vec![1, 7], ..Default::default() };
        assert_eq!(
            trigger(&at(TriggerKind::Monthly, calendar)),
            "Monthly on day 1, the last in Jan, Jul at 09:05"
        );
        let calendar = Calendar {
            weekdays: vec![2],
            weeks: vec!["2".into()],
            months: (1..=12).collect(),
            ..Default::default()
        };
        assert_eq!(trigger(&at(TriggerKind::Monthly, calendar)), "Monthly on the second Tue at 09:05");
        // Numbers that make no sense are left out instead of stopping the app.
        let calendar = Calendar { weekdays: vec![9], months: vec![0, 13], ..Default::default() };
        trigger(&at(TriggerKind::Monthly, calendar));
    }

    #[test]
    fn single_starts_and_repetitions() {
        let once = at(TriggerKind::Once, Calendar::default());
        assert_eq!(trigger(&once), "Once, 2026-12-24 at 09:05");
        let hourly = Trigger { repeat: Some(3600), ..once };
        assert_eq!(trigger(&hourly), "Every 1 h from 2026-12-24 09:05");
        let daily = Trigger { repeat: Some(5400), ..at(TriggerKind::Daily, Calendar::default()) };
        assert_eq!(trigger(&daily), "Daily at 09:05, then every 1 h 30 min");
    }

    #[test]
    fn conditions() {
        let sign_in = Trigger {
            user: Some("PC\\Ann".into()),
            delay: Some(30),
            enabled: false,
            ..Trigger::new(TriggerKind::SignIn)
        };
        assert_eq!(trigger(&sign_in), "At sign-in, only PC\\Ann, after 30 s (switched off)");
        let event = Trigger { detail: Some("System".into()), ..Trigger::new(TriggerKind::Event) };
        assert_eq!(trigger(&event), "On an event: System");
    }

    #[test]
    fn starts_of_a_draft() {
        let from = Moment::parse("2026-12-24T09:05:00");
        let plain = |schedule, from| Start {
            schedule,
            enabled: true,
            from,
            until: None,
            repeat: None,
            delay: None,
            random_delay: None,
            time_limit: None,
        };
        let repeat = |lasting, stop_at_end| Some(Repeat { every: 3600, lasting, stop_at_end });
        let weekly = Schedule::Weekly { every: 1, weekdays: vec![1, 5] };
        let monthly = Schedule::Monthly { days: vec![1], last: true, months: vec![1, 7] };
        for (text, found) in [
            ("Once, 2026-12-24 at 09:05", plain(Schedule::Once, from)),
            (
                "Every 1 h, from 2026-12-24 09:05",
                Start { repeat: repeat(None, false), ..plain(Schedule::Once, from) },
            ),
            ("Daily at 09:05, from 2026-12-24", plain(Schedule::Daily { every: 1 }, from)),
            (
                "Every 2 days at 09:05, from 2026-12-24, then every 1 h, for 8 h, when also the run in progress is stopped",
                Start { repeat: repeat(Some(28_800), true), ..plain(Schedule::Daily { every: 2 }, from) },
            ),
            ("Weekly on Mon, Fri at 09:05, from 2026-12-24", plain(weekly, from)),
            ("Monthly on day 1, the last in Jan, Jul at 09:05, from 2026-12-24", plain(monthly, from)),
            ("At sign-in", plain(Schedule::SignIn { anyone: false }, None)),
            (
                "At the sign-in of anybody, after 30 s (switched off)",
                Start { delay: Some(30), enabled: false, ..plain(Schedule::SignIn { anyone: true }, None) },
            ),
            (
                "At startup, from 2026-12-24 09:05, each run for 1 h at most, until 2027-01-01 00:00 and 30 s UTC+01:00",
                Start {
                    time_limit: Some(3600),
                    until: Moment::parse("2027-01-01T00:00:30+01:00"),
                    ..plain(Schedule::Startup, from)
                },
            ),
            (
                "Daily at 09:05 and 7 s UTC, from 2026-12-24, up to 1 min later at random",
                Start {
                    random_delay: Some(60),
                    ..plain(Schedule::Daily { every: 1 }, Moment::parse("2026-12-24T09:05:07Z"))
                },
            ),
        ] {
            assert_eq!(start(&found), text);
        }
    }

    #[test]
    fn a_draft_says_everything() {
        let before = TaskDraft {
            description: String::new(),
            enabled: true,
            run_as: RunAs::Me,
            starts: Vec::new(),
            program: Program { command: r"C:\a.exe".into(), ..Default::default() },
            options: TaskOptions::default(),
        };
        let options = TaskOptions {
            run_if_missed: false,
            start_on_battery: false,
            keep_on_battery: false,
            time_limit: None,
            if_running: IfRunning::Queue,
        };
        let start_folder = r"C:\Data".to_owned();
        let after = TaskDraft {
            description: "Copies".into(),
            enabled: false,
            run_as: RunAs::System,
            starts: vec![Start {
                schedule: Schedule::Startup,
                enabled: true,
                from: None,
                until: None,
                repeat: None,
                delay: None,
                random_delay: None,
                time_limit: None,
            }],
            program: Program { command: r"C:\b.exe".into(), arguments: "/x".into(), folder: start_folder },
            options,
        };
        let (before, after) = (draft(&before), draft(&after));
        assert_eq!(before.len(), after.len());
        for (before, after) in before.iter().zip(&after) {
            assert_eq!(before.0, after.0);
            assert_ne!(before.1, after.1, "{}", before.0);
        }
        assert_eq!(before[6].1, "only on request");
        assert_eq!(after[11].1, "it starts when the other ends");
    }

    #[test]
    fn recovery_options() {
        let options = |actions: &[_]| {
            let on_failure = OnFailure { actions: actions.to_vec(), ..Default::default() };
            recovery(&Recovery { on_failure, command: "a.exe".into() })
        };
        assert_eq!(options(&[]), ["Nothing"]);
        assert_eq!(options(&[(RecoveryAction::Restart, 60_000); 3]), ["Every time: restart it after 1 min"]);
        assert_eq!(
            options(&[
                (RecoveryAction::Restart, 0),
                (RecoveryAction::RunCommand, 5000),
                (RecoveryAction::Nothing, 0)
            ]),
            ["Failure 1: restart it", "Failure 2: run a.exe after 5 s", "Then always: nothing"]
        );
        let pc = OnFailure { actions: vec![(RecoveryAction::RestartPc, 0)], ..Default::default() };
        assert_eq!(on_failure(&pc, ""), ["Every time: restart the PC"]);
    }
}
