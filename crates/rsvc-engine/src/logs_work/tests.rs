use super::*;
use rsvc_core::{
    event_library::{Folder, ItemId, Shelf},
    event_save::SaveFormat,
    event_work::Progress,
    log_event::EventTime,
    log_properties::WhenFull,
    logs::LogKind,
    model::Loadable,
    time::LocalTime,
};
use std::{
    path::Path,
    sync::{
        Condvar,
        atomic::AtomicUsize,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
};

const PATIENCE: Duration = Duration::from_secs(10);
/// Longer than any test.
const NEVER: Duration = Duration::from_secs(3600);

/// What the invented work shares with the test. The jobs called "held" wait for [`Self::open`], or to be stopped.
struct World {
    is_open: Mutex<bool>,
    opened: Condvar,
    /// The name of each job, when it begins, and "stopped" when one is.
    told: Sender<String>,
    made: AtomicUsize,
    changes: AtomicUsize,
}

impl World {
    fn tell(&self, name: &str) {
        // A test that is over does not listen any more.
        let _ = self.told.send(name.to_owned());
    }

    fn open(&self) {
        *self.is_open.lock().unwrap() = true;
        self.opened.notify_all();
    }

    fn is_open_within(&self, time: Duration) -> bool {
        let is_open = self.is_open.lock().unwrap();
        *self.opened.wait_timeout_while(is_open, time, |is_open| !*is_open).unwrap().0
    }

    /// Whether it got to the end.
    fn count(&self, name: &str, progress: Progress) -> bool {
        self.tell(name);
        match name {
            "broken" => panic!("on purpose"),
            "long" => return (0..1000).all(|events| progress(events).is_continue()),
            _ if !name.starts_with("held") => return true,
            _ => {}
        }
        let mut events = 0;
        while progress(events).is_continue() {
            if self.is_open_within(Duration::from_millis(1)) {
                return true;
            }
            events += 1;
        }
        self.tell("stopped");
        false
    }
}

struct Work(Arc<World>);

impl LogWork for Work {
    /// It says how many changes were made.
    fn library(&mut self) -> Result<Library, SourceError> {
        Ok(library(self.0.changes.load(Ordering::SeqCst)))
    }

    fn change(&mut self, change: &LibraryChange) -> Result<(), SourceError> {
        self.0.changes.fetch_add(1, Ordering::SeqCst);
        match change {
            LibraryChange::Remove(_) => Err(SourceError::Denied),
            _ => Ok(()),
        }
    }

    fn read_view(&mut self, file: &Path) -> Result<ViewDraft, SourceError> {
        match file.to_str().unwrap() {
            "broken" => panic!("on purpose"),
            "held" => {
                self.0.tell("held");
                assert!(self.0.is_open_within(PATIENCE));
            }
            _ => {}
        }
        Ok(view())
    }

    fn write_view(&mut self, _: &ViewDraft, _: &Path) -> Result<(), SourceError> {
        Err(SourceError::Denied)
    }

    fn save(&mut self, request: &SaveRequest, progress: Progress) -> Result<Option<Saved>, SourceError> {
        Ok(self.0.count(&request.log.0, progress).then(Saved::default))
    }

    fn summary(&mut self, logs: &[LogName], progress: Progress) -> Result<Option<Summary>, SourceError> {
        Ok(self.0.count(&logs[0].0, progress).then(|| summary(logs)))
    }

    fn properties(&mut self, log: &LogName) -> Result<LogProperties, SourceError> {
        match &*log.0 {
            "broken" => panic!("on purpose"),
            "missing" => Err(SourceError::NotFound),
            "held" => {
                self.0.tell("held");
                assert!(self.0.is_open_within(PATIENCE));
                Ok(properties())
            }
            _ => Ok(properties()),
        }
    }
}

fn library(changes: usize) -> Library {
    let folder = |number: usize| Folder { is_shared: false, path: vec![number.to_string().into()] };
    Library { view_folders: (0..changes).map(folder).collect(), ..Default::default() }
}

fn view() -> ViewDraft {
    ViewDraft { name: "A view".into(), description: String::new(), xml: "<QueryList/>".into(), fields: None }
}

/// It says how many logs were asked.
fn summary(logs: &[LogName]) -> Summary {
    let time = LocalTime { year: 2026, month: 12, day: 29, hour: 12, minute: 0 };
    Summary {
        levels: Vec::new(),
        when: EventTime { time, second: 0 },
        refused: Vec::new(),
        unreadable: logs.len() as u64,
    }
}

fn properties() -> LogProperties {
    LogProperties {
        kind: LogKind::Admin,
        is_on: true,
        is_classic: false,
        publisher: None,
        path: None,
        max_bytes: 1,
        when_full: WhenFull::Overwrite,
        file: Loadable::Pending,
    }
}

struct Bench {
    worker: Option<LogWorker>,
    world: Arc<World>,
    answers: Receiver<LogAnswer>,
    told: Receiver<String>,
}

impl Bench {
    fn new() -> Self {
        Self::with_interval(NEVER)
    }

    fn with_interval(interval: Duration) -> Self {
        let (publish, answers) = channel();
        let (tell, told) = channel();
        let world = Arc::new(World {
            is_open: Mutex::new(false),
            opened: Condvar::new(),
            told: tell,
            made: AtomicUsize::new(0),
            changes: AtomicUsize::new(0),
        });
        let factory: WorkFactory = {
            let world = world.clone();
            Arc::new(move || -> Box<dyn LogWork> {
                world.made.fetch_add(1, Ordering::SeqCst);
                Box::new(Work(world.clone()))
            })
        };
        let publish = move |answer| {
            let _ = publish.send(answer);
        };
        let worker = Some(LogWorker::start_with(factory, publish, interval));
        Self { worker, world, answers, told }
    }

    fn ask(&self, job: LogJob) {
        self.worker.as_ref().unwrap().ask(job);
    }

    /// The next one that is not only the events done.
    fn answer(&self) -> LogAnswer {
        loop {
            let answer = self.answers.recv_timeout(PATIENCE).expect("there is an answer");
            if !matches!(answer, LogAnswer::Saving { .. } | LogAnswer::Summing { .. }) {
                return answer;
            }
        }
    }

    fn wait_for(&self, name: &str) {
        assert_eq!(self.told.recv_timeout(PATIENCE).as_deref(), Ok(name));
    }
}

fn logs(names: &[&str]) -> Vec<LogName> {
    names.iter().map(|name| LogName((*name).into())).collect()
}

fn save(save: u64, log: &str) -> LogJob {
    let request = SaveRequest {
        log: LogName(log.into()),
        kind: LogKind::Admin,
        query: None,
        numbers: None,
        format: SaveFormat::Xml,
        columns: Vec::new(),
        with_sentences: false,
        target: "example.xml".into(),
    };
    LogJob::Save { save, request }
}

fn saved(save: u64) -> LogAnswer {
    LogAnswer::SaveDone { save, result: Ok(Some(Saved::default())) }
}

fn cancelled(save: u64) -> LogAnswer {
    LogAnswer::SaveDone { save, result: Ok(None) }
}

fn sum(summary: u64, names: &[&str]) -> LogJob {
    LogJob::Summary { summary, logs: logs(names) }
}

fn summed(number: u64, names: &[&str]) -> LogAnswer {
    LogAnswer::SummaryDone { summary: number, result: Ok(summary(&logs(names))) }
}

#[test]
fn a_change_is_answered_and_then_everything_is_read_again() {
    let bench = Bench::new();
    assert_eq!(bench.world.made.load(Ordering::SeqCst), 0);
    bench.ask(LogJob::Library);
    assert_eq!(bench.answer(), LogAnswer::Library(Ok(library(0))));
    let folder = Folder::default();
    let new = LibraryChange::NewFolder(Shelf::Views, folder);
    bench.ask(LogJob::Change { change: 1, what: new });
    assert_eq!(bench.answer(), LogAnswer::Changed { change: 1, result: Ok(()) });
    assert_eq!(bench.answer(), LogAnswer::Library(Ok(library(1))));
    // Also after one that failed: something can be different.
    let remove = LibraryChange::Remove(ItemId("x".into()));
    bench.ask(LogJob::Change { change: 2, what: remove });
    assert_eq!(bench.answer(), LogAnswer::Changed { change: 2, result: Err(SourceError::Denied) });
    assert_eq!(bench.answer(), LogAnswer::Library(Ok(library(2))));
}

#[test]
fn views_go_in_and_out() {
    let bench = Bench::new();
    bench.ask(LogJob::ReadView { read: 1, file: "a.xml".into() });
    bench.ask(LogJob::WriteView { write: 2, view: Box::new(view()), file: "a.xml".into() });
    assert_eq!(bench.answer(), LogAnswer::ViewRead { read: 1, result: Ok(Box::new(view())) });
    assert_eq!(bench.answer(), LogAnswer::ViewWritten { write: 2, result: Err(SourceError::Denied) });
}

#[test]
fn the_same_question_waits_only_once() {
    let bench = Bench::new();
    bench.ask(LogJob::ReadView { read: 1, file: "held".into() });
    bench.wait_for("held");
    bench.ask(LogJob::Library);
    bench.ask(LogJob::Library);
    bench.ask(LogJob::WriteView { write: 2, view: Box::new(view()), file: "a.xml".into() });
    bench.world.open();
    assert_eq!(bench.answer(), LogAnswer::ViewRead { read: 1, result: Ok(Box::new(view())) });
    assert_eq!(bench.answer(), LogAnswer::Library(Ok(library(0))));
    assert_eq!(bench.answer(), LogAnswer::ViewWritten { write: 2, result: Err(SourceError::Denied) });
}

#[test]
fn the_lines_do_not_wait_for_each_other() {
    let bench = Bench::new();
    bench.ask(save(1, "held"));
    bench.wait_for("held");
    bench.ask(sum(2, &["held too"]));
    bench.wait_for("held too");
    bench.ask(LogJob::Library);
    assert_eq!(bench.answer(), LogAnswer::Library(Ok(library(0))));
    bench.ask(LogJob::Sizes { sizes: 3, logs: Vec::new() });
    assert_eq!(bench.answer(), LogAnswer::Sizes { sizes: 3, sizes_of: Vec::new(), is_end: true });
    bench.world.open();
    let done = [bench.answer(), bench.answer()];
    assert!(done.contains(&saved(1)) && done.contains(&summed(2, &["held too"])), "{done:?}");
}

#[test]
fn a_second_save_waits_and_both_can_be_cancelled() {
    let bench = Bench::new();
    bench.ask(save(1, "held"));
    bench.wait_for("held");
    bench.ask(save(2, "held second"));
    bench.ask(save(3, "short"));
    // The one that waits answers at once, and the first goes on.
    bench.ask(LogJob::CancelSave { save: 2 });
    assert_eq!(bench.answer(), cancelled(2));
    bench.ask(LogJob::CancelSave { save: 7 });
    bench.ask(LogJob::CancelSave { save: 1 });
    assert_eq!(bench.answer(), cancelled(1));
    assert_eq!(bench.answer(), saved(3));
    bench.wait_for("stopped");
    bench.wait_for("short");
    bench.world.open();
    bench.ask(save(4, "held"));
    assert_eq!(bench.answer(), saved(4));
}

#[test]
fn a_new_summary_replaces_the_one_before() {
    let bench = Bench::new();
    bench.ask(sum(1, &["held"]));
    bench.wait_for("held");
    bench.ask(sum(2, &["held second"]));
    bench.wait_for("stopped");
    bench.wait_for("held second");
    bench.ask(LogJob::CancelSummary);
    bench.wait_for("stopped");
    bench.ask(sum(3, &["short", "other"]));
    // Neither of the others ever answers.
    assert_eq!(bench.answer(), summed(3, &["short", "other"]));
}

#[test]
fn the_sizes_come_in_groups() {
    let bench = Bench::new();
    let mut names = vec!["a"; 120];
    names[1] = "missing";
    bench.ask(LogJob::Sizes { sizes: 1, logs: logs(&names) });
    for (count, wanted_end) in [(50, false), (50, false), (20, true)] {
        let LogAnswer::Sizes { sizes: 1, sizes_of, is_end } = bench.answer() else { panic!() };
        assert_eq!((sizes_of.len(), is_end), (count, wanted_end));
        let missing = sizes_of.iter().filter(|(_, result)| *result == Err(SourceError::NotFound)).count();
        assert!(missing <= 1 && sizes_of[0].1 == Ok(properties()));
    }
}

#[test]
fn new_sizes_replace_the_ones_before() {
    let bench = Bench::new();
    bench.ask(LogJob::Sizes { sizes: 1, logs: logs(&["held", "a"]) });
    bench.wait_for("held");
    bench.ask(LogJob::Sizes { sizes: 2, logs: logs(&["b"]) });
    bench.world.open();
    let sizes_of = vec![(LogName("b".into()), Ok(properties()))];
    assert_eq!(bench.answer(), LogAnswer::Sizes { sizes: 2, sizes_of, is_end: true });
}

#[test]
fn a_job_that_panics_has_an_answer_and_the_next_one_works() {
    let bench = Bench::new();
    bench.ask(save(1, "broken"));
    bench.ask(save(2, "short"));
    assert!(matches!(bench.answer(), LogAnswer::SaveDone { save: 1, result: Err(SourceError::Failed(_)) }));
    assert_eq!(bench.answer(), saved(2));

    bench.ask(sum(3, &["broken"]));
    assert!(matches!(bench.answer(), LogAnswer::SummaryDone { summary: 3, result: Err(_) }));
    bench.ask(sum(4, &["short"]));
    assert_eq!(bench.answer(), summed(4, &["short"]));

    bench.ask(LogJob::ReadView { read: 5, file: "broken".into() });
    assert!(matches!(bench.answer(), LogAnswer::ViewRead { read: 5, result: Err(_) }));
    bench.ask(LogJob::Library);
    assert_eq!(bench.answer(), LogAnswer::Library(Ok(library(0))));

    // Only that log is unknown.
    bench.ask(LogJob::Sizes { sizes: 6, logs: logs(&["broken", "a"]) });
    let LogAnswer::Sizes { sizes_of, is_end: true, .. } = bench.answer() else { panic!() };
    assert!(sizes_of[0].1.is_err() && sizes_of[1].1.is_ok());
}

#[test]
fn an_answer_that_nobody_can_take_does_not_stop_the_line() {
    let (publish, answers) = channel();
    let factory: WorkFactory = {
        let world = Bench::new().world.clone();
        Arc::new(move || -> Box<dyn LogWork> { Box::new(Work(world.clone())) })
    };
    let is_first = AtomicBool::new(true);
    let worker = LogWorker::start(factory, move |answer| {
        if is_first.swap(false, Ordering::SeqCst) {
            panic!("on purpose");
        }
        let _ = publish.send(answer);
    });
    worker.ask(LogJob::Sizes { sizes: 1, logs: Vec::new() });
    worker.ask(LogJob::Library);
    let first = answers.recv_timeout(PATIENCE).unwrap();
    // One of the two was lost, and both lines still work.
    worker.ask(LogJob::Library);
    worker.ask(LogJob::Sizes { sizes: 2, logs: Vec::new() });
    let mut all = vec![first];
    while !(all.contains(&LogAnswer::Library(Ok(library(0))))
        && all.contains(&LogAnswer::Sizes { sizes: 2, sizes_of: Vec::new(), is_end: true }))
    {
        all.push(answers.recv_timeout(PATIENCE).unwrap());
    }
}

#[test]
fn the_events_done_are_not_told_too_often() {
    for (interval, wanted) in [(NEVER, 1), (Duration::ZERO, 1000)] {
        let bench = Bench::with_interval(interval);
        for (job, end) in [(save(1, "long"), saved(1)), (sum(2, &["long"]), summed(2, &["long"]))] {
            bench.ask(job);
            let mut told = 0;
            loop {
                match bench.answers.recv_timeout(PATIENCE).unwrap() {
                    LogAnswer::Saving { save: 1, events } | LogAnswer::Summing { summary: 2, events } => {
                        assert_eq!(events, told);
                        told += 1;
                    }
                    other => {
                        assert_eq!(other, end);
                        break;
                    }
                }
            }
            assert_eq!(told, wanted);
        }
    }
}

#[test]
fn dropping_it_stops_everything_without_waiting() {
    let mut bench = Bench::with_interval(Duration::ZERO);
    bench.ask(save(1, "held"));
    bench.wait_for("held");
    bench.ask(save(2, "short"));
    bench.ask(sum(3, &["held too"]));
    bench.wait_for("held too");
    bench.ask(LogJob::ReadView { read: 4, file: "held".into() });
    bench.wait_for("held");
    // It comes back even if the reading of the view does not end.
    drop(bench.worker.take());
    bench.wait_for("stopped");
    bench.wait_for("stopped");
    bench.world.open();
    // When the last thread ends nobody can publish any more. Until then there was no answer.
    loop {
        match bench.answers.recv_timeout(PATIENCE) {
            Ok(LogAnswer::Saving { save: 1, .. } | LogAnswer::Summing { summary: 3, .. }) => {}
            Err(RecvTimeoutError::Disconnected) => break,
            other => panic!("{other:?}"),
        }
    }
    // The second save never began.
    assert!(bench.told.try_recv().is_err());
}
