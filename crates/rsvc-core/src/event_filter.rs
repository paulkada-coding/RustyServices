//! Pure filter model, parsing, validation, summary text and Windows Event Log XML query generation.
//! No Windows or UI code: everything here is tested on invented data.

use crate::{event_about::About, log_event::EventTime, logs::LogName, time::LocalTime};
use std::{fmt, fmt::Write as _, sync::Arc};

/// Maximum characters accepted in the Event IDs input.
pub const MAX_EVENT_IDS_CHARS: usize = 1_000;
/// Maximum characters accepted in a comma-separated text list (users, computers) or a typed source name.
pub const MAX_TEXT_LIST_CHARS: usize = 1_000;
/// Maximum characters accepted in a manual XML query.
pub const MAX_XML_QUERY_CHARS: usize = 32_000;
/// Maximum registered event sources read from Windows.
pub const MAX_PUBLISHERS: usize = 10_000;
/// Maximum task categories or keywords read for one event source.
pub const MAX_PUBLISHER_ITEMS: usize = 1_000;
/// Maximum characters kept in the filter summary strip before cutting with `…`.
pub const MAX_SUMMARY_CHARS: usize = 160;

/// Bitmask covering all eight standard Windows event keywords.
pub const STANDARD_KEYWORDS_MASK: u64 = 0x00FF_0000_0000_0000;

/// A standard keyword defined by Windows for every event source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StandardKeyword {
    pub mask: u64,
    pub name: &'static str,
}

/// The eight standard keywords of Windows Event Viewer.
pub const STANDARD_KEYWORDS: [StandardKeyword; 8] = [
    StandardKeyword { mask: 0x0001_0000_0000_0000, name: "Response time" },
    StandardKeyword { mask: 0x0002_0000_0000_0000, name: "WDI context" },
    StandardKeyword { mask: 0x0004_0000_0000_0000, name: "WDI diagnostics" },
    StandardKeyword { mask: 0x0008_0000_0000_0000, name: "SQM" },
    StandardKeyword { mask: 0x0010_0000_0000_0000, name: "Audit failure" },
    StandardKeyword { mask: 0x0020_0000_0000_0000, name: "Audit success" },
    StandardKeyword { mask: 0x0040_0000_0000_0000, name: "Correlation hint" },
    StandardKeyword { mask: 0x0080_0000_0000_0000, name: "Classic" },
];

/// A task category declared by an event source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskCategory {
    pub value: u32,
    pub name: Arc<str>,
}

/// A keyword bit and its display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeywordDef {
    pub mask: u64,
    pub name: Arc<str>,
}

/// Task categories and keywords declared by one event source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceDetails {
    pub tasks: Vec<TaskCategory>,
    pub keywords: Vec<KeywordDef>,
}

/// Combines the standard keywords with those declared by a single chosen source.
/// A source keyword with the same bit replaces the standard one.
pub fn merged_keywords(source: Option<&[KeywordDef]>) -> Vec<KeywordDef> {
    let mut out: Vec<KeywordDef> =
        STANDARD_KEYWORDS.iter().map(|kw| KeywordDef { mask: kw.mask, name: Arc::from(kw.name) }).collect();
    if let Some(extra) = source {
        for kw in extra {
            if kw.mask == 0 {
                continue;
            }
            if let Some(existing) = out.iter_mut().find(|item| item.mask == kw.mask) {
                existing.name = kw.name.clone();
            } else {
                out.push(kw.clone());
            }
        }
    }
    out
}

/// Time window offered by "Logged" in the filter dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Logged {
    #[default]
    Any,
    LastHour,
    Last12Hours,
    Last24Hours,
    Last7Days,
    Last30Days,
    /// Local date and time of the PC; `None` means from the first event / to the last event.
    Custom {
        from: Option<EventTime>,
        to: Option<EventTime>,
    },
}

impl Logged {
    pub fn is_any(self) -> bool {
        matches!(self, Self::Any | Self::Custom { from: None, to: None })
    }

    pub fn has_custom_times(self) -> bool {
        matches!(self, Self::Custom { from: Some(_), .. } | Self::Custom { to: Some(_), .. })
    }

    fn relative_millis(self) -> Option<u64> {
        match self {
            Self::LastHour => Some(3_600_000),
            Self::Last12Hours => Some(43_200_000),
            Self::Last24Hours => Some(86_400_000),
            Self::Last7Days => Some(604_800_000),
            Self::Last30Days => Some(2_592_000_000),
            Self::Any | Self::Custom { .. } => None,
        }
    }
}

/// The five severity levels that can be checked in the filter dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterLevel {
    Critical,
    Error,
    Warning,
    Information,
    Verbose,
}

impl FilterLevel {
    pub const ALL: [Self; 5] = [Self::Critical, Self::Error, Self::Warning, Self::Information, Self::Verbose];

