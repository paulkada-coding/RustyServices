//! What can be done with an entry. The same choices are in the details and in the menu of the right mouse button, always in
//! the same places: those that are not possible now are switched off, not missing.

use crate::{icons, text};
use gpui_kit::component::{
    Icon, Side,
    menu::{PopupMenu, PopupMenuItem},
};
use gpui_kit::{App, Window, assets};
use rsvc_core::{
    change::{self, Change, Offers, START_TYPES},
    model::{Snapshot, StartType},
    row::{EntryId, start_text},
};
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Shows its preview.
    Change(Change),
    /// All that can be chosen about it, in a window of its own.
    Properties,
    CopyName,
    /// Of the file that was checked.
    OpenFolder,
    OpenConsole,
}

/// Does what the user has chosen.
pub type Actor = Rc<dyn Fn(Action, &mut Window, &mut App)>;

pub struct Actions {
    /// Each with whether it is possible.
    pub main: Vec<(Change, bool)>,
    /// None if none is possible.
    pub start_types: Vec<(StartType, bool)>,
    /// The present one, if known.
    pub start_type: Option<StartType>,
    /// `None`: this kind has none.
    pub properties: Option<bool>,
    /// Whether the folder of its file can be opened. `None`: it is not offered for this kind.
    pub folder: Option<bool>,
}

/// The file of a startup app, if it is there.
pub fn file_of(snapshot: &Snapshot, entry: &EntryId) -> Option<Arc<str>> {
    let EntryId::Startup(id) = entry else { return None };
    let entry = snapshot.startup.iter().find(|entry| entry.id == *id)?;
    let file = &entry.provenance.ready()?.file;
    (!file.is_empty()).then(|| file.clone())
}

impl Actions {
    pub fn new(snapshot: &Snapshot, entry: &EntryId, offers: &Offers) -> Self {
        let is_possible = |change: &Change| offers.possible.contains(change);
        let with_state = |change: Change| {
            let possible = is_possible(&change);
            (change, possible)
        };
        let name = match entry {
            EntryId::Service(name) => name,
            EntryId::Task(_) => {
                let switch =
                    if is_possible(&Change::EnableTask) { Change::EnableTask } else { Change::DisableTask };
                let main = [Change::RunTask, Change::StopTask, switch, Change::DeleteTask];
                return Self {
                    main: main.map(with_state).into(),
                    start_types: Vec::new(),
                    start_type: None,
                    properties: Some(offers.edit),
                    folder: None,
                };
            }
            // The tab "Event logs" offers what can be done with a log.
            EntryId::Log(_) => {
                return Self {
                    main: Vec::new(),
                    start_types: Vec::new(),
                    start_type: None,
                    properties: None,
                    folder: None,
                };
            }
            EntryId::Startup(_) => {
                let switch = if is_possible(&Change::TurnOn) { Change::TurnOn } else { Change::TurnOff };
                return Self {
                    main: vec![with_state(switch)],
                    start_types: Vec::new(),
                    start_type: None,
                    properties: None,
                    folder: Some(file_of(snapshot, entry).is_some()),
                };
            }
        };
        let start_types = START_TYPES.map(|to| (to, is_possible(&Change::SetStartType(to))));
        let any = start_types.iter().any(|(_, possible)| *possible);
        let service = snapshot.services.iter().find(|service| service.status.name == *name);
        Self {
            main: [Change::Start, Change::Stop, Change::Restart].map(with_state).into(),
            start_types: if any { start_types.into() } else { Vec::new() },
            start_type: service.and_then(|service| service.config.ready()).map(|config| config.start_type),
            properties: Some(any || offers.on_failure),
            folder: None,
        }
    }
}

