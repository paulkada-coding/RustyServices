//! Pure columns, ordering, grouping and column-settings serialization for the Event logs tab. No Windows or
//! UI code: everything here is tested on invented data.

use crate::{
    log_event::{self, EventTime},
    logs::{EventLine, Level},
    text::fold,
    time::LocalTime,
};
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{HashMap, HashSet},
    fmt::Write as _,
    sync::Arc,
};

/// Display label for the group that holds events with no value in the grouped column.
pub const NONE_GROUP: &str = "(none)";
/// Maximum size in bytes of the user's saved columns file.
pub const MAX_COLUMNS_FILE_BYTES: usize = 16 * 1024;
/// Minimum sensible column width in logical pixels.
pub const MIN_COLUMN_WIDTH: f32 = 50.;
/// Maximum sensible column width in logical pixels.
pub const MAX_COLUMN_WIDTH: f32 = 2400.;

/// Every column of the Event Viewer, plus our Sentence column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventColumn {
    Level,
    Keywords,
    Time,
    Source,
    Id,
    Task,
    User,
    Opcode,
    Log,
    Computer,
    ProcessId,
    ThreadId,
    ProcessorId,
    SessionId,
    KernelTime,
    UserTime,
    ProcessorTime,
    CorrelationId,
    RelativeCorrelationId,
    EventSourceName,
    Sentence,
}

impl EventColumn {
    /// All 21 columns in Event Viewer order, with Sentence last.
    pub const ALL: [Self; 21] = [
        Self::Level,
        Self::Keywords,
        Self::Time,
        Self::Source,
        Self::Id,
        Self::Task,
        Self::User,
        Self::Opcode,
        Self::Log,
        Self::Computer,
        Self::ProcessId,
        Self::ThreadId,
        Self::ProcessorId,
        Self::SessionId,
        Self::KernelTime,
        Self::UserTime,
        Self::ProcessorTime,
        Self::CorrelationId,
        Self::RelativeCorrelationId,
        Self::EventSourceName,
        Self::Sentence,
    ];

    /// Columns shown at first and after "Restore defaults".
    pub const DEFAULT: [Self; 5] = [Self::Level, Self::Time, Self::Source, Self::Id, Self::Sentence];

    /// Stable key saved in the user's columns file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Level => "level",
            Self::Keywords => "keywords",
            Self::Time => "time",
            Self::Source => "source",
            Self::Id => "id",
            Self::Task => "task",
            Self::User => "user",
            Self::Opcode => "opcode",
            Self::Log => "log",
            Self::Computer => "computer",
            Self::ProcessId => "process_id",
            Self::ThreadId => "thread_id",
            Self::ProcessorId => "processor_id",
            Self::SessionId => "session_id",
            Self::KernelTime => "kernel_time",
            Self::UserTime => "user_time",
            Self::ProcessorTime => "processor_time",
            Self::CorrelationId => "correlation_id",
            Self::RelativeCorrelationId => "relative_correlation_id",
            Self::EventSourceName => "event_source_name",
            Self::Sentence => "sentence",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|col| col.key() == key)
    }

    /// Display name, shared with `FullEvent::fields()`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Level => log_event::FIELD_LEVEL,
            Self::Keywords => log_event::FIELD_KEYWORDS,
            Self::Time => log_event::FIELD_TIME,
            Self::Source => log_event::FIELD_SOURCE,
            Self::Id => log_event::FIELD_ID,
            Self::Task => log_event::FIELD_TASK,
            Self::User => log_event::FIELD_USER,
            Self::Opcode => log_event::FIELD_OPCODE,
            Self::Log => log_event::FIELD_LOG,
            Self::Computer => log_event::FIELD_COMPUTER,
            Self::ProcessId => log_event::FIELD_PROCESS_ID,
            Self::ThreadId => log_event::FIELD_THREAD_ID,
            Self::ProcessorId => log_event::FIELD_PROCESSOR_ID,
            Self::SessionId => log_event::FIELD_SESSION_ID,
            Self::KernelTime => log_event::FIELD_KERNEL_TIME,
            Self::UserTime => log_event::FIELD_USER_TIME,
            Self::ProcessorTime => log_event::FIELD_PROCESSOR_TIME,
            Self::CorrelationId => log_event::FIELD_CORRELATION_ID,
            Self::RelativeCorrelationId => log_event::FIELD_RELATIVE_CORRELATION_ID,
            Self::EventSourceName => log_event::FIELD_EVENT_SOURCE_NAME,
            Self::Sentence => log_event::FIELD_SENTENCE,
        }
    }

    pub fn default_width(self) -> f32 {
        match self {
            Self::Level => 120.,
            Self::Keywords => 160.,
            Self::Time => 155.,
            Self::Source => 200.,
            Self::Id => 85.,
            Self::Task => 150.,
            Self::User => 160.,
            Self::Opcode => 130.,
            Self::Log => 150.,
            Self::Computer => 150.,
            Self::ProcessId => 90.,
            Self::ThreadId => 90.,
            Self::ProcessorId => 95.,
            Self::SessionId => 90.,
            Self::KernelTime => 100.,
            Self::UserTime => 95.,
            Self::ProcessorTime => 110.,
            Self::CorrelationId => 240.,
            Self::RelativeCorrelationId => 240.,
            Self::EventSourceName => 180.,
            Self::Sentence => 460.,
        }
    }

    /// Right-aligned numbers in the table.
    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            Self::Id
                | Self::ProcessId
                | Self::ThreadId
                | Self::ProcessorId
                | Self::SessionId
                | Self::KernelTime
                | Self::UserTime
                | Self::ProcessorTime
        )
    }

    /// Every column except Sentence can be ordered and grouped by.
    pub fn can_sort(self) -> bool {
        self != Self::Sentence
    }

    /// True if this column requires reading `MoreFields` from Windows.
    pub fn needs_more(self) -> bool {
        !matches!(self, Self::Level | Self::Time | Self::Source | Self::Id | Self::Sentence)
    }
}

