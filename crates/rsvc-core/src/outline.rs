//! The three ways of seeing the entries of one kind: in sections, flat, or as a tree. [`crate::view`] says which entries are shown and in
//! what order; here they get headings, folders and parents, and what is closed is left out.

use crate::{
    row::{EntryId, EntryKind, Row},
    startup::StartupPlace,
    text::fold,
    view::{Sort, SortKey},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Sections,
    List,
    Tree,
}

impl View {
    pub const ALL: [Self; 3] = [Self::Sections, Self::List, Self::Tree];
}

/// The parts of [`View::Sections`]. An entry is in a part of Windows only if it is certainly part of Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Services,
    Tasks,
    Startup,
    WindowsServices,
    WindowsTasks,
    WindowsStartup,
}

impl Section {
    pub const ALL: [Self; 6] = [
        Self::Services,
        Self::Tasks,
        Self::Startup,
        Self::WindowsServices,
        Self::WindowsTasks,
        Self::WindowsStartup,
    ];

    fn of(row: &Row) -> Self {
        // All the rows have one.
        match (row.id.kind().unwrap_or_default(), row.is_windows) {
            (EntryKind::Service, false) => Self::Services,
            (EntryKind::Task, false) => Self::Tasks,
            (EntryKind::Startup, false) => Self::Startup,
            (EntryKind::Service, true) => Self::WindowsServices,
            (EntryKind::Task, true) => Self::WindowsTasks,
            (EntryKind::Startup, true) => Self::WindowsStartup,
        }
    }
}

/// Something with entries under it, that can be open or closed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Branch {
    Section(Section),
    /// A folder of tasks, with its full path.
    Folder(Arc<str>),
    /// Where startup apps are written.
    Place(StartupPlace),
    /// A service that others depend on, by the key of its row.
    Entry(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Position of its row. `None` for a heading and for a folder, which are not entries but always have a branch.
    pub entry: Option<usize>,
    /// `None` if there is nothing under it.
    pub branch: Option<Branch>,
    pub open: bool,
    pub depth: usize,
    /// For a heading and a folder: how many entries it holds, at any depth.
    pub count: usize,
}

/// What the user chose about the lines, besides which entries to show.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub view: View,
    pub closed: HashSet<Branch>,
    /// During a search nothing is closed, or it could hide what was found.
    pub all_open: bool,
}

impl Layout {
    fn is_open(&self, branch: &Branch) -> bool {
        self.all_open || !self.closed.contains(branch)
    }
}

/// Where an entry is, so that it can be left there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    In(Section),
    /// The key of the parent.
    Under(Option<u64>),
}

#[derive(Clone, Debug, Default)]
pub struct Outline {
    pub lines: Vec<Line>,
    places: HashMap<u64, Place>,
}

impl Outline {
    /// `order` holds the entries to show, already sorted. Those that were in `before` stay in the same section and under
    /// the same parent, even if they now belong elsewhere: used while the user is pointing at the list.
    pub fn new(rows: &[Row], order: &[usize], sort: Sort, layout: &Layout, before: Option<&Self>) -> Self {
        let mut outline = Self::default();
        let place = |row: &Row| before.and_then(|before| before.places.get(&row.key).copied());
        match layout.view {
            View::Sections => outline.add_sections(rows, order, layout, place),
            View::List => outline.lines.extend(order.iter().map(|&ix| entry(ix, 0))),
            View::Tree => {
                outline.add_services(rows, order, layout, place);
                outline.add_tasks(rows, order, sort, layout);
                outline.add_startup(rows, order, layout);
            }
        }
        outline
    }

    /// The line that holds this one.
    pub fn parent(&self, line: usize) -> Option<usize> {
        let depth = self.lines.get(line)?.depth;
        self.lines[..line].iter().rposition(|other| other.depth < depth)
    }

    /// Says if what is under it has to be added.
    fn add_heading(&mut self, branch: Branch, count: usize, depth: usize, layout: &Layout) -> bool {
        let open = layout.is_open(&branch);
        self.lines.push(Line { entry: None, branch: Some(branch), open, depth, count });
        open
    }

    fn add_sections(
        &mut self,
        rows: &[Row],
        order: &[usize],
        layout: &Layout,
        place: impl Fn(&Row) -> Option<Place>,
    ) {
        let mut members = Section::ALL.map(|section| (section, Vec::new()));
        for &ix in order {
            let row = &rows[ix];
            let section = match place(row) {
                Some(Place::In(section)) => section,
                _ => Section::of(row),
            };
            self.places.insert(row.key, Place::In(section));
            members.iter_mut().find(|(other, _)| *other == section).unwrap().1.push(ix);
        }
        for (section, members) in members {
            if !members.is_empty() && self.add_heading(Branch::Section(section), members.len(), 0, layout) {
                self.lines.extend(members.into_iter().map(|ix| entry(ix, 1)));
            }
        }
    }

