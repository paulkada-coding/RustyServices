//! "Filter <Log>" dialog: Filter tab (Logged, Level, Sources, Event IDs, Task categories, Keywords, User,
//! Computers) and XML tab (live read-only preview, "Edit by hand" and "Back to the fields").

use crate::icons;
use crate::{
    event_logs::{library_words, words},
    look,
    properties::{Choice, choice_menu, hint},
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
    button::Button,
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{IndentInline, Input, InputEvent, InputState, OutdentInline, Textarea, TextareaState},
    label::Label,
    scroll::Scrollbar,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    event_about::About,
    event_filter::{
        self, DateTimeError, EventIds, EventIdsError, Filter, FilterLevel, Logged, Query,
        STANDARD_KEYWORDS_MASK, SourceDetails, TextError, XmlError,
    },
    log_event::{EventTime, indent_xml},
    logs::{LogName, Place},
    model::Loadable,
    text::fold,
};
use rsvc_platform::clock;
use std::{ops::Range, rc::Rc, sync::Arc};

/// Choice in the "Logged" dropdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoggedKind {
    #[default]
    Any,
    LastHour,
    Last12Hours,
    Last24Hours,
    Last7Days,
    Last30Days,
    Custom,
}

impl LoggedKind {
    const ALL: [Self; 7] = [
        Self::Any,
        Self::LastHour,
        Self::Last12Hours,
        Self::Last24Hours,
        Self::Last7Days,
        Self::Last30Days,
        Self::Custom,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Any => words::LOGGED_ANY,
            Self::LastHour => words::LOGGED_HOUR,
            Self::Last12Hours => words::LOGGED_12H,
            Self::Last24Hours => words::LOGGED_24H,
            Self::Last7Days => words::LOGGED_7D,
            Self::Last30Days => words::LOGGED_30D,
            Self::Custom => words::LOGGED_CUSTOM,
        }
    }
}

/// Tab shown inside the Filter dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterTab {
    #[default]
    Filter,
    Xml,
}

impl FilterTab {
    const ALL: [Self; 2] = [Self::Filter, Self::Xml];

    fn label(self) -> &'static str {
        match self {
            Self::Filter => words::FILTER_TAB,
            Self::Xml => words::XML_TAB,
        }
    }
}

/// Inline confirmation banner shown before switching between fields and hand-edited XML.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum XmlConfirm {
    EditByHand,
    BackToFields,
}

/// What the Filter dialog is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    /// The filter of one log or file.
    Log,
    /// The temporary filter of a view, which chooses its logs too.
    ViewFilter,
    /// What a view asks, as it is saved.
    ViewQuestion,
}

impl FilterMode {
    /// The mode of the filter of an open place.
    pub(crate) fn of(log: &LogName) -> Self {
        if matches!(log.place(), Place::View(_)) { Self::ViewFilter } else { Self::Log }
    }
}

/// What the dialog starts with.
pub struct Setup {
    /// The log that the question is checked against.
    pub log: LogName,
    pub title: String,
    pub mode: FilterMode,
    pub draft: FilterDraft,
    /// What "Clear" goes back to for a view, and what says whether it can only be changed as XML.
    pub base: FilterDraft,
}

/// Editable values of the Filter dialog, kept per log so "Edit" restores every field as it was left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterDraft {
    /// For a view: the logs where to look, in place of the open one.
    pub logs: Vec<LogName>,
    pub about: Option<About>,
    pub logged_kind: LoggedKind,
    pub has_from: bool,
    pub from_date: String,
    pub from_time: String,
    pub has_to: bool,
    pub to_date: String,
    pub to_time: String,
    pub levels: Vec<FilterLevel>,
    pub sources: Vec<String>,
    pub event_ids: String,
    pub tasks: Vec<u32>,
    pub keywords: u64,
    pub users: String,
    pub computers: String,
    pub manual_xml: bool,
    pub xml_text: String,
}

impl Default for FilterDraft {
    fn default() -> Self {
        Self {
            logs: Vec::new(),
            about: None,
            logged_kind: LoggedKind::Any,
            has_from: false,
            from_date: String::new(),
            from_time: "00:00:00".into(),
            has_to: false,
            to_date: String::new(),
            to_time: "23:59:59".into(),
            levels: Vec::new(),
            sources: Vec::new(),
            event_ids: String::new(),
            tasks: Vec::new(),
            keywords: 0,
            users: String::new(),
            computers: String::new(),
            manual_xml: false,
            xml_text: String::new(),
        }
    }
}

/// Per-field validation results, shown next to each invalid field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Validation {
    time: Option<DateTimeError>,
    sources: Option<TextError>,
    event_ids: Option<EventIdsError>,
    users: Option<TextError>,
    computers: Option<TextError>,
    xml: Option<XmlError>,
    /// What only a view asks for.
    view: Option<&'static str>,
}

impl Validation {
    fn is_ok(&self) -> bool {
        self.time.is_none()
            && self.sources.is_none()
            && self.event_ids.is_none()
            && self.users.is_none()
            && self.computers.is_none()
            && self.xml.is_none()
            && self.view.is_none()
    }

    fn first_message(&self) -> Option<String> {
        let text = |error: &dyn std::fmt::Display| error.to_string();
        self.view
            .map(str::to_owned)
            .or_else(|| self.time.as_ref().map(|e| text(e)))
            .or_else(|| self.sources.as_ref().map(|e| text(e)))
            .or_else(|| self.event_ids.as_ref().map(|e| text(e)))
            .or_else(|| self.users.as_ref().map(|e| text(e)))
            .or_else(|| self.computers.as_ref().map(|e| text(e)))
            .or_else(|| self.xml.as_ref().map(|e| text(e)))
    }
}

impl FilterDraft {
    pub(crate) fn set_level(&mut self, level: FilterLevel, checked: bool) {
        self.levels.retain(|l| *l != level);
        if checked {
            self.levels.push(level);
            self.levels.sort_by_key(|l| FilterLevel::ALL.iter().position(|x| x == l).unwrap_or(0));
        }
    }

    /// The query of these values, `None` if one of them is not valid.
    pub(crate) fn build(&self, log: &LogName) -> Option<Option<Query>> {
        let mode = FilterMode::of(log);
        self.validate_and_build(log, mode).1
    }

    fn single_source(&self) -> Option<Arc<str>> {
        (self.sources.len() == 1).then(|| Arc::from(self.sources[0].as_str()))
    }

