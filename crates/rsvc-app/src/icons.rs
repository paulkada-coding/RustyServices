//! The icons, from Lucide except one: thin lines in the colour of the text. The same thing has the same icon everywhere.

use gpui_kit::{
    AssetSource, Result, SharedString,
    assets::{self, IconName, icon_assets},
    component::Icon,
};
use rsvc_core::{
    account::AccountKind,
    change::Change,
    event_filter::FilterLevel,
    model::{RecoveryAction, StartType},
    outline::{Section, View},
    row::EntryKind,
    task_draft::RunAs,
    view::Filter,
};
use std::borrow::Cow;

// Those that the widgets do not have already.
icon_assets!(
    Extra,
    [
        FileInput,
        FileOutput,
        FolderPlus,
        FolderArchive,
        Import,
        Languages,
        ListPlus,
        Tag,
        Binary,
        WholeWord,
        ArrowUpToLine,
        Activity,
        AppWindow,
        ArrowLeft,
        ArrowRight,
        CalendarClock,
        ChartColumn,
        CircleCheck,
        CircleX,
        Columns3,
        Group,
        MessageSquareText,
        OctagonAlert,
        ChevronsLeft,
        ChevronsRight,
        Boxes,
        CalendarDays,
        Hash,
        Tags,
        Bug,
        Forward,
        Maximize2,
        Wrench,
        Pause,
        FileText,
        Database,
        Hand,
        FileX,
        FolderOpen,
        Funnel,
        KeyRound,
        Link,
        List,
        ListTree,
        Lock,
        LogIn,
        Monitor,
        Pencil,
        Power,
        RotateCcwClock,
        Rows3,
        Save,
        ServerCog,
        Shield,
        ShieldCheck,
        SlidersHorizontal,
        Terminal,
        Timer,
        Trash,
        User,
        Zap,
    ]
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Extra.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok([assets::Assets.list(path)?, Extra.list(path)?].concat())
    }
}

pub const AUDIT_FAILURE: IconName = IconName::Lock;
pub const AUDIT_SUCCESS: IconName = IconName::KeyRound;
pub const COLUMNS: IconName = IconName::Columns3;
pub const BACK: IconName = IconName::ArrowLeft;
pub const COPY: IconName = IconName::Copy;
pub const GROUP: IconName = IconName::Group;
pub const HIDE_TREE: IconName = IconName::ChevronsLeft;
pub const SHOW_TREE: IconName = IconName::ChevronsRight;
pub const ENLARGE: IconName = IconName::Maximize2;
pub const DIRECT_LOGS: IconName = IconName::Bug;
pub const APP_LOGS: IconName = IconName::Boxes;
pub const LOGGED: IconName = IconName::CalendarDays;
pub const SOURCES: IconName = IconName::Boxes;
pub const CATEGORIES: IconName = IconName::Hash;
pub const KEYWORDS: IconName = IconName::Tags;
pub const USER: IconName = IconName::User;
pub const COMPUTER: IconName = IconName::Monitor;
/// The logs of Windows, for the narrow column that takes the place of their list.
pub const WINDOWS_LOGS: [(&str, IconName); 5] = [
    ("Application", IconName::AppWindow),
    ("Security", IconName::Shield),
    ("Setup", IconName::Wrench),
    ("System", IconName::Monitor),
    ("ForwardedEvents", IconName::Forward),
];
pub const PAUSE: IconName = IconName::Pause;
pub const PLAY: IconName = IconName::Play;
pub const DELETE: IconName = IconName::Trash;
pub const EDIT: IconName = IconName::Pencil;
pub const EVENT_LOGS: IconName = IconName::FileText;
pub const FORWARD: IconName = IconName::ArrowRight;
pub const HISTORY: IconName = IconName::RotateCcwClock;
pub const FILTER: IconName = IconName::Funnel;
pub const FOLDER: IconName = IconName::FolderOpen;
pub const LINK: IconName = IconName::Link;
pub const LOCK: IconName = IconName::Lock;
pub const NEW: IconName = IconName::Plus;
pub const OPEN_OUTSIDE: IconName = IconName::ExternalLink;
pub const PROPERTIES: IconName = IconName::SlidersHorizontal;
pub const SAVE: IconName = IconName::Save;
pub const SUMMARY: IconName = IconName::ChartColumn;
pub const VIEW: IconName = IconName::List;
/// A task that starts when an event happens again.
pub const NEW_TASK_ON_EVENT: IconName = IconName::CalendarClock;
pub const NEW_VIEW: IconName = IconName::ListPlus;
pub const IMPORT_VIEW: IconName = IconName::Import;
pub const OPEN_LOG_FILE: IconName = IconName::FileInput;
pub const NEW_FOLDER: IconName = IconName::FolderPlus;
pub const ENGLISH: IconName = IconName::Languages;
pub const NEW_LOG_FOLDER: IconName = IconName::FolderArchive;
pub const EXPORT: IconName = IconName::FileOutput;
pub const PERMISSIONS: IconName = IconName::Shield;
pub const SAVED_LOG: IconName = IconName::FileText;
pub const MORE: IconName = IconName::Ellipsis;
pub const SETTINGS: IconName = IconName::Settings;
pub const REGISTRY: IconName = IconName::Database;
pub const REGISTRY_KEY: IconName = IconName::Folder;
pub const VALUE_NAMES: IconName = IconName::Tag;
pub const VALUE_DATA: IconName = IconName::Binary;
pub const WHOLE_TEXT: IconName = IconName::WholeWord;
pub const FROM_START: IconName = IconName::ArrowUpToLine;
pub const REGISTRY_KEY_OPEN: IconName = IconName::FolderOpen;

