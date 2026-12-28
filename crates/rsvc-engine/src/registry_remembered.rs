//! Background persistence for the Registry tab's remembered state (`registry.json`).
//!
//! Reads lazily on first tab open, coalesces rapid changes with a 1-second debounce, flushes immediately
//! when leaving the tab or closing, writes via a sibling `.part` file + rename, and skips writing when
//! nothing changed.

use rsvc_core::registry::remembered::Remembered;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

/// Debounce delay before persisting UI changes (column widths, tree width, selected key, font).
pub const SAVE_DELAY: Duration = Duration::from_secs(1);
const MAX_PART_ATTEMPTS: u32 = 1_000;

/// Storage backend for `registry.json`; tests implement this in memory without touching disk.
pub trait RememberedStorage: Send + 'static {
    /// Reads the saved JSON text, or `Ok(None)` if no file exists yet.
    fn read(&mut self) -> io::Result<Option<String>>;
    /// Writes the JSON text atomically.
    fn write(&mut self, json: &str) -> io::Result<()>;
}

/// Real on-disk storage at `<folder>/registry.json`, writing via `.part` and rename.
pub struct RememberedFile {
    path: PathBuf,
}

impl RememberedFile {
    pub fn new(folder: &Path) -> Self {
        Self { path: folder.join("registry.json") }
    }
}