    fn validate_and_build(&self, log: &LogName, mode: FilterMode) -> (Validation, Option<Option<Query>>) {
        let mut errors = Validation::default();
        if self.manual_xml {
            if let Err(err) = rsvc_events::validate_query_xml(&self.xml_text, log) {
                errors.xml = Some(err);
                return (errors, None);
            }
            return (errors, Some(Some(Query::Xml(self.xml_text.clone()))));
        }

        let logged = match self.logged_kind {
            LoggedKind::Any => Logged::Any,
            LoggedKind::LastHour => Logged::LastHour,
            LoggedKind::Last12Hours => Logged::Last12Hours,
            LoggedKind::Last24Hours => Logged::Last24Hours,
            LoggedKind::Last7Days => Logged::Last7Days,
            LoggedKind::Last30Days => Logged::Last30Days,
            LoggedKind::Custom => {
                let from = if self.has_from {
                    match event_filter::parse_date_time(&self.from_date, &self.from_time) {
                        Ok(t) => Some(t),
                        Err(e) => {
                            errors.time = Some(e);
                            None
                        }
                    }
                } else {
                    None
                };
                let to = if self.has_to {
                    match event_filter::parse_date_time(&self.to_date, &self.to_time) {
                        Ok(t) => Some(t),
                        Err(e) => {
                            if errors.time.is_none() {
                                errors.time = Some(e);
                            }
                            None
                        }
                    }
                } else {
                    None
                };
                if errors.time.is_none()
                    && let (Some(f), Some(t)) = (from, to)
                    && t < f
                {
                    errors.time = Some(DateTimeError::EndBeforeStart);
                }
                Logged::Custom { from, to }
            }
        };

        for src in &self.sources {
            if let Err(err) = event_filter::validate_text(src) {
                errors.sources = Some(err);
                break;
            }
        }

        let event_ids = match EventIds::parse(&self.event_ids) {
            Ok(ids) => ids,
            Err(err) => {
                errors.event_ids = Some(err);
                EventIds::default()
            }
        };

        let users = match event_filter::parse_text_list(&self.users) {
            Ok(list) => list,
            Err(err) => {
                errors.users = Some(err);
                Vec::new()
            }
        };

        let computers = match event_filter::parse_text_list(&self.computers) {
            Ok(list) => list,
            Err(err) => {
                errors.computers = Some(err);
                Vec::new()
            }
        };

        if mode != FilterMode::Log && self.logs.is_empty() {
            errors.view = Some(library_words::VIEW_NEEDS_LOGS);
        } else if mode == FilterMode::ViewQuestion && users.iter().any(|user| !event_filter::is_sid(user)) {
            errors.view = Some(library_words::VIEW_NEEDS_SIDS);
        }

        if !errors.is_ok() {
            return (errors, None);
        }

        let tasks = if self.sources.len() == 1 { self.tasks.clone() } else { Vec::new() };
        let filter = Filter {
            logs: self.logs.clone(),
            about: self.about.clone(),
            logged,
            levels: self.levels.clone(),
            sources: self.sources.clone(),
            event_ids,
            tasks,
            keywords: self.keywords,
            users,
            computers,
        };
        let query = (!filter.is_empty()).then_some(Query::Fields(filter));
        (errors, Some(query))
    }

    /// Best-effort preview XML for the read-only XML tab, indented for readability.
    fn preview_filter(&self) -> Filter {
        let logged = match self.logged_kind {
            LoggedKind::Any => Logged::Any,
            LoggedKind::LastHour => Logged::LastHour,
            LoggedKind::Last12Hours => Logged::Last12Hours,
            LoggedKind::Last24Hours => Logged::Last24Hours,
            LoggedKind::Last7Days => Logged::Last7Days,
            LoggedKind::Last30Days => Logged::Last30Days,
            LoggedKind::Custom => Logged::Custom {
                from: self
                    .has_from
                    .then(|| event_filter::parse_date_time(&self.from_date, &self.from_time).ok())
                    .flatten(),
                to: self
                    .has_to
                    .then(|| event_filter::parse_date_time(&self.to_date, &self.to_time).ok())
                    .flatten(),
            },
        };
        let sources: Vec<String> =
            self.sources.iter().filter(|s| event_filter::validate_text(s).is_ok()).cloned().collect();
        let event_ids = EventIds::parse(&self.event_ids).unwrap_or_default();
        let users = event_filter::parse_text_list(&self.users).unwrap_or_default();
        let computers = event_filter::parse_text_list(&self.computers).unwrap_or_default();
        let tasks = if sources.len() == 1 { self.tasks.clone() } else { Vec::new() };
        Filter {
            logs: self.logs.clone(),
            about: self.about.clone(),
            logged,
            levels: self.levels.clone(),
            sources,
            event_ids,
            tasks,
            keywords: self.keywords,
            users,
            computers,
        }
    }

    fn preview_xml(&self, log: &LogName) -> String {
        // A view without logs asks nothing yet.
        if FilterMode::of(log) != FilterMode::Log && self.logs.is_empty() {
            return String::new();
        }
        let utc = |local: EventTime| EventTime { time: clock::local_to_utc(local.time), ..local };
        let xml = self.preview_filter().to_xml_resolved(log, utc, |user| Ok(user.to_owned()));
        indent_xml(&xml.unwrap_or_default())
    }

    /// The fields that say what `filter` asks.
    pub(crate) fn from_filter(filter: &Filter) -> Self {
        let mut draft = Self {
            logs: filter.logs.clone(),
            about: filter.about.clone(),
            levels: filter.levels.clone(),
            sources: filter.sources.clone(),
            event_ids: filter.event_ids.format(),
            tasks: filter.tasks.clone(),
            keywords: filter.keywords,
            users: filter.users.join(", "),
            computers: filter.computers.join(", "),
            ..Default::default()
        };
        draft.logged_kind = match filter.logged {
            Logged::Any => LoggedKind::Any,
            Logged::LastHour => LoggedKind::LastHour,
            Logged::Last12Hours => LoggedKind::Last12Hours,
            Logged::Last24Hours => LoggedKind::Last24Hours,
            Logged::Last7Days => LoggedKind::Last7Days,
            Logged::Last30Days => LoggedKind::Last30Days,
            Logged::Custom { from, to } => {
                if let Some(from) = from {
                    draft.has_from = true;
                    draft.from_date = event_filter::format_date(from);
                    draft.from_time = event_filter::format_clock(from);
                }
                if let Some(to) = to {
                    draft.has_to = true;
                    draft.to_date = event_filter::format_date(to);
                    draft.to_time = event_filter::format_clock(to);
                }
                LoggedKind::Custom
            }
        };
        draft
    }

    /// The XML of a view that asks this, and its fields if the XML was not written by hand. `log`: of a view.
    pub(crate) fn view_question(&self, log: &LogName) -> Result<(String, Option<Filter>), String> {
        let (errors, _) = self.validate_and_build(log, FilterMode::ViewQuestion);
        if let Some(why) = errors.first_message() {
            return Err(why);
        }
        if self.manual_xml {
            return Ok((self.xml_text.clone(), None));
        }
        let filter = self.preview_filter();
        let utc = |local: EventTime| EventTime { time: clock::local_to_utc(local.time), ..local };
        let xml = filter.to_xml_resolved(log, utc, |user| {
            event_filter::normalize_sid(user).ok_or_else(|| library_words::VIEW_NEEDS_SIDS.to_owned())
        })?;
        Ok((xml, Some(filter)))
    }
}

/// Told the only source chosen, or none, whenever that changes.
type OnSingleSource = Rc<dyn Fn(Option<Arc<str>>, &mut App)>;

pub struct FilterDialog {
    /// Where the fields are scrolled to.
    fields_scroll: ScrollHandle,
    log: LogName,
    tab: FilterTab,
    draft: FilterDraft,
    /// The service or task that the filter was made for, to choose it again after leaving it out.
    about: Option<About>,
    confirm: Option<XmlConfirm>,
    publishers: Loadable<Arc<[Arc<str>]>>,
    details: Option<(Arc<str>, Loadable<Arc<SourceDetails>>)>,
    source_query: String,
    filtered_sources: Rc<Vec<Arc<str>>>,
    source_scroll: UniformListScrollHandle,
    from_date: Entity<InputState>,
    from_time: Entity<InputState>,
    to_date: Entity<InputState>,
    to_time: Entity<InputState>,
    source_search: Entity<InputState>,
    event_ids: Entity<InputState>,
    users: Entity<InputState>,
    computers: Entity<InputState>,
    xml: Entity<TextareaState>,
    mode: FilterMode,
    title: String,
    base: FilterDraft,
    /// Every log that a view can choose.
    available: Rc<[LogName]>,
    log_search: Entity<InputState>,
    log_query: String,
    /// Those that the search finds, the chosen ones first.
    shown_logs: Rc<Vec<LogName>>,
    log_scroll: UniformListScrollHandle,
    on_single_source: OnSingleSource,
    _subscriptions: [Subscription; 10],
}