    fn add_services(
        &mut self,
        rows: &[Row],
        order: &[usize],
        layout: &Layout,
        place: impl Fn(&Row) -> Option<Place>,
    ) {
        let parents = shown_parents(rows, order, place);
        let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut top = Vec::new();
        for &ix in order.iter().filter(|&&ix| rows[ix].id.kind() == Some(EntryKind::Service)) {
            self.places.insert(rows[ix].key, Place::Under(parents[ix].map(|parent| rows[parent].key)));
            match parents[ix] {
                Some(parent) => children.entry(parent).or_default().push(ix),
                None => top.push(ix),
            }
        }
        // The next one to add is the last.
        let mut waiting: Vec<(usize, usize)> = top.into_iter().rev().map(|ix| (ix, 0)).collect();
        while let Some((ix, depth)) = waiting.pop() {
            let mut line = entry(ix, depth);
            if let Some(children) = children.get(&ix) {
                let branch = Branch::Entry(rows[ix].key);
                line.open = layout.is_open(&branch);
                line.branch = Some(branch);
                if line.open {
                    waiting.extend(children.iter().rev().map(|&child| (child, depth + 1)));
                }
            }
            self.lines.push(line);
        }
    }

    fn add_tasks(&mut self, rows: &[Row], order: &[usize], sort: Sort, layout: &Layout) {
        let mut root = Folder::default();
        for &ix in order {
            if let EntryId::Task(path) = &rows[ix].id {
                root.add(&path.0, ix);
            }
        }
        self.add_folder(root, 0, sort, layout);
    }

    fn add_startup(&mut self, rows: &[Row], order: &[usize], layout: &Layout) {
        for place in StartupPlace::ALL {
            let is_here = |ix: &usize| matches!(&rows[*ix].id, EntryId::Startup(id) if id.place == place);
            let members: Vec<usize> = order.iter().copied().filter(is_here).collect();
            if !members.is_empty() && self.add_heading(Branch::Place(place), members.len(), 0, layout) {
                self.lines.extend(members.into_iter().map(|ix| entry(ix, 1)));
            }
        }
    }

    /// Folders come before tasks. They have only a name, so the other columns do not move them.
    fn add_folder(&mut self, folder: Folder, depth: usize, sort: Sort, layout: &Layout) {
        let mut folders: Vec<Folder> = folder.folders.into_values().collect();
        if sort == (Sort { key: SortKey::Name, descending: true }) {
            folders.reverse();
        }
        for folder in folders {
            if self.add_heading(Branch::Folder(folder.path.as_str().into()), folder.count, depth, layout) {
                self.add_folder(folder, depth + 1, sort, layout);
            }
        }
        self.lines.extend(folder.tasks.into_iter().map(|ix| entry(ix, depth)));
    }
}

fn entry(ix: usize, depth: usize) -> Line {
    Line { entry: Some(ix), branch: None, open: false, depth, count: 0 }
}

#[derive(Default)]
struct Folder {
    path: String,
    /// By name as a person would order them; the exact name keeps apart two that differ only by an accent.
    folders: BTreeMap<(String, String), Folder>,
    tasks: Vec<usize>,
    count: usize,
}

impl Folder {
    fn add(&mut self, path: &str, ix: usize) {
        let mut folder = self;
        folder.count += 1;
        let (folders, _) = path.rsplit_once('\\').unwrap_or_default();
        for name in folders.split('\\').filter(|name| !name.is_empty()) {
            let path = format!(r"{}\{name}", folder.path);
            folder = folder.folders.entry((fold(name), name.into())).or_default();
            folder.path = path;
            folder.count += 1;
        }
        folder.tasks.push(ix);
    }
}

/// For each row, the row it goes under. When the parent is not shown, the nearest shown one above it takes its place.
fn shown_parents(rows: &[Row], order: &[usize], place: impl Fn(&Row) -> Option<Place>) -> Vec<Option<usize>> {
    let real = parents(rows);
    let shown: HashMap<u64, usize> = order.iter().map(|&ix| (rows[ix].key, ix)).collect();
    let mut found = vec![None; rows.len()];
    for &ix in order {
        found[ix] = match place(&rows[ix]) {
            Some(Place::Under(None)) => None,
            Some(Place::Under(Some(key))) if shown.contains_key(&key) => Some(shown[&key]),
            _ => std::iter::successors(real[ix], |&parent| real[parent])
                .find(|&parent| shown.contains_key(&rows[parent].key)),
        };
    }
    // Places from before and new ones can close a circle together.
    cut_circles(&mut found);
    found
}