    pub fn label(self) -> &'static str {
        match self {
            Self::Critical => "Critical",
            Self::Error => "Error",
            Self::Warning => "Warning",
            Self::Information => "Information",
            Self::Verbose => "Verbose",
        }
    }

    fn push_xpath(self, out: &mut Vec<&'static str>) {
        match self {
            Self::Critical => out.push("Level=1"),
            Self::Error => out.push("Level=2"),
            Self::Warning => out.push("Level=3"),
            // Windows represents Information as both level 4 and level 0.
            Self::Information => {
                out.push("Level=4");
                out.push("Level=0");
            }
            Self::Verbose => out.push("Level=5"),
        }
    }
}

/// Inclusive range of event IDs (`start <= end`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdRange {
    pub start: u16,
    pub end: u16,
}

impl IdRange {
    pub fn single(id: u16) -> Self {
        Self { start: id, end: id }
    }

    fn format_text(self) -> String {
        if self.start == self.end { self.start.to_string() } else { format!("{}-{}", self.start, self.end) }
    }

    fn format_xpath(self) -> String {
        if self.start == self.end {
            format!("EventID={}", self.start)
        } else {
            format!("(EventID >= {} and EventID <= {})", self.start, self.end)
        }
    }
}

/// Included and excluded event IDs parsed from Windows syntax (`1, 3, 5-99, -76`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventIds {
    pub include: Vec<IdRange>,
    pub exclude: Vec<IdRange>,
}

/// Why an Event IDs string could not be parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventIdsError {
    TooLong,
    ControlChar,
    EmptyItem,
    InvalidNumber,
    OutOfRange,
    RangeReversed,
    InvalidRange,
}

impl fmt::Display for EventIdsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLong => "Event IDs can be at most 1,000 characters long.",
            Self::ControlChar => "Control characters are not allowed.",
            Self::EmptyItem => "Remove empty items between commas.",
            Self::InvalidNumber => "Use numbers or ranges separated by commas, such as 1, 5-99, -76.",
            Self::OutOfRange => "Event IDs must be between 0 and 65535.",
            Self::RangeReversed => "In a range, the first number cannot be greater than the second.",
            Self::InvalidRange => "Write a range with two numbers separated by a dash, such as 5-99.",
        })
    }
}

impl EventIds {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    /// Parses Windows Event ID filter syntax: `1, 3, 5-99, -76`, including excluded ranges `-10-20`.
    pub fn parse(text: &str) -> Result<Self, EventIdsError> {
        if text.chars().count() > MAX_EVENT_IDS_CHARS {
            return Err(EventIdsError::TooLong);
        }
        if text.chars().any(char::is_control) {
            return Err(EventIdsError::ControlChar);
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Self::default());
        }
        let mut include = Vec::new();
        let mut exclude = Vec::new();
        for raw_item in trimmed.split(',') {
            let item = raw_item.trim();
            if item.is_empty() {
                return Err(EventIdsError::EmptyItem);
            }
            let (is_exclude, rest) = match item.strip_prefix('-') {
                Some(rest) => (true, rest.trim()),
                None => (false, item),
            };
            if rest.is_empty() {
                return Err(EventIdsError::InvalidNumber);
            }
            let range = parse_id_range(rest)?;
            if is_exclude {
                exclude.push(range);
            } else {
                include.push(range);
            }
        }
        Ok(Self { include, exclude })
    }

    /// Formats back to the comma-separated syntax accepted by [`Self::parse`].
    pub fn format(&self) -> String {
        let mut parts = Vec::with_capacity(self.include.len() + self.exclude.len());
        for range in &self.include {
            parts.push(range.format_text());
        }
        for range in &self.exclude {
            parts.push(format!("-{}", range.format_text()));
        }
        parts.join(", ")
    }
}

fn parse_id_range(text: &str) -> Result<IdRange, EventIdsError> {
    if let Some((left, right)) = text.split_once('-') {
        if right.contains('-') {
            return Err(EventIdsError::InvalidRange);
        }
        let (left, right) = (left.trim(), right.trim());
        if left.is_empty() || right.is_empty() {
            return Err(EventIdsError::InvalidRange);
        }
        let start = parse_event_id(left)?;
        let end = parse_event_id(right)?;
        if start > end {
            return Err(EventIdsError::RangeReversed);
        }
        Ok(IdRange { start, end })
    } else {
        Ok(IdRange::single(parse_event_id(text)?))
    }
}

fn parse_event_id(text: &str) -> Result<u16, EventIdsError> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(EventIdsError::InvalidNumber);
    }
    text.parse::<u16>().map_err(|_| EventIdsError::OutOfRange)
}

/// Why a text field (source, user, computer) is not valid for a Windows XPath query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextError {
    TooLong,
    ControlChar,
    BothQuotes,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLong => "Text can be at most 1,000 characters long.",
            Self::ControlChar => "Control characters are not allowed.",
            Self::BothQuotes => "Cannot contain both single (') and double (\") quotes.",
        })
    }
}

