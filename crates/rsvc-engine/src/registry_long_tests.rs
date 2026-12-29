use super::*;
use rsvc_core::{
    registry::{
        KeyInfo,
        demo::Invented,
        find::{Found, Query, What},
        path::{KeyPath, Name},
        value::{Kind, ValueSeen},
    },
    source::SourceError,
};
use std::{
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    sync::mpsc::RecvTimeoutError,
    thread,
};

const PATIENCE: Duration = Duration::from_secs(10);

fn path(text: &str) -> KeyPath {
    KeyPath::parse(text).unwrap()
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Unique temporary directory under `std::env::temp_dir()`, removed automatically on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rsvc-reg-long-{tag}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Pause hook shared between test thread and worker source.
#[derive(Default)]
struct Gate {
    pause: Mutex<Option<(Sender<KeyPath>, Receiver<()>)>>,
}

impl Gate {
    fn pause_next(&self) -> (Receiver<KeyPath>, Sender<()>) {
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        *self.pause.lock().unwrap() = Some((entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    fn maybe_wait(&self, key: &KeyPath) {
        let hook = self.pause.lock().unwrap().take();
        if let Some((entered, release)) = hook {
            let _ = entered.send(key.clone());
            let _ = release.recv();
        }
    }
}

struct ControlledSource {
    inner: Invented,
    gate: Arc<Gate>,
    /// Dropped when the worker thread drops its source on exit.
    _alive: Option<Sender<()>>,
}

impl RegistrySource for ControlledSource {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        self.gate.maybe_wait(key);
        self.inner.key(key)
    }

    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
        self.inner.keys(key)
    }

    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
        self.inner.values(key, most)
    }

    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.inner.value(key, name)
    }

    fn whole(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.inner.whole(key, name)
    }

    fn is_forbidden(&mut self) -> bool {
        self.inner.is_forbidden()
    }
}

fn latin1(units: &[u16]) -> Vec<u8> {
    units.iter().map(|&u| if u <= 0xFF { u as u8 } else { b'?' }).collect()
}

fn test_time(ft: u64) -> String {
    format!("FT:{ft}")
}

fn make_long_with_printer(
    reg: Invented,
    gate: Arc<Gate>,
    starts: Arc<AtomicUsize>,
    exits_tx: Sender<Receiver<()>>,
    interval: Duration,
    choose_printer: PrinterChooser,
) -> (Long, Receiver<LongAnswer>) {
    let (ans_tx, ans_rx) = channel();
    let source = LongSource {
        source: Arc::new(move || {
            starts.fetch_add(1, Ordering::SeqCst);
            let (alive_tx, alive_rx) = channel();
            let _ = exits_tx.send(alive_rx);
            Box::new(ControlledSource { inner: reg.clone(), gate: Arc::clone(&gate), _alive: Some(alive_tx) })
        }),
        to_code_page: Arc::new(latin1),
        format_time: Arc::new(test_time),
        choose_printer,
    };
    let long = Long::start_with_interval(source, interval, move |ans| {
        let _ = ans_tx.send(ans);
    });
    (long, ans_rx)
}

fn make_long(
    reg: Invented,
    gate: Arc<Gate>,
    starts: Arc<AtomicUsize>,
    exits_tx: Sender<Receiver<()>>,
    interval: Duration,
) -> (Long, Receiver<LongAnswer>) {
    make_long_with_printer(reg, gate, starts, exits_tx, interval, Arc::new(|_| Ok(None)))
}

