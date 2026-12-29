//! Background worker for long-running registry operations: search and export.
//!
//! Separate from [`crate::registry::Reader`] so a slow walk never delays interactive tree clicks. The
//! worker thread is created lazily on the first job and exits as soon as no jobs remain active.

use rsvc_core::{
    registry::{
        RegistrySource,
        export::{Exported, Exporter, Format},
        find::{Found, Query, Search},
        path::KeyPath,
        print::{Pages, Printed},
    },
    source::SourceError,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    time::{Duration, Instant},
};

/// Minimum interval between progress notifications (`Found` batches and `Exporting` ticks).
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// Maximum `.part` suffix retries before giving up on temporary file creation.
const MAX_PART_ATTEMPTS: u32 = 1_000;

/// Owned export format selector for [`Job::Export`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Reg5,
    Reg4,
    Text,
}

/// Minimal printer interface implemented by `rsvc_platform::print::Printer` and by test doubles.
pub trait PrintTarget: Send {
    fn size(&self) -> (usize, usize);
    fn start(&mut self, title: &str) -> Result<(), SourceError>;
    fn page(&mut self, lines: &[String]) -> Result<(), SourceError>;
    fn end(&mut self) -> Result<(), SourceError>;
    fn abort(&mut self);
}

/// Factory creating a fresh [`RegistrySource`] on the worker thread.
pub type SourceFactory = Arc<dyn Fn() -> Box<dyn RegistrySource> + Send + Sync>;
/// Converts raw UTF-16 units to the PC's ANSI code page for `REGEDIT4`.
pub type CodePageEncoder = Arc<dyn Fn(&[u16]) -> Vec<u8> + Send + Sync>;
/// Formats a UTC Windows file time as local text for text export.
pub type TimeFormatter = Arc<dyn Fn(u64) -> String + Send + Sync>;
/// Chooses a printer on a dedicated thread (`Ok(None)` when the user cancels).
pub type PrinterChooser =
    Arc<dyn Fn(Option<isize>) -> Result<Option<Box<dyn PrintTarget>>, SourceError> + Send + Sync>;
type AnswerCallback = Box<dyn FnMut(LongAnswer) + Send>;

/// Factories and formatters used on the long-running registry worker thread.
pub struct LongSource {
    pub source: SourceFactory,
    pub to_code_page: CodePageEncoder,
    pub format_time: TimeFormatter,
    pub choose_printer: PrinterChooser,
}

/// Request sent to [`Long::ask`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// Starts a search; replaces any search currently in progress.
    Find { id: u64, from: KeyPath, query: Query },
    /// Exports one or more branches to `file` via a sibling `.part` file, running concurrently with any search.
    Export { id: u64, from: Vec<KeyPath>, format: ExportFormat, file: PathBuf },
    /// Prints one or more branches after choosing a printer on a background thread.
    Print { id: u64, from: Vec<KeyPath>, owner: Option<isize> },
    /// Cancels the active find, export, or print with this `id`.
    Stop(u64),
}

/// Messages emitted by [`Long`] to the caller's callback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LongAnswer {
    /// `regedit` is forbidden by an administrator.
    Forbidden,
    /// Grouped search matches and progress, sent at most once per [`PROGRESS_INTERVAL`].
    Found { id: u64, found: Vec<Found>, keys_read: usize },
    /// Search finished, reached its limit, or was stopped.
    FindDone {
        id: u64,
        keys_read: usize,
        closed: usize,
        not_searched: usize,
        reached_limit: bool,
        stopped: bool,
    },
    /// Export progress tick.
    Exporting { id: u64, keys: usize },
    /// Export completed, was stopped, or failed.
    ExportDone { id: u64, result: Result<Exported, String> },
    /// A printer was chosen and the document was started. Not sent if the dialog is cancelled.
    PrintStarted { id: u64 },
    /// Print progress tick.
    Printing { id: u64, keys: usize, pages: usize },
    /// Print completed (`Ok(Some(_))`), cancelled in the printer dialog (`Ok(None)`), stopped, or failed.
    PrintDone { id: u64, result: Result<Option<Printed>, String> },
}