impl RememberedStorage for RememberedFile {
    fn read(&mut self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(Some(text)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn write(&mut self, json: &str) -> io::Result<()> {
        if let Some(folder) = self.path.parent()
            && !folder.as_os_str().is_empty()
        {
            fs::create_dir_all(folder)?;
        }
        let mut part = TempPart::create(&self.path)?;
        part.write_all(json.as_bytes())?;
        part.commit(&self.path)
    }
}

struct TempPart {
    file: Option<File>,
    path: PathBuf,
    committed: bool,
}

impl TempPart {
    fn create(target: &Path) -> io::Result<Self> {
        for attempt in 0..MAX_PART_ATTEMPTS {
            let mut name = target.as_os_str().to_os_string();
            if attempt == 0 {
                name.push(".part");
            } else {
                name.push(format!(".part.{attempt}"));
            }
            let candidate = PathBuf::from(name);
            match OpenOptions::new().write(true).create_new(true).open(&candidate) {
                Ok(file) => return Ok(Self { file: Some(file), path: candidate, committed: false }),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "Could not create a temporary .part file."))
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let file = self.file.as_mut().ok_or_else(|| io::Error::other("Temporary file closed."))?;
        file.write_all(bytes)
    }

    fn commit(mut self, target: &Path) -> io::Result<()> {
        let file = self.file.take().ok_or_else(|| io::Error::other("Temporary file closed."))?;
        file.sync_all()?;
        // Windows refuses to rename while a handle to the source file is still open.
        drop(file);
        fs::rename(&self.path, target)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for TempPart {
    fn drop(&mut self) {
        self.file.take();
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Commands sent from the UI to the background persistence worker.
#[derive(Clone, Debug, PartialEq)]
pub enum RememberedCommand {
    /// Reads `registry.json` once when the tab is opened for the first time.
    Load,
    /// Schedules a debounced save ~1 second after the last change, only if different from disk.
    Save(Remembered),
    /// Writes any pending change immediately (e.g. when leaving the tab).
    Flush(Option<Remembered>),
}

/// Events emitted back to the UI from the background persistence worker.
#[derive(Clone, Debug, PartialEq)]
pub enum RememberedEvent {
    Loaded(Remembered),
    WriteFailed(String),
}

enum Msg {
    Command(RememberedCommand),
    FlushAck(Option<Remembered>, Sender<()>),
    Stop,
}

type StorageFactory = Box<dyn FnOnce() -> Box<dyn RememberedStorage> + Send>;
type EventCallback = Box<dyn FnMut(RememberedEvent) + Send>;

struct LazySlot {
    tx: Option<Sender<Msg>>,
    setup: Option<(StorageFactory, EventCallback)>,
    dropped: bool,
}

/// Lazy background handle for reading and writing `registry.json`.
///
/// Spawns no thread and performs no I/O until the first command arrives.
pub struct RememberedStore {
    delay: Duration,
    slot: Mutex<LazySlot>,
}

impl RememberedStore {
    /// Creates a lazy handle backed by `storage`; `on_event` runs on the worker thread and must not block.
    pub fn new(
        storage: impl FnOnce() -> Box<dyn RememberedStorage> + Send + 'static,
        on_event: impl FnMut(RememberedEvent) + Send + 'static,
    ) -> Self {
        Self::with_delay(SAVE_DELAY, storage, on_event)
    }

    fn with_delay(
        delay: Duration,
        storage: impl FnOnce() -> Box<dyn RememberedStorage> + Send + 'static,
        on_event: impl FnMut(RememberedEvent) + Send + 'static,
    ) -> Self {
        Self {
            delay,
            slot: Mutex::new(LazySlot {
                tx: None,
                setup: Some((Box::new(storage), Box::new(on_event))),
                dropped: false,
            }),
        }
    }

    /// Sends a command to the persistence worker, starting its thread on demand.
    pub fn send(&self, command: RememberedCommand) {
        let Ok(mut slot) = self.slot.lock() else {
            return;
        };
        if slot.dropped {
            return;
        }
        if slot.tx.is_none()
            && let Some((storage, on_event)) = slot.setup.take()
        {
            let (tx, rx) = channel();
            let delay = self.delay;
            crate::spawn("registry-remembered", move || run(storage(), delay, on_event, rx));
            slot.tx = Some(tx);
        }
        if let Some(tx) = &slot.tx {
            let _ = tx.send(Msg::Command(command));
        }
    }

    /// Flushes any pending change immediately (optionally replacing it with `state`) and returns a
    /// receiver that signals once the background thread has finished writing (or confirmed nothing changed).
    ///
    /// If the worker was never started, returns an already-ready receiver without spawning a thread.
    pub fn flush_ack(&self, state: Option<Remembered>) -> Receiver<()> {
        let (done_tx, done_rx) = channel();
        let Ok(slot) = self.slot.lock() else {
            let _ = done_tx.send(());
            return done_rx;
        };
        if slot.dropped {
            let _ = done_tx.send(());
            return done_rx;
        }
        match &slot.tx {
            Some(tx) => {
                if tx.send(Msg::FlushAck(state, done_tx)).is_err() {
                    // Worker already exited; receiver sees Disconnected immediately.
                }
            }
            None => {
                let _ = done_tx.send(());
            }
        }
        done_rx
    }
}

impl Drop for RememberedStore {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.slot.lock() {
            slot.dropped = true;
            if let Some(tx) = slot.tx.take() {
                let _ = tx.send(Msg::Stop);
            }
        }
    }
}

fn run(
    mut storage: Box<dyn RememberedStorage>,
    delay: Duration,
    mut on_event: EventCallback,
    inbox: Receiver<Msg>,
) {
    let mut last_saved: Option<Remembered> = None;
    let mut pending: Option<Remembered> = None;
    let mut deadline: Option<Instant> = None;

    let flush = |storage: &mut dyn RememberedStorage,
                 last_saved: &mut Option<Remembered>,
                 pending: &mut Option<Remembered>,
                 deadline: &mut Option<Instant>,
                 on_event: &mut EventCallback| {
        *deadline = None;
        let Some(candidate) = pending.take() else {
            return;
        };
        if last_saved.as_ref() == Some(&candidate) {
            return;
        }
        let json = candidate.to_json();
        match storage.write(&json) {
            Ok(()) => *last_saved = Some(candidate),
            Err(err) => on_event(RememberedEvent::WriteFailed(err.to_string())),
        }
    };

    loop {
        let msg = match deadline {
            None => match inbox.recv() {
                Ok(msg) => Some(msg),
                Err(_) => break,
            },
            Some(at) => match inbox.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Timeout) => {
                    flush(&mut *storage, &mut last_saved, &mut pending, &mut deadline, &mut on_event);
                    None
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };

        let Some(msg) = msg else {
            continue;
        };
        match msg {
            Msg::Stop => {
                flush(&mut *storage, &mut last_saved, &mut pending, &mut deadline, &mut on_event);
                return;
            }
            Msg::Command(RememberedCommand::Load) => {
                let loaded = match storage.read() {
                    Ok(Some(text)) => Remembered::from_json(&text),
                    Ok(None) | Err(_) => Remembered::default(),
                };
                // Record what is currently on disk so opening without changes writes nothing.
                last_saved = Some(loaded.sanitized());
                on_event(RememberedEvent::Loaded(loaded));
            }
            Msg::Command(RememberedCommand::Save(state)) => {
                let clean = state.sanitized();
                if last_saved.as_ref() == Some(&clean) {
                    pending = None;
                    deadline = None;
                } else {
                    pending = Some(clean);
                    deadline = Some(Instant::now() + delay);
                }
            }
            Msg::Command(RememberedCommand::Flush(state)) => {
                if let Some(state) = state {
                    pending = Some(state.sanitized());
                }
                flush(&mut *storage, &mut last_saved, &mut pending, &mut deadline, &mut on_event);
            }
            Msg::FlushAck(state, done) => {
                if let Some(state) = state {
                    pending = Some(state.sanitized());
                }
                flush(&mut *storage, &mut last_saved, &mut pending, &mut deadline, &mut on_event);
                let _ = done.send(());
            }
        }
    }
    flush(&mut *storage, &mut last_saved, &mut pending, &mut deadline, &mut on_event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    };

    const PATIENCE: Duration = Duration::from_secs(5);

    struct MemoryStorage {
        text: Arc<Mutex<Option<String>>>,
        reads: Arc<AtomicUsize>,
        writes: Arc<AtomicUsize>,
        fail_write: Arc<Mutex<Option<String>>>,
        written_tx: Option<Sender<String>>,
    }

    impl RememberedStorage for MemoryStorage {
        fn read(&mut self) -> io::Result<Option<String>> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            Ok(self.text.lock().unwrap().clone())
        }

        fn write(&mut self, json: &str) -> io::Result<()> {
            if let Some(msg) = self.fail_write.lock().unwrap().clone() {
                return Err(io::Error::other(msg));
            }
            self.writes.fetch_add(1, Ordering::SeqCst);
            *self.text.lock().unwrap() = Some(json.to_owned());
            if let Some(tx) = &self.written_tx {
                let _ = tx.send(json.to_owned());
            }
            Ok(())
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("rsvc-reg-rem-{tag}-{}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nothing_read_before_load_debounces_writes_flushes_and_skips_unchanged() {
        let reads = Arc::new(AtomicUsize::new(0));
        let writes = Arc::new(AtomicUsize::new(0));
        let text = Arc::new(Mutex::new(None));
        let fail_write = Arc::new(Mutex::new(None));
        let (written_tx, written_rx) = channel();
        let (events_tx, events_rx) = channel();

        let store = RememberedStore::with_delay(
            Duration::from_millis(40),
            {
                let text = Arc::clone(&text);
                let reads = Arc::clone(&reads);
                let writes = Arc::clone(&writes);
                let fail_write = Arc::clone(&fail_write);
                move || {
                    Box::new(MemoryStorage { text, reads, writes, fail_write, written_tx: Some(written_tx) })
                }
            },
            move |ev| {
                let _ = events_tx.send(ev);
            },
        );

        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert_eq!(writes.load(Ordering::SeqCst), 0);

        store.send(RememberedCommand::Load);
        assert_eq!(events_rx.recv_timeout(PATIENCE).unwrap(), RememberedEvent::Loaded(Remembered::default()));
        assert_eq!(reads.load(Ordering::SeqCst), 1);

        // Saving the unchanged default state writes nothing.
        store.send(RememberedCommand::Save(Remembered::default()));
        store.send(RememberedCommand::Flush(None));
        assert_eq!(writes.load(Ordering::SeqCst), 0);

        // Rapid edits coalesce into a single debounced write.
        let s1 = Remembered { tree_width: 300.0, ..Remembered::default() };
        let s2 = Remembered { key: Some(r"HKEY_LOCAL_MACHINE\SOFTWARE".into()), ..s1.clone() };
        store.send(RememberedCommand::Save(s1));
        store.send(RememberedCommand::Save(s2.clone()));
        let saved = written_rx.recv_timeout(PATIENCE).unwrap();
        assert_eq!(Remembered::from_json(&saved), s2);
        assert_eq!(writes.load(Ordering::SeqCst), 1);

        // Flush writes immediately without waiting for the debounce delay.
        let s3 = Remembered { font_size: Some(16), ..s2 };
        store.send(RememberedCommand::Flush(Some(s3.clone())));
        let flushed = written_rx.recv_timeout(PATIENCE).unwrap();
        assert_eq!(Remembered::from_json(&flushed), s3);
        assert_eq!(writes.load(Ordering::SeqCst), 2);

        // Write error reports WriteFailed.
        *fail_write.lock().unwrap() = Some("disk full".into());
        let s4 = Remembered { tree_width: 400.0, ..s3 };
        store.send(RememberedCommand::Flush(Some(s4)));
        assert_eq!(
            events_rx.recv_timeout(PATIENCE).unwrap(),
            RememberedEvent::WriteFailed("disk full".into())
        );
    }

    #[test]
    fn file_storage_writes_via_part_and_replaces_existing() {
        let dir = TempDir::new("file");
        let mut file = RememberedFile::new(&dir.0);
        assert_eq!(file.read().unwrap(), None);

        let first = Remembered { key: Some(r"HKEY_CURRENT_USER\Software".into()), ..Remembered::default() };
        file.write(&first.to_json()).unwrap();
        assert!(!dir.0.join("registry.json.part").exists());
        assert_eq!(Remembered::from_json(&file.read().unwrap().unwrap()), first);

        let second = Remembered { tree_width: 350.0, ..first };
        file.write(&second.to_json()).unwrap();
        assert!(!dir.0.join("registry.json.part").exists());
        assert_eq!(Remembered::from_json(&file.read().unwrap().unwrap()), second);
    }

    #[test]
    fn save_followed_at_once_by_flush_ack_is_in_storage_when_answer_arrives() {
        let reads = Arc::new(AtomicUsize::new(0));
        let writes = Arc::new(AtomicUsize::new(0));
        let text = Arc::new(Mutex::new(None));
        let fail_write = Arc::new(Mutex::new(None));
        let (events_tx, events_rx) = channel();

        // Long debounce delay so only `flush_ack` can trigger the write promptly.
        let store = RememberedStore::with_delay(
            Duration::from_secs(60),
            {
                let text = Arc::clone(&text);
                let reads = Arc::clone(&reads);
                let writes = Arc::clone(&writes);
                let fail_write = Arc::clone(&fail_write);
                move || Box::new(MemoryStorage { text, reads, writes, fail_write, written_tx: None })
            },
            move |ev| {
                let _ = events_tx.send(ev);
            },
        );

        // Before the worker is ever started, `flush_ack` returns ready without spawning or reading.
        store.flush_ack(None).recv_timeout(PATIENCE).unwrap();
        assert_eq!(reads.load(Ordering::SeqCst), 0);

        store.send(RememberedCommand::Load);
        assert_eq!(events_rx.recv_timeout(PATIENCE).unwrap(), RememberedEvent::Loaded(Remembered::default()));

        let updated = Remembered {
            key: Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\InstantFlush".into()),
            font_size: Some(17),
            ..Remembered::default()
        };
        store.send(RememberedCommand::Save(updated.clone()));
        store.flush_ack(None).recv_timeout(PATIENCE).unwrap();

        let stored = text.lock().unwrap().clone().expect("must be written before flush_ack returns");
        assert_eq!(Remembered::from_json(&stored), updated);
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }
}