/// The four squares of Windows 11, crossed out. No collection of icons has it.
pub fn hide_windows() -> Icon {
    Icon::default().data(include_bytes!("../../../assets/hide-windows.svg"))
}

pub fn kind(kind: EntryKind) -> IconName {
    match kind {
        EntryKind::Service => IconName::ServerCog,
        EntryKind::Task => IconName::CalendarClock,
        EntryKind::Startup => IconName::LogIn,
    }
}

pub fn section(section: Section) -> IconName {
    match section {
        Section::Services => kind(EntryKind::Service),
        Section::Tasks => kind(EntryKind::Task),
        Section::Startup => kind(EntryKind::Startup),
        Section::WindowsServices | Section::WindowsTasks | Section::WindowsStartup => IconName::AppWindow,
    }
}

pub fn view(view: View) -> IconName {
    match view {
        View::Sections => IconName::Rows3,
        View::List => IconName::List,
        View::Tree => IconName::ListTree,
    }
}

pub fn level(level: FilterLevel) -> IconName {
    match level {
        FilterLevel::Critical => IconName::OctagonAlert,
        FilterLevel::Error => IconName::CircleX,
        FilterLevel::Warning => IconName::TriangleAlert,
        FilterLevel::Information => IconName::Info,
        FilterLevel::Verbose => IconName::MessageSquareText,
    }
}

pub fn filter(filter: Filter) -> IconName {
    match filter {
        Filter::Running => IconName::Activity,
        Filter::Automatic => IconName::Zap,
        Filter::Failed => IconName::TriangleAlert,
        Filter::Disabled => IconName::Ban,
        Filter::Missing => IconName::FileX,
    }
}

pub fn change(change: &Change) -> IconName {
    match change {
        Change::Start | Change::RunTask => IconName::Play,
        Change::Stop | Change::StopTask => IconName::Square,
        Change::Restart => IconName::RotateCw,
        Change::SetStartType(to) => start_type(*to),
        Change::SetOnFailure(_) => PROPERTIES,
        Change::SetAccount(_) => IconName::User,
        Change::EnableTask | Change::TurnOn => IconName::CircleCheck,
        Change::DisableTask | Change::TurnOff => IconName::Ban,
        Change::CreateTask(_) => NEW,
        Change::EditTask(_) => EDIT,
        Change::SetLog(_) => PROPERTIES,
        Change::ClearLog => DELETE,
        Change::DeleteTask => DELETE,
        Change::RestoreTask(_) => IconName::Undo2,
    }
}

pub fn start_type(start_type: StartType) -> IconName {
    match start_type {
        StartType::Automatic | StartType::Boot | StartType::System => IconName::Zap,
        StartType::AutomaticDelayed => IconName::Timer,
        StartType::Manual => IconName::Hand,
        StartType::Disabled => IconName::Ban,
        StartType::Unknown => IconName::Info,
    }
}