/// One visible column and its width in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnSpec {
    pub column: EventColumn,
    pub width: f32,
}

pub fn default_columns() -> Vec<ColumnSpec> {
    EventColumn::DEFAULT
        .into_iter()
        .map(|column| ColumnSpec { column, width: column.default_width() })
        .collect()
}

/// Turns `column` on or off. Refuses to hide the last visible column and returns whether anything changed.
pub fn toggle_column(columns: &mut Vec<ColumnSpec>, column: EventColumn) -> bool {
    if let Some(pos) = columns.iter().position(|spec| spec.column == column) {
        if columns.len() <= 1 {
            return false;
        }
        columns.remove(pos);
        return true;
    }
    // The sentence is wide: after it, a new column would be out of sight.
    let last_is_sentence = columns.last().is_some_and(|spec| spec.column == EventColumn::Sentence);
    let at = columns.len() - usize::from(last_is_sentence);
    columns.insert(at, ColumnSpec { column, width: column.default_width() });
    true
}

/// Moves column `from` so it ends up at `to`. Returns whether anything changed.
pub fn move_column(columns: &mut Vec<ColumnSpec>, from: usize, to: usize) -> bool {
    if from >= columns.len() || to >= columns.len() || from == to {
        return false;
    }
    let spec = columns.remove(from);
    columns.insert(to, spec);
    true
}

/// True if any visible column, the active order or the active grouping needs `MoreFields`.
pub fn needs_more(columns: &[ColumnSpec], sort: Option<EventSort>, group_by: Option<EventColumn>) -> bool {
    columns.iter().any(|spec| spec.column.needs_more())
        || sort.is_some_and(|sort| sort.column.needs_more())
        || group_by.is_some_and(EventColumn::needs_more)
}

/// Formats visible columns as `key\twidth\n` lines for the user's file.
pub fn format_columns(columns: &[ColumnSpec]) -> String {
    let mut out = String::new();
    for spec in columns {
        let width = spec.width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH).round() as u32;
        let _ = writeln!(out, "{}\t{width}", spec.column.key());
    }
    out
}

/// Parses the user's columns file (`key\twidth` per line). A file larger than 16 KB or with no valid column
/// yields defaults; unknown or repeated keys are skipped; senseless widths fall back to that column's default.
pub fn parse_columns(text: &str) -> Vec<ColumnSpec> {
    if text.len() > MAX_COLUMNS_FILE_BYTES {
        return default_columns();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let Some((key, rest)) = line.split_once('\t') else {
            continue;
        };
        if rest.contains('\t') {
            continue;
        }
        let Some(column) = EventColumn::from_key(key) else {
            continue;
        };
        if !seen.insert(column) {
            continue;
        }
        let width = rest
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|w| w.is_finite() && (MIN_COLUMN_WIDTH..=MAX_COLUMN_WIDTH).contains(w))
            .unwrap_or_else(|| column.default_width());
        out.push(ColumnSpec { column, width });
    }
    if out.is_empty() { default_columns() } else { out }
}

/// Active column ordering. `None` means the natural arrival order ("newest first").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventSort {
    pub column: EventColumn,
    pub descending: bool,
}

/// Click cycle on a header: ascending -> descending -> back to default (`None`).
pub fn next_sort(current: Option<EventSort>, column: EventColumn) -> Option<EventSort> {
    if !column.can_sort() {
        return current;
    }
    match current {
        Some(sort) if sort.column == column && !sort.descending => {
            Some(EventSort { column, descending: true })
        }
        Some(sort) if sort.column == column && sort.descending => None,
        _ => Some(EventSort { column, descending: false }),
    }
}

/// True when ordering or grouping requires waiting for the whole log to finish reading.
/// Date descending with no groups on a normal log already matches arrival order.
pub fn needs_whole_log(sort: Option<EventSort>, group_by: Option<EventColumn>, is_direct: bool) -> bool {
    if group_by.is_some() {
        return true;
    }
    match sort {
        None => false,
        Some(EventSort { column: EventColumn::Time, descending: true }) if !is_direct => false,
        Some(_) => true,
    }
}

/// Level gravity order: Critical, Error, Warning, Information, Verbose, others, then audits.
pub fn level_rank(level: Level) -> (u8, u8) {
    match level {
        Level::Critical => (0, 0),
        Level::Error => (1, 0),
        Level::Warning => (2, 0),
        Level::Information => (3, 0),
        Level::Verbose => (4, 0),
        Level::Other(n) => (5, n),
        Level::AuditFailure => (6, 0),
        Level::AuditSuccess => (7, 0),
    }
}

