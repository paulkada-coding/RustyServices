//! The names and the descriptions of the services in English, on a Windows in another language.

use crate::model::{Loadable, Service, ServiceName, Snapshot};
use std::{collections::HashMap, sync::Arc};

/// A text of a service, in English.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum InEnglish {
    /// Who made the service wrote it once, in whatever language: there is nothing else to show.
    #[default]
    OnlyOne,
    Found(Arc<str>),
    /// It has a text for each language, but the English one is not on this PC.
    Missing,
}

impl InEnglish {
    fn found(&self) -> Option<&Arc<str>> {
        if let Self::Found(text) = self { Some(text) } else { None }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct English {
    pub name: InEnglish,
    pub description: InEnglish,
    /// The name that Windows uses, when the English one is in its place.
    pub replaced: Option<Arc<str>>,
}

impl Service {
    fn english(&self) -> Option<&English> {
        self.config.ready().map(|config| &*config.english)
    }

    /// The name in the language of Windows, which is also the one in its logs.
    pub fn windows_name(&self) -> &Arc<str> {
        self.english().and_then(|english| english.replaced.as_ref()).unwrap_or(&self.status.display_name)
    }

    /// The name that is not shown, so that a search finds the service with both.
    pub fn other_name(&self) -> Option<Arc<str>> {
        let english = self.english()?;
        english.replaced.clone().or_else(|| self.english_name())
    }

    fn english_name(&self) -> Option<Arc<str>> {
        let name = self.english()?.name.found()?;
        // Windows adds the user to the name of the copies that it makes for them.
        let suffix = self.status.name.0.rfind('_').map(|at| &self.status.name.0[at..]);
        let suffix = suffix.filter(|suffix| {
            self.status.is_user_copy && self.status.display_name.ends_with(suffix) && !name.ends_with(suffix)
        });
        Some(suffix.map_or_else(|| name.clone(), |suffix| format!("{name}{suffix}").into()))
    }

    /// `None`: it would be the same.
    fn in_english(&self) -> Option<Self> {
        let config = self.config.ready()?;
        let name = self.english_name().filter(|name| *name != self.status.display_name);
        let description = config.english.description.found();
        let description =
            description.filter(|text| config.description.ready().is_none_or(|now| **now != ***text));
        if name.is_none() && description.is_none() {
            return None;
        }
        let mut config = config.clone();
        if let Some(description) = description {
            config.description = Loadable::Ready(description.to_string());
        }
        let mut status = self.status.clone();
        if let Some(name) = name {
            config.english.replaced = Some(std::mem::replace(&mut status.display_name, name));
        }
        Some(Self { status, config: Loadable::Ready(config), provenance: self.provenance.clone() })
    }

    fn lacks_english(&self) -> bool {
        let missing = |text: &InEnglish| *text == InEnglish::Missing;
        self.english().is_some_and(|english| missing(&english.name) || missing(&english.description))
    }
}

/// Puts the English texts in place of those of Windows. An entry that has not changed stays the same one, so the list
/// does not make its row again.
#[derive(Default)]
pub struct EnglishServices {
    /// As it arrived, and in English.
    made: HashMap<ServiceName, (Arc<Service>, Option<Arc<Service>>)>,
}

impl EnglishServices {
    pub fn update(&mut self, snapshot: &Snapshot) {
        let mut before = std::mem::take(&mut self.made);
        let made = snapshot.services.iter().map(|service| {
            let name = service.status.name.clone();
            let made = match before.remove(&name) {
                Some(made) if Arc::ptr_eq(&made.0, service) => made,
                _ => (service.clone(), service.in_english().map(Arc::new)),
            };
            (name, made)
        });
        self.made = made.collect();
    }

    pub fn apply(&self, snapshot: &mut Snapshot) {
        for service in &mut snapshot.services {
            if let Some((_, Some(english))) = self.made.get(&service.status.name) {
                *service = english.clone();
            }
        }
    }

    /// Whether anything would change.
    pub fn has_any(&self) -> bool {
        self.made.values().any(|(_, english)| english.is_some())
    }

    /// How many have an English text that is not on this PC.
    pub fn missing(&self) -> usize {
        self.made.values().filter(|(service, _)| service.lacks_english()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::Demo;

    fn found(text: &str) -> InEnglish {
        InEnglish::Found(text.into())
    }

    fn snapshot() -> Snapshot {
        let mut snapshot = Demo::new(3, 0, 1).snapshot();
        let texts = [
            English { name: found("Print Spooler"), description: found("Prints."), replaced: None },
            English { name: InEnglish::Missing, ..Default::default() },
            English::default(),
        ];
        for (service, english) in snapshot.services.iter_mut().zip(texts) {
            let service = Arc::make_mut(service);
            service.status.display_name = "Spooler di stampa".into();
            let Loadable::Ready(config) = &mut service.config else { panic!() };
            *config.english = english;
        }
        snapshot
    }

    #[test]
    fn only_what_has_an_english_text_changes() {
        let arrived = snapshot();
        let mut english = EnglishServices::default();
        english.update(&arrived);
        assert!(english.has_any());
        assert_eq!(english.missing(), 1);

        let mut shown = arrived.clone();
        english.apply(&mut shown);
        let first = &shown.services[0];
        assert_eq!(&*first.status.display_name, "Print Spooler");
        assert_eq!(first.config.ready().unwrap().description, Loadable::Ready("Prints.".into()));
        assert_eq!(&**first.windows_name(), "Spooler di stampa");
        assert_eq!(first.other_name().as_deref(), Some("Spooler di stampa"));
        assert_eq!(arrived.services[0].other_name().as_deref(), Some("Print Spooler"));
        for ix in [1, 2] {
            assert!(Arc::ptr_eq(&shown.services[ix], &arrived.services[ix]));
        }

        // Nothing is made twice.
        english.update(&arrived);
        let mut again = arrived.clone();
        english.apply(&mut again);
        assert!(Arc::ptr_eq(&again.services[0], first));
    }

    #[test]
    fn copies_for_a_user_keep_the_user_in_the_name() {
        let mut service = Service::clone(&snapshot().services[0]);
        service.status.name = ServiceName("Spooler_ac74".into());
        service.status.display_name = "Spooler di stampa_ac74".into();
        service.status.is_user_copy = true;
        assert_eq!(&*service.in_english().unwrap().status.display_name, "Print Spooler_ac74");
    }

    #[test]
    fn on_an_english_windows_there_is_nothing_to_do() {
        let mut service = Service::clone(&snapshot().services[0]);
        service.status.display_name = "Print Spooler".into();
        let Loadable::Ready(config) = &mut service.config else { panic!() };
        config.description = Loadable::Ready("Prints.".into());
        assert_eq!(service.in_english(), None);
    }
}