#[test]
fn thread_starts_lazily_exits_when_idle_and_restarts_on_next_job() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Lazy");
    reg.set_value(&base, "Greeting", Kind::SZ, utf16z("hello"));

    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, exits_rx) = channel();
    let (long, answers) = make_long(reg, gate, Arc::clone(&starts), exits_tx, PROGRESS_INTERVAL);

    // Neither `start` nor `Stop` while idle spawns a worker thread.
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    long.ask(Job::Stop(99));
    assert_eq!(starts.load(Ordering::SeqCst), 0);

    // First Find spawns the worker, returns results, and the thread exits once done.
    let q = Query { text: "hello".into(), keys: true, values: true, data: true, whole: false };
    long.ask(Job::Find { id: 1, from: base.clone(), query: q.clone() });
    let alive1 = exits_rx.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::Found {
            id: 1,
            found: vec![Found { key: base.clone(), what: What::Data(Name::from("Greeting")) }],
            keys_read: 1,
        }
    );
    assert_eq!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::FindDone {
            id: 1,
            keys_read: 1,
            closed: 0,
            not_searched: 0,
            reached_limit: false,
            stopped: false,
        }
    );
    assert_eq!(alive1.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
    assert_eq!(starts.load(Ordering::SeqCst), 1);

    // Second job spawns a new worker cleanly.
    long.ask(Job::Find { id: 2, from: base, query: q });
    let alive2 = exits_rx.recv_timeout(PATIENCE).unwrap();
    assert!(matches!(answers.recv_timeout(PATIENCE).unwrap(), LongAnswer::Found { id: 2, .. }));
    assert!(matches!(answers.recv_timeout(PATIENCE).unwrap(), LongAnswer::FindDone { id: 2, .. }));
    assert_eq!(alive2.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
    assert_eq!(starts.load(Ordering::SeqCst), 2);
}

#[test]
fn find_and_export_run_together_and_new_find_replaces_old() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Both");
    reg.set_value(&base, "Alpha", Kind::SZ, utf16z("one")).set_value(
        &path(r"HKLM\Both\Child"),
        "Beta",
        Kind::SZ,
        utf16z("two"),
    );

    let dir = TempDir::new("together");
    let out_file = dir.path("branch.reg");

    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    let (long, answers) = make_long(reg, Arc::clone(&gate), starts, exits_tx, PROGRESS_INTERVAL);

    // Pause on the first key of Find #1, then queue Export #2 and replacement Find #3.
    let (entered, release) = gate.pause_next();
    long.ask(Job::Find {
        id: 1,
        from: base.clone(),
        query: Query { text: "one".into(), keys: true, values: true, data: true, whole: false },
    });
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), base);

    long.ask(Job::Export {
        id: 2,
        from: vec![base.clone()],
        format: ExportFormat::Reg5,
        file: out_file.clone(),
    });
    long.ask(Job::Find {
        id: 3,
        from: base.clone(),
        query: Query { text: "two".into(), keys: true, values: true, data: true, whole: false },
    });
    release.send(()).unwrap();

    let mut seen = Vec::new();
    let mut done_find1 = false;
    let mut done_exp2 = false;
    let mut done_find3 = false;
    while !(done_find1 && done_exp2 && done_find3) {
        let msg = answers.recv_timeout(PATIENCE).unwrap();
        match &msg {
            LongAnswer::FindDone { id: 1, stopped: true, .. } => done_find1 = true,
            LongAnswer::ExportDone { id: 2, result: Ok(rep) } => {
                assert_eq!(rep.keys, 2);
                assert_eq!(rep.values, 2);
                done_exp2 = true;
            }
            LongAnswer::FindDone { id: 3, stopped: false, keys_read: 2, .. } => done_find3 = true,
            _ => {}
        }
        seen.push(msg);
    }

    assert!(seen.iter().any(|m| matches!(
        m,
        LongAnswer::Found { id: 3, found, .. }
            if found == &[Found { key: path(r"HKLM\Both\Child"), what: What::Data(Name::from("Beta")) }]
    )));
    let written = fs::read(&out_file).unwrap();
    assert!(written.starts_with(&[0xFF, 0xFE]));
}