pub fn account(kind: AccountKind) -> IconName {
    match kind {
        AccountKind::System => IconName::Shield,
        AccountKind::LocalService => IconName::Monitor,
        AccountKind::NetworkService => IconName::Network,
        AccountKind::Own => IconName::KeyRound,
        AccountKind::User => IconName::User,
    }
}

/// The same as for the services, where it is the same account.
pub fn run_as(run_as: RunAs) -> IconName {
    match run_as {
        RunAs::Me => account(AccountKind::User),
        RunAs::MeWithFullRights => IconName::ShieldCheck,
        RunAs::System => account(AccountKind::System),
        RunAs::LocalService => account(AccountKind::LocalService),
        RunAs::NetworkService => account(AccountKind::NetworkService),
    }
}

/// Whether changes can be made without the permission prompt.
pub fn access(has_rights: bool) -> IconName {
    if has_rights { IconName::ShieldCheck } else { IconName::Shield }
}

pub fn recovery(action: RecoveryAction) -> IconName {
    match action {
        RecoveryAction::Nothing => IconName::Minus,
        RecoveryAction::Restart | RecoveryAction::OwnRestart => IconName::RotateCw,
        RecoveryAction::RestartPc => IconName::Power,
        RecoveryAction::RunCommand => IconName::Terminal,
        RecoveryAction::Unknown => IconName::Info,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::change::START_TYPES;

    /// One that is not in the program would leave an empty place, without any error.
    #[test]
    fn every_icon_is_in_the_program() {
        let mut icons = vec![
            BACK,
            COPY,
            DELETE,
            EDIT,
            EVENT_LOGS,
            FILTER,
            FOLDER,
            FORWARD,
            HISTORY,
            LINK,
            LOCK,
            NEW,
            OPEN_OUTSIDE,
            PROPERTIES,
            SETTINGS,
            REGISTRY,
            REGISTRY_KEY,
            REGISTRY_KEY_OPEN,
            VALUE_NAMES,
            VALUE_DATA,
            WHOLE_TEXT,
            FROM_START,
        ];
        icons.extend(EntryKind::ALL.map(kind));
        icons.extend(Section::ALL.map(section));
        icons.extend(View::ALL.map(view));
        icons.extend(Filter::ALL.map(filter));
        icons.extend(FilterLevel::ALL.map(level));
        icons.extend([
            HIDE_TREE,
            SHOW_TREE,
            ENLARGE,
            DIRECT_LOGS,
            APP_LOGS,
            LOGGED,
            CATEGORIES,
            KEYWORDS,
            USER,
            COMPUTER,
        ]);
        icons.extend(WINDOWS_LOGS.map(|(_, icon)| icon));
        icons.extend([EXPORT, PERMISSIONS]);
        icons.extend([NEW_VIEW, IMPORT_VIEW, OPEN_LOG_FILE, NEW_FOLDER, NEW_LOG_FOLDER]);
        icons.extend([SUMMARY, VIEW, SAVED_LOG, MORE, SAVE]);
        icons.extend([AUDIT_FAILURE, AUDIT_SUCCESS, COLUMNS, GROUP, PAUSE, PLAY]);
        icons.extend(AccountKind::ALL.map(account));
        icons.extend(RunAs::ALL.map(run_as));
        icons.extend([true, false].map(access));
        icons.extend(START_TYPES.map(start_type));
        icons.push(start_type(StartType::Unknown));
        use RecoveryAction::*;
        icons.extend([Nothing, Restart, RestartPc, RunCommand, Unknown].map(recovery));
        let changes = [
            Change::Start,
            Change::Stop,
            Change::Restart,
            Change::SetOnFailure(Default::default()),
            Change::SetAccount(String::new()),
            Change::EnableTask,
            Change::DisableTask,
            Change::RunTask,
            Change::StopTask,
            Change::TurnOn,
            Change::TurnOff,
            Change::DeleteTask,
            Change::RestoreTask("".into()),
            Change::ClearLog,
        ];
        icons.extend(changes.iter().map(change));
        for icon in icons {
            let path = icon.path();
            assert!(Assets.load(&path).unwrap().is_some(), "{path}");
        }
    }
}