/// The first service each one depends on, among those that exist: a service has only one place. What is not a service, such
/// as a driver, is skipped.
fn parents(rows: &[Row]) -> Vec<Option<usize>> {
    let services = rows.iter().enumerate().filter_map(|(ix, row)| match &row.id {
        EntryId::Service(name) => Some((name.0.to_lowercase(), ix)),
        EntryId::Task(_) | EntryId::Startup(_) | EntryId::Log(_) => None,
    });
    let services: HashMap<String, usize> = services.collect();
    let mut parents: Vec<Option<usize>> =
        rows.iter().map(|row| row.needs.iter().find_map(|name| services.get(name).copied())).collect();
    cut_circles(&mut parents);
    parents
}

/// Services that need each other in a circle have no top: one of them becomes it, always the same for the same rows.
fn cut_circles(parents: &mut [Option<usize>]) {
    // The walk that reached each row. Zero: none yet.
    let mut reached = vec![0; parents.len()];
    for start in 0..parents.len() {
        let mut at = start;
        while reached[at] == 0 {
            reached[at] = start + 1;
            match parents[at] {
                Some(parent) if reached[parent] == start + 1 => parents[at] = None,
                Some(parent) => at = parent,
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        demo::Demo,
        model::*,
        row::Rows,
        view::{Filter, Query, arrange, arrange_in_place},
    };

    const BY_NAME: Sort = Sort { key: SortKey::Name, descending: false };

    #[test]
    fn startup_apps_are_under_the_place_where_they_are_written() {
        let mut rows = Rows::default();
        rows.update(&Demo::new(3, 3, 7).with_startup(22).snapshot());
        let mut query = Query::default();
        query.set_kind(EntryKind::Startup);
        let order = arrange(rows.list(), &query, BY_NAME).order;
        assert_eq!(order.len(), 22);
        let layout = Layout { view: View::Tree, ..Default::default() };
        let outline = Outline::new(rows.list(), &order, BY_NAME, &layout, None);
        let places: Vec<_> = outline.lines.iter().filter_map(|line| line.branch.clone()).collect();
        assert_eq!(places, StartupPlace::ALL.map(Branch::Place));
        assert!(outline.lines.iter().filter(|line| line.branch.is_some()).all(|line| line.count == 2));
        assert_eq!(outline.lines.len(), 22 + places.len());
    }

    /// The services are named "a", "b"... and need those written after the colon.
    fn snapshot(services: &[&str], tasks: &[&str]) -> Snapshot {
        let mut snapshot = Demo::new(services.len(), tasks.len(), 7).snapshot();
        for (service, text) in snapshot.services.iter_mut().zip(services) {
            let service = Arc::make_mut(service);
            let (name, needs) = text.split_once(':').unwrap_or((text, ""));
            service.status.name = ServiceName(name.into());
            service.status.display_name = name.into();
            service.status.state = ServiceState::Running;
            service.provenance = Loadable::Pending;
            set_needs(service, needs);
        }
        for (task, path) in snapshot.tasks.iter_mut().zip(tasks) {
            let task = Arc::make_mut(task);
            task.path = TaskPath((*path).into());
            task.provenance = Loadable::Pending;
        }
        snapshot
    }

    fn set_needs(service: &mut Service, needs: &str) {
        let Loadable::Ready(config) = &mut service.config else { panic!() };
        let needs = needs.split_whitespace().map(|name| match name.strip_prefix('+') {
            Some(group) => Dependency::Group(group.into()),
            None => Dependency::Service(ServiceName(name.into())),
        });
        config.depends_on = needs.collect();
    }

    fn made_by_windows() -> Loadable<Provenance> {
        Loadable::Ready(Provenance { origin: Origin::Windows, file: "".into() })
    }

    struct Test {
        rows: Rows,
        query: Query,
        sort: Sort,
        layout: Layout,
    }

    impl Test {
        fn new(view: View, snapshot: &Snapshot) -> Self {
            let mut rows = Rows::default();
            rows.update(snapshot);
            let layout = Layout { view, ..Default::default() };
            let mut query = Query::default();
            query.kind = if snapshot.services.is_empty() { EntryKind::Task } else { EntryKind::Service };
            Self { rows, query, sort: BY_NAME, layout }
        }

        fn outline(&self) -> Outline {
            let rows = self.rows.list();
            Outline::new(rows, &arrange(rows, &self.query, self.sort).order, self.sort, &self.layout, None)
        }

        /// As [`Self::outline`], while the user is pointing at `before`.
        fn in_place(&self, before: &Outline, shown: &[u64]) -> Outline {
            let rows = self.rows.list();
            let order = arrange_in_place(rows, &self.query, self.sort, shown).order;
            Outline::new(rows, &order, self.sort, &self.layout, Some(before))
        }

        fn keys(&self) -> Vec<u64> {
            let rows = self.rows.list();
            arrange(rows, &self.query, self.sort).order.iter().map(|&ix| rows[ix].key).collect()
        }

        /// One text for each line: two spaces for each level, then "+" if it is closed and "-" if it is open.
        fn draw(&self, outline: &Outline) -> Vec<String> {
            let lines = outline.lines.iter().map(|line| {
                let name = match (line.entry, &line.branch) {
                    (Some(ix), _) => self.rows.list()[ix].name.to_string(),
                    (None, Some(Branch::Folder(path))) => format!("{path} {}", line.count),
                    (None, Some(Branch::Section(section))) => format!("{section:?} {}", line.count),
                    other => panic!("{other:?}"),
                };
                let sign = match (&line.branch, line.open) {
                    (None, _) => "",
                    (Some(_), true) => "-",
                    (Some(_), false) => "+",
                };
                format!("{}{sign}{name}", "  ".repeat(line.depth))
            });
            lines.collect()
        }

        fn lines(&self) -> Vec<String> {
            self.draw(&self.outline())
        }
    }

    #[test]
    fn sections_hold_only_what_is_certain() {
        let mut snapshot = snapshot(&["a", "b", "c"], &[r"\x\t", r"\u"]);
        Arc::make_mut(&mut snapshot.services[1]).provenance = made_by_windows();
        Arc::make_mut(&mut snapshot.services[2]).provenance = Loadable::Denied;
        let mut test = Test::new(View::Sections, &snapshot);
        assert_eq!(
            test.lines(),
            ["-Services 2", "  a", "  c", "-WindowsServices 1", "  b"],
            "what is not known stays with the others"
        );
        test.query.kind = EntryKind::Task;
        assert_eq!(test.lines(), ["-Tasks 2", "  t", "  u"], "an empty section is not shown");
        test.query.kind = EntryKind::Service;
        test.sort.descending = true;
        assert_eq!(test.lines()[..3], ["-Services 2", "  c", "  a"]);
        test.layout.closed.insert(Branch::Section(Section::Services));
        assert_eq!(test.lines()[..2], ["+Services 2", "-WindowsServices 1"]);
    }

    #[test]
    fn the_list_is_flat() {
        let demo = Demo::new(30, 20, 7).snapshot();
        let test = Test::new(View::List, &demo);
        let outline = test.outline();
        let entries: Vec<usize> = outline.lines.iter().filter_map(|line| line.entry).collect();
        assert_eq!(entries, arrange(test.rows.list(), &test.query, BY_NAME).order);
        assert!(outline.lines.iter().all(|line| line.depth == 0 && line.branch.is_none()));
    }

    #[test]
    fn tasks_are_in_their_folders() {
        let paths = [r"\Z", r"\a\t2", r"\a\t1", r"\B\c\t3", r"\B\t4"];
        let mut test = Test::new(View::Tree, &snapshot(&[], &paths));
        assert_eq!(test.lines(), [r"-\a 2", "  t1", "  t2", r"-\B 2", r"  -\B\c 1", "    t3", "  t4", "Z"]);
        test.layout.closed.insert(Branch::Folder(r"\B".into()));
        test.sort.descending = true;
        assert_eq!(test.lines(), [r"+\B 2", r"-\a 2", "  t2", "  t1", "Z"]);
    }

    #[test]
    fn services_are_under_the_first_one_they_depend_on() {
        let services = ["rpc", "b:+group driver RPC a", "a:rpc", "c:b a", "d:missing"];
        let mut test = Test::new(View::Tree, &snapshot(&services, &[]));
        let lines = ["d", "-rpc", "  a", "  -b", "    c"];
        assert_eq!(test.lines(), lines);
        test.sort.descending = true;
        assert_eq!(test.lines(), ["-rpc", "  -b", "    c", "  a", "d"]);
        let key = test.rows.list()[1].key;
        test.layout.closed.insert(Branch::Entry(key));
        assert_eq!(test.lines(), ["-rpc", "  +b", "  a", "d"]);
        let outline = test.outline();
        assert_eq!([0, 1, 2, 3].map(|line| outline.parent(line)), [None, Some(0), Some(0), None]);
    }

    #[test]
    fn a_service_that_could_not_be_read_is_at_the_top() {
        let mut snapshot = snapshot(&["a", "b:a"], &[]);
        Arc::make_mut(&mut snapshot.services[1]).config = Loadable::Denied;
        assert_eq!(Test::new(View::Tree, &snapshot).lines(), ["a", "b"]);
    }

    #[test]
    fn every_service_appears_once_even_in_a_circle() {
        let services = ["a:b", "b:c", "c:a", "d:a", "e:e", "f:e"];
        assert_eq!(
            Test::new(View::Tree, &snapshot(&services, &[])).lines(),
            ["-c", "  -b", "    -a", "      d", "-e", "  f"]
        );
    }

    #[test]
    fn a_child_whose_parent_is_left_out_goes_under_the_nearest_shown() {
        let mut snapshot = snapshot(&["a", "b:a", "c:b", "d:c"], &[]);
        Arc::make_mut(&mut snapshot.services[1]).status.state = ServiceState::Stopped;
        let mut test = Test::new(View::Tree, &snapshot);
        test.query.filter = Some(Filter::Running);
        assert_eq!(test.lines(), ["-a", "  -c", "    d"]);
        test.query.set_search("d");
        assert_eq!(test.lines()[..], ["-a", "  -c", "    d"], "the description matches");
        let Loadable::Ready(config) = &mut Arc::make_mut(&mut snapshot.services[0]).config else { panic!() };
        config.description = Loadable::Pending;
        test.rows.update(&snapshot);
        assert_eq!(test.lines(), ["-c", "  d"]);
    }

    #[test]
    fn a_search_opens_everything_without_forgetting() {
        let mut test = Test::new(View::Tree, &snapshot(&[], &[r"\x\t", r"\u"]));
        test.layout.closed.insert(Branch::Folder(r"\x".into()));
        assert_eq!(test.lines(), [r"+\x 1", "u"]);
        test.layout.all_open = true;
        assert_eq!(test.lines(), [r"-\x 1", "  t", "u"]);
        test.layout.all_open = false;
        assert_eq!(test.lines(), [r"+\x 1", "u"]);
    }

    #[test]
    fn nothing_changes_section_under_the_pointer() {
        let mut snapshot = snapshot(&["a", "b", "c"], &[]);
        let mut test = Test::new(View::Sections, &snapshot);
        let (before, keys) = (test.outline(), test.keys());
        Arc::make_mut(&mut snapshot.services[0]).provenance = made_by_windows();
        test.rows.update(&snapshot);
        let after = test.in_place(&before, &keys);
        assert_eq!(after.lines, before.lines);
        assert_eq!(test.in_place(&after, &keys).lines, before.lines, "nor at the next refresh");
        assert_eq!(test.lines(), ["-Services 2", "  b", "  c", "-WindowsServices 1", "  a"]);
    }

    #[test]
    fn nothing_changes_parent_under_the_pointer() {
        let mut snapshot = snapshot(&["a", "b", "c:b"], &[]);
        let new = snapshot.services.pop().unwrap();
        let mut test = Test::new(View::Tree, &snapshot);
        let (before, keys) = (test.outline(), test.keys());
        assert_eq!(test.draw(&before), ["a", "b"]);
        set_needs(Arc::make_mut(&mut snapshot.services[0]), "b");
        snapshot.services.push(new);
        test.rows.update(&snapshot);
        let after = test.in_place(&before, &keys);
        assert_eq!(test.draw(&after), ["a", "-b", "  c"], "what is new finds its place");
        assert_eq!(test.lines(), ["-b", "  a", "  c"]);
    }

    #[test]
    fn old_and_new_places_do_not_make_a_circle() {
        // Before: a, and under it b, and under it c.
        let mut snapshot = snapshot(&["a", "b:a", "c:b"], &[]);
        let mut test = Test::new(View::Tree, &snapshot);
        let (before, keys) = (test.outline(), test.keys());
        // The parent of b disappears, and now b depends on c, which stays where it was.
        snapshot.services.remove(0);
        set_needs(Arc::make_mut(&mut snapshot.services[0]), "c");
        set_needs(Arc::make_mut(&mut snapshot.services[1]), "");
        test.rows.update(&snapshot);
        let lines = test.draw(&test.in_place(&before, &keys));
        assert_eq!(lines.len(), 2, "{lines:?}");
    }
}