/// Checks one text value that will become an XPath string literal.
pub fn validate_text(text: &str) -> Result<(), TextError> {
    if text.chars().count() > MAX_TEXT_LIST_CHARS {
        return Err(TextError::TooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(TextError::ControlChar);
    }
    if text.contains('\'') && text.contains('"') {
        return Err(TextError::BothQuotes);
    }
    Ok(())
}

/// Parses a comma-separated list of names (users or computers), validating every item.
pub fn parse_text_list(text: &str) -> Result<Vec<String>, TextError> {
    if text.chars().count() > MAX_TEXT_LIST_CHARS {
        return Err(TextError::TooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(TextError::ControlChar);
    }
    let mut items = Vec::new();
    for raw in text.split(',') {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        if item.contains('\'') && item.contains('"') {
            return Err(TextError::BothQuotes);
        }
        if !items.iter().any(|existing: &String| existing == item) {
            items.push(item.to_owned());
        }
    }
    Ok(items)
}

/// Why a custom date or time is not valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DateTimeError {
    InvalidDate,
    InvalidTime,
    EndBeforeStart,
}

impl fmt::Display for DateTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDate => "Write a valid date as YYYY-MM-DD.",
            Self::InvalidTime => "Write a valid time as HH:MM:SS.",
            Self::EndBeforeStart => "The end time cannot be earlier than the start time.",
        })
    }
}

/// Parses local date (`YYYY-MM-DD`) and time (`HH:MM:SS` or `HH:MM`) with calendar validation.
pub fn parse_date_time(date: &str, time: &str) -> Result<EventTime, DateTimeError> {
    let mut d = date.trim().split('-');
    let (Some(y), Some(m), Some(day), None) = (d.next(), d.next(), d.next(), d.next()) else {
        return Err(DateTimeError::InvalidDate);
    };
    if y.len() != 4 || !y.bytes().all(|b| b.is_ascii_digit()) {
        return Err(DateTimeError::InvalidDate);
    }
    let year: i32 = y.parse().map_err(|_| DateTimeError::InvalidDate)?;
    let month: u32 = m.parse().map_err(|_| DateTimeError::InvalidDate)?;
    let day: u32 = day.parse().map_err(|_| DateTimeError::InvalidDate)?;
    if !(1601..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days_in(year, month)).contains(&day)
    {
        return Err(DateTimeError::InvalidDate);
    }

    let mut t = time.trim().split(':');
    let (Some(h), Some(min)) = (t.next(), t.next()) else {
        return Err(DateTimeError::InvalidTime);
    };
    let sec = t.next();
    if t.next().is_some() {
        return Err(DateTimeError::InvalidTime);
    }
    let parse_part = |s: &str, max: u32| -> Result<u32, DateTimeError> {
        if s.is_empty() || s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DateTimeError::InvalidTime);
        }
        let val: u32 = s.parse().map_err(|_| DateTimeError::InvalidTime)?;
        if val < max { Ok(val) } else { Err(DateTimeError::InvalidTime) }
    };
    let hour = parse_part(h, 24)?;
    let minute = parse_part(min, 60)?;
    let second = match sec {
        Some(s) => parse_part(s, 60)? as u8,
        None => 0,
    };

    Ok(EventTime { time: LocalTime { year, month, day, hour, minute }, second })
}

pub fn format_date(time: EventTime) -> String {
    let LocalTime { year, month, day, .. } = time.time;
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn format_clock(time: EventTime) -> String {
    let LocalTime { hour, minute, .. } = time.time;
    format!("{hour:02}:{minute:02}:{:02}", time.second)
}

fn days_in(year: i32, month: u32) -> u32 {
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => 31,
    }
}

/// Why a hand-written XML query is refused before sending it to Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XmlError {
    Empty,
    TooLong,
    ControlChar,
    Malformed,
    WrongRoot,
    FilePath,
    /// In a view: opening it would send who the user is to another PC.
    NetworkPath,
    OtherLog(String),
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Write a QueryList XML query, or go back to the fields."),
            Self::TooLong => f.write_str("The XML query can be at most 32,000 characters long."),
            Self::ControlChar => f.write_str("Control characters are not allowed in the XML query."),
            Self::Malformed => f.write_str("The XML is not well formed."),
            Self::WrongRoot => f.write_str("The root element must be QueryList."),
            Self::FilePath => f.write_str(concat!(
                "This query names a file. ",
                "Only the open log can be filtered here; to look in others make a view.",
            )),
            Self::NetworkPath => f.write_str(
                "This query names a file on the network. Opening it would send your credentials to that PC.",
            ),
            Self::OtherLog(other) => write!(
                f,
                "This query names another log (“{other}”). \
                 Only the open log can be filtered here; to look in others make a view.",
            ),
        }
    }
}

/// True when `text` has the syntax of a Windows SID (`S-1-5-18`, `S-1-5-21-...`).
pub fn is_sid(text: &str) -> bool {
    normalize_sid(text).is_some()
}

/// Returns the canonical `S-...` form if `text` is a valid SID string.
pub fn normalize_sid(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix("S-").or_else(|| trimmed.strip_prefix("s-"))?;
    let mut parts = rest.split('-');
    let rev = parts.next()?;
    if rev.is_empty() || !rev.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let _: u8 = rev.parse().ok()?;
    let auth = parts.next()?;
    if auth.is_empty() || !auth.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let _: u64 = auth.parse().ok()?;
    let mut sub_count = 0usize;
    for sub in parts {
        if sub.is_empty() || !sub.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let _: u32 = sub.parse().ok()?;
        sub_count += 1;
    }
    (sub_count >= 1).then(|| format!("S-{rest}"))
}