#[test]
fn stop_cancels_find_and_export_between_keys_preserving_existing_file() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Stop");
    reg.add_key(&path(r"HKLM\Stop\K1")).add_key(&path(r"HKLM\Stop\K2"));

    let dir = TempDir::new("stop");
    let target = dir.path("keep.reg");
    fs::write(&target, b"original content").unwrap();

    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    let (long, answers) = make_long(reg, Arc::clone(&gate), starts, exits_tx, PROGRESS_INTERVAL);

    // 1. Stop Find after the first key.
    let (entered, release) = gate.pause_next();
    long.ask(Job::Find {
        id: 10,
        from: base.clone(),
        query: Query { text: "K2".into(), keys: true, values: false, data: false, whole: false },
    });
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), base);
    long.ask(Job::Stop(10));
    release.send(()).unwrap();

    assert_eq!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::FindDone {
            id: 10,
            keys_read: 1,
            closed: 0,
            not_searched: 0,
            reached_limit: false,
            stopped: true,
        }
    );

    // 2. Stop Export after the first key: `.part` is removed and `target` keeps its original bytes.
    let (entered, release) = gate.pause_next();
    long.ask(Job::Export { id: 11, from: vec![base], format: ExportFormat::Reg5, file: target.clone() });
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), path(r"HKLM\Stop"));
    long.ask(Job::Stop(11));
    release.send(()).unwrap();

    assert!(matches!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::ExportDone { id: 11, result: Err(_) }
    ));
    assert_eq!(fs::read(&target).unwrap(), b"original content");
    assert!(!dir.path("keep.reg.part").exists());
}

#[test]
fn export_avoids_existing_part_file_and_supports_reg4_and_text_formats() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Fmt");
    reg.written(&base, 777).set_value(&base, "Café", Kind::SZ, utf16z("ok"));

    let dir = TempDir::new("part");
    let target = dir.path("out.reg");
    let foreign_part = dir.path("out.reg.part");
    fs::write(&target, b"old").unwrap();
    fs::write(&foreign_part, b"do not touch").unwrap();

    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    let (long, answers) = make_long(reg, gate, starts, exits_tx, PROGRESS_INTERVAL);

    // REGEDIT4 overwrites `out.reg` without touching existing `out.reg.part`.
    long.ask(Job::Export {
        id: 1,
        from: vec![base.clone()],
        format: ExportFormat::Reg4,
        file: target.clone(),
    });
    assert!(matches!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::ExportDone { id: 1, result: Ok(r) } if r.keys == 1 && r.values == 1
    ));
    assert_eq!(fs::read(&foreign_part).unwrap(), b"do not touch");
    assert!(!dir.path("out.reg.part.1").exists());
    let reg4 = fs::read(&target).unwrap();
    assert!(reg4.starts_with(b"REGEDIT4\r\n\r\n"));
    assert!(reg4.windows(4).any(|w| w == b"Caf\xe9"));

    // Text export uses the `format_time` callback passed to `start`.
    let txt_file = dir.path("out.txt");
    long.ask(Job::Export { id: 2, from: vec![base], format: ExportFormat::Text, file: txt_file.clone() });
    assert!(matches!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::ExportDone { id: 2, result: Ok(r) } if r.keys == 1 && r.values == 1
    ));
    let txt_bytes = fs::read(&txt_file).unwrap();
    let units: Vec<u16> = txt_bytes[2..].as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    let text = String::from_utf16(&units).unwrap();
    assert!(text.contains("Last Write Time:   FT:777\r\n"));
}

