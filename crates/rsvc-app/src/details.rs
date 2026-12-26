//! What the side panel says about the selected entry.

use crate::text;
use rsvc_core::{
    change::{self, Offers},
    model::{
        Dependency, LastResult, Loadable, Provenance, Service, ServiceConfig, ServiceName, Snapshot, Task,
        TaskDefinition,
    },
    row::{EntryId, EntryKind, Row, service_state, start_text, startup_state, task_state},
    startup::{StartupEntry, StartupPlace, StartupState},
    words,
};

pub struct Details {
    pub title: String,
    /// "Service, running".
    pub summary: String,
    /// Name and value of each field.
    pub fields: Vec<(&'static str, String)>,
    pub offers: Offers,
}

impl Details {
    /// `None` if the entry does not exist any more. `row` is its row in the list.
    pub fn new(snapshot: &Snapshot, id: &EntryId, row: Option<&Row>) -> Option<Self> {
        let details = match id {
            EntryId::Service(name) => snapshot
                .services
                .iter()
                .find(|service| service.status.name == *name)
                .map(|service| Self::service(service, snapshot, row)),
            EntryId::Task(path) => {
                snapshot.tasks.iter().find(|task| task.path == *path).map(|task| Self::task(task))
            }
            EntryId::Startup(id) => {
                snapshot.startup.iter().find(|entry| entry.id == *id).map(|entry| Self::startup(entry))
            }
        };
        details.map(|details| Self { offers: change::offers(snapshot, id), ..details })
    }

    fn service(service: &Service, snapshot: &Snapshot, row: Option<&Row>) -> Self {
        let status = &service.status;
        let config = &service.config;
        let state = service_state(service);
        let mut fields = vec![(text::FIELD_SERVICE_NAME, status.name.to_string())];
        if let Some(failure) = &status.failure {
            fields.push((text::FIELD_FAILURE, failure.to_string()));
        }
        fields.extend([
            (
                text::FIELD_STARTS,
                text::loadable(config, |config| start_text(config.start_type, config.trigger_start()).into()),
            ),
            (text::FIELD_PID, status.pid.map_or_else(|| text::NOTHING.into(), |pid| pid.to_string())),
        ]);
        if let Some(pid) = status.pid {
            if let Some(row) = row {
                fields.extend([
                    (text::FIELD_MEMORY, text::load_in_words(&row.load, |load| text::memory(load.memory))),
                    (text::FIELD_CPU, text::load_in_words(&row.load, |load| text::cpu(load.cpu))),
                ]);
            }
            let others = snapshot.services.iter().map(|other| &other.status);
            let others = others.filter(|other| other.pid == Some(pid) && other.name != status.name);
            let others: Vec<String> = others.map(|other| other.display_name.to_string()).collect();
            if !others.is_empty() {
                fields.push((text::FIELD_SHARED, others.join("\n")));
            }
        }
        fields.extend(made_by(&service.provenance));
        // One line is enough to say that nothing else can be known.
        if let Loadable::Ready(config) = config {
            fields.extend([
                (text::FIELD_TRIGGERS, service_triggers(config)),
                (text::FIELD_NEEDS, needs(config, snapshot)),
                (text::FIELD_USED_BY, used_by(service, snapshot)),
                (
                    text::FIELD_RECOVERY,
                    text::loadable(&config.recovery, |plan| words::recovery(plan).join("\n")),
                ),
                (text::FIELD_ACCOUNT, or_nothing(&config.account)),
                (text::FIELD_COMMAND, or_nothing(&config.command)),
                (text::FIELD_DESCRIPTION, text::loadable(&config.description, |text| or_nothing(text))),
            ]);
        }
        Self {
            title: status.display_name.to_string(),
            summary: summary(EntryKind::Service, state.label()),
            fields,
            offers: Offers::default(),
        }
    }

