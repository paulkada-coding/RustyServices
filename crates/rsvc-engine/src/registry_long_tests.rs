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

fn make_long(
    reg: Invented,
    gate: Arc<Gate>,
    starts: Arc<AtomicUsize>,
    exits_tx: Sender<Receiver<()>>,
    interval: Duration,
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
    };
    let long = Long::start_with_interval(source, interval, move |ans| {
        let _ = ans_tx.send(ans);
    });
    (long, ans_rx)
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