type ChoiceResult = Result<Option<Box<dyn PrintTarget>>, SourceError>;

enum Msg {
    Job(Job),
    PrinterChosen { id: u64, result: ChoiceResult },
    Shutdown,
}

struct WorkerSlot {
    tx: Option<Sender<Msg>>,
    dropped: bool,
}

struct Shared {
    source: LongSource,
    interval: Duration,
    answer: Mutex<AnswerCallback>,
    worker: Mutex<WorkerSlot>,
}

impl Shared {
    fn emit(&self, answer: LongAnswer) {
        if let Ok(mut callback) = self.answer.lock() {
            callback(answer);
        }
    }
}

/// Lazy worker handle for registry search and export.
pub struct Long {
    shared: Arc<Shared>,
}

impl Long {
    /// Prepares a worker without spawning a thread until the first non-`Stop` job arrives.
    ///
    /// `answer` is called from the worker thread and must not block.
    pub fn start(source: LongSource, answer: impl FnMut(LongAnswer) + Send + 'static) -> Self {
        Self::start_with_interval(source, PROGRESS_INTERVAL, answer)
    }

    fn start_with_interval(
        source: LongSource,
        interval: Duration,
        answer: impl FnMut(LongAnswer) + Send + 'static,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                source,
                interval,
                answer: Mutex::new(Box::new(answer)),
                worker: Mutex::new(WorkerSlot { tx: None, dropped: false }),
            }),
        }
    }

    /// Sends a job to the worker, spawning it on demand if idle.
    pub fn ask(&self, mut job: Job) {
        let Ok(mut slot) = self.shared.worker.lock() else {
            return;
        };
        if slot.dropped {
            return;
        }
        if let Some(tx) = &slot.tx {
            match tx.send(Msg::Job(job)) {
                Ok(()) => return,
                Err(err) => {
                    let Msg::Job(returned) = err.0 else {
                        return;
                    };
                    job = returned;
                    slot.tx = None;
                }
            }
        }
        if matches!(job, Job::Stop(_)) {
            return;
        }
        let (tx, rx) = channel();
        let _ = tx.send(Msg::Job(job));
        let worker_tx = tx.clone();
        slot.tx = Some(tx);
        let shared = Arc::clone(&self.shared);
        crate::spawn("registry-long", move || run(shared, worker_tx, rx));
    }
}

impl Drop for Long {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.shared.worker.lock() {
            slot.dropped = true;
            if let Some(tx) = slot.tx.take() {
                // Wake the worker immediately even if a printer-dialog thread still holds a sender clone.
                let _ = tx.send(Msg::Shutdown);
            }
        }
    }
}

struct ActiveFind {
    id: u64,
    search: Search,
    pending: Vec<Found>,
    last_sent: Instant,
}

impl ActiveFind {
    fn new(id: u64, from: &KeyPath, query: Query) -> Self {
        Self { id, search: Search::new(from, query), pending: Vec::new(), last_sent: Instant::now() }
    }

    fn finish(mut self, shared: &Shared, stopped: bool) {
        if !self.pending.is_empty() {
            shared.emit(LongAnswer::Found {
                id: self.id,
                found: std::mem::take(&mut self.pending),
                keys_read: self.search.keys_read(),
            });
        }
        shared.emit(LongAnswer::FindDone {
            id: self.id,
            keys_read: self.search.keys_read(),
            closed: self.search.closed(),
            not_searched: self.search.not_searched(),
            reached_limit: self.search.reached_limit(),
            stopped,
        });
    }
}

/// Temporary sibling `.part` file that deletes itself on drop unless committed via rename.
struct PartFile {
    writer: Option<BufWriter<File>>,
    path: PathBuf,
    committed: bool,
}

