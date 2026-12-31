//! Which rows the list shows, and in what order.

use crate::{
    model::Loadable,
    row::{EntryKind, Row},
    text::fold,
    time::LocalTime,
};
use std::{cmp::Ordering, collections::HashMap};

/// Filters on what the entry does. One at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Running,
    Automatic,
    Failed,
    Disabled,
    /// Its program does not exist any more.
    Missing,
}

impl Filter {
    pub const ALL: [Self; 5] = [Self::Running, Self::Automatic, Self::Failed, Self::Disabled, Self::Missing];

    /// Those that make sense for a kind: the others would always say that nothing is known.
    pub fn of(kind: EntryKind) -> &'static [Self] {
        match kind {
            EntryKind::Service | EntryKind::Task => {
                &[Self::Running, Self::Automatic, Self::Failed, Self::Disabled]
            }
            EntryKind::Startup => &[Self::Automatic, Self::Disabled, Self::Missing],
        }
    }

    /// `None` when the answer is not known.
    fn accepts(self, row: &Row) -> Option<bool> {
        match self {
            Self::Running => row.facts.running,
            Self::Automatic => row.facts.automatic,
            Self::Failed => row.facts.failed,
            Self::Disabled => row.facts.disabled,
            Self::Missing => row.facts.missing,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub kind: EntryKind,
    pub filter: Option<Filter>,
    /// Leaves out what is certainly part of Windows.
    pub hide_windows: bool,
    words: Vec<String>,
}

impl Query {
    /// The filter stays, if the new kind has it too.
    pub fn set_kind(&mut self, kind: EntryKind) {
        self.kind = kind;
        self.filter = self.filter.filter(|filter| Filter::of(kind).contains(filter));
    }

    /// Every word has to be found, in any order.
    pub fn set_search(&mut self, text: &str) {
        self.words = fold(text).split_whitespace().map(Into::into).collect();
    }

    pub fn is_search(&self) -> bool {
        !self.words.is_empty()
    }

    fn hides(&self, row: &Row) -> bool {
        self.hide_windows && row.is_windows
    }

    fn accepts_kind(&self, row: &Row) -> bool {
        row.id.kind() == Some(self.kind)
    }

    fn accepts_words(&self, row: &Row) -> bool {
        self.words.iter().all(|word| row.searchable.contains(word))
    }

    fn accepts(&self, row: &Row) -> Option<bool> {
        if !self.accepts_kind(row) || !self.accepts_words(row) {
            return Some(false);
        }
        self.filter.map_or(Some(true), |filter| filter.accepts(row))
    }
}

/// Numbers shown next to the kinds and the filters. "Hide Windows" changes them all, the search only `found`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// In the order of [`EntryKind::ALL`].
    pub all: [usize; EntryKind::COUNT],
    /// As `all`, only what matches the words of the search.
    pub found: [usize; EntryKind::COUNT],
    /// In the order of [`Filter::ALL`], within the chosen kind.
    pub filters: [usize; Filter::ALL.len()],
    /// Of the chosen kind.
    pub unreadable: usize,
}

impl Counts {
    pub fn new(rows: &[Row], query: &Query) -> Self {
        let mut counts = Self::default();
        for row in rows {
            counts.unreadable += usize::from(row.unreadable && query.accepts_kind(row));
            if query.hides(row) {
                continue;
            }
            let Some(kind) = row.id.kind() else { continue };
            counts.all[kind as usize] += 1;
            counts.found[kind as usize] += usize::from(query.accepts_words(row));
            if query.accepts_kind(row) {
                for (count, filter) in counts.filters.iter_mut().zip(Filter::ALL) {
                    *count += usize::from(filter.accepts(row) == Some(true));
                }
            }
        }
        counts
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    State,
    Starts,
    Memory,
    Cpu,
    LastRun,
    NextRun,
    Who,
    MadeBy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self { key: SortKey::Name, descending: false }
    }
}