#[test]
fn find_batches_results_by_progress_interval() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Batch");
    reg.add_key(&path(r"HKLM\Batch\Hit1"))
        .add_key(&path(r"HKLM\Batch\Hit2"))
        .add_key(&path(r"HKLM\Batch\Hit3"));

    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    // Use a 40 ms interval so the test verifies periodic batching without waiting a full 100+ ms.
    let (long, answers) = make_long(reg, Arc::clone(&gate), starts, exits_tx, Duration::from_millis(40));

    let (entered, release) = gate.pause_next();
    long.ask(Job::Find {
        id: 5,
        from: base.clone(),
        query: Query { text: "Hit".into(), keys: true, values: false, data: false, whole: false },
    });
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), base);
    // Hold past one interval so the first key triggers a periodic flush, then let the rest batch together.
    thread::sleep(Duration::from_millis(50));
    release.send(()).unwrap();

    let mut batches = Vec::new();
    loop {
        match answers.recv_timeout(PATIENCE).unwrap() {
            LongAnswer::Found { id: 5, found, keys_read } => batches.push((found, keys_read)),
            LongAnswer::FindDone { id: 5, keys_read: 4, stopped: false, .. } => break,
            other => panic!("unexpected {other:?}"),
        }
    }

    // First tick had 0 matches (root key) with keys_read == 1; all 3 matches arrive afterwards.
    assert!(batches.len() >= 2, "{batches:?}");
    assert_eq!(batches[0], (Vec::new(), 1));
    let total_found: usize = batches[1..].iter().map(|(f, _)| f.len()).sum();
    assert_eq!(total_found, 3);
    assert_eq!(batches.last().unwrap().1, 4);
}

#[test]
fn forbidden_blocks_find_and_export_without_creating_files() {
    let mut reg = Invented::new();
    reg.forbid();

    let dir = TempDir::new("forbid");
    let target = dir.path("never.reg");

    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    let (long, answers) = make_long(reg, gate, starts, exits_tx, PROGRESS_INTERVAL);

    long.ask(Job::Find {
        id: 1,
        from: path(r"HKLM"),
        query: Query { text: "x".into(), keys: true, values: false, data: false, whole: false },
    });
    assert_eq!(answers.recv_timeout(PATIENCE).unwrap(), LongAnswer::Forbidden);

    long.ask(Job::Export {
        id: 2,
        from: vec![path(r"HKLM")],
        format: ExportFormat::Reg5,
        file: target.clone(),
    });
    assert_eq!(answers.recv_timeout(PATIENCE).unwrap(), LongAnswer::Forbidden);
    assert!(!target.exists());
}

#[test]
fn export_multiple_roots_writes_one_file_with_one_header() {
    let mut reg = Invented::new();
    reg.set_value(&path(r"HKLM\One"), "A", Kind::DWORD, 1u32.to_le_bytes()).set_value(
        &path(r"HKU\Two"),
        "B",
        Kind::DWORD,
        2u32.to_le_bytes(),
    );

    let dir = TempDir::new("multi");
    let target = dir.path("all.reg");
    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    let (long, answers) = make_long(reg, gate, starts, exits_tx, PROGRESS_INTERVAL);

    long.ask(Job::Export {
        id: 7,
        from: vec![path("HKLM"), path("HKU")],
        format: ExportFormat::Reg5,
        file: target.clone(),
    });
    assert!(matches!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::ExportDone { id: 7, result: Ok(r) } if r.keys == 4 && r.values == 2
    ));
    let bytes = fs::read(&target).unwrap();
    let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
    let text = String::from_utf16(&units).unwrap();
    assert_eq!(text.matches("Windows Registry Editor Version 5.00").count(), 1);
    assert!(text.contains("[HKEY_LOCAL_MACHINE\\One]"));
    assert!(text.contains("[HKEY_USERS\\Two]"));
}

#[derive(Default)]
struct FakePrinterLog {
    title: Option<String>,
    pages: Vec<Vec<String>>,
    ended: bool,
    aborted: bool,
}

struct FakePrinter {
    log: Arc<Mutex<FakePrinterLog>>,
}

impl PrintTarget for FakePrinter {
    fn size(&self) -> (usize, usize) {
        (60, 12)
    }

    fn start(&mut self, title: &str) -> Result<(), SourceError> {
        self.log.lock().unwrap().title = Some(title.to_owned());
        Ok(())
    }