impl PartFile {
    fn create(target: &Path) -> io::Result<Self> {
        for attempt in 0..MAX_PART_ATTEMPTS {
            let candidate = part_path(target, attempt);
            match OpenOptions::new().write(true).create_new(true).open(&candidate) {
                Ok(file) => {
                    return Ok(Self {
                        writer: Some(BufWriter::new(file)),
                        path: candidate,
                        committed: false,
                    });
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "Could not create a temporary .part file."))
    }

    fn writer_mut(&mut self) -> io::Result<&mut BufWriter<File>> {
        self.writer.as_mut().ok_or_else(|| io::Error::other("Export file already closed."))
    }

    fn finish(mut self, target: &Path) -> io::Result<()> {
        let writer = self.writer.take().ok_or_else(|| io::Error::other("Export file already closed."))?;
        let file = writer.into_inner().map_err(|err| err.into_error())?;
        file.sync_all()?;
        // Windows refuses to rename a file while a handle to it is still open.
        drop(file);
        fs::rename(&self.path, target)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        // Close the handle before removing the file on Windows.
        self.writer.take();
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn part_path(target: &Path, attempt: u32) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    if attempt == 0 {
        name.push(".part");
    } else {
        name.push(format!(".part.{attempt}"));
    }
    PathBuf::from(name)
}

struct ActiveExport<'a> {
    id: u64,
    target: PathBuf,
    exporter: Exporter<'a>,
    part: PartFile,
    last_sent: Instant,
}

struct ChoosingPrinter {
    id: u64,
    from: Vec<KeyPath>,
}

struct ActivePrint<'a> {
    id: u64,
    exporter: Exporter<'a>,
    pages: Pages,
    printer: Box<dyn PrintTarget>,
    buf: Vec<u8>,
    last_sent: Instant,
}

struct WorkerState<'a> {
    shared: &'a Shared,
    tx: Sender<Msg>,
    encode: &'a dyn Fn(&[u16]) -> Vec<u8>,
    format_time: &'a dyn Fn(u64) -> String,
    source: Box<dyn RegistrySource>,
    forbidden: Option<bool>,
    find: Option<ActiveFind>,
    exports: Vec<ActiveExport<'a>>,
    choosing_printer: Option<ChoosingPrinter>,
    print: Option<ActivePrint<'a>>,
    next_export: usize,
}

impl<'a> WorkerState<'a> {
    fn is_idle(&self) -> bool {
        self.find.is_none()
            && self.exports.is_empty()
            && self.choosing_printer.is_none()
            && self.print.is_none()
    }

    fn has_active_output(&self) -> bool {
        !self.exports.is_empty() || self.choosing_printer.is_some() || self.print.is_some()
    }

    fn is_forbidden(&mut self) -> bool {
        let source = &mut *self.source;
        *self.forbidden.get_or_insert_with(|| source.is_forbidden())
    }