impl Sort {
    /// Equal rows are ordered by name, then by identity, so the result is always the same for the same data.
    fn compare(self, a: &Row, b: &Row) -> Ordering {
        let by_name = || a.folded_name.cmp(&b.folded_name);
        let main = match self.key {
            SortKey::Name => Ok(by_name()),
            SortKey::State => compare_values(a.state.ready(), b.state.ready()),
            SortKey::Starts => compare_values(a.starts.ready(), b.starts.ready()),
            SortKey::Memory => compare_values(memory(a), memory(b)),
            SortKey::Cpu => compare_values(cpu(a), cpu(b)),
            SortKey::LastRun => compare_values(time(&a.last_run), time(&b.last_run)),
            SortKey::NextRun => compare_values(time(&a.next_run), time(&b.next_run)),
            SortKey::Who => compare_values(a.who, b.who),
            SortKey::MadeBy => compare_values(a.made_by.ready(), b.made_by.ready()),
        };
        let main = match main {
            Ok(order) if self.descending => order.reverse(),
            Ok(order) | Err(order) => order,
        };
        main.then_with(by_name).then_with(|| a.key.cmp(&b.key))
    }
}

/// `Err` holds an order that does not depend on the direction: entries without a value stay at the bottom.
fn compare_values<T: Ord>(a: Option<T>, b: Option<T>) -> Result<Ordering, Ordering> {
    match (a, b) {
        (Some(a), Some(b)) => Ok(a.cmp(&b)),
        (Some(_), None) => Err(Ordering::Less),
        (None, Some(_)) => Err(Ordering::Greater),
        (None, None) => Ok(Ordering::Equal),
    }
}

fn time(time: &Loadable<Option<LocalTime>>) -> Option<LocalTime> {
    *time.ready()?
}

fn memory(row: &Row) -> Option<u64> {
    Some((*row.load.ready()?)?.memory)
}

/// In thousandths of a point, because `f32` has no complete order.
fn cpu(row: &Row) -> Option<u32> {
    Some(((*row.load.ready()?)?.cpu? * 1000.) as u32)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// Position in the rows of each line shown.
    pub order: Vec<usize>,
    /// How many entries the filter could neither accept nor refuse, because their data are not known.
    pub undecided: usize,
    /// How many entries of Windows would be in the list if they were not hidden.
    pub hidden: usize,
}

/// Works out the list from scratch.
pub fn arrange(rows: &[Row], query: &Query, sort: Sort) -> Lines {
    let mut lines = Lines::default();
    for (ix, row) in rows.iter().enumerate() {
        match query.accepts(row) {
            Some(true) if query.hides(row) => lines.hidden += 1,
            Some(true) => lines.order.push(ix),
            Some(false) => {}
            None if query.hides(row) => {}
            None => lines.undecided += 1,
        }
    }
    lines.order.sort_by(|&a, &b| sort.compare(&rows[a], &rows[b]));
    lines
}