/// Structured filter built from the fields of the Filter tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// For a view: the logs where to look, in place of the open one.
    pub logs: Vec<LogName>,
    /// Only the events about this service or task.
    pub about: Option<About>,
    pub logged: Logged,
    pub levels: Vec<FilterLevel>,
    pub sources: Vec<String>,
    pub event_ids: EventIds,
    /// Task category IDs, applied only when `sources.len() == 1`.
    pub tasks: Vec<u32>,
    /// Combined keyword bitmask; `0` means no keyword filter.
    pub keywords: u64,
    pub users: Vec<String>,
    pub computers: Vec<String>,
}

/// What can be sent to open a filtered event log.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::large_enum_variant, reason = "there is one for each filtered log, behind an `Arc`")]
pub enum Query {
    Fields(Filter),
    Xml(String),
}

impl Query {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Fields(filter) => filter.is_empty(),
            Self::Xml(xml) => xml.trim().is_empty(),
        }
    }
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.logs.is_empty()
            && self.about.is_none()
            && self.logged.is_any()
            && self.levels.is_empty()
            && self.sources.is_empty()
            && self.event_ids.is_empty()
            && self.keywords == 0
            && self.users.is_empty()
            && self.computers.is_empty()
    }

    pub fn has_unresolved_users(&self) -> bool {
        self.users.iter().any(|user| !is_sid(user))
    }

    pub fn has_custom_times(&self) -> bool {
        self.logged.has_custom_times()
    }

    /// Validates all text fields (sources, users, computers) against XPath quoting and control-char rules.
    pub fn validate(&self) -> Result<(), TextError> {
        for text in self.sources.iter().chain(&self.users).chain(&self.computers) {
            validate_text(text)?;
        }
        Ok(())
    }

    /// Builds the Windows Event Log `QueryList` XML directly from the fields (times formatted as given,
    /// user entries kept as written). Suitable for previews and pure tests.
    pub fn to_xml(&self, log: &LogName) -> String {
        let Ok(xml) = self.to_xml_resolved(log, |t| t, |user| Ok(user.to_owned())) else {
            return empty_query_xml(log);
        };
        xml
    }

    /// Builds the Windows Event Log `QueryList` XML, converting local times to UTC and resolving user names
    /// to SIDs through the given closures.
    pub fn to_xml_resolved(
        &self,
        log: &LogName,
        local_to_utc: impl Fn(EventTime) -> EventTime,
        resolve_user: impl Fn(&str) -> Result<String, String>,
    ) -> Result<String, String> {
        let mut conditions: Vec<String> = Vec::new();

        if let Some(source) = self.about.as_ref().and_then(About::source) {
            conditions.push(format!("Provider[@Name={}]", xpath_literal(source)?));
        }

        if !self.sources.is_empty() {
            let mut parts = Vec::with_capacity(self.sources.len());
            for source in &self.sources {
                let lit = xpath_literal(source)?;
                parts.push(format!("@Name={lit}"));
            }
            conditions.push(format!("Provider[{}]", parts.join(" or ")));
        }

        if !self.levels.is_empty() {
            let mut parts = Vec::new();
            for level in FilterLevel::ALL {
                if self.levels.contains(&level) {
                    level.push_xpath(&mut parts);
                }
            }
            if !parts.is_empty() {
                conditions.push(format!("({})", parts.join(" or ")));
            }
        }

        if self.sources.len() == 1 && !self.tasks.is_empty() {
            let parts: Vec<String> = self.tasks.iter().map(|t| format!("Task = {t}")).collect();
            conditions.push(format!("({})", parts.join(" or ")));
        }

        if self.keywords != 0 {
            conditions.push(format!("(band(Keywords,{}))", self.keywords));
        }

        if !self.event_ids.include.is_empty() {
            let parts: Vec<String> = self.event_ids.include.iter().map(|r| r.format_xpath()).collect();
            conditions.push(format!("( ({}) )", parts.join(" or ")));
        }

        if let Some(ms) = self.logged.relative_millis() {
            conditions.push(format!("TimeCreated[timediff(@SystemTime) <= {ms}]"));
        } else if let Logged::Custom { from, to } = self.logged {
            let mut time_parts = Vec::new();
            if let Some(start) = from {
                let utc = local_to_utc(start);
                time_parts.push(format!("@SystemTime>='{}'", format_utc(utc, "000")));
            }
            if let Some(end) = to {
                let utc = local_to_utc(end);
                time_parts.push(format!("@SystemTime<='{}'", format_utc(utc, "999")));
            }
            if !time_parts.is_empty() {
                conditions.push(format!("TimeCreated[{}]", time_parts.join(" and ")));
            }
        }

        if !self.users.is_empty() {
            let mut parts = Vec::with_capacity(self.users.len());
            for user in &self.users {
                let resolved = resolve_user(user)?;
                let lit = xpath_literal(&resolved)?;
                parts.push(format!("@UserID={lit}"));
            }
            conditions.push(format!("Security[{}]", parts.join(" or ")));
        }

        if !self.computers.is_empty() {
            let mut parts = Vec::with_capacity(self.computers.len());
            for computer in &self.computers {
                let lit = xpath_literal(computer)?;
                parts.push(format!("Computer={lit}"));
            }
            conditions.push(format!("({})", parts.join(" or ")));
        }

        let system = (!conditions.is_empty()).then(|| format!("System[{}]", conditions.join(" and ")));
        let about = self.about.as_ref().map(About::condition).transpose()?;
        let parts: Vec<String> = system.into_iter().chain(about).collect();
        let select = if parts.is_empty() {
            "*".to_owned()
        } else {
            format!("*[{}]", escape_xml_text(&parts.join(" and ")))
        };

        let logs = if self.logs.is_empty() { std::slice::from_ref(log) } else { &self.logs[..] };
        let paths: Vec<String> = logs.iter().map(|log| escape_xml_attr(&log.0)).collect();
        // One question for all of them, as the Event Viewer writes it.
        let mut xml = format!("<QueryList><Query Id=\"0\" Path=\"{}\">", paths[0]);
        for path in &paths {
            let _ = write!(xml, "<Select Path=\"{path}\">{select}</Select>");
        }
        if !self.event_ids.exclude.is_empty() {
            let parts: Vec<String> = self.event_ids.exclude.iter().map(|r| r.format_xpath()).collect();
            let suppress = escape_xml_text(&format!("*[System[({})]]", parts.join(" or ")));
            for path in &paths {
                let _ = write!(xml, "<Suppress Path=\"{path}\">{suppress}</Suppress>");
            }
        }
        xml.push_str("</Query></QueryList>");
        Ok(xml)
    }

    /// Plain-English summary of the active fields, joined with `; ` and cut with `…` if long.
    pub fn summary(&self) -> String {
        self.summary_with(None)
    }

    /// Same as [`Self::summary`], using task and keyword names from `details` when available.
    pub fn summary_with(&self, details: Option<&SourceDetails>) -> String {
        let mut parts: Vec<String> = self.about.iter().map(About::words).collect();

        if !self.levels.is_empty() {
            let names: Vec<&str> = FilterLevel::ALL
                .into_iter()
                .filter(|level| self.levels.contains(level))
                .map(FilterLevel::label)
                .collect();
            if !names.is_empty() {
                parts.push(names.join(", "));
            }
        }

        match self.logged {
            Logged::Any | Logged::Custom { from: None, to: None } => {}
            Logged::LastHour => parts.push("last hour".into()),
            Logged::Last12Hours => parts.push("last 12 hours".into()),
            Logged::Last24Hours => parts.push("last 24 hours".into()),
            Logged::Last7Days => parts.push("last 7 days".into()),
            Logged::Last30Days => parts.push("last 30 days".into()),
            Logged::Custom { from: Some(f), to: Some(t) } => {
                parts.push(format!("from {} to {}", f.format(), t.format()));
            }
            Logged::Custom { from: Some(f), to: None } => parts.push(format!("from {}", f.format())),
            Logged::Custom { from: None, to: Some(t) } => parts.push(format!("to {}", t.format())),
        }

        if !self.sources.is_empty() {
            parts.push(named_list("source", "sources", &self.sources));
        }

        if !self.event_ids.is_empty() {
            let text = self.event_ids.format();
            let prefix = if self.event_ids.include.len() == 1
                && self.event_ids.exclude.is_empty()
                && self.event_ids.include[0].start == self.event_ids.include[0].end
            {
                "ID"
            } else {
                "IDs"
            };
            parts.push(format!("{prefix} {text}"));
        }

        if self.sources.len() == 1 && !self.tasks.is_empty() {
            let names: Vec<String> = self
                .tasks
                .iter()
                .map(|&id| {
                    details
                        .and_then(|d| d.tasks.iter().find(|t| t.value == id))
                        .map(|t| t.name.to_string())
                        .unwrap_or_else(|| id.to_string())
                })
                .collect();
            parts.push(named_list("task", "tasks", &names));
        }

        if self.keywords != 0 {
            let all = merged_keywords(details.map(|d| d.keywords.as_slice()));
            let mut names = Vec::new();
            let mut remaining = self.keywords;
            for kw in &all {
                if kw.mask != 0 && (remaining & kw.mask) == kw.mask {
                    names.push(kw.name.to_string());
                    remaining &= !kw.mask;
                }
            }
            if remaining != 0 {
                names.push(format!("0x{remaining:X}"));
            }
            parts.push(named_list("keyword", "keywords", &names));
        }

        if !self.users.is_empty() {
            parts.push(named_list("user", "users", &self.users));
        }

        if !self.computers.is_empty() {
            parts.push(named_list("computer", "computers", &self.computers));
        }

        cut_ellipsis(&parts.join("; "), MAX_SUMMARY_CHARS)
    }
}