    fn handle(&mut self, job: Job) {
        match job {
            Job::Stop(id) => {
                if self.find.as_ref().is_some_and(|find| find.id == id)
                    && let Some(find) = self.find.take()
                {
                    find.finish(self.shared, true);
                }
                if let Some(ix) = self.exports.iter().position(|exp| exp.id == id) {
                    let removed = self.exports.remove(ix);
                    // Dropping `removed` closes and deletes only its own `.part` file.
                    drop(removed);
                    self.shared.emit(LongAnswer::ExportDone { id, result: Err("Export stopped.".into()) });
                }
                if self.choosing_printer.as_ref().is_some_and(|choose| choose.id == id) {
                    self.choosing_printer = None;
                    self.shared.emit(LongAnswer::PrintDone { id, result: Err("Print stopped.".into()) });
                }
                if self.print.as_ref().is_some_and(|print| print.id == id)
                    && let Some(mut print) = self.print.take()
                {
                    print.printer.abort();
                    self.shared.emit(LongAnswer::PrintDone { id, result: Err("Print stopped.".into()) });
                }
            }
            Job::Find { id, from, query } => {
                if self.is_forbidden() {
                    self.shared.emit(LongAnswer::Forbidden);
                    return;
                }
                // A new Find replaces the previous one.
                if let Some(previous) = self.find.take() {
                    previous.finish(self.shared, true);
                }
                self.find = Some(ActiveFind::new(id, &from, query));
            }
            Job::Export { id, from, format, file } => {
                if self.is_forbidden() {
                    self.shared.emit(LongAnswer::Forbidden);
                    return;
                }
                if self.has_active_output() {
                    self.shared.emit(LongAnswer::ExportDone {
                        id,
                        result: Err("Another export or print is already running.".into()),
                    });
                    return;
                }
                let part = match PartFile::create(&file) {
                    Ok(part) => part,
                    Err(err) => {
                        self.shared.emit(LongAnswer::ExportDone { id, result: Err(err.to_string()) });
                        return;
                    }
                };
                let export_format = match format {
                    ExportFormat::Reg5 => Format::Reg5,
                    ExportFormat::Reg4 => Format::Reg4 { encode: self.encode },
                    ExportFormat::Text => Format::Text { format_time: self.format_time },
                };
                self.exports.push(ActiveExport {
                    id,
                    target: file,
                    exporter: Exporter::new(&from, export_format),
                    part,
                    last_sent: Instant::now(),
                });
            }
            Job::Print { id, from, owner } => {
                if self.is_forbidden() {
                    self.shared.emit(LongAnswer::Forbidden);
                    return;
                }
                if self.has_active_output() {
                    self.shared.emit(LongAnswer::PrintDone {
                        id,
                        result: Err("Another export or print is already running.".into()),
                    });
                    return;
                }
                let chooser = Arc::clone(&self.shared.source.choose_printer);
                let reply_tx = self.tx.clone();
                // Show the Windows printer dialog on its own thread and wake our inbox when it finishes.
                crate::spawn("registry-print-dialog", move || {
                    let _ = reply_tx.send(Msg::PrinterChosen { id, result: chooser(owner) });
                });
                self.choosing_printer = Some(ChoosingPrinter { id, from });
            }
        }
    }