    fn page(&mut self, lines: &[String]) -> Result<(), SourceError> {
        self.log.lock().unwrap().pages.push(lines.to_vec());
        Ok(())
    }

    fn end(&mut self) -> Result<(), SourceError> {
        self.log.lock().unwrap().ended = true;
        Ok(())
    }

    fn abort(&mut self) {
        self.log.lock().unwrap().aborted = true;
    }
}

#[test]
fn print_streams_pages_aborts_on_stop_blocks_concurrent_export_and_keeps_search_running() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Print");
    reg.set_value(&base, "A", Kind::SZ, utf16z("hello"))
        .set_value(&path(r"HKLM\Print\Sub"), "B", Kind::DWORD, 7u32.to_le_bytes())
        .deny(&path(r"HKLM\Print\Locked"));

    // 1. Complete print with fake printer + verify report.
    let log = Arc::new(Mutex::new(FakePrinterLog::default()));
    let log_for_chooser = Arc::clone(&log);
    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    let (long, answers) = make_long_with_printer(
        reg.clone(),
        Arc::clone(&gate),
        starts,
        exits_tx,
        PROGRESS_INTERVAL,
        Arc::new(move |_| Ok(Some(Box::new(FakePrinter { log: Arc::clone(&log_for_chooser) })))),
    );
    long.ask(Job::Print { id: 1, from: vec![base.clone()], owner: None });
    assert_eq!(answers.recv_timeout(PATIENCE).unwrap(), LongAnswer::PrintStarted { id: 1 });
    let done = answers.recv_timeout(PATIENCE).unwrap();
    match done {
        LongAnswer::PrintDone { id: 1, result: Ok(Some(report)) } => {
            assert_eq!(report.keys, 2);
            assert_eq!(report.closed_count, 1);
            assert!(report.pages >= 1);
        }
        other => panic!("unexpected {other:?}"),
    }
    let guard = log.lock().unwrap();
    assert!(guard.ended && !guard.aborted);
    assert_eq!(guard.title.as_deref(), Some(r"HKEY_LOCAL_MACHINE\Print"));
    assert!(!guard.pages.is_empty());
    drop(guard);

    // 2. While the printer dialog is open, a search still finishes AND an export is rejected.
    let (dialog_entered_tx, dialog_entered_rx) = channel();
    let (dialog_release_tx, dialog_release_rx) = channel();
    let dialog_release = Arc::new(Mutex::new(Some(dialog_release_rx)));
    let dialog_entered = Arc::new(Mutex::new(Some(dialog_entered_tx)));
    let log2 = Arc::new(Mutex::new(FakePrinterLog::default()));
    let log2_clone = Arc::clone(&log2);
    let gate2 = Arc::new(Gate::default());
    let starts2 = Arc::new(AtomicUsize::new(0));
    let (exits_tx2, _exits_rx2) = channel();
    let (long2, answers2) = make_long_with_printer(
        reg,
        Arc::clone(&gate2),
        starts2,
        exits_tx2,
        PROGRESS_INTERVAL,
        Arc::new(move |_| {
            if let Some(tx) = dialog_entered.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = dialog_release.lock().unwrap().take() {
                let _ = rx.recv();
            }
            Ok(Some(Box::new(FakePrinter { log: Arc::clone(&log2_clone) })))
        }),
    );

    long2.ask(Job::Print { id: 2, from: vec![base.clone()], owner: None });
    dialog_entered_rx.recv_timeout(PATIENCE).unwrap();

    // Start a search while the print dialog is still open: search must finish without waiting!
    long2.ask(Job::Find {
        id: 3,
        from: base.clone(),
        query: Query { text: "hello".into(), keys: true, values: true, data: true, whole: false },
    });
    let dir = TempDir::new("busy-print");
    long2.ask(Job::Export {
        id: 4,
        from: vec![base.clone()],
        format: ExportFormat::Reg5,
        file: dir.path("blocked.reg"),
    });

    let mut search_done = false;
    let mut export_rejected = false;
    while !(search_done && export_rejected) {
        match answers2.recv_timeout(PATIENCE).unwrap() {
            LongAnswer::FindDone { id: 3, stopped: false, .. } => search_done = true,
            LongAnswer::ExportDone { id: 4, result: Err(_) } => export_rejected = true,
            _ => {}
        }
    }

    // Now let the printer dialog finish, pause on the first key, and send Stop -> must call abort().
    let (entered, release) = gate2.pause_next();
    dialog_release_tx.send(()).unwrap();
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), base);
    long2.ask(Job::Stop(2));
    release.send(()).unwrap();
    assert_eq!(answers2.recv_timeout(PATIENCE).unwrap(), LongAnswer::PrintStarted { id: 2 });
    assert!(matches!(
        answers2.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::PrintDone { id: 2, result: Err(_) }
    ));
    assert!(log2.lock().unwrap().aborted, "Stop during print must call abort()");
}