    fn task(task: &Task) -> Self {
        let mut fields = vec![
            (text::FIELD_PATH, task.path.to_string()),
            (text::FIELD_STARTS, text::loadable(&task.definition, task_triggers)),
        ];
        if let Loadable::Ready(status) = &task.status {
            fields.extend([
                (text::FIELD_LAST_RUN, text::time_or(status.last_run, text::NEVER)),
                (text::FIELD_LAST_RESULT, last_result(&status.last_result)),
                (text::FIELD_NEXT_RUN, text::time_or(status.next_run, text::NOTHING)),
            ]);
        }
        fields.extend(made_by(&task.provenance));
        if let Loadable::Ready(definition) = &task.definition {
            let actions: Vec<String> = definition.actions.iter().map(words::action).collect();
            fields.push((text::FIELD_DOES, or_nothing(&actions.join("\n"))));
            let mut account = or_nothing(&definition.account);
            if definition.elevated {
                account += ", with administrator rights if it has them";
            }
            fields.push((text::FIELD_ACCOUNT, account));
            fields.push((text::FIELD_AUTHOR, or_nothing(&definition.author)));
            if definition.hidden {
                fields.push((text::FIELD_HIDDEN, text::YES.into()));
            }
            fields.push((text::FIELD_DESCRIPTION, or_nothing(&definition.description)));
        }
        let state = text::loadable(&task.status, |status| task_state(status).label().into());
        Self {
            title: task.path.name().into(),
            summary: summary(EntryKind::Task, &state),
            fields,
            offers: Offers::default(),
        }
    }
}

impl Details {
    fn startup(entry: &StartupEntry) -> Self {
        let place = entry.id.place;
        let mut fields = vec![(text::FIELD_STARTS, text::startup_starts(place).into())];
        match entry.state.ready() {
            Some(StartupState::Off { since: Some(since) }) => {
                fields.push((text::FIELD_OFF_SINCE, since.to_string()));
            }
            Some(StartupState::OnByPolicy | StartupState::OffByPolicy) => {
                fields.push((text::FIELD_STATE, text::BY_POLICY.into()));
            }
            Some(StartupState::Unknown) => fields.push((text::FIELD_STATE, text::STATE_NOT_CLEAR.into())),
            _ => {}
        }
        fields.push((text::FIELD_COMMAND, text::loadable(&entry.runs, |runs| or_nothing(runs))));
        fields.extend(made_by(&entry.provenance));
        fields.push((text::FIELD_WRITTEN_IN, place.written_in().into()));
        if place == StartupPlace::Package {
            fields.push((text::FIELD_NAME_IN_WINDOWS, entry.id.to_string()));
        }
        let state = text::loadable(&entry.state, |state| startup_state(state).label().into());
        Self {
            title: entry.title.to_string(),
            summary: summary(EntryKind::Startup, &state),
            fields,
            offers: Offers::default(),
        }
    }
}

fn summary(kind: EntryKind, state: &str) -> String {
    format!("{}, {}", kind.label(), state.to_lowercase())
}

fn made_by(provenance: &Loadable<Provenance>) -> Vec<(&'static str, String)> {
    let mut fields =
        vec![(text::FIELD_MADE_BY, text::loadable(provenance, |found| words::origin(&found.origin)))];
    if let Some(found) = provenance.ready()
        && !found.file.is_empty()
    {
        fields.push((text::FIELD_FILE, found.file.to_string()));
    }
    fields
}

fn task_triggers(definition: &TaskDefinition) -> String {
    if definition.triggers.is_empty() {
        return words::starts(definition);
    }
    definition.triggers.iter().map(words::trigger).collect::<Vec<_>>().join("\n")
}

fn service_triggers(config: &ServiceConfig) -> String {
    let mut lines: Vec<String> = Vec::new();
    for trigger in &config.triggers {
        let what = if trigger.starts { "Starts" } else { "Stops" };
        let line = format!("{what} when {}", words::service_trigger(trigger.kind));
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    or_nothing(&lines.join("\n"))
}

/// Windows does not distinguish upper and lower case in these names.
fn is_same(a: &ServiceName, b: &ServiceName) -> bool {
    a.0.to_lowercase() == b.0.to_lowercase()
}

fn with_state(service: &Service) -> String {
    let state = service_state(service).label().to_lowercase();
    format!("{} ({state})", service.status.display_name)
}

fn needs(config: &ServiceConfig, snapshot: &Snapshot) -> String {
    let line = |dependency: &Dependency| match dependency {
        Dependency::Group(group) => format!("One service of the group {group}"),
        Dependency::Service(name) => {
            match snapshot.services.iter().find(|service| is_same(&service.status.name, name)) {
                Some(service) => with_state(service),
                None => format!("{name} (not a service: probably a driver)"),
            }
        }
    };
    or_nothing(&config.depends_on.iter().map(line).collect::<Vec<_>>().join("\n"))
}

/// The services that need this one directly.
fn used_by(service: &Service, snapshot: &Snapshot) -> String {
    let needs_it = |other: &Service| {
        let config = other.config.ready()?;
        Some(config.depends_on.iter().any(|dependency| {
            matches!(dependency, Dependency::Service(name) if is_same(name, &service.status.name))
        }))
    };
    let users = snapshot.services.iter().filter(|other| needs_it(other) == Some(true));
    let mut lines: Vec<String> = users.map(|other| with_state(other)).collect();
    if lines.is_empty() {
        lines.push(text::NOTHING.into());
    }
    if snapshot.services.iter().any(|other| other.config.is_pending()) {
        lines.push(text::READING.into());
    }
    match snapshot.services.iter().filter(|other| other.config.is_unreadable()).count() {
        0 => {}
        unreadable => lines.push(text::unreadable_services(unreadable)),
    }
    lines.join("\n")
}

fn or_nothing(value: &str) -> String {
    if value.trim().is_empty() { text::NOTHING.into() } else { value.trim().into() }
}

fn last_result(result: &LastResult) -> String {
    match result {
        LastResult::NeverRun => text::NOTHING.into(),
        LastResult::Success => text::SUCCESS.into(),
        LastResult::Information(problem) | LastResult::Failed(problem) => problem.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::{demo::Demo, model::ServiceName, source::Problem};
    use std::sync::Arc;

    fn value<'a>(details: &'a Details, field: &str) -> Option<&'a str> {
        details.fields.iter().find(|(name, _)| *name == field).map(|(_, value)| value.as_str())
    }

    #[test]
    fn a_startup_app_says_why_its_state_is_so() {
        let snapshot = Demo::new(0, 0, 7).with_startup(33).snapshot();
        for entry in &snapshot.startup {
            let mut entry = StartupEntry::clone(entry);
            let details = |entry: &StartupEntry| {
                let snapshot = Snapshot { startup: vec![Arc::new(entry.clone())], ..Default::default() };
                Details::new(&snapshot, &EntryId::Startup(entry.id.clone()), None).unwrap()
            };
            let shown = details(&entry);
            assert!(value(&shown, text::FIELD_COMMAND).unwrap().contains("helper"));
            assert_eq!(value(&shown, text::FIELD_WRITTEN_IN), Some(entry.id.place.written_in()));
            assert!(shown.offers.possible.is_empty() && shown.offers.refused.is_empty());
            entry.state = Loadable::Ready(StartupState::Unknown);
            let shown = details(&entry);
            assert_eq!(shown.summary, "Startup app, unknown");
            assert_eq!(value(&shown, text::FIELD_STATE), Some(text::STATE_NOT_CLEAR));
            entry.state = Loadable::Denied;
            assert_eq!(details(&entry).summary, "Startup app, access denied");
        }
    }

    #[test]
    fn a_service_that_failed_and_cannot_be_read() {
        let mut service = Service::clone(&Demo::new(1, 0, 1).snapshot().services[0]);
        service.status.state = rsvc_core::model::ServiceState::Stopped;
        service.status.failure = Some(Problem { code: 1053, message: "Too slow.".into() });
        service.config = Loadable::Denied;
        let snapshot = Snapshot { services: vec![Arc::new(service)], ..Default::default() };
        let id = EntryId::Service(ServiceName("DemoSvc1".into()));
        let details = Details::new(&snapshot, &id, None).unwrap();
        assert_eq!(details.summary, "Service, failed");
        assert_eq!(value(&details, text::FIELD_FAILURE), Some("Too slow. (error 1053)"));
        assert_eq!(value(&details, text::FIELD_STARTS), Some(text::DENIED));
        assert_eq!(value(&details, text::FIELD_COMMAND), None);
        assert_eq!(details.offers.possible, []);
        assert_eq!(details.offers.refused, [change::Refusal::NotKnown]);
    }

    #[test]
    fn services_that_need_each_other() {
        let mut snapshot = Demo::new(4, 0, 1).snapshot();
        let mut change = |ix: usize, change: &dyn Fn(&mut Service)| {
            change(Arc::make_mut(&mut snapshot.services[ix]));
        };
        for (ix, name) in ["Base", "User", "Other", "Secret"].into_iter().enumerate() {
            change(ix, &|service| {
                service.status.display_name = name.into();
                service.status.state = rsvc_core::model::ServiceState::Running;
                service.status.pid = Some(if ix < 2 { 10 } else { 20 + ix as u32 });
            });
        }
        change(1, &|service| {
            let Loadable::Ready(config) = &mut service.config else { panic!() };
            config.depends_on = vec![
                Dependency::Service(ServiceName("DEMOSVC1".into())),
                Dependency::Service(ServiceName("Tcpip".into())),
                Dependency::Group("Net".into()),
            ];
        });
        change(3, &|service| service.config = Loadable::Denied);
        let mut rows = rsvc_core::row::Rows::default();
        rows.update(&snapshot);
        let details = |ix: usize| {
            let row = &rows.list()[ix];
            Details::new(&snapshot, &row.id, Some(row)).unwrap()
        };
        let (base, user) = (details(0), details(1));
        assert_eq!(
            value(&user, text::FIELD_NEEDS).unwrap().lines().collect::<Vec<_>>(),
            ["Base (running)", "Tcpip (not a service: probably a driver)", "One service of the group Net"]
        );
        assert_eq!(value(&base, text::FIELD_NEEDS), Some(text::NOTHING));
        assert_eq!(
            value(&base, text::FIELD_USED_BY),
            Some("User (running)\nNot known for 1 service that could not be read")
        );
        assert_eq!(value(&base, text::FIELD_SHARED), Some("User"));
        assert_eq!(value(&details(2), text::FIELD_SHARED), None);
    }

    #[test]
    fn a_task_and_an_entry_that_is_gone() {
        let snapshot = Demo::new(0, 1, 1).snapshot();
        let id = EntryId::Task(snapshot.tasks[0].path.clone());
        let details = Details::new(&snapshot, &id, None).unwrap();
        assert_eq!(value(&details, text::FIELD_LAST_RUN).map(|time| &time[..8]), Some("2026-12-"));
        assert_eq!(value(&details, text::FIELD_NEXT_RUN), Some(text::NOTHING));
        assert_eq!(value(&details, text::FIELD_DOES), Some(r"C:\Example\task.exe /run"));
        assert!(value(&details, text::FIELD_MADE_BY).is_some_and(|text| !text.is_empty()));
        assert!(Details::new(&Snapshot::default(), &id, None).is_none());
    }
}