fn named_list(singular: &str, plural: &str, items: &[String]) -> String {
    match items {
        [one] => format!("{singular} {one}"),
        many => format!("{plural} {}", many.join(", ")),
    }
}

fn cut_ellipsis(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn empty_query_xml(log: &LogName) -> String {
    let path = escape_xml_attr(&log.0);
    format!(
        "<QueryList><Query Id=\"0\" Path=\"{path}\"><Select Path=\"{path}\">*</Select></Query></QueryList>"
    )
}

fn format_utc(time: EventTime, millis: &str) -> String {
    let LocalTime { year, month, day, hour, minute } = time.time;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{:02}.{millis}Z", time.second)
}

/// Wraps `text` as a safe Windows XPath string literal. Refuses control characters and strings containing both
/// single and double quotes so no input can ever break out of the string literal.
pub(crate) fn xpath_literal(text: &str) -> Result<String, String> {
    if text.chars().any(char::is_control) {
        return Err(TextError::ControlChar.to_string());
    }
    let has_single = text.contains('\'');
    let has_double = text.contains('"');
    if has_single && has_double {
        return Err(TextError::BothQuotes.to_string());
    }
    if has_single { Ok(format!("\"{text}\"")) } else { Ok(format!("'{text}'")) }
}

/// `>` stays as it is where XML allows it: in what is between quotes Windows loses the spaces after a character written in another
/// way, and finds nothing. For `&` and `<` there is no other way: see [`crate::task_event::is_lost_in_xml`].
pub(crate) fn escape_xml_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace("]]>", "]]&gt;")
}