impl FilterDialog {
    fn new(
        setup: Setup,
        available: Rc<[LogName]>,
        publishers: Loadable<Arc<[Arc<str>]>>,
        details: Option<(Arc<str>, Loadable<Arc<SourceDetails>>)>,
        on_single_source: OnSingleSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Setup { log, title, mode, draft, base } = setup;
        let initial_tab = if draft.manual_xml { FilterTab::Xml } else { FilterTab::Filter };
        let initial_xml = if draft.manual_xml { draft.xml_text.clone() } else { draft.preview_xml(&log) };

        let from_date = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(words::DATE_EXAMPLE)
                .default_value(draft.from_date.clone())
        });
        let from_time = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(words::TIME_EXAMPLE)
                .default_value(draft.from_time.clone())
        });
        let to_date = cx.new(|cx| {
            InputState::new(window, cx).placeholder(words::DATE_EXAMPLE).default_value(draft.to_date.clone())
        });
        let to_time = cx.new(|cx| {
            InputState::new(window, cx).placeholder(words::TIME_EXAMPLE).default_value(draft.to_time.clone())
        });
        let source_search = cx.new(|cx| InputState::new(window, cx).placeholder(words::FIND_OR_TYPE_SOURCE));
        let event_ids = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(words::EVENT_IDS_EXAMPLE)
                .default_value(draft.event_ids.clone())
        });
        let users = cx.new(|cx| {
            InputState::new(window, cx).placeholder(words::USERS_EXAMPLE).default_value(draft.users.clone())
        });
        let computers = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(words::COMPUTERS_EXAMPLE)
                .default_value(draft.computers.clone())
        });
        let xml = cx.new(|cx| TextareaState::new(window, cx).default_value(initial_xml));
        let log_search = cx.new(|cx| InputState::new(window, cx).placeholder(library_words::FIND_LOGS));

        let subscriptions = [
            cx.subscribe(&log_search, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.log_query = state.read(cx).value().to_string();
                    this.rebuild_shown_logs();
                    cx.notify();
                }
            }),
            cx.subscribe(&from_date, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.from_date = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe(&from_time, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.from_time = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe(&to_date, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.to_date = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe(&to_time, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.to_time = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe(&source_search, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.source_query = state.read(cx).value().to_string();
                    this.rebuild_filtered_sources();
                    cx.notify();
                }
            }),
            cx.subscribe(&event_ids, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.event_ids = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe(&users, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.users = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe(&computers, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.computers = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe(&xml, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && this.draft.manual_xml {
                    this.draft.xml_text = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];

        let mut dialog = Self {
            fields_scroll: ScrollHandle::new(),
            log,
            tab: initial_tab,
            about: draft.about.clone(),
            draft,
            confirm: None,
            publishers,
            details,
            source_query: String::new(),
            filtered_sources: Rc::default(),
            source_scroll: UniformListScrollHandle::new(),
            from_date,
            from_time,
            to_date,
            to_time,
            source_search,
            event_ids,
            users,
            computers,
            xml,
            mode,
            title,
            base,
            available,
            log_search,
            log_query: String::new(),
            shown_logs: Rc::default(),
            log_scroll: UniformListScrollHandle::new(),
            on_single_source,
            _subscriptions: subscriptions,
        };
        dialog.rebuild_filtered_sources();
        dialog.rebuild_shown_logs();
        dialog
    }

    /// A view written by hand, or with parts that the fields cannot say.
    fn is_xml_only(&self) -> bool {
        self.mode != FilterMode::Log && self.base.manual_xml
    }

    fn rebuild_shown_logs(&mut self) {
        let words: Vec<String> = fold(&self.log_query).split_whitespace().map(Into::into).collect();
        // The files that a view names are not among the logs of Windows.
        let others = self.draft.logs.iter().filter(|log| !self.available.contains(log));
        let mut shown: Vec<LogName> = self
            .available
            .iter()
            .chain(others)
            .filter(|log| {
                let folded = fold(&log.0);
                words.iter().all(|word| folded.contains(word))
            })
            .cloned()
            .collect();
        shown.sort_by_key(|log| !self.draft.logs.contains(log));
        self.shown_logs = Rc::new(shown);
    }

    pub fn toggle_log(&mut self, log: &LogName, cx: &mut Context<Self>) {
        if let Some(at) = self.draft.logs.iter().position(|chosen| chosen == log) {
            self.draft.logs.remove(at);
        } else {
            self.draft.logs.push(log.clone());
        }
        cx.notify();
    }

    fn choose_shown_logs(&mut self, cx: &mut Context<Self>) {
        let shown = self.shown_logs.clone();
        for log in shown.iter() {
            if !self.draft.logs.contains(log) {
                self.draft.logs.push(log.clone());
            }
        }
        cx.notify();
    }

    fn choose_no_log(&mut self, cx: &mut Context<Self>) {
        self.draft.logs.clear();
        cx.notify();
    }

    pub fn set_publishers(&mut self, publishers: Loadable<Arc<[Arc<str>]>>, cx: &mut Context<Self>) {
        self.publishers = publishers;
        self.rebuild_filtered_sources();
        cx.notify();
    }

    pub fn set_source_details(
        &mut self,
        source: Arc<str>,
        details: Loadable<Arc<SourceDetails>>,
        cx: &mut Context<Self>,
    ) {
        if self.draft.single_source().as_ref() != Some(&source) {
            return;
        }
        self.details = Some((source, details));
        cx.notify();
    }

    fn rebuild_filtered_sources(&mut self) {
        let Some(all) = self.publishers.ready() else {
            self.filtered_sources = Rc::default();
            return;
        };
        let words: Vec<String> = fold(&self.source_query).split_whitespace().map(Into::into).collect();
        let list: Vec<Arc<str>> = if words.is_empty() {
            all.iter().cloned().collect()
        } else {
            all.iter()
                .filter(|name| {
                    let folded = fold(name);
                    words.iter().all(|w| folded.contains(w))
                })
                .cloned()
                .collect()
        };
        self.filtered_sources = Rc::new(list);
    }

    fn current_details(&self) -> Option<&Loadable<Arc<SourceDetails>>> {
        let single = self.draft.single_source()?;
        self.details.as_ref().filter(|(name, _)| *name == single).map(|(_, d)| d)
    }

    fn sources_changed(&mut self, prev_single: Option<Arc<str>>, cx: &mut Context<Self>) {
        let now_single = self.draft.single_source();
        if prev_single != now_single {
            self.draft.tasks.clear();
            self.draft.keywords &= STANDARD_KEYWORDS_MASK;
            self.details = now_single.clone().map(|src| (src, Loadable::Pending));
            (self.on_single_source)(now_single, cx);
        }
    }

    pub fn toggle_source(&mut self, name: &str, cx: &mut Context<Self>) {
        let prev = self.draft.single_source();
        if let Some(pos) = self.draft.sources.iter().position(|s| s == name) {
            self.draft.sources.remove(pos);
        } else {
            self.draft.sources.push(name.to_owned());
        }
        self.sources_changed(prev, cx);
        cx.notify();
    }

    pub fn add_typed_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.source_query.trim().to_owned();
        if name.is_empty() || event_filter::validate_text(&name).is_err() {
            return;
        }
        if !self.draft.sources.iter().any(|s| s == &name) {
            let prev = self.draft.single_source();
            self.draft.sources.push(name);
            self.sources_changed(prev, cx);
        }
        self.source_query.clear();
        self.source_search.update(cx, |input, cx| input.set_value("", window, cx));
        self.rebuild_filtered_sources();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_level(&mut self, level: FilterLevel, checked: bool, cx: &mut Context<Self>) {
        self.draft.set_level(level, checked);
        cx.notify();
    }

    pub fn set_about(&mut self, only: bool, cx: &mut Context<Self>) {
        self.draft.about = self.about.clone().filter(|_| only);
        cx.notify();
    }

    pub fn set_task(&mut self, value: u32, checked: bool, cx: &mut Context<Self>) {
        self.draft.tasks.retain(|t| *t != value);
        if checked {
            self.draft.tasks.push(value);
            self.draft.tasks.sort_unstable();
        }
        cx.notify();
    }

    pub fn set_keyword(&mut self, mask: u64, checked: bool, cx: &mut Context<Self>) {
        if checked {
            self.draft.keywords |= mask;
        } else {
            self.draft.keywords &= !mask;
        }
        cx.notify();
    }

    pub fn set_logged_kind(&mut self, kind: LoggedKind, cx: &mut Context<Self>) {
        self.draft.logged_kind = kind;
        cx.notify();
    }

    pub fn set_has_from(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.has_from = enabled;
        if enabled && self.draft.from_date.trim().is_empty() {
            let now = clock::now();
            let date = event_filter::format_date(EventTime { time: now, second: 0 });
            self.draft.from_date = date.clone();
            self.from_date.update(cx, |input, cx| input.set_value(date, window, cx));
            if self.draft.from_time.trim().is_empty() {
                self.draft.from_time = "00:00:00".into();
                self.from_time.update(cx, |input, cx| input.set_value("00:00:00", window, cx));
            }
        }
        cx.notify();
    }

    pub fn set_has_to(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.has_to = enabled;
        if enabled && self.draft.to_date.trim().is_empty() {
            let now = clock::now();
            let date = event_filter::format_date(EventTime { time: now, second: 0 });
            let time = event_filter::format_clock(EventTime { time: now, second: 0 });
            self.draft.to_date = date.clone();
            self.draft.to_time = time.clone();
            self.to_date.update(cx, |input, cx| input.set_value(date, window, cx));
            self.to_time.update(cx, |input, cx| input.set_value(time, window, cx));
        }
        cx.notify();
    }

    pub fn clear_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prev = self.draft.single_source();
        self.draft = match self.mode {
            FilterMode::Log => FilterDraft::default(),
            // What a view saves is emptied, but it keeps its logs.
            FilterMode::ViewQuestion if !self.base.manual_xml => {
                FilterDraft { logs: self.base.logs.clone(), ..Default::default() }
            }
            FilterMode::ViewQuestion | FilterMode::ViewFilter => self.base.clone(),
        };
        self.confirm = None;
        self.source_query.clear();
        let draft = self.draft.clone();
        let or = |text: &str, otherwise: &str| {
            if text.is_empty() { otherwise.to_owned() } else { text.to_owned() }
        };
        self.from_date.update(cx, |s, cx| s.set_value(draft.from_date.clone(), window, cx));
        self.from_time.update(cx, |s, cx| s.set_value(or(&draft.from_time, "00:00:00"), window, cx));
        self.to_date.update(cx, |s, cx| s.set_value(draft.to_date.clone(), window, cx));
        self.to_time.update(cx, |s, cx| s.set_value(or(&draft.to_time, "23:59:59"), window, cx));
        self.source_search.update(cx, |s, cx| s.set_value("", window, cx));
        self.event_ids.update(cx, |s, cx| s.set_value(draft.event_ids.clone(), window, cx));
        self.users.update(cx, |s, cx| s.set_value(draft.users.clone(), window, cx));
        self.computers.update(cx, |s, cx| s.set_value(draft.computers.clone(), window, cx));
        self.rebuild_shown_logs();
        let preview = if draft.manual_xml { draft.xml_text.clone() } else { draft.preview_xml(&self.log) };
        self.xml.update(cx, |s, cx| s.set_value(preview, window, cx));
        self.rebuild_filtered_sources();
        self.sources_changed(prev, cx);
        cx.notify();
    }

    pub fn set_tab(&mut self, tab: FilterTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.confirm = None;
        if tab == FilterTab::Xml && !self.draft.manual_xml {
            let preview = self.draft.preview_xml(&self.log);
            self.xml.update(cx, |s, cx| s.set_value(preview, window, cx));
        }
        cx.notify();
    }

    pub fn confirm_edit_by_hand(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let initial = self.draft.preview_xml(&self.log);
        self.draft.manual_xml = true;
        self.draft.xml_text = initial.clone();
        self.confirm = None;
        self.xml.update(cx, |s, cx| {
            s.set_value(initial, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub fn confirm_back_to_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.manual_xml = false;
        self.draft.xml_text.clear();
        self.confirm = None;
        let preview = self.draft.preview_xml(&self.log);
        self.xml.update(cx, |s, cx| s.set_value(preview, window, cx));
        cx.notify();
    }

    fn try_build(&self) -> Option<(FilterDraft, Option<Query>)> {
        let (_, built) = self.draft.validate_and_build(&self.log, self.mode);
        built.map(|query| (self.draft.clone(), query))
    }

    #[cfg(test)]
    pub(crate) fn draft(&self) -> &FilterDraft {
        &self.draft
    }

    #[cfg(test)]
    pub(crate) fn set_event_ids_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.event_ids = text.into();
        self.event_ids.update(cx, |s, cx| s.set_value(text, window, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_users_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.users = text.into();
        self.users.update(cx, |s, cx| s.set_value(text, window, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_xml_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.xml_text = text.into();
        self.xml.update(cx, |s, cx| s.set_value(text, window, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn can_apply(&self) -> bool {
        self.try_build().is_some()
    }

    #[cfg(test)]
    pub(crate) fn available_sources(&self) -> &[Arc<str>] {
        &self.filtered_sources
    }

    #[cfg(test)]
    pub(crate) fn current_source_details(&self) -> Option<Loadable<Arc<SourceDetails>>> {
        self.current_details().cloned()
    }
}

/// Opens the Filter dialog. Returns the dialog entity so `EventLogs` can push arriving lists to it.
#[allow(clippy::too_many_arguments)]
pub fn open(
    setup: Setup,
    available: Rc<[LogName]>,
    publishers: Loadable<Arc<[Arc<str>]>>,
    details: Option<(Arc<str>, Loadable<Arc<SourceDetails>>)>,
    on_single_source: impl Fn(Option<Arc<str>>, &mut App) + 'static,
    on_apply: impl Fn(FilterDraft, Option<Query>, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<FilterDialog> {
    let on_single_source: OnSingleSource = Rc::new(on_single_source);
    let form =
        cx.new(|cx| FilterDialog::new(setup, available, publishers, details, on_single_source, window, cx));
    let shown = form.clone();
    let on_apply = Rc::new(on_apply);
    let on_close = Rc::new(on_close);

    window.open_dialog(cx, move |dialog, window, cx| {
        if shown.read(cx).tab == FilterTab::Xml {
            sync_xml_preview(&shown, window, cx);
        }
        let state = shown.read(cx);
        let (validation, built) = state.draft.validate_and_build(&state.log, state.mode);
        let can_apply = built.is_some();
        let title = state.title.clone();
        let confirm_words =
            if state.mode == FilterMode::ViewQuestion { library_words::CHOOSE_EVENTS } else { words::APPLY };

        let viewport = window.viewport_size();
        let width = px(640.).min((viewport.width - px(48.)).max(px(480.)));
        let body_h = (look::dialog_room(window) - px(50.)).clamp(px(120.), px(520.));

        let ok_form = shown.clone();
        let ok_apply = on_apply.clone();
        let apply_btn_form = shown.clone();
        let apply_btn_cb = on_apply.clone();
        let clear_form = shown.clone();
        let close_cb = on_close.clone();

        let footer = DialogFooter::new()
            .w_full()
            .child(
                Button::new("filter-clear")
                    .debug_selector(|| "filter-clear".into())
                    .outline()
                    .label(words::CLEAR)
                    .accessibility_label(words::CLEAR)
                    .on_click(move |_, window, cx| {
                        clear_form.update(cx, |form, cx| form.clear_all(window, cx));
                    }),
            )
            .child(div().flex_1())
            .child(
                Button::new("filter-cancel")
                    .debug_selector(|| "filter-cancel".into())
                    .outline()
                    .label(words::CANCEL)
                    .accessibility_label(words::CANCEL)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                div().debug_selector(|| "filter-apply".into()).child(
                    look::evident(Button::new("filter-apply"), cx)
                        .label(confirm_words)
                        .accessibility_label(confirm_words)
                        .disabled(!can_apply)
                        .on_click(move |_, window, cx| {
                            if let Some((draft, query)) = apply_btn_form.read(cx).try_build() {
                                apply_btn_cb(draft, query, window, cx);
                                window.close_dialog(cx);
                            }
                        }),
                ),
            );

        let content = match state.tab {
            FilterTab::Filter => render_fields_tab(state, &shown, &validation, body_h, cx).into_any_element(),
            FilterTab::Xml => render_xml_tab(state, &shown, &validation, body_h, cx).into_any_element(),
        };

        dialog
            .title(look::dialog_title(title, cx))
            .close_button(false)
            .w(width)
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            .overlay_closable(false)
            .on_ok(move |_, window, cx| {
                if let Some((draft, query)) = ok_form.read(cx).try_build() {
                    ok_apply(draft, query, window, cx);
                    true
                } else {
                    false
                }
            })
            .on_close(move |_, window, cx| close_cb(window, cx))
            .child(
                v_flex()
                    .debug_selector(|| "filter-dialog".into())
                    .w_full()
                    .gap_2()
                    .text_sm()
                    .child(render_tabs(state, &shown, cx))
                    .child(content),
            )
            .footer(footer)
    });

    form
}

/// Keeps the read-only query the same as the fields.
fn sync_xml_preview(form: &Entity<FilterDialog>, window: &mut Window, cx: &mut App) {
    let form = form.read(cx);
    if form.draft.manual_xml {
        return;
    }
    let preview = form.draft.preview_xml(&form.log);
    let xml = form.xml.clone();
    if xml.read(cx).value().as_ref() != preview {
        xml.update(cx, |state, cx| state.set_value(preview, window, cx));
    }
}

/// Whether a query written by hand looks for a user by name.
fn names_a_user(xml: &str) -> bool {
    xml.split("@UserID").skip(1).any(|rest| {
        let value = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '=' | '\'' | '"'));
        !value.get(..2).is_some_and(|start| start.eq_ignore_ascii_case("S-"))
    })
}

fn render_tabs(state: &FilterDialog, form: &Entity<FilterDialog>, cx: &App) -> Div {
    let form = form.clone();
    let tabs = FilterTab::ALL.into_iter().enumerate().map(|(ix, tab)| {
        let name = tab.label();
        Tab::new().label(name).aria_label(name).debug_selector(move || format!("filter-tab-{ix}"))
    });
    div().w_full().flex_none().border_b_1().border_color(cx.theme().border).child(
        TabBar::new("filter-tabs")
            .underline()
            .small()
            .selected_index(state.tab as usize)
            .children(tabs)
            .on_click(move |ix: &usize, window, cx| {
                form.update(cx, |form, cx| form.set_tab(FilterTab::ALL[*ix], window, cx));
            }),
    )
}

fn field_error(id: &'static str, text: String, cx: &App) -> Label {
    Label::new(text).id(id).text_xs().text_color(cx.theme().danger)
}

fn render_fields_tab(
    state: &FilterDialog,
    form: &Entity<FilterDialog>,
    validation: &Validation,
    height: Pixels,
    cx: &App,
) -> Div {
    let disabled = state.draft.manual_xml;
    let notice = if state.is_xml_only() { library_words::XML_ONLY_NOTICE } else { words::XML_MANUAL_NOTICE };
    let manual_notice = disabled.then(|| {
        div().flex_none().debug_selector(|| "filter-manual-notice".into()).child(look::notice(
            "filter-manual-notice",
            notice,
            false,
            cx,
        ))
    });

    let fields = v_flex()
        .id("filter-fields-scroll")
        .w_full()
        .h(height)
        .gap_3()
        .children(manual_notice)
        .children(
            render_logs_section(state, form, validation, disabled, cx).map(|section| section.flex_none()),
        )
        .children(render_about_section(state, form, disabled, cx).map(|section| section.flex_none()))
        .child(render_logged_section(state, form, validation, disabled, cx).flex_none())
        .child(render_sources_section(state, form, validation, disabled, cx).flex_none())
        .child(render_event_ids_section(state, validation, disabled, cx).flex_none())
        .child(render_tasks_section(state, form, disabled, cx).flex_none())
        .child(render_keywords_section(state, form, disabled, cx).flex_none())
        .child(render_users_section(state, validation, disabled, cx).flex_none())
        .child(render_computers_section(state, validation, disabled, cx).flex_none());
    look::with_scrollbar(fields, &state.fields_scroll)
}

fn section_box(title: &'static str, content: impl IntoElement, cx: &App) -> Div {
    let theme = cx.theme();
    let icon = match title {
        words::LOGGED => icons::LOGGED,
        words::SOURCES => icons::SOURCES,
        words::TASK_CATEGORIES => icons::CATEGORIES,
        words::KEYWORDS => icons::KEYWORDS,
        words::USER => icons::USER,
        words::COMPUTERS => icons::COMPUTER,
        _ => icons::FILTER,
    };
    v_flex()
        .w_full()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .child(
            h_flex()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .bg(theme.muted)
                .border_b_1()
                .border_color(theme.border)
                .child(Icon::new(icon).small().text_color(theme.primary))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title)),
        )
        .child(div().p_3().child(content))
}

/// Only for a filter that comes from the details of a service or of a task.
fn render_about_section(
    state: &FilterDialog,
    form: &Entity<FilterDialog>,
    disabled: bool,
    cx: &App,
) -> Option<Div> {
    let about = state.about.as_ref()?;
    let form = form.clone();
    let only = Checkbox::new("filter-about")
        .small()
        .label(words::only_about(about))
        .checked(state.draft.about.is_some())
        .disabled(disabled)
        .on_change(move |checked: &bool, _, cx| {
            form.update(cx, |form, cx| form.set_about(*checked, cx));
        });
    let only = div().debug_selector(|| "filter-about".into()).child(only);
    Some(section_box(words::ABOUT, only, cx))
}

/// Only for a view: the logs it reads.
fn render_logs_section(
    state: &FilterDialog,
    form: &Entity<FilterDialog>,
    validation: &Validation,
    disabled: bool,
    cx: &App,
) -> Option<Div> {
    if state.mode == FilterMode::Log {
        return None;
    }
    let theme = cx.theme();
    let muted = theme.muted_foreground;

    let search = div().w_full().debug_selector(|| "filter-log-search".into()).child(
        Input::new(&state.log_search)
            .small()
            .cleanable(true)
            .disabled(disabled)
            .aria_label(library_words::FIND_LOGS)
            .prefix(Icon::new(IconName::Search).small().text_color(muted)),
    );

    let all_form = form.clone();
    let none_form = form.clone();
    let count = h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .child(
            div().flex_1().min_w_0().debug_selector(|| "filter-logs-count".into()).child(
                Label::new(library_words::logs_chosen(state.draft.logs.len()))
                    .id("filter-logs-count")
                    .text_xs()
                    .text_color(muted),
            ),
        )
        .child(
            Button::new("filter-logs-all")
                .debug_selector(|| "filter-logs-all".into())
                .outline()
                .xsmall()
                .label(library_words::CHOOSE_SHOWN)
                .accessibility_label(library_words::CHOOSE_SHOWN)
                .disabled(disabled || state.shown_logs.is_empty())
                .on_click(move |_, _, cx| {
                    all_form.update(cx, |form, cx| form.choose_shown_logs(cx));
                }),
        )
        .child(
            Button::new("filter-logs-none")
                .debug_selector(|| "filter-logs-none".into())
                .outline()
                .xsmall()
                .label(library_words::CHOOSE_NONE)
                .accessibility_label(library_words::CHOOSE_NONE)
                .disabled(disabled || state.draft.logs.is_empty())
                .on_click(move |_, _, cx| {
                    none_form.update(cx, |form, cx| form.choose_no_log(cx));
                }),
        );

    let list_area = if state.shown_logs.is_empty() {
        Label::new(library_words::NO_LOG_MATCHES)
            .id("filter-logs-empty")
            .text_xs()
            .text_color(muted)
            .into_any_element()
    } else {
        let items = state.shown_logs.clone();
        let chosen: Rc<Vec<LogName>> = Rc::new(state.draft.logs.clone());
        let form = form.clone();
        let scroll = state.log_scroll.clone();
        let list = uniform_list("filter-logs-list", items.len(), move |range: Range<usize>, _, _| {
            range
                .map(|ix| {
                    let log = items[ix].clone();
                    let checked = chosen.contains(&log);
                    let name = match log.place() {
                        Place::File(path) => path.to_owned(),
                        Place::Log(_) | Place::View(_) => log.0.to_string(),
                    };
                    let form = form.clone();
                    h_flex()
                        .id(("filter-log-row", ix))
                        .h(px(26.))
                        .w_full()
                        .px_1p5()
                        .items_center()
                        .child(
                            Checkbox::new(("filter-log-chk", ix))
                                .small()
                                .label(SharedString::from(name))
                                .checked(checked)
                                .disabled(disabled)
                                .on_change(move |_, _, cx| {
                                    form.update(cx, |form, cx| form.toggle_log(&log, cx));
                                }),
                        )
                        .into_any_element()
                })
                .collect()
        })
        .size_full()
        .track_scroll(&scroll);

        div()
            .id("filter-logs-box")
            // The wheel over the list moves the list, not the dialog under it.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .relative()
            .w_full()
            .h(px(156.))
            .rounded(theme.radius)
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .child(list)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(Scrollbar::width())
                    .child(Scrollbar::vertical(&scroll).viewport_from_layout()),
            )
            .into_any_element()
    };

    let err = validation.view.filter(|why| *why == library_words::VIEW_NEEDS_LOGS).map(|why| {
        div().debug_selector(|| "filter-logs-error".into()).child(field_error(
            "filter-logs-error",
            why.to_owned(),
            cx,
        ))
    });

    Some(section_box(
        library_words::LOGS,
        v_flex().w_full().gap_1p5().child(search).child(count).child(list_area).children(err),
        cx,
    ))
}

fn render_logged_section(
    state: &FilterDialog,
    form: &Entity<FilterDialog>,
    validation: &Validation,
    disabled: bool,
    cx: &App,
) -> Div {
    let options: Vec<Choice<LoggedKind>> = LoggedKind::ALL
        .into_iter()
        .map(|kind| Choice { value: kind, icon: None, label: kind.label().into() })
        .collect();
    let set_kind = {
        let form = form.clone();
        move |kind: LoggedKind, _: &mut Window, cx: &mut App| {
            form.update(cx, |form, cx| form.set_logged_kind(kind, cx));
        }
    };
    let dropdown = choice_menu(words::LOGGED, options, state.draft.logged_kind, move |_| !disabled, set_kind);

    let custom = (state.draft.logged_kind == LoggedKind::Custom).then(|| {
        let from_form = form.clone();
        let from_check = Checkbox::new("filter-has-from")
            .small()
            .label(words::FROM)
            .checked(state.draft.has_from)
            .disabled(disabled)
            .on_change(move |checked: &bool, window, cx| {
                from_form.update(cx, |form, cx| form.set_has_from(*checked, window, cx));
            });
        let from_row =
            h_flex().w_full().gap_2().items_center().child(div().w(px(64.)).child(from_check)).child(
                if state.draft.has_from {
                    h_flex()
                        .gap_2()
                        .child(
                            div().w(px(120.)).debug_selector(|| "filter-from-date".into()).child(
                                Input::new(&state.from_date)
                                    .small()
                                    .disabled(disabled)
                                    .aria_label(words::FROM_DATE_A11Y),
                            ),
                        )
                        .child(
                            div().w(px(95.)).debug_selector(|| "filter-from-time".into()).child(
                                Input::new(&state.from_time)
                                    .small()
                                    .disabled(disabled)
                                    .aria_label(words::FROM_TIME_A11Y),
                            ),
                        )
                        .into_any_element()
                } else {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(words::FIRST_EVENT)
                        .into_any_element()
                },
            );

        let to_form = form.clone();
        let to_check = Checkbox::new("filter-has-to")
            .small()
            .label(words::TO)
            .checked(state.draft.has_to)
            .disabled(disabled)
            .on_change(move |checked: &bool, window, cx| {
                to_form.update(cx, |form, cx| form.set_has_to(*checked, window, cx));
            });
        let to_row = h_flex().w_full().gap_2().items_center().child(div().w(px(64.)).child(to_check)).child(
            if state.draft.has_to {
                h_flex()
                    .gap_2()
                    .child(div().w(px(120.)).debug_selector(|| "filter-to-date".into()).child(
                        Input::new(&state.to_date).small().disabled(disabled).aria_label(words::TO_DATE_A11Y),
                    ))
                    .child(div().w(px(95.)).debug_selector(|| "filter-to-time".into()).child(
                        Input::new(&state.to_time).small().disabled(disabled).aria_label(words::TO_TIME_A11Y),
                    ))
                    .into_any_element()
            } else {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(words::LAST_EVENT)
                    .into_any_element()
            },
        );

        v_flex().w_full().gap_1p5().pt_1().child(from_row).child(to_row)
    });

    let err = validation.time.as_ref().map(|e| {
        div().debug_selector(|| "filter-time-error".into()).child(field_error(
            "filter-time-error",
            e.to_string(),
            cx,
        ))
    });

    section_box(
        words::LOGGED,
        v_flex().w_full().gap_1p5().child(h_flex().w_full().child(dropdown)).children(custom).children(err),
        cx,
    )
}

fn render_sources_section(
    state: &FilterDialog,
    form: &Entity<FilterDialog>,
    validation: &Validation,
    disabled: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let typed = state.source_query.trim();
    let typed_err = (!typed.is_empty()).then(|| event_filter::validate_text(typed).err()).flatten();
    let can_add = !disabled && !typed.is_empty() && typed_err.is_none();

    let add_form = form.clone();
    let search_bar = h_flex()
        .w_full()
        .gap_2()
        .items_center()
        .child(
            div().flex_1().min_w_0().debug_selector(|| "filter-source-search".into()).child(
                Input::new(&state.source_search)
                    .small()
                    .cleanable(true)
                    .disabled(disabled)
                    .aria_label(words::FIND_OR_TYPE_SOURCE)
                    .prefix(Icon::new(IconName::Search).small().text_color(muted)),
            ),
        )
        .child(
            Button::new("filter-add-source")
                .debug_selector(|| "filter-add-source".into())
                .outline()
                .small()
                .label(words::ADD_SOURCE)
                .accessibility_label(words::ADD_SOURCE)
                .disabled(!can_add)
                .on_click(move |_, window, cx| {
                    add_form.update(cx, |form, cx| form.add_typed_source(window, cx));
                }),
        );

    let chosen = (!state.draft.sources.is_empty()).then(|| {
        let pills = state.draft.sources.iter().enumerate().map(|(ix, src)| {
            let form = form.clone();
            let name = src.clone();
            let a11y = words::remove_source_a11y(src);
            Button::new(("chosen-source", ix))
                .debug_selector(move || format!("chosen-source-{ix}"))
                .outline()
                .xsmall()
                .disabled(disabled)
                .label(format!("{src} ×"))
                .accessibility_label(a11y)
                .on_click(move |_, _, cx| {
                    form.update(cx, |form, cx| form.toggle_source(&name, cx));
                })
        });
        h_flex().w_full().flex_wrap().gap_1().children(pills)
    });

    let list_area = match &state.publishers {
        Loadable::Pending => div()
            .debug_selector(|| "filter-sources-loading".into())
            .child(Label::new(words::READING).id("filter-sources-loading").text_xs().text_color(muted))
            .into_any_element(),
        Loadable::Denied | Loadable::Failed(_) => div()
            .debug_selector(|| "filter-sources-failed".into())
            .child(
                Label::new(words::SOURCES_UNREADABLE).id("filter-sources-failed").text_xs().text_color(muted),
            )
            .into_any_element(),
        Loadable::Ready(_) => {
            if state.filtered_sources.is_empty() {
                Label::new(words::NO_MATCHING_SOURCES)
                    .id("filter-sources-empty")
                    .text_xs()
                    .text_color(muted)
                    .into_any_element()
            } else {
                let items = state.filtered_sources.clone();
                let selected: Rc<Vec<String>> = Rc::new(state.draft.sources.clone());
                let form_list = form.clone();
                let scroll = state.source_scroll.clone();
                let list =
                    uniform_list("filter-sources-list", items.len(), move |range: Range<usize>, _, _| {
                        range
                            .map(|ix| {
                                let name = items[ix].clone();
                                let is_checked = selected.iter().any(|s| s == &*name);
                                let form = form_list.clone();
                                let toggle_name = name.clone();
                                h_flex()
                                    .id(("filter-src-row", ix))
                                    .h(px(26.))
                                    .w_full()
                                    .px_1p5()
                                    .items_center()
                                    .child(
                                        Checkbox::new(("filter-src-chk", ix))
                                            .small()
                                            .label(SharedString::from(name))
                                            .checked(is_checked)
                                            .disabled(disabled)
                                            .on_change(move |_, _, cx| {
                                                form.update(cx, |form, cx| {
                                                    form.toggle_source(&toggle_name, cx);
                                                });
                                            }),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    })
                    .size_full()
                    .track_scroll(&scroll);

                div()
                    .id("filter-sources-box")
                    // The wheel over the list moves the list, not the dialog under it.
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .relative()
                    .w_full()
                    .h(px(156.))
                    .rounded(theme.radius)
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .child(list)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .bottom_0()
                            .w(Scrollbar::width())
                            .child(Scrollbar::vertical(&scroll).viewport_from_layout()),
                    )
                    .into_any_element()
            }
        }
    };

    let err = typed_err.or_else(|| validation.sources.clone()).map(|e| {
        div().debug_selector(|| "filter-source-error".into()).child(field_error(
            "filter-source-error",
            e.to_string(),
            cx,
        ))
    });

    section_box(
        words::SOURCES,
        v_flex().w_full().gap_1p5().child(search_bar).children(chosen).child(list_area).children(err),
        cx,
    )
}

fn render_event_ids_section(state: &FilterDialog, validation: &Validation, disabled: bool, cx: &App) -> Div {
    let err = validation.event_ids.as_ref().map(|e| {
        div().debug_selector(|| "filter-event-ids-error".into()).child(field_error(
            "filter-event-ids-error",
            e.to_string(),
            cx,
        ))
    });
    section_box(
        words::EVENT_IDS,
        v_flex()
            .w_full()
            .gap_1()
            .child(
                div().w_full().debug_selector(|| "filter-event-ids".into()).child(
                    Input::new(&state.event_ids).small().disabled(disabled).aria_label(words::EVENT_IDS),
                ),
            )
            .children(err),
        cx,
    )
}

fn render_tasks_section(state: &FilterDialog, form: &Entity<FilterDialog>, disabled: bool, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let body = if state.draft.sources.len() != 1 {
        Label::new(words::TASKS_NEED_ONE_SOURCE)
            .id("filter-tasks-need-one")
            .text_xs()
            .text_color(muted)
            .into_any_element()
    } else {
        match state.current_details() {
            None | Some(Loadable::Pending) => div()
                .debug_selector(|| "filter-tasks-loading".into())
                .child(Label::new(words::READING).id("filter-tasks-loading").text_xs().text_color(muted))
                .into_any_element(),
            Some(Loadable::Denied | Loadable::Failed(_)) => Label::new(words::DETAILS_UNREADABLE)
                .id("filter-tasks-failed")
                .text_xs()
                .text_color(muted)
                .into_any_element(),
            Some(Loadable::Ready(details)) if details.tasks.is_empty() => Label::new(words::NO_TASKS)
                .id("filter-tasks-empty")
                .text_xs()
                .text_color(muted)
                .into_any_element(),
            Some(Loadable::Ready(details)) => {
                let items = details.tasks.iter().enumerate().map(|(ix, task)| {
                    let form = form.clone();
                    let val = task.value;
                    let checked = state.draft.tasks.contains(&val);
                    div().flex_none().child(
                        Checkbox::new(("filter-task", ix))
                            .small()
                            .label(SharedString::from(task.name.clone()))
                            .checked(checked)
                            .disabled(disabled)
                            .on_change(move |checked: &bool, _, cx| {
                                form.update(cx, |form, cx| form.set_task(val, *checked, cx));
                            }),
                    )
                });
                v_flex()
                    .id("filter-tasks-scroll")
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .w_full()
                    .max_h(px(110.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(items)
                    .into_any_element()
            }
        }
    };
    section_box(words::TASK_CATEGORIES, body, cx)
}

fn render_keywords_section(
    state: &FilterDialog,
    form: &Entity<FilterDialog>,
    disabled: bool,
    cx: &App,
) -> Div {
    let muted = cx.theme().muted_foreground;
    let extra = state.current_details().and_then(Loadable::ready).map(|d| d.keywords.as_slice());
    let loading_extra =
        state.draft.sources.len() == 1 && matches!(state.current_details(), None | Some(Loadable::Pending));
    let merged = event_filter::merged_keywords(extra);
    let items = merged.into_iter().enumerate().map(|(ix, kw)| {
        let form = form.clone();
        let mask = kw.mask;
        let checked = mask != 0 && (state.draft.keywords & mask) == mask;
        div().flex_none().w(px(180.)).child(
            Checkbox::new(("filter-kw", ix))
                .small()
                .label(SharedString::from(kw.name))
                .checked(checked)
                .disabled(disabled)
                .on_change(move |checked: &bool, _, cx| {
                    form.update(cx, |form, cx| form.set_keyword(mask, *checked, cx));
                }),
        )
    });

    let loading_note = loading_extra
        .then(|| Label::new(words::READING).id("filter-keywords-loading").text_xs().text_color(muted));

    section_box(
        words::KEYWORDS,
        v_flex()
            .w_full()
            .gap_1p5()
            .child(hint("filter-keywords-hint", words::KEYWORDS_HINT.into(), cx))
            .children(loading_note)
            .child(
                div()
                    .id("filter-keywords-scroll")
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .w_full()
                    .max_h(px(120.))
                    .overflow_y_scroll()
                    .child(h_flex().w_full().flex_wrap().gap_x_2().gap_y_1().children(items)),
            ),
        cx,
    )
}

fn render_users_section(state: &FilterDialog, validation: &Validation, disabled: bool, cx: &App) -> Div {
    let err = validation.users.as_ref().map(|e| {
        div().debug_selector(|| "filter-users-error".into()).child(field_error(
            "filter-users-error",
            e.to_string(),
            cx,
        ))
    });
    let sid = validation.view.filter(|why| *why == library_words::VIEW_NEEDS_SIDS).map(|why| {
        div().debug_selector(|| "filter-users-sid".into()).child(field_error(
            "filter-users-sid",
            why.to_owned(),
            cx,
        ))
    });
    section_box(
        words::USER,
        v_flex()
            .w_full()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .debug_selector(|| "filter-users".into())
                    .child(Input::new(&state.users).small().disabled(disabled).aria_label(words::USER)),
            )
            .children(err)
            .children(sid),
        cx,
    )
}

fn render_computers_section(state: &FilterDialog, validation: &Validation, disabled: bool, cx: &App) -> Div {
    let err = validation.computers.as_ref().map(|e| {
        div().debug_selector(|| "filter-computers-error".into()).child(field_error(
            "filter-computers-error",
            e.to_string(),
            cx,
        ))
    });
    section_box(
        words::COMPUTERS,
        v_flex()
            .w_full()
            .gap_1()
            .child(
                div().w_full().debug_selector(|| "filter-computers".into()).child(
                    Input::new(&state.computers).small().disabled(disabled).aria_label(words::COMPUTERS),
                ),
            )
            .children(err),
        cx,
    )
}

fn render_xml_tab(
    state: &FilterDialog,
    form: &Entity<FilterDialog>,
    validation: &Validation,
    height: Pixels,
    cx: &App,
) -> Div {
    let manual = state.draft.manual_xml;
    let action_btn = if state.is_xml_only() {
        None
    } else if manual {
        let form = form.clone();
        Some(
            Button::new("xml-back-to-fields")
                .debug_selector(|| "xml-back-to-fields".into())
                .outline()
                .small()
                .label(words::BACK_TO_FIELDS)
                .accessibility_label(words::BACK_TO_FIELDS)
                .on_click(move |_, _, cx| {
                    form.update(cx, |form, cx| {
                        form.confirm = Some(XmlConfirm::BackToFields);
                        cx.notify();
                    });
                }),
        )
    } else {
        let form = form.clone();
        Some(
            Button::new("xml-edit-by-hand")
                .debug_selector(|| "xml-edit-by-hand".into())
                .outline()
                .small()
                .label(words::EDIT_BY_HAND)
                .accessibility_label(words::EDIT_BY_HAND)
                .on_click(move |_, _, cx| {
                    form.update(cx, |form, cx| {
                        form.confirm = Some(XmlConfirm::EditByHand);
                        cx.notify();
                    });
                }),
        )
    };

    let confirm_bar = state.confirm.map(|which| {
        let (msg, ok_label, ok_id) = match which {
            XmlConfirm::EditByHand => (words::CONFIRM_EDIT_XML, words::EDIT_XML_ACTION, "xml-confirm-edit"),
            XmlConfirm::BackToFields => {
                (words::CONFIRM_BACK_TO_FIELDS, words::DISCARD_XML_ACTION, "xml-confirm-back")
            }
        };
        let ok_form = form.clone();
        let cancel_form = form.clone();
        v_flex()
            .flex_none()
            .w_full()
            .gap_1p5()
            .child(look::notice("xml-confirm-notice", msg, true, cx))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("xml-confirm-cancel")
                            .debug_selector(|| "xml-confirm-cancel".into())
                            .outline()
                            .xsmall()
                            .label(words::CANCEL)
                            .on_click(move |_, _, cx| {
                                cancel_form.update(cx, |form, cx| {
                                    form.confirm = None;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        look::evident(Button::new(ok_id), cx)
                            .debug_selector(move || ok_id.into())
                            .xsmall()
                            .label(ok_label)
                            .on_click(move |_, window, cx| {
                                ok_form.update(cx, |form, cx| match which {
                                    XmlConfirm::EditByHand => form.confirm_edit_by_hand(window, cx),
                                    XmlConfirm::BackToFields => form.confirm_back_to_fields(window, cx),
                                });
                            }),
                    ),
            )
    });

    let xml_only = state.is_xml_only().then(|| {
        div().flex_none().debug_selector(|| "filter-xml-only".into()).child(look::notice(
            "filter-xml-only",
            library_words::XML_ONLY_NOTICE,
            false,
            cx,
        ))
    });

    let preview_filter = (!manual).then(|| state.draft.preview_filter());
    let user_note = preview_filter
        .as_ref()
        .is_some_and(Filter::has_unresolved_users)
        .then(|| hint("xml-user-sid-note", words::XML_USER_SID_NOTE.into(), cx));
    let time_note = preview_filter
        .as_ref()
        .is_some_and(Filter::has_custom_times)
        .then(|| hint("xml-time-utc-note", words::XML_TIME_UTC_NOTE.into(), cx));

    let names_note = (manual && names_a_user(&state.draft.xml_text))
        .then(|| hint("xml-names-note", words::XML_NAMES_NOTE.into(), cx));

    let err = validation.xml.as_ref().map(|e| {
        div().flex_none().debug_selector(|| "filter-xml-error".into()).child(field_error(
            "filter-xml-error",
            e.to_string(),
            cx,
        ))
    });

    let editor = div()
        .w_full()
        .flex_1()
        .min_h_0()
        .debug_selector(|| "filter-xml-editor".into())
        // Let Tab move focus out of the XML box so keyboard users are never trapped.
        .capture_action(|_: &IndentInline, window: &mut Window, cx: &mut App| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .capture_action(|_: &OutdentInline, window: &mut Window, cx: &mut App| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
        .child(
            Textarea::new(&state.xml)
                .small()
                .h_full()
                .readonly(!manual)
                .font_family("Consolas")
                .aria_label(words::XML_QUERY_A11Y),
        );

    v_flex()
        .w_full()
        .h(height)
        .gap_2()
        .children(
            action_btn
                .map(|button| h_flex().w_full().flex_none().justify_between().items_center().child(button)),
        )
        .children(xml_only)
        .children(confirm_bar)
        .children(user_note)
        .children(time_note)
        .children(names_note)
        .child(editor)
        .children(err)
}