/// `2026-12-26`.
pub fn day_text(time: LocalTime) -> String {
    format!("{:04}-{:02}-{:02}", time.year, time.month, time.day)
}

/// Displayed text of `line` for `column`. Sentence is empty here because it comes from the sentence cache.
pub fn value(line: &EventLine, column: EventColumn) -> Cow<'_, str> {
    let more = line.more.as_deref();
    let opt_u32 =
        |n: Option<u32>| -> Cow<'_, str> { n.map_or(Cow::Borrowed(""), |v| Cow::Owned(v.to_string())) };
    let opt_u64 =
        |n: Option<u64>| -> Cow<'_, str> { n.map_or(Cow::Borrowed(""), |v| Cow::Owned(v.to_string())) };
    let opt_guid = |g: Option<u128>| -> Cow<'_, str> {
        g.map_or(Cow::Borrowed(""), |v| Cow::Owned(log_event::format_guid(v)))
    };
    match column {
        EventColumn::Level => line.level.label(),
        EventColumn::Keywords => more.and_then(|m| m.keywords.as_deref()).unwrap_or_default().into(),
        EventColumn::Time => Cow::Owned(EventTime { time: line.time, second: line.second }.format()),
        EventColumn::Source => Cow::Borrowed(line.source.as_ref()),
        EventColumn::Id => Cow::Owned(line.id.to_string()),
        EventColumn::Task => more.and_then(|m| m.task.as_deref()).unwrap_or_default().into(),
        EventColumn::User => more.and_then(|m| m.user.as_deref()).unwrap_or_default().into(),
        EventColumn::Opcode => more.and_then(|m| m.opcode.as_deref()).unwrap_or_default().into(),
        EventColumn::Log => more.and_then(|m| m.log.as_deref()).unwrap_or_default().into(),
        EventColumn::Computer => more.and_then(|m| m.computer.as_deref()).unwrap_or_default().into(),
        EventColumn::ProcessId => opt_u32(more.and_then(|m| m.process_id)),
        EventColumn::ThreadId => opt_u32(more.and_then(|m| m.thread_id)),
        EventColumn::ProcessorId => opt_u32(more.and_then(|m| m.processor_id)),
        EventColumn::SessionId => opt_u32(more.and_then(|m| m.session_id)),
        EventColumn::KernelTime => opt_u64(more.and_then(|m| m.kernel_time)),
        EventColumn::UserTime => opt_u64(more.and_then(|m| m.user_time)),
        EventColumn::ProcessorTime => opt_u64(more.and_then(|m| m.processor_time)),
        EventColumn::CorrelationId => opt_guid(more.and_then(|m| m.correlation_id)),
        EventColumn::RelativeCorrelationId => opt_guid(more.and_then(|m| m.relative_correlation_id)),
        EventColumn::EventSourceName => {
            more.and_then(|m| m.event_source_name.as_deref()).unwrap_or_default().into()
        }
        EventColumn::Sentence => Cow::Borrowed(""),
    }
}

/// One group header row in a grouped view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupHeading {
    /// Stable group identifier (empty string for absent values so it cannot collide with a literal `"(none)"`).
    pub key: Arc<str>,
    /// Label shown to the user.
    pub label: Arc<str>,
    /// Number of events in this group.
    pub count: u32,
    /// Starting offset of this group's events inside [`Arranged::order`].
    pub start: u32,
}

/// One visible row in the ordered/grouped events table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewRow {
    /// Index into `headings`.
    Heading(u32),
    /// Index into `lines`.
    Event(u32),
}

/// Pre-ordered and pre-grouped indices so opening or closing a group does not re-sort.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arranged {
    pub order: Vec<u32>,
    pub headings: Vec<GroupHeading>,
}

impl Arranged {
    /// Expands open groups and omits events inside closed groups without re-sorting.
    pub fn rows(&self, closed: &HashSet<Arc<str>>) -> Vec<ViewRow> {
        if self.headings.is_empty() {
            return self.order.iter().copied().map(ViewRow::Event).collect();
        }
        let mut out = Vec::with_capacity(self.headings.len() + self.order.len());
        for (ix, heading) in self.headings.iter().enumerate() {
            out.push(ViewRow::Heading(ix as u32));
            if !closed.contains(&heading.key) {
                let start = heading.start as usize;
                let end = start.saturating_add(heading.count as usize).min(self.order.len());
                out.extend(self.order[start..end].iter().copied().map(ViewRow::Event));
            }
        }
        out
    }

    /// The same order and groups with only the events that `has` accepts. A group left empty goes away.
    pub fn keeping(&self, has: impl Fn(u32) -> bool) -> Self {
        if self.headings.is_empty() {
            let order = self.order.iter().copied().filter(|ix| has(*ix)).collect();
            return Self { order, headings: Vec::new() };
        }
        let mut kept = Self::default();
        for heading in &self.headings {
            let start = kept.order.len() as u32;
            let group = self.order.iter().skip(heading.start as usize).take(heading.count as usize);
            kept.order.extend(group.copied().filter(|ix| has(*ix)));
            let count = kept.order.len() as u32 - start;
            if count > 0 {
                kept.headings.push(GroupHeading { start, count, ..heading.clone() });
            }
        }
        kept
    }
}