fn escape_xml_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(name: &str) -> LogName {
        LogName(name.into())
    }

    fn et(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u8) -> EventTime {
        EventTime { time: LocalTime { year, month, day, hour, minute }, second }
    }

    #[test]
    fn event_ids_every_form_spaces_wrong_ones_and_limits() {
        assert_eq!(EventIds::parse(""), Ok(EventIds::default()));
        assert_eq!(EventIds::parse("   "), Ok(EventIds::default()));

        let parsed = EventIds::parse(" 1 , 3 , 5 - 99 , -76 , -10-20 , 0 , 65535 , 42-42 ").unwrap();
        assert_eq!(
            parsed.include,
            [
                IdRange::single(1),
                IdRange::single(3),
                IdRange { start: 5, end: 99 },
                IdRange::single(0),
                IdRange::single(65535),
                IdRange { start: 42, end: 42 },
            ]
        );
        assert_eq!(parsed.exclude, [IdRange::single(76), IdRange { start: 10, end: 20 }]);
        assert_eq!(EventIds::parse(&parsed.format()), Ok(parsed));

        assert_eq!(EventIds::parse("1,,2"), Err(EventIdsError::EmptyItem));
        assert_eq!(EventIds::parse(",1"), Err(EventIdsError::EmptyItem));
        assert_eq!(EventIds::parse("1,"), Err(EventIdsError::EmptyItem));
        assert_eq!(EventIds::parse("abc"), Err(EventIdsError::InvalidNumber));
        assert_eq!(EventIds::parse("-"), Err(EventIdsError::InvalidNumber));
        assert_eq!(EventIds::parse("--5"), Err(EventIdsError::InvalidRange));
        assert_eq!(EventIds::parse("65536"), Err(EventIdsError::OutOfRange));
        assert_eq!(EventIds::parse("999999"), Err(EventIdsError::OutOfRange));
        assert_eq!(EventIds::parse("99-5"), Err(EventIdsError::RangeReversed));
        assert_eq!(EventIds::parse("-20-10"), Err(EventIdsError::RangeReversed));
        assert_eq!(EventIds::parse("1-2-3"), Err(EventIdsError::InvalidRange));
        assert_eq!(EventIds::parse("5-"), Err(EventIdsError::InvalidRange));
        assert_eq!(EventIds::parse("1\n2"), Err(EventIdsError::ControlChar));
        assert_eq!(EventIds::parse("1\t2"), Err(EventIdsError::ControlChar));

        // 1,000 characters allowed, 1,001 refused.
        let mut exact = "1,".repeat(499);
        exact.push_str("12");
        assert_eq!(exact.chars().count(), 1_000);
        assert!(EventIds::parse(&exact).is_ok());
        exact.push('3');
        assert_eq!(exact.chars().count(), 1_001);
        assert_eq!(EventIds::parse(&exact), Err(EventIdsError::TooLong));
    }

    #[test]
    fn xml_of_every_field_alone_and_all_together() {
        let sys = log("System");

        // Relative time
        let f = Filter { logged: Logged::LastHour, ..Default::default() };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[TimeCreated[timediff(@SystemTime) &lt;= 3600000]]]",
                "</Select></Query></QueryList>",
            )
        );

        // Custom times
        let f = Filter {
            logged: Logged::Custom {
                from: Some(et(2026, 12, 27, 10, 0, 0)),
                to: Some(et(2026, 12, 27, 11, 0, 0)),
            },
            ..Default::default()
        };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[TimeCreated[@SystemTime>='2026-12-27T10:00:00.000Z' ",
                "and @SystemTime&lt;='2026-12-27T11:00:00.999Z']]]",
                "</Select></Query></QueryList>",
            )
        );

        // Information is levels 4 and 0
        let f = Filter { levels: vec![FilterLevel::Information], ..Default::default() };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[(Level=4 or Level=0)]]</Select></Query></QueryList>",
            )
        );

        // Tasks (only when exactly one source is chosen)
        let f = Filter { sources: vec!["MySrc".into()], tasks: vec![1, 2], ..Default::default() };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[Provider[@Name='MySrc'] and (Task = 1 or Task = 2)]]",
                "</Select></Query></QueryList>",
            )
        );
        // Tasks ignored when two sources are chosen
        let f2 = Filter { sources: vec!["A".into(), "B".into()], tasks: vec![1, 2], ..Default::default() };
        assert!(!f2.to_xml(&sys).contains("Task"));

        // Keywords in decimal
        let f = Filter { keywords: 0x0080_0000_0000_0000 | 0x0010_0000_0000_0000, ..Default::default() };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[(band(Keywords,40532396646334464))]]</Select></Query></QueryList>",
            )
        );

        // User
        let f = Filter { users: vec!["S-1-5-18".into()], ..Default::default() };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[Security[@UserID='S-1-5-18']]]</Select></Query></QueryList>",
            )
        );

        // Computer
        let f = Filter { computers: vec!["a".into(), "b".into()], ..Default::default() };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[(Computer='a' or Computer='b')]]</Select></Query></QueryList>",
            )
        );

        // Prompt's combined example
        let f = Filter {
            logged: Logged::LastHour,
            levels: vec![FilterLevel::Critical, FilterLevel::Error],
            sources: vec!["a".into(), "b".into()],
            event_ids: EventIds::parse("1,5-99,-76").unwrap(),
            ..Default::default()
        };
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[Provider[@Name='a' or @Name='b'] and (Level=1 or Level=2) ",
                "and ( (EventID=1 or (EventID >= 5 and EventID &lt;= 99)) ) ",
                "and TimeCreated[timediff(@SystemTime) &lt;= 3600000]]]</Select>",
                "<Suppress Path=\"System\">*[System[(EventID=76)]]</Suppress></Query></QueryList>",
            )
        );

        // All fields together
        let all = Filter {
            logs: Vec::new(),
            about: None,
            logged: Logged::Last24Hours,
            levels: vec![FilterLevel::Critical, FilterLevel::Verbose],
            sources: vec!["Src".into()],
            event_ids: EventIds::parse("10,-20-30").unwrap(),
            tasks: vec![7],
            keywords: 0x0080_0000_0000_0000,
            users: vec!["S-1-5-18".into()],
            computers: vec!["PC1".into()],
        };
        assert_eq!(
            all.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[Provider[@Name='Src'] and (Level=1 or Level=5) and (Task = 7) ",
                "and (band(Keywords,36028797018963968)) and ( (EventID=10) ) ",
                "and TimeCreated[timediff(@SystemTime) &lt;= 86400000] ",
                "and Security[@UserID='S-1-5-18'] and (Computer='PC1')]]</Select>",
                "<Suppress Path=\"System\">*[System[((EventID >= 20 and EventID &lt;= 30))]]",
                "</Suppress></Query></QueryList>",
            )
        );
    }

    #[test]
    fn a_view_asks_the_same_to_each_of_its_logs() {
        let f = Filter {
            logs: vec![log("A"), log("B")],
            event_ids: EventIds::parse("-76").unwrap(),
            ..Default::default()
        };
        assert_eq!(
            f.to_xml(&LogName::view("x")),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"A\"><Select Path=\"A\">*</Select><Select Path=\"B\">*</Select>",
                "<Suppress Path=\"A\">*[System[(EventID=76)]]</Suppress>",
                "<Suppress Path=\"B\">*[System[(EventID=76)]]</Suppress></Query></QueryList>",
            )
        );
        assert!(!Filter { logs: vec![log("A")], ..Default::default() }.is_empty());
    }

    #[test]
    fn only_exclusions_uses_star_for_select() {
        let f = Filter { event_ids: EventIds::parse("-76,-100-110").unwrap(), ..Default::default() };
        assert!(!f.is_empty());
        assert_eq!(
            f.to_xml(&log("System")),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">*</Select>",
                "<Suppress Path=\"System\">*[System[(EventID=76 or ",
                "(EventID >= 100 and EventID &lt;= 110))]]</Suppress></Query></QueryList>",
            )
        );
    }

    #[test]
    fn quotes_special_chars_and_control_chars_cannot_change_query_structure() {
        let sys = log("System");

        // Single quote -> wrapped in double quotes; XML specials escaped.
        let tricky = "O'Brien ]]> & <tag>";
        for f in [
            Filter { sources: vec![tricky.into()], ..Default::default() },
            Filter { users: vec![tricky.into()], ..Default::default() },
            Filter { computers: vec![tricky.into()], ..Default::default() },
        ] {
            assert_eq!(f.validate(), Ok(()));
            let xml = f.to_xml(&sys);
            assert!(xml.contains("\"O'Brien ]]&gt; &amp; &lt;tag>\""), "{xml}");
            assert!(!xml.contains("]]>"), "must not contain raw CDATA end: {xml}");
            assert!(!xml.contains("<tag>"), "must escape tags: {xml}");
        }

        // Double quote -> wrapped in single quotes.
        let with_double = "Say \"hi\" or 1=1]";
        let f = Filter { computers: vec![with_double.into()], ..Default::default() };
        assert_eq!(f.validate(), Ok(()));
        assert_eq!(
            f.to_xml(&sys),
            concat!(
                "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">",
                "*[System[(Computer='Say \"hi\" or 1=1]')]]</Select></Query></QueryList>",
            )
        );

        // Both kinds of quotes -> refused in every text field.
        let both = "a'b\"c";
        assert_eq!(validate_text(both), Err(TextError::BothQuotes));
        assert_eq!(parse_text_list(both), Err(TextError::BothQuotes));
        for f in [
            Filter { sources: vec![both.into()], ..Default::default() },
            Filter { users: vec![both.into()], ..Default::default() },
            Filter { computers: vec![both.into()], ..Default::default() },
        ] {
            assert_eq!(f.validate(), Err(TextError::BothQuotes));
            assert!(f.to_xml_resolved(&sys, |t| t, |u| Ok(u.into())).is_err());
        }

        // Control characters -> refused in every text field.
        for bad in ["a\0b", "a\nb", "a\rb", "a\tb", "a\x1fb"] {
            assert_eq!(validate_text(bad), Err(TextError::ControlChar));
            assert_eq!(parse_text_list(bad), Err(TextError::ControlChar));
            for f in [
                Filter { sources: vec![bad.into()], ..Default::default() },
                Filter { users: vec![bad.into()], ..Default::default() },
                Filter { computers: vec![bad.into()], ..Default::default() },
            ] {
                assert_eq!(f.validate(), Err(TextError::ControlChar));
                assert!(f.to_xml_resolved(&sys, |t| t, |u| Ok(u.into())).is_err());
            }
        }
    }

    #[test]
    fn summary_text_and_merged_keywords() {
        let f = Filter {
            logged: Logged::Last24Hours,
            levels: vec![FilterLevel::Critical, FilterLevel::Error],
            sources: vec!["Service Control Manager".into()],
            ..Default::default()
        };
        assert_eq!(f.summary(), "Critical, Error; last 24 hours; source Service Control Manager");

        let many = Filter {
            logged: Logged::Custom { from: Some(et(2026, 12, 27, 10, 0, 0)), to: None },
            sources: vec!["S".into()],
            event_ids: EventIds::parse("7034").unwrap(),
            tasks: vec![3],
            keywords: 0x0080_0000_0000_0000,
            users: vec!["Alice".into()],
            computers: vec!["PC1".into(), "PC2".into()],
            ..Default::default()
        };
        let details = SourceDetails {
            tasks: vec![TaskCategory { value: 3, name: "Startup".into() }],
            keywords: vec![KeywordDef { mask: 0x0080_0000_0000_0000, name: "Custom Classic".into() }],
        };
        assert_eq!(
            many.summary_with(Some(&details)),
            concat!(
                "from 2026-12-27 10:00:00; source S; ID 7034; task Startup; ",
                "keyword Custom Classic; user Alice; computers PC1, PC2",
            )
        );

        let merged = merged_keywords(Some(&details.keywords));
        assert_eq!(merged.len(), 8, "same bit replaces standard keyword");
        assert!(merged.iter().any(|kw| kw.mask == 0x0080_0000_0000_0000 && &*kw.name == "Custom Classic"));

        // Long summary is cut with ellipsis.
        let long = Filter { sources: vec!["A".repeat(250)], ..Default::default() };
        let summary = long.summary();
        assert_eq!(summary.chars().count(), MAX_SUMMARY_CHARS + 1);
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn date_time_and_sid_parsing() {
        assert_eq!(parse_date_time("2024-02-29", "23:59:59"), Ok(et(2024, 2, 29, 23, 59, 59)));
        assert_eq!(parse_date_time("2026-12-27", "9:05"), Ok(et(2026, 12, 27, 9, 5, 0)));
        assert_eq!(parse_date_time("2026-02-29", "10:00:00"), Err(DateTimeError::InvalidDate));
        assert_eq!(parse_date_time("2026-13-01", "10:00:00"), Err(DateTimeError::InvalidDate));
        assert_eq!(parse_date_time("2026-12-27", "24:00:00"), Err(DateTimeError::InvalidTime));
        assert_eq!(parse_date_time("2026-12-27", "10:00:60"), Err(DateTimeError::InvalidTime));

        assert_eq!(normalize_sid("S-1-5-18").as_deref(), Some("S-1-5-18"));
        assert_eq!(normalize_sid("s-1-5-21-100-200-300-1001").as_deref(), Some("S-1-5-21-100-200-300-1001"));
        assert!(!is_sid("S-1-"));
        assert!(!is_sid("NT AUTHORITY\\SYSTEM"));
        assert!(!is_sid("S-1-5-abc"));
    }
}
