//! The long or occasional work of the tab "Event logs", on threads of its own: the views and the saved logs, saving, the
//! summary. The reading of the open log stays in [`crate::logs`], and never waits for these.

use crate::spawn;
use rsvc_core::{
    event_library::{Library, LibraryChange, ViewDraft},
    event_save::{SaveRequest, Saved},
    event_summary::Summary,
    event_work::LogWork,
    log_properties::LogProperties,
    logs::LogName,
    source::{Problem, SourceError},
};
use std::{
    collections::VecDeque,
    ops::ControlFlow,
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogJob {
    /// Reads the views and the saved logs.
    Library,
    /// Answered by [`LogAnswer::Changed`], then by a whole [`LogAnswer::Library`].
    Change {
        change: u64,
        what: LibraryChange,
    },
    ReadView {
        read: u64,
        file: PathBuf,
    },
    WriteView {
        write: u64,
        view: Box<ViewDraft>,
        file: PathBuf,
    },
    /// One at a time: a second one waits for the first.
    Save {
        save: u64,
        request: SaveRequest,
    },
    CancelSave {
        save: u64,
    },
    /// Replaces the one before.
    Summary {
        summary: u64,
        logs: Vec<LogName>,
    },
    CancelSummary,
    /// The size of these logs, in groups.
    Sizes {
        sizes: u64,
        logs: Vec<LogName>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogAnswer {
    Library(Result<Library, SourceError>),
    Changed {
        change: u64,
        result: Result<(), SourceError>,
    },
    ViewRead {
        read: u64,
        result: Result<Box<ViewDraft>, SourceError>,
    },
    ViewWritten {
        write: u64,
        result: Result<(), SourceError>,
    },
    /// At most ten times each second.
    Saving {
        save: u64,
        events: u64,
    },
    /// `Ok(None)`: stopped by the user, and nothing was left on the disk.
    SaveDone {
        save: u64,
        result: Result<Option<Saved>, SourceError>,
    },
    /// At most ten times each second.
    Summing {
        summary: u64,
        events: u64,
    },
    /// Never sent for one that was stopped or replaced.
    SummaryDone {
        summary: u64,
        result: Result<Summary, SourceError>,
    },
    Sizes {
        sizes: u64,
        sizes_of: Vec<(LogName, Result<LogProperties, SourceError>)>,
        is_end: bool,
    },
}

/// Makes a new [`LogWork`] in the thread that uses it.
pub type WorkFactory = Arc<dyn Fn() -> Box<dyn LogWork> + Send + Sync>;

/// How often the events done are told.
const PROGRESS: Duration = Duration::from_millis(100);
/// How many logs are in one answer with the sizes.
const GROUP: usize = 50;

/// The name of a thread, and what it does.
type Line = (&'static str, fn(&Shared));

const FILE_LINE: Line = ("log-library", file_line);
const SAVE_LINE: Line = ("log-save", save_line);
const SUMMARY_LINE: Line = ("log-summary", summary_line);
const SIZES_LINE: Line = ("log-sizes", sizes_line);

/// Runs the jobs until dropped. Dropping it stops the one that is running.
///
/// There are four lines that do not wait for each other: the library with the views in and out, saving, the summary and
/// the sizes. Each has a thread only while there is something to do.
pub struct LogWorker {
    shared: Arc<Shared>,
}

impl LogWorker {
    /// `publish` is called from the threads of the worker, and must not block. It is called also from [`Self::ask`], when a save
    /// that did not begin is cancelled. It must not ask anything itself.
    pub fn start(factory: WorkFactory, publish: impl Fn(LogAnswer) + Send + Sync + 'static) -> Self {
        Self::start_with(factory, publish, PROGRESS)
    }

    fn start_with(
        factory: WorkFactory,
        publish: impl Fn(LogAnswer) + Send + Sync + 'static,
        interval: Duration,
    ) -> Self {
        let publish = Box::new(publish);
        Self { shared: Arc::new(Shared { factory, publish, interval, lines: Mutex::default() }) }
    }

    /// Never waits.
    pub fn ask(&self, job: LogJob) {
        let mut lines = self.shared.lock();
        let line = match job {
            LogJob::Library => lines.add_file_job(FileJob::Library),
            LogJob::Change { change, what } => lines.add_file_job(FileJob::Change { change, what }),
            LogJob::ReadView { read, file } => lines.add_file_job(FileJob::ReadView { read, file }),
            LogJob::WriteView { write, view, file } => {
                lines.add_file_job(FileJob::WriteView { write, view, file })
            }
            LogJob::Save { save, request } => {
                lines.saves.push_back((save, request));
                begins(&mut lines.is_saving).then_some(SAVE_LINE)
            }
            LogJob::CancelSave { save } => {
                if let Some((running, stop)) = &lines.save
                    && *running == save
                {
                    stop.store(true, Ordering::Relaxed);
                } else if let Some(at) = lines.saves.iter().position(|(waiting, _)| *waiting == save) {
                    lines.saves.remove(at);
                    (self.shared.publish)(LogAnswer::SaveDone { save, result: Ok(None) });
                }
                None
            }
            LogJob::Summary { summary, logs } => lines.summary.replace(summary, logs).then_some(SUMMARY_LINE),
            LogJob::CancelSummary => {
                lines.summary.stop();
                None
            }
            LogJob::Sizes { sizes, logs } => lines.sizes.replace(sizes, logs).then_some(SIZES_LINE),
        };
        drop(lines);
        if let Some((name, line)) = line {
            let shared = self.shared.clone();
            spawn(name, move || line(&shared));
        }
    }
}

impl Drop for LogWorker {
    /// Without waiting: a thread that is inside Windows ends when it comes back, and what it says is not published.
    fn drop(&mut self) {
        let mut lines = self.shared.lock();
        lines.is_closed = true;
        lines.files.clear();
        lines.saves.clear();
        if let Some((_, stop)) = &lines.save {
            stop.store(true, Ordering::Relaxed);
        }
        lines.summary.stop();
        lines.sizes.stop();
    }
}

struct Shared {
    factory: WorkFactory,
    publish: Box<dyn Fn(LogAnswer) + Send + Sync>,
    interval: Duration,
    lines: Mutex<Lines>,
}

impl Shared {
    /// A job that panics never has this lock, so what is inside is always whole.
    fn lock(&self) -> MutexGuard<'_, Lines> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it was published. With the lock, so that nothing arrives after who asked has stopped it.
    fn publish(&self, stop: Option<&AtomicBool>, answer: LogAnswer) -> bool {
        let lines = self.lock();
        let is_wanted = !lines.is_closed && !stop.is_some_and(|stop| stop.load(Ordering::Relaxed));
        if is_wanted {
            // A line must not end because of who takes the answers: its thread would never be made again.
            let _ = panic::catch_unwind(AssertUnwindSafe(|| (self.publish)(answer)));
        }
        is_wanted
    }

    /// Tells the events done, not too often, and stops the job if nobody wants it any more.
    fn progress(
        &self,
        stop: &AtomicBool,
        answer: impl Fn(u64) -> LogAnswer,
    ) -> impl FnMut(u64) -> ControlFlow<()> {
        let mut told: Option<Instant> = None;
        move |events| {
            if stop.load(Ordering::Relaxed) {
                return ControlFlow::Break(());
            }
            if told.is_none_or(|told| told.elapsed() >= self.interval) {
                told = Some(Instant::now());
                if !self.publish(Some(stop), answer(events)) {
                    return ControlFlow::Break(());
                }
            }
            ControlFlow::Continue(())
        }
    }
}

#[derive(Default)]
struct Lines {
    is_closed: bool,
    files: VecDeque<FileJob>,
    has_file_thread: bool,
    saves: VecDeque<(u64, SaveRequest)>,
    /// The one that is running, and what stops it.
    save: Option<(u64, Arc<AtomicBool>)>,
    is_saving: bool,
    summary: Latest,
    sizes: Latest,
}

impl Lines {
    /// Answers with the line to begin, if it has no thread.
    fn add_file_job(&mut self, job: FileJob) -> Option<Line> {
        // The last one waiting will already read everything.
        let is_known = job == FileJob::Library
            && matches!(self.files.back(), Some(FileJob::Library | FileJob::Change { .. }));
        if is_known {
            return None;
        }
        self.files.push_back(job);
        begins(&mut self.has_file_thread).then_some(FILE_LINE)
    }
}

/// Whether a thread is needed, which from now on is there.
fn begins(is_running: &mut bool) -> bool {
    !std::mem::replace(is_running, true)
}

#[derive(Debug, PartialEq, Eq)]
enum FileJob {
    Library,
    Change { change: u64, what: LibraryChange },
    ReadView { read: u64, file: PathBuf },
    WriteView { write: u64, view: Box<ViewDraft>, file: PathBuf },
}

/// Jobs where only the last one asked counts.
#[derive(Default)]
struct Latest {
    waiting: Option<(u64, Vec<LogName>)>,
    /// Of the one that is running.
    stop: Arc<AtomicBool>,
    is_running: bool,
}

impl Latest {
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.waiting = None;
    }

    /// Whether a thread is needed.
    fn replace(&mut self, id: u64, logs: Vec<LogName>) -> bool {
        self.stop();
        self.waiting = Some((id, logs));
        begins(&mut self.is_running)
    }

    /// `None`: there is nothing else, and the thread must end.
    fn take(&mut self) -> Option<(u64, Vec<LogName>, Arc<AtomicBool>)> {
        self.is_running = self.waiting.is_some();
        let (id, logs) = self.waiting.take()?;
        self.stop = Arc::default();
        Some((id, logs, self.stop.clone()))
    }
}

/// What does the work, made at the first job of a thread.
struct Worker<'a> {
    factory: &'a WorkFactory,
    work: Option<Box<dyn LogWork>>,
}

impl<'a> Worker<'a> {
    fn new(shared: &'a Shared) -> Self {
        Self { factory: &shared.factory, work: None }
    }

    /// Who asked always has an answer, even if the job panics. After that, a new [`LogWork`] is made.
    fn call<T>(
        &mut self,
        job: impl FnOnce(&mut dyn LogWork) -> Result<T, SourceError>,
    ) -> Result<T, SourceError> {
        let work = self.work.take();
        let factory = self.factory;
        let done = panic::catch_unwind(AssertUnwindSafe(|| {
            let mut work = match work {
                Some(work) => work,
                None => factory(),
            };
            let result = job(&mut *work);
            (work, result)
        }));
        match done {
            Ok((work, result)) => {
                self.work = Some(work);
                result
            }
            Err(_) => Err(failed("The app stopped in the middle of this work, for an error of its own.")),
        }
    }
}

fn failed(message: &str) -> SourceError {
    SourceError::Failed(Problem { code: 0, message: message.into() })
}

fn file_line(shared: &Shared) {
    let mut worker = Worker::new(shared);
    loop {
        let job = {
            let mut lines = shared.lock();
            let job = lines.files.pop_front();
            lines.has_file_thread = job.is_some();
            job
        };
        let Some(job) = job else { return };
        let answer = match job {
            FileJob::Library => LogAnswer::Library(worker.call(|work| work.library())),
            FileJob::Change { change, what } => {
                let result = worker.call(|work| work.change(&what));
                if !shared.publish(None, LogAnswer::Changed { change, result }) {
                    continue;
                }
                LogAnswer::Library(worker.call(|work| work.library()))
            }
            FileJob::ReadView { read, file } => {
                LogAnswer::ViewRead { read, result: worker.call(|work| work.read_view(&file).map(Box::new)) }
            }
            FileJob::WriteView { write, view, file } => {
                LogAnswer::ViewWritten { write, result: worker.call(|work| work.write_view(&view, &file)) }
            }
        };
        shared.publish(None, answer);
    }
}

fn save_line(shared: &Shared) {
    let mut worker = Worker::new(shared);
    loop {
        let stop = Arc::new(AtomicBool::new(false));
        let job = {
            let mut lines = shared.lock();
            let job = lines.saves.pop_front();
            lines.is_saving = job.is_some();
            lines.save = job.as_ref().map(|(save, _)| (*save, stop.clone()));
            job
        };
        let Some((save, request)) = job else { return };
        let mut progress = shared.progress(&stop, |events| LogAnswer::Saving { save, events });
        let result = worker.call(|work| work.save(&request, &mut progress));
        shared.publish(None, LogAnswer::SaveDone { save, result });
    }
}

fn summary_line(shared: &Shared) {
    let mut worker = Worker::new(shared);
    loop {
        let job = shared.lock().summary.take();
        let Some((summary, logs, stop)) = job else { return };
        let mut progress = shared.progress(&stop, |events| LogAnswer::Summing { summary, events });
        let result = worker.call(|work| {
            // Stopped, it is not published at all.
            work.summary(&logs, &mut progress)?.ok_or_else(|| failed("The counting stopped before the end."))
        });
        shared.publish(Some(&stop), LogAnswer::SummaryDone { summary, result });
    }
}

fn sizes_line(shared: &Shared) {
    let mut worker = Worker::new(shared);
    loop {
        let job = shared.lock().sizes.take();
        let Some((sizes, logs, stop)) = job else { return };
        // Also for no log at all there is an answer, the last one.
        let groups = logs.len().div_ceil(GROUP).max(1);
        for group in 0..groups {
            let mut sizes_of = Vec::new();
            for log in logs.iter().skip(group * GROUP).take(GROUP) {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                sizes_of.push((log.clone(), worker.call(|work| work.properties(log))));
            }
            if !shared.publish(Some(&stop), LogAnswer::Sizes { sizes, sizes_of, is_end: group + 1 == groups })
            {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;
