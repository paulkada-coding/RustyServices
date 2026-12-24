//! What the side panel says about the selected entry.

use crate::text;
use rsvc_core::{
    model::{LastResult, Loadable, Service, Snapshot, Task},
    row::{EntryId, EntryKind, service_state, start_text, task_state, triggers_text},
    time::LocalTime,
};

pub struct Details {
    pub title: String,
    /// "Service, running".
    pub summary: String,
    /// Name and value of each field.
    pub fields: Vec<(&'static str, String)>,
}

impl Details {
    /// `None` if the entry does not exist any more.
    pub fn new(snapshot: &Snapshot, id: &EntryId) -> Option<Self> {
        match id {
            EntryId::Service(name) => snapshot
                .services
                .iter()
                .find(|service| service.status.name == *name)
                .map(|service| Self::service(service)),
            EntryId::Task(path) => {
                snapshot.tasks.iter().find(|task| task.path == *path).map(|task| Self::task(task))
            }
        }
    }

    fn service(service: &Service) -> Self {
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
                text::loadable(config, |config| start_text(config.start_type, config.trigger_start).into()),
            ),
            (text::FIELD_PID, status.pid.map_or_else(|| text::NOTHING.into(), |pid| pid.to_string())),
        ]);
        // One line is enough to say that nothing else can be known.
        if let Loadable::Ready(config) = config {
            fields.extend([
                (text::FIELD_ACCOUNT, or_nothing(&config.account)),
                (text::FIELD_COMMAND, or_nothing(&config.command)),
                (text::FIELD_DESCRIPTION, text::loadable(&config.description, |text| or_nothing(text))),
            ]);
        }
        Self {
            title: status.display_name.to_string(),
            summary: summary(EntryKind::Service, state.label()),
            fields,
        }
    }

    fn task(task: &Task) -> Self {
        let mut fields = vec![
            (text::FIELD_PATH, task.path.to_string()),
            (text::FIELD_STARTS, text::loadable(&task.definition, triggers_text)),
        ];
        if let Loadable::Ready(status) = &task.status {
            fields.extend([
                (text::FIELD_LAST_RUN, time_or(status.last_run, text::NEVER)),
                (text::FIELD_LAST_RESULT, last_result(&status.last_result)),
                (text::FIELD_NEXT_RUN, time_or(status.next_run, text::NOTHING)),
            ]);
        }
        if let Loadable::Ready(definition) = &task.definition {
            fields.push((text::FIELD_AUTHOR, or_nothing(&definition.author)));
            if definition.hidden {
                fields.push((text::FIELD_HIDDEN, text::YES.into()));
            }
            fields.push((text::FIELD_DESCRIPTION, or_nothing(&definition.description)));
        }
        let state = text::loadable(&task.status, |status| task_state(status).label().into());
        Self { title: task.path.name().into(), summary: summary(EntryKind::Task, &state), fields }
    }
}

fn summary(kind: EntryKind, state: &str) -> String {
    format!("{}, {}", kind.label(), state.to_lowercase())
}

fn or_nothing(value: &str) -> String {
    if value.trim().is_empty() { text::NOTHING.into() } else { value.trim().into() }
}

fn time_or(time: Option<LocalTime>, otherwise: &str) -> String {
    time.map_or_else(|| otherwise.into(), |time| time.to_string())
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
    fn a_service_that_failed_and_cannot_be_read() {
        let mut service = Service::clone(&Demo::new(1, 0, 1).snapshot().services[0]);
        service.status.state = rsvc_core::model::ServiceState::Stopped;
        service.status.failure = Some(Problem { code: 1053, message: "Too slow.".into() });
        service.config = Loadable::Denied;
        let snapshot = Snapshot { services: vec![Arc::new(service)], ..Default::default() };
        let id = EntryId::Service(ServiceName("DemoSvc1".into()));
        let details = Details::new(&snapshot, &id).unwrap();
        assert_eq!(details.summary, "Service, failed");
        assert_eq!(value(&details, text::FIELD_FAILURE), Some("Too slow. (error 1053)"));
        assert_eq!(value(&details, text::FIELD_STARTS), Some(text::DENIED));
        assert_eq!(value(&details, text::FIELD_COMMAND), None);
    }

    #[test]
    fn a_task_and_an_entry_that_is_gone() {
        let snapshot = Demo::new(0, 1, 1).snapshot();
        let id = EntryId::Task(snapshot.tasks[0].path.clone());
        let details = Details::new(&snapshot, &id).unwrap();
        assert_eq!(value(&details, text::FIELD_LAST_RUN).map(|time| &time[..8]), Some("2026-12-"));
        assert_eq!(value(&details, text::FIELD_NEXT_RUN), Some(text::NOTHING));
        assert!(Details::new(&Snapshot::default(), &id).is_none());
    }
}