/// Like [`arrange`], but the lines already shown (`shown`, as row keys) stay where they are, even if their new values
/// would move or hide them: used while the user is pointing at the list. New entries are still added.
pub fn arrange_in_place(rows: &[Row], query: &Query, sort: Sort, shown: &[u64]) -> Lines {
    let mut lines = arrange(rows, query, sort);
    let positions: HashMap<u64, usize> = rows.iter().enumerate().map(|(ix, row)| (row.key, ix)).collect();
    let mut order: Vec<usize> = shown.iter().filter_map(|key| positions.get(key).copied()).collect();
    let kept: std::collections::HashSet<usize> = order.iter().copied().collect();
    for &ix in lines.order.iter().filter(|ix| !kept.contains(ix)) {
        let at = order.partition_point(|&other| sort.compare(&rows[other], &rows[ix]).is_lt());
        order.insert(at, ix);
    }
    lines.order = order;
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::*,
        row::{EntryState, Rows},
        source::Problem,
    };
    use std::sync::Arc;

    #[test]
    fn a_filter_that_the_other_kind_does_not_have_is_removed() {
        let mut query = Query { filter: Some(Filter::Disabled), ..Default::default() };
        query.set_kind(EntryKind::Startup);
        assert_eq!(query.filter, Some(Filter::Disabled));
        query.filter = Some(Filter::Missing);
        query.set_kind(EntryKind::Task);
        assert_eq!(query.filter, None);
    }

    fn service(
        name: &str,
        display_name: &str,
        state: ServiceState,
        config: Option<StartType>,
    ) -> Arc<Service> {
        Arc::new(Service {
            status: ServiceStatus {
                name: ServiceName(name.into()),
                display_name: display_name.into(),
                state,
                pid: None,
                failure: None,
                accepts_stop: true,
                is_user_copy: false,
            },
            provenance: Loadable::Pending,
            config: config.map_or(Loadable::Denied, |start_type| {
                Loadable::Ready(ServiceConfig {
                    english: Default::default(),
                    start_type,
                    triggers: Vec::new(),
                    depends_on: Vec::new(),
                    recovery: Loadable::Pending,
                    protected: Loadable::Ready(false),
                    shares_process: false,
                    account: String::new(),
                    command: String::new(),
                    description: Loadable::Ready("Keeps the clock right".into()),
                })
            }),
        })
    }

    fn task(path: &str, last_result: LastResult) -> Arc<Task> {
        Arc::new(Task {
            path: TaskPath(path.into()),
            status: Loadable::Ready(TaskStatus {
                state: TaskState::Ready,
                last_run: None,
                last_result,
                next_run: None,
            }),
            definition: Loadable::Pending,
            provenance: Loadable::Pending,
        })
    }

    fn rows() -> Rows {
        use ServiceState::*;
        let mut rows = Rows::default();
        rows.update(&snapshot(Running));
        fn snapshot(audio: ServiceState) -> Snapshot {
            Snapshot {
                services: vec![
                    service("w32time", "Ora di Windows", Running, Some(StartType::Automatic)),
                    service("AudioSrv", "audio", audio, Some(StartType::Manual)),
                    service("McmSvc", "Mobile", Stopped, None),
                ],
                tasks: vec![
                    task(r"\Contoso\Attività", LastResult::Success),
                    task(r"\Backup", LastResult::Failed(Problem { code: 1, message: "".into() })),
                ],
                ..Default::default()
            }
        }
        rows
    }

    fn names(rows: &[Row], lines: &Lines) -> Vec<String> {
        lines.order.iter().map(|&ix| rows[ix].name.to_string()).collect()
    }

    fn found(kind: EntryKind, filter: Option<Filter>, text: &str) -> Vec<String> {
        let rows = rows();
        let mut query = Query { kind, filter, ..Default::default() };
        query.set_search(text);
        names(rows.list(), &arrange(rows.list(), &query, Sort::default()))
    }

    /// The services, then the tasks.
    fn search(text: &str) -> Vec<String> {
        EntryKind::ALL.into_iter().flat_map(|kind| found(kind, None, text)).collect()
    }

    #[test]
    fn search_covers_names_paths_and_descriptions() {
        assert_eq!(search(""), ["audio", "Mobile", "Ora di Windows", "Attività", "Backup"]);
        assert_eq!(search("ATTIVITA"), ["Attività"]);
        assert_eq!(search("contoso"), ["Attività"]);
        assert_eq!(search("w32"), ["Ora di Windows"]);
        assert_eq!(search("windows ora"), ["Ora di Windows"]);
        assert_eq!(search("clock"), ["audio", "Ora di Windows"]);
        assert!(search("clock contoso").is_empty());
    }

    #[test]
    fn a_word_does_not_match_across_two_texts() {
        assert!(search("audioaudiosrv").is_empty());
    }

    #[test]
    fn filters_combine_with_the_kind() {
        let found = |kind, filter| found(kind, Some(filter), "");
        assert_eq!(found(EntryKind::Service, Filter::Running), ["audio", "Ora di Windows"]);
        assert!(found(EntryKind::Task, Filter::Running).is_empty());
        assert_eq!(found(EntryKind::Task, Filter::Failed), ["Backup"]);
        assert!(found(EntryKind::Service, Filter::Failed).is_empty());
    }

    #[test]
    fn entries_a_filter_cannot_judge_are_counted() {
        let rows = rows();
        let mut query = Query { filter: Some(Filter::Automatic), ..Default::default() };
        query.set_search("windows");
        let counts = Counts::new(rows.list(), &query);
        assert_eq!((counts.all, counts.found, counts.unreadable), ([3, 2, 0], [1, 0, 0], 1));
        assert_eq!(counts.filters, [2, 1, 0, 0, 0]);
        query.set_search("");
        let lines = arrange(rows.list(), &query, Sort::default());
        assert_eq!(names(rows.list(), &lines), ["Ora di Windows"]);
        assert_eq!(lines.undecided, 1, "a denied service");
        query.kind = EntryKind::Task;
        assert_eq!(arrange(rows.list(), &query, Sort::default()).undecided, 2, "still loading");
        let counts = Counts::new(rows.list(), &query);
        assert_eq!((counts.found, counts.unreadable, counts.filters), ([3, 2, 0], 0, [0, 0, 1, 0, 0]));
    }

    #[test]
    fn windows_can_be_hidden_but_not_what_is_unknown() {
        let mut snapshot = crate::demo::Demo::new(3, 1, 7).snapshot();
        let origins = [Origin::Windows, Origin::Microsoft, Origin::Through("cmd.exe".into())];
        for (service, origin) in snapshot.services.iter_mut().zip(origins) {
            let provenance = Provenance { origin, file: "".into() };
            Arc::make_mut(service).provenance = Loadable::Ready(provenance);
        }
        Arc::make_mut(&mut snapshot.tasks[0]).provenance = Loadable::Denied;
        let mut rows = Rows::default();
        rows.update(&snapshot);
        let query = Query { hide_windows: true, ..Default::default() };
        let lines = arrange(rows.list(), &query, Sort::default());
        assert_eq!((lines.order.len(), lines.hidden), (2, 1));
        assert!(!lines.order.contains(&0));
        let counts = Counts::new(rows.list(), &query);
        assert_eq!(counts.all, [2, 1, 0]);
        let query = Query { kind: EntryKind::Task, ..query };
        assert_eq!(arrange(rows.list(), &query, Sort::default()).hidden, 0);
    }

    #[test]
    fn the_heaviest_first() {
        let mut snapshot = crate::demo::Demo::new(3, 1, 7).snapshot();
        let mut processes = Processes::new();
        for (ix, service) in snapshot.services.iter_mut().enumerate() {
            let pid = ix as u32 + 1;
            Arc::make_mut(service).status.pid = Some(pid);
            processes.insert(pid, Usage { memory: [20, 30, 10][ix], cpu: [None, Some(0.5), Some(1.5)][ix] });
        }
        snapshot.processes = Loadable::Ready(Arc::new(processes));
        let mut rows = Rows::default();
        rows.update(&snapshot);
        let sorted =
            |key, descending| arrange(rows.list(), &Query::default(), Sort { key, descending }).order;
        assert_eq!(sorted(SortKey::Memory, true), [1, 0, 2]);
        assert_eq!(sorted(SortKey::Cpu, true)[..2], [2, 1]);
        assert_eq!(sorted(SortKey::Cpu, false)[..2], [1, 2], "without a value: last in both directions");
    }

    #[test]
    fn sorting() {
        let rows = rows();
        let sorted = |key, descending| {
            names(rows.list(), &arrange(rows.list(), &Query::default(), Sort { key, descending }))
        };
        assert_eq!(sorted(SortKey::State, false), ["audio", "Ora di Windows", "Mobile"]);
        assert_eq!(sorted(SortKey::Name, true), ["Ora di Windows", "Mobile", "audio"]);
        // Without a value: last in both directions.
        assert_eq!(sorted(SortKey::Starts, false)[..2], ["Ora di Windows", "audio"]);
        assert_eq!(sorted(SortKey::Starts, true)[..2], ["audio", "Ora di Windows"]);
    }

    #[test]
    fn the_last_run_first() {
        let mut snapshot = crate::demo::Demo::new(0, 3, 7).snapshot();
        for (task, day) in snapshot.tasks.iter_mut().zip([Some(5), None, Some(9)]) {
            let Loadable::Ready(status) = &mut Arc::make_mut(task).status else { panic!() };
            status.last_run = day.map(|day| LocalTime { year: 2026, month: 12, day, hour: 9, minute: 5 });
            status.next_run = status.last_run;
        }
        let mut rows = Rows::default();
        rows.update(&snapshot);
        let query = Query { kind: EntryKind::Task, ..Default::default() };
        for key in [SortKey::LastRun, SortKey::NextRun] {
            let sorted = |descending| arrange(rows.list(), &query, Sort { key, descending }).order;
            assert_eq!((sorted(true), sorted(false)), (vec![2, 0, 1], vec![0, 2, 1]), "never is always last");
        }
    }

    #[test]
    fn lines_in_place_do_not_move_but_accept_new_entries() {
        let rows = rows();
        let list = rows.list();
        let query = Query { filter: Some(Filter::Running), ..Default::default() };
        let sort = Sort { key: SortKey::State, descending: false };
        // Shown: Mobile (which is not running any more), then Windows time. The audio service is new.
        let shown = [list[2].key, list[0].key, 999];
        let lines = arrange_in_place(list, &query, sort, &shown);
        assert_eq!(list[2].state, Loadable::Ready(EntryState::Stopped));
        let names = names(list, &lines);
        assert_eq!(names.len(), 3);
        let position = |name| names.iter().position(|other| other == name).unwrap();
        assert!(position("Mobile") < position("Ora di Windows"));
        assert!(names.contains(&"audio".into()));
    }
}
