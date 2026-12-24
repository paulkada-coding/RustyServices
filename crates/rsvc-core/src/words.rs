//! Triggers, actions and recovery options in words.

use crate::{
    account::AccountKind,
    model::{
        Action, OnFailure, Origin, Recovery, RecoveryAction, ServiceName, ServiceTriggerKind, TaskDefinition,
        Trigger, TriggerKind,
    },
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
    use crate::model::Calendar;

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