/// Orders and groups `lines`, computing sort keys once per line.
pub fn arrange(lines: &[EventLine], sort: Option<EventSort>, group_by: Option<EventColumn>) -> Arranged {
    let sort = sort.filter(|s| s.column.can_sort());
    let group_by = group_by.filter(|c| c.can_sort());
    match group_by {
        Some(col) => arrange_grouped(lines, sort, col),
        None => {
            let order = match sort {
                Some(sort) => sort_indices(lines, sort),
                None => (0..lines.len() as u32).collect(),
            };
            Arranged { order, headings: Vec::new() }
        }
    }
}

fn opt_text(line: &EventLine, column: EventColumn) -> Option<&str> {
    let text = match column {
        EventColumn::Source => Some(line.source.as_ref()),
        EventColumn::Keywords => line.more.as_deref().and_then(|m| m.keywords.as_deref()),
        EventColumn::Task => line.more.as_deref().and_then(|m| m.task.as_deref()),
        EventColumn::User => line.more.as_deref().and_then(|m| m.user.as_deref()),
        EventColumn::Opcode => line.more.as_deref().and_then(|m| m.opcode.as_deref()),
        EventColumn::Log => line.more.as_deref().and_then(|m| m.log.as_deref()),
        EventColumn::Computer => line.more.as_deref().and_then(|m| m.computer.as_deref()),
        EventColumn::EventSourceName => line.more.as_deref().and_then(|m| m.event_source_name.as_deref()),
        _ => None,
    };
    text.filter(|s| !s.is_empty())
}

fn opt_u32_field(line: &EventLine, column: EventColumn) -> Option<u32> {
    let more = line.more.as_deref()?;
    match column {
        EventColumn::ProcessId => more.process_id,
        EventColumn::ThreadId => more.thread_id,
        EventColumn::ProcessorId => more.processor_id,
        EventColumn::SessionId => more.session_id,
        _ => None,
    }
}

fn opt_u64_field(line: &EventLine, column: EventColumn) -> Option<u64> {
    let more = line.more.as_deref()?;
    match column {
        EventColumn::KernelTime => more.kernel_time,
        EventColumn::UserTime => more.user_time,
        EventColumn::ProcessorTime => more.processor_time,
        _ => None,
    }
}

fn opt_guid_field(line: &EventLine, column: EventColumn) -> Option<u128> {
    let more = line.more.as_deref()?;
    match column {
        EventColumn::CorrelationId => more.correlation_id,
        EventColumn::RelativeCorrelationId => more.relative_correlation_id,
        _ => None,
    }
}

