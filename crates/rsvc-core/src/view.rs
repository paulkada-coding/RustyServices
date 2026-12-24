//! Which rows the list shows, and in what order.

use crate::{
    row::{EntryKind, Row},
    text::fold,
};
use std::{cmp::Ordering, collections::HashMap};

/// Filters on what the entry does. One at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Running,
    Automatic,
    Failed,
    Disabled,
}

impl Filter {
    pub const ALL: [Self; 4] = [Self::Running, Self::Automatic, Self::Failed, Self::Disabled];

    /// `None` when the answer is not known.
    fn accepts(self, row: &Row) -> Option<bool> {
        match self {
            Self::Running => row.facts.running,
            Self::Automatic => row.facts.automatic,
            Self::Failed => row.facts.failed,
            Self::Disabled => row.facts.disabled,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// `None` shows both services and tasks.
    pub kind: Option<EntryKind>,
    pub filter: Option<Filter>,
    /// Leaves out what is certainly part of Windows.
    pub hide_windows: bool,
    words: Vec<String>,
}

impl Query {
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
        self.kind.is_none_or(|kind| row.id.kind() == kind)
    }

    fn accepts(&self, row: &Row) -> Option<bool> {
        if !self.accepts_kind(row) || !self.words.iter().all(|word| row.searchable.contains(word)) {
            return Some(false);
        }
        self.filter.map_or(Some(true), |filter| filter.accepts(row))
    }
}

/// Numbers shown next to the kinds and the filters. The search does not change them, "Hide Windows" does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub services: usize,
    pub tasks: usize,
    /// In the order of [`Filter::ALL`], within the chosen kind.
    pub filters: [usize; 4],
    pub unreadable: usize,
}

impl Counts {
    pub fn new(rows: &[Row], query: &Query) -> Self {
        let mut counts = Self::default();
        for row in rows {
            counts.unreadable += usize::from(row.unreadable);
            if query.hides(row) {
                continue;
            }
            match row.id.kind() {
                EntryKind::Service => counts.services += 1,
                EntryKind::Task => counts.tasks += 1,
            }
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
    Kind,
    State,
    Starts,
    Memory,
    Cpu,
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
            SortKey::Kind => Ok(a.id.kind().cmp(&b.id.kind())),
            SortKey::State => compare_values(a.state.ready(), b.state.ready()),
            SortKey::Starts => compare_values(a.starts.ready(), b.starts.ready()),
            SortKey::Memory => compare_values(memory(a), memory(b)),
            SortKey::Cpu => compare_values(cpu(a), cpu(b)),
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
                    start_type,
                    triggers: Vec::new(),
                    depends_on: Vec::new(),
                    recovery: Loadable::Pending,
                    protected: Loadable::Ready(false),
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

    fn found(query: &Query) -> Vec<String> {
        let rows = rows();
        names(rows.list(), &arrange(rows.list(), query, Sort::default()))
    }

    fn search(text: &str) -> Vec<String> {
        let mut query = Query::default();
        query.set_search(text);
        found(&query)
    }

    #[test]
    fn search_covers_names_paths_and_descriptions() {
        assert_eq!(search(""), ["Attività", "audio", "Backup", "Mobile", "Ora di Windows"]);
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
        let query = |kind, filter| Query { kind, filter, ..Default::default() };
        assert_eq!(found(&query(Some(EntryKind::Task), None)), ["Attività", "Backup"]);
        assert_eq!(found(&query(None, Some(Filter::Running))), ["audio", "Ora di Windows"]);
        assert_eq!(found(&query(None, Some(Filter::Failed))), ["Backup"]);
        assert!(found(&query(Some(EntryKind::Service), Some(Filter::Failed))).is_empty());
    }

    #[test]
    fn entries_a_filter_cannot_judge_are_counted() {
        let rows = rows();
        let query = Query { filter: Some(Filter::Automatic), ..Default::default() };
        let lines = arrange(rows.list(), &query, Sort::default());
        assert_eq!(names(rows.list(), &lines), ["Ora di Windows"]);
        assert_eq!(lines.undecided, 3, "one denied service and two tasks still loading");
        let counts = Counts::new(rows.list(), &query);
        assert_eq!((counts.services, counts.tasks, counts.unreadable), (3, 2, 1));
        assert_eq!(counts.filters, [2, 1, 1, 0]);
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
        assert_eq!((lines.order.len(), lines.hidden), (3, 1));
        assert!(!lines.order.contains(&0));
        let counts = Counts::new(rows.list(), &query);
        assert_eq!((counts.services, counts.tasks), (2, 1));
        let query = Query { kind: Some(EntryKind::Task), ..query };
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
        assert_eq!(sorted(SortKey::Memory, true), [1, 0, 2, 3]);
        assert_eq!(sorted(SortKey::Cpu, true)[..2], [2, 1]);
        assert_eq!(sorted(SortKey::Cpu, false)[..2], [1, 2], "without a value: last in both directions");
    }

    #[test]
    fn sorting() {
        let rows = rows();
        let sorted = |key, descending| {
            names(rows.list(), &arrange(rows.list(), &Query::default(), Sort { key, descending }))
        };
        assert_eq!(
            sorted(SortKey::State, false),
            ["Backup", "audio", "Ora di Windows", "Attività", "Mobile"]
        );
        assert_eq!(sorted(SortKey::Name, true), ["Ora di Windows", "Mobile", "Backup", "audio", "Attività"]);
        // Without a value: last in both directions.
        assert_eq!(sorted(SortKey::Starts, false)[..2], ["Ora di Windows", "audio"]);
        assert_eq!(sorted(SortKey::Starts, true)[..2], ["audio", "Ora di Windows"]);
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