/// What shows all that can be chosen about an entry: its name, that name with the keys, and the icon.
pub fn properties_of(entry: &EntryId) -> (&'static str, &'static str, assets::IconName) {
    match entry {
        EntryId::Service(_) => (text::PROPERTIES, text::PROPERTIES_HINT, icons::PROPERTIES),
        // The startup apps have nothing of this, and the logs have their own.
        EntryId::Task(_) | EntryId::Startup(_) | EntryId::Log(_) => {
            (text::EDIT, text::EDIT_HINT, icons::EDIT)
        }
    }
}

/// Fills the menu of an entry.
pub fn menu(snapshot: &Snapshot, entry: &EntryId, menu: PopupMenu, act: Actor) -> PopupMenu {
    let actions = Actions::new(snapshot, entry, &change::offers(snapshot, entry));
    let item = |label: &'static str, icon, action: Action| {
        let act = act.clone();
        PopupMenuItem::new(label)
            .icon(Icon::new(icon))
            .on_click(move |_, window, cx| act(action.clone(), window, cx))
    };
    let menu = actions.main.into_iter().fold(menu, |menu, (change, possible)| {
        let (label, icon) = (change.label(), icons::change(&change));
        menu.item(item(label, icon, Action::Change(change)).disabled(!possible))
    });
    let menu = if actions.start_types.is_empty() {
        menu
    } else {
        // On the left there are the icons.
        let menu = menu.check_side(Side::Right).separator().label(text::START_TYPE);
        actions.start_types.into_iter().fold(menu, |menu, (to, possible)| {
            let action = Action::Change(Change::SetStartType(to));
            let item = item(start_text(to, false), icons::start_type(to), action);
            menu.item(item.checked(actions.start_type == Some(to)).disabled(!possible))
        })
    };
    let copy = match entry {
        EntryId::Service(_) => text::COPY_SERVICE,
        EntryId::Task(_) => text::COPY_TASK,
        EntryId::Startup(_) => text::COPY_STARTUP,
        EntryId::Log(_) => text::COPY_LOG,
    };
    let menu = menu.separator().item(item(copy, icons::COPY, Action::CopyName));
    let menu = match actions.folder {
        Some(possible) => {
            menu.item(item(text::OPEN_FOLDER, icons::FOLDER, Action::OpenFolder).disabled(!possible))
        }
        None => menu,
    };
    let menu = menu.item(item(
        text::open_windows(entry.kind().unwrap_or_default()),
        icons::OPEN_OUTSIDE,
        Action::OpenConsole,
    ));
    let Some(possible) = actions.properties else { return menu };
    let (label, _, icon) = properties_of(entry);
    menu.separator().item(item(label, icon, Action::Properties).disabled(!possible))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::demo::Demo;

    #[test]
    fn the_same_places_for_every_entry() {
        let snapshot = Demo::new(60, 40, 2026).with_startup(22).snapshot();
        let services = snapshot.services.iter().map(|it| EntryId::Service(it.status.name.clone()));
        let tasks = snapshot.tasks.iter().map(|it| EntryId::Task(it.path.clone()));
        let startup = snapshot.startup.iter().map(|it| EntryId::Startup(it.id.clone()));
        for entry in services.chain(tasks).chain(startup) {
            let offers = change::offers(&snapshot, &entry);
            let actions = Actions::new(&snapshot, &entry, &offers);
            let places = match entry {
                EntryId::Service(_) => 3,
                EntryId::Task(_) => 4,
                EntryId::Startup(_) => 1,
                EntryId::Log(_) => 0,
            };
            assert_eq!(actions.main.len(), places, "{entry:?}");
            let main = actions.main.into_iter().filter(|(_, possible)| *possible).map(|(change, _)| change);
            let types = actions.start_types.into_iter().filter(|(_, possible)| *possible);
            let shown: Vec<Change> = main.chain(types.map(|(to, _)| Change::SetStartType(to))).collect();
            assert_eq!(shown.len(), offers.possible.len(), "{entry:?}: nothing possible is left out");
            assert!(shown.iter().all(|change| offers.possible.contains(change)));
        }
    }
}