/// Absent values always come last in both ascending and descending order.
fn cmp_opt<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => {
            let ord = a.cmp(&b);
            if descending { ord.reverse() } else { ord }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Maps each line's optional text to a case-insensitive rank, folding each distinct string only once.
fn text_ranks(lines: &[EventLine], column: EventColumn) -> Vec<Option<u32>> {
    let mut raw_to_id: HashMap<&str, u32> = HashMap::new();
    let mut unique: Vec<&str> = Vec::new();
    let mut ids: Vec<Option<u32>> = Vec::with_capacity(lines.len());
    for line in lines {
        match opt_text(line, column) {
            Some(text) => {
                let id = match raw_to_id.get(text) {
                    Some(&id) => id,
                    None => {
                        let id = unique.len() as u32;
                        unique.push(text);
                        raw_to_id.insert(text, id);
                        id
                    }
                };
                ids.push(Some(id));
            }
            None => ids.push(None),
        }
    }
    let folded: Vec<String> = unique.iter().map(|text| fold(text)).collect();
    let mut order: Vec<usize> = (0..folded.len()).collect();
    order.sort_by(|&a, &b| folded[a].cmp(&folded[b]));
    let mut rank_of_raw = vec![0u32; unique.len()];
    let mut rank = 0u32;
    for (pos, &ix) in order.iter().enumerate() {
        if pos > 0 && folded[ix] != folded[order[pos - 1]] {
            rank += 1;
        }
        rank_of_raw[ix] = rank;
    }
    ids.into_iter().map(|id| id.map(|id| rank_of_raw[id as usize])).collect()
}

fn sort_indices(lines: &[EventLine], sort: EventSort) -> Vec<u32> {
    let mut indices: Vec<u32> = (0..lines.len() as u32).collect();
    let desc = sort.descending;
    match sort.column {
        EventColumn::Time => {
            let keys: Vec<(LocalTime, u8)> = lines.iter().map(|l| (l.time, l.second)).collect();
            indices.sort_unstable_by(|&a, &b| {
                let ord = keys[a as usize].cmp(&keys[b as usize]);
                (if desc { ord.reverse() } else { ord }).then_with(|| a.cmp(&b))
            });
        }
        EventColumn::Level => {
            let keys: Vec<(u8, u8)> = lines.iter().map(|l| level_rank(l.level)).collect();
            indices.sort_unstable_by(|&a, &b| {
                let ord = keys[a as usize].cmp(&keys[b as usize]);
                (if desc { ord.reverse() } else { ord }).then_with(|| a.cmp(&b))
            });
        }
        EventColumn::Id => {
            let keys: Vec<u32> = lines.iter().map(|l| l.id).collect();
            indices.sort_unstable_by(|&a, &b| {
                let ord = keys[a as usize].cmp(&keys[b as usize]);
                (if desc { ord.reverse() } else { ord }).then_with(|| a.cmp(&b))
            });
        }
        EventColumn::ProcessId
        | EventColumn::ThreadId
        | EventColumn::ProcessorId
        | EventColumn::SessionId => {
            let keys: Vec<Option<u32>> = lines.iter().map(|l| opt_u32_field(l, sort.column)).collect();
            indices.sort_unstable_by(|&a, &b| {
                cmp_opt(keys[a as usize], keys[b as usize], desc).then_with(|| a.cmp(&b))
            });
        }
        EventColumn::KernelTime | EventColumn::UserTime | EventColumn::ProcessorTime => {
            let keys: Vec<Option<u64>> = lines.iter().map(|l| opt_u64_field(l, sort.column)).collect();
            indices.sort_unstable_by(|&a, &b| {
                cmp_opt(keys[a as usize], keys[b as usize], desc).then_with(|| a.cmp(&b))
            });
        }
        EventColumn::CorrelationId | EventColumn::RelativeCorrelationId => {
            let keys: Vec<Option<u128>> = lines.iter().map(|l| opt_guid_field(l, sort.column)).collect();
            indices.sort_unstable_by(|&a, &b| {
                cmp_opt(keys[a as usize], keys[b as usize], desc).then_with(|| a.cmp(&b))
            });
        }
        EventColumn::Source
        | EventColumn::Keywords
        | EventColumn::Task
        | EventColumn::User
        | EventColumn::Opcode
        | EventColumn::Log
        | EventColumn::Computer
        | EventColumn::EventSourceName => {
            let keys = text_ranks(lines, sort.column);
            indices.sort_unstable_by(|&a, &b| {
                cmp_opt(keys[a as usize], keys[b as usize], desc).then_with(|| a.cmp(&b))
            });
        }
        EventColumn::Sentence => {}
    }
    indices
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum GroupKey<'a> {
    Absent,
    Day(i32, u32, u32),
    Level(Level),
    U32(u32),
    U64(u64),
    Guid(u128),
    Text(&'a str),
}

fn group_key(line: &EventLine, column: EventColumn) -> GroupKey<'_> {
    match column {
        EventColumn::Time => GroupKey::Day(line.time.year, line.time.month, line.time.day),
        EventColumn::Level => GroupKey::Level(line.level),
        EventColumn::Id => GroupKey::U32(line.id),
        EventColumn::ProcessId
        | EventColumn::ThreadId
        | EventColumn::ProcessorId
        | EventColumn::SessionId => opt_u32_field(line, column).map_or(GroupKey::Absent, GroupKey::U32),
        EventColumn::KernelTime | EventColumn::UserTime | EventColumn::ProcessorTime => {
            opt_u64_field(line, column).map_or(GroupKey::Absent, GroupKey::U64)
        }
        EventColumn::CorrelationId | EventColumn::RelativeCorrelationId => {
            opt_guid_field(line, column).map_or(GroupKey::Absent, GroupKey::Guid)
        }
        EventColumn::Source
        | EventColumn::Keywords
        | EventColumn::Task
        | EventColumn::User
        | EventColumn::Opcode
        | EventColumn::Log
        | EventColumn::Computer
        | EventColumn::EventSourceName => opt_text(line, column).map_or(GroupKey::Absent, GroupKey::Text),
        EventColumn::Sentence => GroupKey::Absent,
    }
}

fn group_identity(key: GroupKey<'_>) -> (Arc<str>, Arc<str>) {
    match key {
        GroupKey::Absent => (Arc::from(""), Arc::from(NONE_GROUP)),
        GroupKey::Day(year, month, day) => {
            let label: Arc<str> = format!("{year:04}-{month:02}-{day:02}").into();
            (label.clone(), label)
        }
        GroupKey::Level(level) => {
            let label: Arc<str> = level.label().into_owned().into();
            (label.clone(), label)
        }
        GroupKey::U32(n) => {
            let label: Arc<str> = n.to_string().into();
            (label.clone(), label)
        }
        GroupKey::U64(n) => {
            let label: Arc<str> = n.to_string().into();
            (label.clone(), label)
        }
        GroupKey::Guid(g) => {
            let label: Arc<str> = log_event::format_guid(g).into();
            (label.clone(), label)
        }
        GroupKey::Text(text) => {
            let label: Arc<str> = Arc::from(text);
            (label.clone(), label)
        }
    }
}

fn arrange_grouped(lines: &[EventLine], sort: Option<EventSort>, group_by: EventColumn) -> Arranged {
    let base_order: Vec<u32> = match sort {
        Some(s) if s.column != group_by || group_by == EventColumn::Time => sort_indices(lines, s),
        _ => (0..lines.len() as u32).collect(),
    };

    let mut map: HashMap<GroupKey<'_>, usize> = HashMap::new();
    let mut buckets: Vec<(GroupKey<'_>, Vec<u32>)> = Vec::new();
    for ix in base_order {
        let key = group_key(&lines[ix as usize], group_by);
        match map.get(&key) {
            Some(&bucket_ix) => buckets[bucket_ix].1.push(ix),
            None => {
                let bucket_ix = buckets.len();
                map.insert(key, bucket_ix);
                buckets.push((key, vec![ix]));
            }
        }
    }

    let descending = match sort {
        Some(s) if s.column == group_by => s.descending,
        _ => matches!(group_by, EventColumn::Time),
    };

    let folded: Vec<Option<String>> = buckets
        .iter()
        .map(|(key, _)| match key {
            GroupKey::Text(text) => Some(fold(text)),
            _ => None,
        })
        .collect();
    let mut bucket_order: Vec<usize> = (0..buckets.len()).collect();
    bucket_order.sort_by(|&a, &b| {
        let (ka, kb) = (buckets[a].0, buckets[b].0);
        match (ka, kb) {
            (GroupKey::Absent, GroupKey::Absent) => Ordering::Equal,
            (_, GroupKey::Absent) => Ordering::Less,
            (GroupKey::Absent, _) => Ordering::Greater,
            (GroupKey::Day(ay, am, ad), GroupKey::Day(by, bm, bd)) => {
                let ord = (ay, am, ad).cmp(&(by, bm, bd));
                if descending { ord.reverse() } else { ord }
            }
            (GroupKey::Level(la), GroupKey::Level(lb)) => {
                let ord = level_rank(la).cmp(&level_rank(lb));
                if descending { ord.reverse() } else { ord }
            }
            (GroupKey::U32(na), GroupKey::U32(nb)) => {
                let ord = na.cmp(&nb);
                if descending { ord.reverse() } else { ord }
            }
            (GroupKey::U64(na), GroupKey::U64(nb)) => {
                let ord = na.cmp(&nb);
                if descending { ord.reverse() } else { ord }
            }
            (GroupKey::Guid(ga), GroupKey::Guid(gb)) => {
                let ord = ga.cmp(&gb);
                if descending { ord.reverse() } else { ord }
            }
            (GroupKey::Text(ta), GroupKey::Text(tb)) => {
                let ord = folded[a].cmp(&folded[b]).then_with(|| ta.cmp(tb));
                if descending { ord.reverse() } else { ord }
            }
            _ => Ordering::Equal,
        }
    });

    let mut order = Vec::with_capacity(lines.len());
    let mut headings = Vec::with_capacity(buckets.len());
    for bucket_ix in bucket_order {
        let (key, members) = &buckets[bucket_ix];
        let start = order.len() as u32;
        let count = members.len() as u32;
        order.extend_from_slice(members);
        let (heading_key, label) = group_identity(*key);
        headings.push(GroupHeading { key: heading_key, label, count, start });
    }
    Arranged { order, headings }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logs::MoreFields;

    fn base_line(number: u64, day: u32, hour: u32, level: Level, source: &str, id: u32) -> EventLine {
        EventLine {
            number,
            time: LocalTime { year: 2026, month: 12, day, hour, minute: 0 },
            second: 0,
            level,
            source: source.into(),
            id,
            more: None,
        }
    }

    fn with_more(mut line: EventLine, more: MoreFields) -> EventLine {
        line.more = Some(Box::new(more));
        line
    }

    fn sorted_numbers(lines: &[EventLine], column: EventColumn, descending: bool) -> Vec<u64> {
        let arranged = arrange(lines, Some(EventSort { column, descending }), None);
        arranged.order.into_iter().map(|ix| lines[ix as usize].number).collect()
    }

    #[test]
    fn every_sortable_column_orders_with_absent_last_and_equal_stable() {
        let g1 = log_event::parse_guid("{00000001-0000-0000-0000-000000000000}").unwrap();
        let g2 = log_event::parse_guid("{00000002-0000-0000-0000-000000000000}").unwrap();

        let lines = vec![
            // Record 100 (newest, index 0): high values
            with_more(
                base_line(100, 26, 15, Level::Warning, "zeta", 10),
                MoreFields {
                    keywords: Some("Zeta".into()),
                    task: Some("Task B".into()),
                    user: Some("User B".into()),
                    opcode: Some("Stop".into()),
                    log: Some("System".into()),
                    computer: Some("PC-9".into()),
                    process_id: Some(100),
                    thread_id: Some(200),
                    processor_id: Some(3),
                    session_id: Some(2),
                    kernel_time: Some(50),
                    user_time: Some(60),
                    processor_time: Some(70),
                    correlation_id: Some(g2),
                    relative_correlation_id: Some(g2),
                    event_source_name: Some("SrcB".into()),
                },
            ),
            // Record 90 (index 1): absent extra fields, equal on base fields to record 70
            base_line(90, 25, 10, Level::Error, "", 2),
            // Record 80 (index 2): low values, same case-insensitive text as record 70
            with_more(
                base_line(80, 24, 8, Level::Critical, "Alpha", 2),
                MoreFields {
                    keywords: Some("alpha".into()),
                    task: Some("task a".into()),
                    user: Some("user a".into()),
                    opcode: Some("Info".into()),
                    log: Some("Application".into()),
                    computer: Some("pc-2".into()),
                    process_id: Some(20),
                    thread_id: Some(30),
                    processor_id: Some(1),
                    session_id: Some(0),
                    kernel_time: Some(5),
                    user_time: Some(6),
                    processor_time: Some(7),
                    correlation_id: Some(g1),
                    relative_correlation_id: Some(g1),
                    event_source_name: Some("srcA".into()),
                },
            ),
            // Record 70 (oldest, index 3): equal on extra values to record 80, differing only in case
            with_more(
                base_line(70, 24, 8, Level::Critical, "alpha", 2),
                MoreFields {
                    keywords: Some("ALPHA".into()),
                    task: Some("TASK A".into()),
                    user: Some("USER A".into()),
                    opcode: Some("info".into()),
                    log: Some("application".into()),
                    computer: Some("PC-2".into()),
                    process_id: Some(20),
                    thread_id: Some(30),
                    processor_id: Some(1),
                    session_id: Some(0),
                    kernel_time: Some(5),
                    user_time: Some(6),
                    processor_time: Some(7),
                    correlation_id: Some(g1),
                    relative_correlation_id: Some(g1),
                    event_source_name: Some("SRCA".into()),
                },
            ),
        ];

        // Time: 70 & 80 equal (80 before 70), then 90, then 100.
        assert_eq!(sorted_numbers(&lines, EventColumn::Time, false), [80, 70, 90, 100]);
        assert_eq!(sorted_numbers(&lines, EventColumn::Time, true), [100, 90, 80, 70]);

        // Id: numeric 2 < 10, equal 2s preserve original order [90, 80, 70].
        assert_eq!(sorted_numbers(&lines, EventColumn::Id, false), [90, 80, 70, 100]);
        assert_eq!(sorted_numbers(&lines, EventColumn::Id, true), [100, 90, 80, 70]);

        // Source: empty (90) always last; "Alpha" & "alpha" equal so 80 before 70.
        assert_eq!(sorted_numbers(&lines, EventColumn::Source, false), [80, 70, 100, 90]);
        assert_eq!(sorted_numbers(&lines, EventColumn::Source, true), [100, 80, 70, 90]);

        // Every extra column: 80 & 70 equal (80 before 70), 100 higher, 90 absent and always last.
        for col in EventColumn::ALL.into_iter().filter(|c| c.needs_more()) {
            assert_eq!(sorted_numbers(&lines, col, false), [80, 70, 100, 90], "{col:?} asc");
            assert_eq!(sorted_numbers(&lines, col, true), [100, 80, 70, 90], "{col:?} desc");
        }

        // Sentence is not sortable.
        assert!(!EventColumn::Sentence.can_sort());
        assert_eq!(next_sort(None, EventColumn::Sentence), None);
        assert_eq!(sorted_numbers(&lines, EventColumn::Sentence, false), [100, 90, 80, 70]);
    }

    #[test]
    fn level_orders_by_gravity_with_audits_after_others() {
        let levels = [
            Level::AuditSuccess,
            Level::Verbose,
            Level::Other(9),
            Level::Information,
            Level::Critical,
            Level::AuditFailure,
            Level::Warning,
            Level::Other(6),
            Level::Error,
        ];
        let lines: Vec<EventLine> = levels
            .into_iter()
            .enumerate()
            .map(|(ix, level)| base_line(100 - ix as u64, 26, 12, level, "S", 1))
            .collect();
        let asc: Vec<Level> =
            arrange(&lines, Some(EventSort { column: EventColumn::Level, descending: false }), None)
                .order
                .into_iter()
                .map(|ix| lines[ix as usize].level)
                .collect();
        assert_eq!(
            asc,
            [
                Level::Critical,
                Level::Error,
                Level::Warning,
                Level::Information,
                Level::Verbose,
                Level::Other(6),
                Level::Other(9),
                Level::AuditFailure,
                Level::AuditSuccess,
            ]
        );
        let desc: Vec<Level> =
            arrange(&lines, Some(EventSort { column: EventColumn::Level, descending: true }), None)
                .order
                .into_iter()
                .map(|ix| lines[ix as usize].level)
                .collect();
        let mut expected_desc = asc;
        expected_desc.reverse();
        assert_eq!(desc, expected_desc);
    }

    #[test]
    fn groups_by_day_by_value_and_none_with_closed_groups() {
        let lines = vec![
            base_line(5, 26, 15, Level::Warning, "Beta", 20),
            base_line(4, 26, 9, Level::Critical, "", 10),
            base_line(3, 25, 18, Level::Error, "Alpha", 2),
            base_line(2, 27, 8, Level::Information, "(none)", 10),
            base_line(1, 25, 7, Level::Error, "Alpha", 20),
        ];

        // Group by day: newest day first by default, events inside keep order in force.
        let by_day = arrange(&lines, None, Some(EventColumn::Time));
        let labels: Vec<(&str, u32)> = by_day.headings.iter().map(|h| (h.label.as_ref(), h.count)).collect();
        assert_eq!(labels, [("2026-12-27", 1), ("2026-12-26", 2), ("2026-12-25", 2)]);

        // When sorted by Date ascending, groups follow ascending too, and events inside are oldest first.
        let by_day_asc = arrange(
            &lines,
            Some(EventSort { column: EventColumn::Time, descending: false }),
            Some(EventColumn::Time),
        );
        let asc_labels: Vec<&str> = by_day_asc.headings.iter().map(|h| h.label.as_ref()).collect();
        assert_eq!(asc_labels, ["2026-12-25", "2026-12-26", "2026-12-27"]);
        let day25 = &by_day_asc.headings[0];
        let range = day25.start as usize..(day25.start + day25.count) as usize;
        let day25_nums: Vec<u64> =
            by_day_asc.order[range].iter().map(|&ix| lines[ix as usize].number).collect();
        assert_eq!(day25_nums, [1, 3]);

        // Group by Source: literal "(none)" is distinct from absent (empty) which is last.
        let by_source = arrange(&lines, None, Some(EventColumn::Source));
        let src_keys: Vec<(&str, &str, u32)> =
            by_source.headings.iter().map(|h| (h.key.as_ref(), h.label.as_ref(), h.count)).collect();
        assert_eq!(
            src_keys,
            [("(none)", "(none)", 1), ("Alpha", "Alpha", 2), ("Beta", "Beta", 1), ("", "(none)", 1),]
        );

        // Closing "Alpha" hides its 2 events without re-sorting.
        let mut closed = HashSet::new();
        closed.insert(Arc::from("Alpha"));
        let rows = by_source.rows(&closed);
        assert_eq!(
            rows,
            [
                ViewRow::Heading(0),
                ViewRow::Event(3),
                ViewRow::Heading(1),
                ViewRow::Heading(2),
                ViewRow::Event(0),
                ViewRow::Heading(3),
                ViewRow::Event(1),
            ]
        );

        // Group by Level: gravity order by default even when sorted by Event ID ascending.
        let by_level = arrange(
            &lines,
            Some(EventSort { column: EventColumn::Id, descending: false }),
            Some(EventColumn::Level),
        );
        let level_labels: Vec<&str> = by_level.headings.iter().map(|h| h.label.as_ref()).collect();
        assert_eq!(level_labels, ["Critical", "Error", "Warning", "Information"]);
        // Inside Error group, sorted by Event ID ascending: record 3 (id 2) before record 1 (id 20).
        let err_h = &by_level.headings[1];
        let err_nums: Vec<u64> = by_level.order[err_h.start as usize..(err_h.start + err_h.count) as usize]
            .iter()
            .map(|&ix| lines[ix as usize].number)
            .collect();
        assert_eq!(err_nums, [3, 1]);

        // Group by Id: numeric order (2, 10, 20), not text ("10", "2", "20").
        let by_id = arrange(&lines, None, Some(EventColumn::Id));
        let id_labels: Vec<&str> = by_id.headings.iter().map(|h| h.label.as_ref()).collect();
        assert_eq!(id_labels, ["2", "10", "20"]);
    }

    #[test]
    fn columns_toggle_last_kept_move_and_file_validation() {
        let mut cols = default_columns();
        assert_eq!(cols.len(), 5);
        assert!(!needs_more(&cols, None, None));

        // Turn on an extra column -> needs_more becomes true.
        assert!(toggle_column(&mut cols, EventColumn::User));
        assert!(needs_more(&cols, None, None));
        assert_eq!(cols[4].column, EventColumn::User);
        assert!(move_column(&mut cols, 4, 0));
        assert_eq!(cols[0].column, EventColumn::User);

        // Turn off until only 1 remains; the last one cannot be turned off.
        while cols.len() > 1 {
            let last = cols.last().unwrap().column;
            assert!(toggle_column(&mut cols, last));
        }
        let last = cols[0].column;
        assert!(!toggle_column(&mut cols, last));
        assert_eq!(cols.len(), 1);

        // Round trip.
        let saved = format_columns(&[
            ColumnSpec { column: EventColumn::User, width: 175.4 },
            ColumnSpec { column: EventColumn::Id, width: 92.0 },
        ]);
        assert_eq!(saved, "user\t175\nid\t92\n");
        let parsed = parse_columns(&saved);
        assert_eq!(
            parsed,
            [
                ColumnSpec { column: EventColumn::User, width: 175. },
                ColumnSpec { column: EventColumn::Id, width: 92. },
            ]
        );

        // Unknown keys, repeated keys, broken lines, and senseless widths.
        let messy = "\
            not-a-tab-line\n\
            unknown\t100\n\
            level\t140\n\
            level\t200\n\
            source\t-10\n\
            id\t99999\n\
            time\tabc\n\
            task\t180\textra\n";
        let cleaned = parse_columns(messy);
        assert_eq!(
            cleaned,
            [
                ColumnSpec { column: EventColumn::Level, width: 140. },
                ColumnSpec { column: EventColumn::Source, width: EventColumn::Source.default_width() },
                ColumnSpec { column: EventColumn::Id, width: EventColumn::Id.default_width() },
                ColumnSpec { column: EventColumn::Time, width: EventColumn::Time.default_width() },
            ]
        );

        // Empty, broken, or oversized (> 16 KB) yields defaults.
        assert_eq!(parse_columns(""), default_columns());
        assert_eq!(parse_columns("broken garbage\n"), default_columns());
        let huge = "level\t120\n".repeat(2_000);
        assert!(huge.len() > MAX_COLUMNS_FILE_BYTES);
        assert_eq!(parse_columns(&huge), default_columns());
    }

    #[test]
    fn sort_cycle_and_whole_log_rules() {
        let s1 = next_sort(None, EventColumn::Time);
        assert_eq!(s1, Some(EventSort { column: EventColumn::Time, descending: false }));
        let s2 = next_sort(s1, EventColumn::Time);
        assert_eq!(s2, Some(EventSort { column: EventColumn::Time, descending: true }));
        assert_eq!(next_sort(s2, EventColumn::Time), None);

        assert!(!needs_whole_log(None, None, false));
        assert!(!needs_whole_log(s2, None, false));
        assert!(needs_whole_log(s2, None, true));
        assert!(needs_whole_log(s1, None, false));
        assert!(needs_whole_log(s2, Some(EventColumn::Level), false));
    }
}
