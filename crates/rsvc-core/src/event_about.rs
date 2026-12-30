//! What of this app the events of a log are about: the history of a task, or what the service manager wrote about a
//! service. One of the conditions of a [`Filter`](crate::event_filter::Filter).

use crate::{
    event_filter::xpath_literal,
    logs::{LogName, TASK_HISTORY},
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum About {
    /// Its path.
    Task(Arc<str>),
    Service {
        name: Arc<str>,
        /// Only if no other service has the same: some events have only this one.
        display_name: Option<Arc<str>>,
    },
}

impl About {
    /// The log where Windows writes it.
    pub fn log(&self) -> LogName {
        LogName(match self {
            Self::Task(_) => TASK_HISTORY.into(),
            Self::Service { .. } => "System".into(),
        })
    }

    /// Who writes these events, when others write in the same log. A false event of another program is not taken.
    pub(crate) fn source(&self) -> Option<&'static str> {
        match self {
            Self::Task(_) => None,
            Self::Service { .. } => Some("Service Control Manager"),
        }
    }

    /// The condition on the values of an event. The names go between quotes, so they cannot change the question; Windows does not
    /// tell capital letters from small ones. The error says why it cannot be written.
    pub(crate) fn condition(&self) -> Result<String, String> {
        Ok(match self {
            Self::Task(path) => {
                let path = xpath_literal(path)?;
                format!("EventData[Data[@Name='TaskName']={path} or Data[@Name='TaskPath']={path}]")
            }
            Self::Service { name, display_name } => {
                let other = display_name.as_ref().filter(|other| other != &name);
                let names: Result<Vec<_>, _> =
                    std::iter::once(name).chain(other).map(|name| xpath_literal(name)).collect();
                let names: Vec<_> = names?.iter().map(|name| format!("Data={name}")).collect();
                format!("EventData[{}]", names.join(" or "))
            }
        })
    }

    /// The question that finds these events in their log, by itself.
    pub fn question(&self) -> Result<String, String> {
        let condition = self.condition()?;
        Ok(match self.source() {
            Some(source) => format!("*[System[Provider[@Name='{source}']] and {condition}]"),
            None => format!("*[{condition}]"),
        })
    }

    /// "task \Example\Backup".
    pub fn words(&self) -> String {
        match self {
            Self::Task(path) => format!("task {path}"),
            Self::Service { name, display_name: None } => format!("service {name}"),
            Self::Service { display_name: Some(name), .. } => format!("service {name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_filter::{EventIds, Filter, FilterLevel};

    fn service(name: &str, display_name: Option<&str>) -> About {
        About::Service { name: name.into(), display_name: display_name.map(Into::into) }
    }

    fn xml(about: About) -> String {
        let log = about.log();
        Filter { about: Some(about), ..Default::default() }.to_xml(&log)
    }

    #[test]
    fn the_history_of_a_task_is_every_event_that_names_it() {
        let xml = xml(About::Task(r"\Bob's & Ann's".into()));
        assert!(xml.contains("Path=\"Microsoft-Windows-TaskScheduler/Operational\""), "{xml}");
        let path = "\"\\Bob's &amp; Ann's\"";
        let wanted = format!("*[EventData[Data[@Name='TaskName']={path} or Data[@Name='TaskPath']={path}]]");
        assert!(xml.contains(&wanted), "{xml}");
    }

    #[test]
    fn a_service_is_looked_for_by_both_names_and_only_from_its_manager() {
        let both = xml(service("Spooler", Some("Print Spooler")));
        let from = "*[System[Provider[@Name='Service Control Manager']] and ";
        assert!(
            both.contains(&format!("{from}EventData[Data='Spooler' or Data='Print Spooler']]")),
            "{both}"
        );
        for once in [service("Example", None), service("Example", Some("Example"))] {
            assert!(xml(once).contains(&format!("{from}EventData[Data='Example']]")));
        }
    }

    #[test]
    fn it_goes_together_with_the_other_fields() {
        let filter = Filter {
            about: Some(service("Example", None)),
            levels: vec![FilterLevel::Error],
            event_ids: EventIds::parse("-7036").unwrap(),
            ..Default::default()
        };
        let xml = filter.to_xml(&LogName("System".into()));
        let select = "*[System[Provider[@Name='Service Control Manager'] and (Level=2)] and EventData[Data='Example']]";
        assert!(xml.contains(select), "{xml}");
        assert!(xml.contains("<Suppress"));
        assert!(!filter.is_empty());
        assert!(filter.summary().starts_with("service Example; Error"), "{}", filter.summary());
    }

    #[test]
    fn a_name_that_cannot_be_written_is_refused_not_left_out() {
        for about in [service("a'b\"c", None), service("a", Some("b\u{7}")), About::Task("\\'\"".into())] {
            let filter = Filter { about: Some(about.clone()), ..Default::default() };
            let result = filter.to_xml_resolved(&about.log(), |time| time, |user| Ok(user.into()));
            assert!(result.is_err(), "{about:?}");
        }
        let trick = xml(service("x'] or *[y", None));
        assert!(trick.contains("Data=\"x'] or *[y\""), "{trick}");
    }
}