    fn handle_msg(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Job(job) => {
                self.handle(job);
                true
            }
            Msg::PrinterChosen { id, result } => {
                self.on_printer_chosen(id, result);
                true
            }
            Msg::Shutdown => {
                self.shutdown();
                false
            }
        }
    }

    fn shutdown(&mut self) {
        // Drop active exports and abort any print cleanly.
        self.find = None;
        self.exports.clear();
        self.choosing_printer = None;
        if let Some(mut print) = self.print.take() {
            print.printer.abort();
        }
    }

    fn drain(&mut self, inbox: &Receiver<Msg>) -> bool {
        loop {
            match inbox.try_recv() {
                Ok(msg) => {
                    if !self.handle_msg(msg) {
                        return false;
                    }
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    self.shutdown();
                    return false;
                }
            }
        }
    }

    fn step_find(&mut self) {
        let Some(mut find) = self.find.take() else {
            return;
        };
        let step = find.search.step(&mut *self.source);
        find.pending.extend(step.found);
        if step.done {
            find.finish(self.shared, false);
            return;
        }
        if find.last_sent.elapsed() >= self.shared.interval {
            self.shared.emit(LongAnswer::Found {
                id: find.id,
                found: std::mem::take(&mut find.pending),
                keys_read: find.search.keys_read(),
            });
            find.last_sent = Instant::now();
        }
        self.find = Some(find);
    }

    fn step_export(&mut self) {
        if self.exports.is_empty() {
            return;
        }
        let ix = self.next_export % self.exports.len();
        self.next_export = ix + 1;

        let step_result = {
            let active = &mut self.exports[ix];
            match active.part.writer_mut() {
                Ok(writer) => active.exporter.step(&mut *self.source, writer),
                Err(err) => Err(err),
            }
        };

        match step_result {
            Ok(true) => {
                let active = &mut self.exports[ix];
                if active.last_sent.elapsed() >= self.shared.interval {
                    self.shared
                        .emit(LongAnswer::Exporting { id: active.id, keys: active.exporter.report().keys });
                    active.last_sent = Instant::now();
                }
            }
            Ok(false) => {
                let active = self.exports.remove(ix);
                let id = active.id;
                let report = active.exporter.into_report();
                let result = active.part.finish(&active.target).map(|()| report).map_err(|e| e.to_string());
                self.shared.emit(LongAnswer::ExportDone { id, result });
            }
            Err(err) => {
                let active = self.exports.remove(ix);
                let id = active.id;
                drop(active);
                self.shared.emit(LongAnswer::ExportDone { id, result: Err(err.to_string()) });
            }
        }
    }

    fn on_printer_chosen(&mut self, id: u64, result: ChoiceResult) {
        if self.choosing_printer.as_ref().is_none_or(|choosing| choosing.id != id) {
            // Stopped or superseded while the dialog was open: drop any returned printer without printing.
            drop(result);
            return;
        }
        let Some(choosing) = self.choosing_printer.take() else {
            return;
        };
        match result {
            Ok(None) => {
                self.shared.emit(LongAnswer::PrintDone { id: choosing.id, result: Ok(None) });
            }
            Err(err) => {
                self.shared
                    .emit(LongAnswer::PrintDone { id: choosing.id, result: Err(source_error_text(&err)) });
            }
            Ok(Some(mut printer)) => {
                let title = match choosing.from.as_slice() {
                    [single] => single.text(),
                    _ => "Registry".to_owned(),
                };
                let footer = match choosing.from.as_slice() {
                    [single] => single.text(),
                    many => many.iter().map(KeyPath::text).collect::<Vec<_>>().join(", "),
                };
                if let Err(err) = printer.start(&title) {
                    self.shared.emit(LongAnswer::PrintDone {
                        id: choosing.id,
                        result: Err(source_error_text(&err)),
                    });
                    return;
                }
                self.shared.emit(LongAnswer::PrintStarted { id: choosing.id });
                let (columns, lines) = printer.size();
                self.print = Some(ActivePrint {
                    id: choosing.id,
                    exporter: Exporter::new(&choosing.from, Format::Text { format_time: self.format_time }),
                    pages: Pages::new(footer, columns, lines),
                    printer,
                    buf: Vec::new(),
                    last_sent: Instant::now(),
                });
            }
        }
    }

    fn step_print(&mut self) {
        let Some(mut active) = self.print.take() else {
            return;
        };
        active.buf.clear();
        let step_result = active.exporter.step(&mut *self.source, &mut active.buf);
        match step_result {
            Ok(more) => {
                let page_res = active.pages.push_bytes(&active.buf, |lines| active.printer.page(lines));
                if let Err(err) = page_res {
                    active.printer.abort();
                    self.shared
                        .emit(LongAnswer::PrintDone { id: active.id, result: Err(source_error_text(&err)) });
                    return;
                }
                if more {
                    if active.last_sent.elapsed() >= self.shared.interval {
                        self.shared.emit(LongAnswer::Printing {
                            id: active.id,
                            keys: active.exporter.report().keys,
                            pages: active.pages.pages_emitted(),
                        });
                        active.last_sent = Instant::now();
                    }
                    self.print = Some(active);
                } else {
                    if let Err(err) = active.pages.finish(|lines| active.printer.page(lines)) {
                        active.printer.abort();
                        self.shared.emit(LongAnswer::PrintDone {
                            id: active.id,
                            result: Err(source_error_text(&err)),
                        });
                        return;
                    }
                    if let Err(err) = active.printer.end() {
                        active.printer.abort();
                        self.shared.emit(LongAnswer::PrintDone {
                            id: active.id,
                            result: Err(source_error_text(&err)),
                        });
                        return;
                    }
                    let pages = active.pages.pages_emitted();
                    let report = Printed::from_exported(active.exporter.into_report(), pages);
                    self.shared.emit(LongAnswer::PrintDone { id: active.id, result: Ok(Some(report)) });
                }
            }
            Err(err) => {
                active.printer.abort();
                self.shared.emit(LongAnswer::PrintDone { id: active.id, result: Err(err.to_string()) });
            }
        }
    }
}

fn source_error_text(error: &SourceError) -> String {
    match error {
        SourceError::Denied => "Access denied".to_owned(),
        SourceError::NotFound => "Not found".to_owned(),
        SourceError::Failed(problem) => problem.to_string(),
        SourceError::InvalidQuery(reason) => reason.to_string(),
    }
}