#[test]
fn printer_chosen_after_stop_is_discarded_and_drop_exits_while_dialog_open() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\LatePrint");
    reg.set_value(&base, "A", Kind::SZ, utf16z("hello"));

    // 1. Stop while the dialog is open; when the dialog later returns a printer, nothing is printed.
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let entered = Arc::new(Mutex::new(Some(entered_tx)));
    let release = Arc::new(Mutex::new(Some(release_rx)));
    let log = Arc::new(Mutex::new(FakePrinterLog::default()));
    let log_for_chooser = Arc::clone(&log);
    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, exits_rx) = channel();
    let (long, answers) = make_long_with_printer(
        reg.clone(),
        gate,
        starts,
        exits_tx,
        PROGRESS_INTERVAL,
        Arc::new(move |_| {
            if let Some(tx) = entered.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = release.lock().unwrap().take() {
                let _ = rx.recv();
            }
            Ok(Some(Box::new(FakePrinter { log: Arc::clone(&log_for_chooser) })))
        }),
    );

    long.ask(Job::Print { id: 20, from: vec![base.clone()], owner: None });
    let alive = exits_rx.recv_timeout(PATIENCE).unwrap();
    entered_rx.recv_timeout(PATIENCE).unwrap();
    // Stop wakes `inbox.recv()` immediately even while the dialog thread is still open.
    long.ask(Job::Stop(20));
    assert_eq!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::PrintDone { id: 20, result: Err("Print stopped.".into()) }
    );
    assert_eq!(alive.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
    release_tx.send(()).unwrap();
    let guard = log.lock().unwrap();
    assert!(guard.title.is_none() && guard.pages.is_empty() && !guard.ended);
    drop(guard);

    // 2. While another job keeps the worker alive, a late `PrinterChosen` after Stop is discarded.
    let (entered3_tx, entered3_rx) = channel();
    let (release3_tx, release3_rx) = channel();
    let entered3 = Arc::new(Mutex::new(Some(entered3_tx)));
    let release3 = Arc::new(Mutex::new(Some(release3_rx)));
    let log3 = Arc::new(Mutex::new(FakePrinterLog::default()));
    let log3_for_chooser = Arc::clone(&log3);
    let gate3 = Arc::new(Gate::default());
    let starts3 = Arc::new(AtomicUsize::new(0));
    let (exits3_tx, exits3_rx) = channel();
    let (long3, answers3) = make_long_with_printer(
        reg.clone(),
        Arc::clone(&gate3),
        starts3,
        exits3_tx,
        PROGRESS_INTERVAL,
        Arc::new(move |_| {
            if let Some(tx) = entered3.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = release3.lock().unwrap().take() {
                let _ = rx.recv();
            }
            Ok(Some(Box::new(FakePrinter { log: Arc::clone(&log3_for_chooser) })))
        }),
    );

    long3.ask(Job::Print { id: 22, from: vec![base.clone()], owner: None });
    let alive3 = exits3_rx.recv_timeout(PATIENCE).unwrap();
    entered3_rx.recv_timeout(PATIENCE).unwrap();
    let (find_entered, find_release) = gate3.pause_next();
    long3.ask(Job::Find {
        id: 23,
        from: base.clone(),
        query: Query { text: "hello".into(), keys: true, values: true, data: true, whole: false },
    });
    assert_eq!(find_entered.recv_timeout(PATIENCE).unwrap(), base);
    long3.ask(Job::Stop(22));
    release3_tx.send(()).unwrap();
    find_release.send(()).unwrap();
    let mut print_stopped = false;
    let mut find_done = false;
    while !(print_stopped && find_done) {
        match answers3.recv_timeout(PATIENCE).unwrap() {
            LongAnswer::PrintDone { id: 22, result: Err(msg) } if msg == "Print stopped." => {
                print_stopped = true;
            }
            LongAnswer::FindDone { id: 23, stopped: false, .. } => find_done = true,
            _ => {}
        }
    }
    assert_eq!(alive3.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
    let guard3 = log3.lock().unwrap();
    assert!(guard3.title.is_none() && guard3.pages.is_empty() && !guard3.ended);
    drop(guard3);

    // 3. Dropping `Long` while the dialog is still open wakes `recv()` and ends the worker immediately.
    let (entered2_tx, entered2_rx) = channel();
    let (release2_tx, release2_rx) = channel();
    let entered2 = Arc::new(Mutex::new(Some(entered2_tx)));
    let release2 = Arc::new(Mutex::new(Some(release2_rx)));
    let gate2 = Arc::new(Gate::default());
    let starts2 = Arc::new(AtomicUsize::new(0));
    let (exits2_tx, exits2_rx) = channel();
    let (long2, _answers2) = make_long_with_printer(
        reg,
        gate2,
        starts2,
        exits2_tx,
        PROGRESS_INTERVAL,
        Arc::new(move |_| {
            if let Some(tx) = entered2.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = release2.lock().unwrap().take() {
                let _ = rx.recv();
            }
            Ok(None)
        }),
    );

    long2.ask(Job::Print { id: 21, from: vec![base], owner: None });
    let alive2 = exits2_rx.recv_timeout(PATIENCE).unwrap();
    entered2_rx.recv_timeout(PATIENCE).unwrap();
    drop(long2);
    assert_eq!(alive2.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
    let _ = release2_tx.send(());
}

#[test]
fn print_started_is_said_only_after_a_printer_is_chosen() {
    let mut reg = Invented::new();
    let base = path(r"HKLM\Choose");
    reg.set_value(&base, "A", Kind::SZ, utf16z("hello"));

    // The test decides what each opening of the dialog returns: a printer, or a cancel.
    let (choose_tx, choose_rx) = channel::<bool>();
    let choose_rx = Mutex::new(choose_rx);
    let log = Arc::new(Mutex::new(FakePrinterLog::default()));
    let log_for_chooser = Arc::clone(&log);
    let gate = Arc::new(Gate::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let (exits_tx, _exits_rx) = channel();
    let (long, answers) = make_long_with_printer(
        reg,
        gate,
        starts,
        exits_tx,
        PROGRESS_INTERVAL,
        Arc::new(move |_| {
            if choose_rx.lock().unwrap().recv() != Ok(true) {
                return Ok(None);
            }
            let printer: Box<dyn PrintTarget> = Box::new(FakePrinter { log: Arc::clone(&log_for_chooser) });
            Ok(Some(printer))
        }),
    );
    let short = Duration::from_millis(200);

    // Choosing: nothing is said while the dialog is open. Then printing, once chosen.
    long.ask(Job::Print { id: 1, from: vec![base.clone()], owner: None });
    assert_eq!(answers.recv_timeout(short), Err(RecvTimeoutError::Timeout));
    choose_tx.send(true).unwrap();
    assert_eq!(answers.recv_timeout(PATIENCE).unwrap(), LongAnswer::PrintStarted { id: 1 });
    assert!(matches!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::PrintDone { id: 1, result: Ok(Some(_)) }
    ));

    // Cancelled in the dialog: never said to be printing.
    long.ask(Job::Print { id: 2, from: vec![base.clone()], owner: None });
    choose_tx.send(false).unwrap();
    assert_eq!(answers.recv_timeout(PATIENCE).unwrap(), LongAnswer::PrintDone { id: 2, result: Ok(None) });

    // Stopped while choosing: the printer chosen afterwards says and prints nothing.
    log.lock().unwrap().title = None;
    long.ask(Job::Print { id: 3, from: vec![base], owner: None });
    long.ask(Job::Stop(3));
    assert_eq!(
        answers.recv_timeout(PATIENCE).unwrap(),
        LongAnswer::PrintDone { id: 3, result: Err("Print stopped.".into()) }
    );
    choose_tx.send(true).unwrap();
    assert!(answers.recv_timeout(short).is_err());
    assert!(log.lock().unwrap().title.is_none());
}

#[test]
fn export_sync_shares_part_rename_replaces_existing_and_checks_forbidden() {
    let dir = TempDir::new("sync-export");
    let mut reg = Invented::new();
    let base = path(r"HKLM\SyncExport");
    reg.set_value(&base, "Val", Kind::SZ, utf16z("ok"));

    let out = dir.path("sync.reg");
    fs::write(&out, b"previous").unwrap();
    let report =
        export_sync(&mut reg, std::slice::from_ref(&base), ExportFormat::Reg5, &out, &latin1, &test_time)
            .expect("sync export succeeds");
    assert_eq!(report.keys, 1);
    assert!(!dir.path("sync.reg.part").exists());
    assert!(fs::read(&out).unwrap().starts_with(&[0xFF, 0xFE]));

    // Missing starting key fails without overwriting an existing file.
    let existing = dir.path("keep.reg");
    fs::write(&existing, b"good backup").unwrap();
    let missing = path(r"HKLM\DoesNotExist");
    let err = export_sync(
        &mut reg,
        std::slice::from_ref(&missing),
        ExportFormat::Reg5,
        &existing,
        &latin1,
        &test_time,
    )
    .expect_err("missing starting key must fail");
    assert!(err.contains("There is no such key"), "{err}");
    assert_eq!(fs::read(&existing).unwrap(), b"good backup");
    assert!(!dir.path("keep.reg.part").exists());

    // Denied starting key (and both starting keys denied) fails without overwriting existing file.
    let denied = path(r"HKLM\LockedRoot");
    reg.deny(&denied);
    let err = export_sync(
        &mut reg,
        std::slice::from_ref(&denied),
        ExportFormat::Reg5,
        &existing,
        &latin1,
        &test_time,
    )
    .expect_err("denied starting key must fail");
    assert!(err.contains("Access denied"), "{err}");
    assert_eq!(fs::read(&existing).unwrap(), b"good backup");

    let denied2 = path(r"HKU\LockedRoot2");
    reg.deny(&denied2);
    let err = export_sync(&mut reg, &[denied, denied2], ExportFormat::Reg5, &existing, &latin1, &test_time)
        .expect_err("all starting keys denied must fail");
    assert!(err.contains("Access denied"), "{err}");
    assert_eq!(fs::read(&existing).unwrap(), b"good backup");

    reg.forbid();
    let denied_out = dir.path("blocked.reg");
    assert!(
        export_sync(
            &mut reg,
            std::slice::from_ref(&base),
            ExportFormat::Reg5,
            &denied_out,
            &latin1,
            &test_time,
        )
        .is_err()
    );
    assert!(!denied_out.exists());
}