fn run(shared: Arc<Shared>, tx: Sender<Msg>, inbox: Receiver<Msg>) {
    let encode: &dyn Fn(&[u16]) -> Vec<u8> = &*shared.source.to_code_page;
    let format_time: &dyn Fn(u64) -> String = &*shared.source.format_time;
    let source = (shared.source.source)();

    let mut state = WorkerState {
        shared: &shared,
        tx,
        encode,
        format_time,
        source,
        forbidden: None,
        find: None,
        exports: Vec::new(),
        choosing_printer: None,
        print: None,
        next_export: 0,
    };

    loop {
        if !state.drain(&inbox) {
            return;
        }

        if state.is_idle() {
            // Check once more under the slot lock so a concurrent `ask` can never be lost as we exit.
            let Ok(mut slot) = shared.worker.lock() else {
                return;
            };
            match inbox.try_recv() {
                Ok(msg) => {
                    drop(slot);
                    if !state.handle_msg(msg) {
                        return;
                    }
                    continue;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => {
                    slot.tx = None;
                    return;
                }
            }
        }

        // If only waiting on the printer dialog thread, block with `recv()` until it or a job wakes us.
        if state.find.is_none()
            && state.exports.is_empty()
            && state.print.is_none()
            && state.choosing_printer.is_some()
        {
            match inbox.recv() {
                Ok(msg) => {
                    if !state.handle_msg(msg) {
                        return;
                    }
                }
                Err(_) => {
                    state.shutdown();
                    return;
                }
            }
            continue;
        }

        // Check for Stop/new jobs between every two keys of Find, Export, and Print.
        state.step_find();
        if !state.drain(&inbox) {
            return;
        }
        state.step_export();
        if !state.drain(&inbox) {
            return;
        }
        state.step_print();
    }
}

/// Exports `from` synchronously to `file` via a sibling `.part` file and rename (replacing `file` if it
/// already exists). Reuses the same `PartFile` and `Exporter` logic as [`Job::Export`] without spawning
/// a background thread.
///
/// Fails without touching `file` if `regedit` is forbidden or if none of the starting keys in `from`
/// could be read at all.
pub fn export_sync(
    source: &mut dyn RegistrySource,
    from: &[KeyPath],
    format: ExportFormat,
    file: &Path,
    encode: &dyn Fn(&[u16]) -> Vec<u8>,
    format_time: &dyn Fn(u64) -> String,
) -> Result<Exported, String> {
    if source.is_forbidden() {
        return Err("Registry editing has been disabled by your administrator.".into());
    }
    if from.is_empty() {
        return Err("There is no such key.".into());
    }
    let mut part = PartFile::create(file).map_err(|err| err.to_string())?;
    let export_format = match format {
        ExportFormat::Reg5 => Format::Reg5,
        ExportFormat::Reg4 => Format::Reg4 { encode },
        ExportFormat::Text => Format::Text { format_time },
    };
    let mut exporter = Exporter::new(from, export_format);
    loop {
        let writer = part.writer_mut().map_err(|err| err.to_string())?;
        if !exporter.step(source, writer).map_err(|err| err.to_string())? {
            break;
        }
    }
    let report = exporter.into_report();
    if report.keys == 0 {
        // Drop `part` without renaming so any existing destination file stays untouched.
        drop(part);
        return Err(starting_keys_error(source, from));
    }
    part.finish(file).map_err(|err| err.to_string())?;
    Ok(report)
}

fn starting_keys_error(source: &mut dyn RegistrySource, from: &[KeyPath]) -> String {
    for root in from {
        let err = source
            .key_quick(root)
            .err()
            .or_else(|| source.values(root, 0).err())
            .or_else(|| source.keys(root).err());
        if let Some(err) = err {
            return match err {
                SourceError::NotFound => "There is no such key.".to_owned(),
                SourceError::Denied => "Access denied.".to_owned(),
                SourceError::Failed(problem) => problem.to_string(),
                SourceError::InvalidQuery(reason) => reason.to_string(),
            };
        }
    }
    "Could not read the starting key.".to_owned()
}

#[cfg(test)]
#[path = "registry_long_tests.rs"]
mod tests;
