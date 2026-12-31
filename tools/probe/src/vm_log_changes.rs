//! Changes the logs of Windows as the app does, through the real `rsvc-helper`, and asks `wevtutil` what came of it. **It changes the
//! PC, so it refuses to run outside a virtual machine.** Started by `Test-LogChanges` of `tools/vm/logs.ps1`.
//!
//! `--vm-log-changes <log> <analytic log> <log with events> <source>`: the first is on, the second is off and is written by WMI,
//! the third can be cleared, and the source writes in it.

use crate::vm::{LAST_QUESTION, QUESTIONS, SAYS_YES, answer_questions, is_virtual_machine, report};
use rsvc_core::{
    change::{self, Change, Command, Refusal},
    log_change::{CLEARED_FOLDER, LogCopy, LogEntry, LogSettings, LogState, PathFlaw, ToRead, default_path},
    log_properties::WhenFull,
    logs::{LogKind, LogName, LogSource as _},
    model::{Loadable, Snapshot},
    protocol::Answer,
    row::EntryId,
    source::{ChangeError, ChangeSource as _, LogStates as _},
};
use rsvc_events::{change::WindowsLogStates, logs::WindowsLogs};
use rsvc_platform::helper::Helper;
use std::{
    collections::BTreeMap,
    fmt::Debug,
    fs,
    path::{Path, PathBuf},
    process,
    sync::{Arc, atomic::Ordering},
    thread,
    time::Duration,
};

/// As Windows counts: it rounds the sizes, and adds the beginning of the file.
const ROUNDING: u64 = 68 * 1024;
const MB: u64 = 1 << 20;

struct Test {
    helper: Helper,
    failed: usize,
}

/// Returns the number of failed checks.
pub fn run(log: &str, direct: &str, full: &str, source: &str) -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    thread::spawn(answer_questions);
    let [log, direct, full] = [log, direct, full].map(|name| LogName(name.into()));
    let mut test = Test { helper: Helper::default(), failed: 0 };
    test.settings(&log);
    test.the_user_says_no(&log);
    test.analytic(&direct);
    test.clear(&full);
    test.a_folder_of_others(&full, source);
    test.read();
    test.hostile_requests(&log, &direct);
    println!("{} failed", test.failed);
    test.failed
}

fn run_program(program: &str, arguments: &[&str]) -> String {
    let output = process::Command::new(program).args(arguments).output();
    output.map_or_else(
        |error| format!("{program}: {error}"),
        |it| String::from_utf8_lossy(&it.stdout).into_owned(),
    )
}

/// What Windows says with its own program: `enabled`, `retention`, `autoBackup`, `maxSize` and `logFileName`.
fn facts(log: &LogName) -> BTreeMap<String, String> {
    let text = run_program("wevtutil.exe", &["gl", &log.0]);
    let wanted = ["enabled", "retention", "autoBackup", "maxSize", "logFileName"];
    let lines = text.lines().filter_map(|line| line.trim().split_once(": "));
    let lines = lines.filter(|(name, _)| wanted.contains(name));
    lines.map(|(name, value)| (name.to_owned(), value.trim().to_owned())).collect()
}

fn is_same(facts: &BTreeMap<String, String>, settings: &LogSettings) -> bool {
    let get = |name: &str| facts.get(name).map(String::as_str).unwrap_or_default();
    let (keeps, archives) = match settings.when_full {
        WhenFull::Overwrite => ("false", "false"),
        WhenFull::Archive => ("true", "true"),
        WhenFull::Stop => ("true", "false"),
    };
    let size = get("maxSize").parse::<u64>().unwrap_or_default();
    get("enabled") == settings.is_on.to_string()
        && (get("retention"), get("autoBackup")) == (keeps, archives)
        && size.abs_diff(settings.max_bytes) <= ROUNDING
        && get("logFileName").eq_ignore_ascii_case(&settings.path)
}

fn state(log: &LogName) -> LogState {
    WindowsLogStates.state(log).unwrap_or_else(|error| panic!("{log} cannot be read: {error:?}"))
}

/// What the app would know.
fn snapshot(log: &LogName) -> Snapshot {
    let entry = LogEntry { name: log.clone(), state: Loadable::Ready(Some(state(log))) };
    Snapshot { logs: vec![Arc::new(entry)], ..Default::default() }
}

fn count(log: &LogName) -> u64 {
    state(log).contents.ready().map_or(u64::MAX, |contents| contents.events)
}

fn questions() -> usize {
    QUESTIONS.load(Ordering::SeqCst)
}

fn cleared_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramData").expect("Windows says where it is")).join(CLEARED_FOLDER)
}

/// How many events the tab would show of this file.
fn events_in(file: &str) -> Result<u64, String> {
    let mut logs = WindowsLogs::default();
    logs.open(&LogName::file(file), LogKind::Operational).map_err(|error| format!("{error:?}"))?;
    let mut events = 0;
    loop {
        let block = logs.next(2_000).map_err(|error| format!("{error:?}"))?;
        events += block.lines.len() as u64;
        if block.is_end {
            return Ok(events);
        }
    }
}

impl Test {
    fn check(&mut self, what: &str, passed: bool, found: impl Debug) {
        self.failed += usize::from(!passed);
        report(what, passed, found);
    }

    /// As the window does: the plan, and then the helper.
    fn make(&mut self, log: &LogName, change: Change) -> (Vec<Command>, Result<Answer, ChangeError>) {
        match change::plan(&snapshot(log), &EntryId::Log(log.clone()), &[change]) {
            Ok(plan) => {
                let answer = self.helper.execute(&plan.commands);
                (plan.commands, answer)
            }
            Err(refusal) => (Vec::new(), Ok(Answer::Refused(refusal))),
        }
    }

    /// Makes a change and its undo. `asks`: whether the helper has to ask, there and back.
    fn there_and_back(&mut self, what: &str, log: &LogName, to: LogSettings, asks: [bool; 2]) {
        let before = state(log).settings;
        for (part, wanted, asks) in [(what, &to, asks[0]), ("  undo", &before, asks[1])] {
            let asked = questions();
            let (commands, answer) = self.make(log, Change::SetLog(wanted.clone()));
            self.check(part, answer == Ok(Answer::Done), (&commands, &answer));
            let asked = questions() - asked;
            self.check("  asked as it should", asked == usize::from(asks), asked);
            let found = facts(log);
            self.check("  Windows says the same", is_same(&found, wanted), (&found, wanted));
        }
    }

    fn settings(&mut self, log: &LogName) {
        let usual = LogSettings {
            is_on: true,
            max_bytes: 4 * MB,
            when_full: WhenFull::Overwrite,
            path: default_path(log).into(),
        };
        if !state(log).settings.is_same(&usual) {
            let (_, answer) = self.make(log, Change::SetLog(usual.clone()));
            self.check("the log is as the tests want it", answer == Ok(Answer::Done), &answer);
        }
        self.there_and_back("turn off", log, LogSettings { is_on: false, ..usual.clone() }, [true, false]);
        self.there_and_back(
            "larger",
            log,
            LogSettings { max_bytes: 64 * MB, ..usual.clone() },
            [false, true],
        );
        let events = count(log);
        self.there_and_back("smaller", log, LogSettings { max_bytes: MB, ..usual.clone() }, [true, false]);
        println!("        (events before and after the smaller size: {events}, {})", count(log));
        for (when_full, asks) in [(WhenFull::Archive, false), (WhenFull::Stop, true)] {
            let to = LogSettings { when_full, ..usual.clone() };
            self.there_and_back(&format!("when it is full: {when_full:?}"), log, to, [asks, false]);
        }
        let all =
            LogSettings { is_on: false, max_bytes: 8 * MB, when_full: WhenFull::Archive, ..usual.clone() };
        self.there_and_back("all together", log, all, [true, true]);

        let folder = PathBuf::from(r"C:\rsvc-test-logs");
        let _ = fs::remove_dir_all(&folder);
        let path = folder.join("moved.evtx");
        let to = LogSettings { path: path.to_string_lossy().into(), ..usual };
        self.there_and_back("move the file", log, to, [true, true]);
        self.check("  the new file is there", path.is_file(), &path);
        let rules = run_program("icacls.exe", &[&folder.to_string_lossy()]);
        let is_closed = !rules.contains("Everyone") && !rules.contains(r"Authenticated Users");
        self.check("  its folder is only for administrators", is_closed, rules);
        let _ = fs::remove_dir_all(&folder);
    }

    fn the_user_says_no(&mut self, log: &LogName) {
        SAYS_YES.store(false, Ordering::SeqCst);
        let (before, events) = (facts(log), count(log));
        let files = fs::read_dir(cleared_folder()).map_or(0, Iterator::count);
        for change in [Change::TurnOff, Change::ClearLog] {
            let (_, answer) = self.make(log, change.clone());
            let is_declined = answer == Ok(Answer::Refused(Refusal::Declined));
            // Without events there is nothing to clear, and nobody is asked.
            let is_empty = events == 0 && change == Change::ClearLog;
            self.check(&format!("{change:?}: the user says no"), is_declined || is_empty, &answer);
        }
        SAYS_YES.store(true, Ordering::SeqCst);
        let after = facts(log);
        self.check("  nothing changed", after == before && count(log) >= events, (&before, &after));
        let left = fs::read_dir(cleared_folder()).map_or(0, Iterator::count);
        self.check("  no copy is left", left == files, (files, left));
    }

    fn analytic(&mut self, log: &LogName) {
        let (_, answer) = self.make(log, Change::TurnOn);
        self.check("turn an analytic log on", answer == Ok(Answer::Done), &answer);
        let larger = LogSettings { max_bytes: 128 * MB, ..state(log).settings };
        let (_, answer) = self.make(log, Change::SetLog(larger));
        self.check(
            "  nothing else while it is on",
            answer == Ok(Answer::Refused(Refusal::TurnOffFirst)),
            &answer,
        );
        for _ in 0..5 {
            run_program(
                "powershell.exe",
                &["-NoProfile", "-Command", "Get-CimInstance Win32_OperatingSystem"],
            );
        }
        let (_, answer) = self.make(log, Change::TurnOff);
        self.check("  turn it off", answer == Ok(Answer::Done), &answer);
        let events = count(log);
        self.check("  it has events", events > 0 && events != u64::MAX, events);
        let (_, answer) = self.make(log, Change::ClearLog);
        let question = LAST_QUESTION.lock().unwrap().clone();
        let is_right = match &answer {
            Ok(Answer::Copied(copy)) => copy.events >= events && events_in(&copy.file) == Ok(copy.events),
            // Then the question has to say it.
            Ok(Answer::Done) => question.contains("THERE IS NO COPY"),
            _ => false,
        };
        self.check("  clear it", is_right, (&answer, &question));
        println!("        (a copy of an analytic log: {answer:?})");
        self.check("  it is empty", count(log) == 0, count(log));
    }

    fn clear(&mut self, log: &LogName) {
        let events = count(log);
        let asked = questions();
        let (commands, answer) = self.make(log, Change::ClearLog);
        let copy = match &answer {
            Ok(Answer::Copied(copy)) => copy.clone(),
            _ => LogCopy { file: "".into(), events: 0 },
        };
        self.check("clear a log", copy.events == events && events > 0, (events, &answer));
        self.check("  the user was asked", questions() - asked == 1, questions() - asked);
        let file = Path::new(&*copy.file);
        self.check("  the copy is where it should be", file.parent() == Some(&cleared_folder()), &copy);
        let found = events_in(&copy.file);
        self.check("  the tab opens it", found == Ok(events), &found);
        self.check("  the log is empty", count(log) == 0, count(log));
        let undo = change::undo(&snapshot(log), &commands);
        self.check("  it has no undo", matches!(undo, Ok(None)), &undo);
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let again = self.helper.read_log(&ToRead::Cleared(name.into()));
        let is_right = matches!(&again, Ok(Answer::Copied(again)) if again.events == events);
        self.check("  administrators can give it to the user", is_right, &again);
        if let Ok(Answer::Copied(again)) = &again {
            self.helper.forget_log(again);
        }
    }

    /// If others can write where the copies go, nothing is deleted.
    fn a_folder_of_others(&mut self, log: &LogName, source: &str) {
        let folder = cleared_folder().to_string_lossy().into_owned();
        let write = format!(
            "Write-EventLog -LogName '{log}' -Source '{source}' -EventId 7 -Message 'after clearing'"
        );
        run_program("powershell.exe", &["-NoProfile", "-Command", &write]);
        thread::sleep(Duration::from_secs(2));
        let events = count(log);
        self.check("an event is written again", events > 0, events);
        // The group of all the users, whatever it is called in the language of Windows.
        run_program("icacls.exe", &[&folder, "/grant", "*S-1-5-32-545:(OI)(CI)M"]);
        let (_, answer) = self.make(log, Change::ClearLog);
        let is_failed =
            matches!(&answer, Ok(Answer::Failed { done: 0, problem }) if problem.message.contains(&folder));
        self.check(
            "the folder of the copies can be written by others: nothing is cleared",
            is_failed,
            &answer,
        );
        self.check("  the events are there", count(log) >= events, count(log));
        run_program("icacls.exe", &[&folder, "/remove:g", "*S-1-5-32-545"]);
        run_program("icacls.exe", &[&folder, "/grant", "*S-1-5-32-545:RX"]);
        let (_, answer) = self.make(log, Change::ClearLog);
        self.check("  and is again when they cannot", matches!(answer, Ok(Answer::Copied(_))), &answer);
    }

    fn read(&mut self) {
        let security = ToRead::Log(LogName("Security".into()));
        let asked = questions();
        let answer = self.helper.read_log(&security);
        let Ok(Answer::Copied(copy)) = &answer else { return self.check("read Security", false, &answer) };
        let found = events_in(&copy.file);
        self.check("read Security", copy.events > 0 && found == Ok(copy.events), (copy, &found));
        self.check("  without other questions", questions() == asked, questions() - asked);
        let rules = run_program("icacls.exe", &[&copy.file]);
        println!("        (who can read it: {})", rules.replace(['\r', '\n'], " "));
        self.helper.forget_log(copy);
        self.check("  the app deletes it", !Path::new(&*copy.file).exists(), &copy.file);
    }

    /// Requests that the app would not make: they arrive to the helper without its checks.
    fn hostile_requests(&mut self, log: &LogName, direct: &LogName) {
        let (before, asked) = (facts(log), questions());
        let (now, events) = (state(log).settings, count(log));
        let set = |name: &str, from: &LogSettings, change: &dyn Fn(&mut LogSettings)| {
            let mut to = from.clone();
            change(&mut to);
            Command::SetLog { log: LogName(name.into()), from: from.clone(), to }
        };
        let moved = |path: &str| set(&log.0, &now, &|to| to.path = path.into());
        let open = PathBuf::from(r"C:\rsvc-test-open");
        let _ = fs::create_dir_all(&open);
        run_program("icacls.exe", &[&open.to_string_lossy(), "/grant", "*S-1-1-0:(OI)(CI)F"]);
        let system = state(&LogName("System".into())).settings;
        let stale = LogSettings { max_bytes: now.max_bytes + 10 * MB, ..now.clone() };
        let of_windows = LogName(r"..\System".into());
        let clear = |name: &LogName, last| Command::ClearLog { log: name.clone(), last };
        let path = |flaw| Refusal::LogPath(flaw);
        let requests = [
            ("turn System off", vec![set("System", &system, &|to| to.is_on = false)], Refusal::AlwaysOn),
            (
                "a log that is not there",
                vec![set("rsvc-nothing", &now, &|to| to.is_on = false)],
                Refusal::Gone,
            ),
            (
                "the name in other letters",
                vec![set(&log.0.to_uppercase(), &now, &|to| to.is_on = false)],
                Refusal::Gone,
            ),
            ("a path as a name", vec![clear(&of_windows, None)], Refusal::Gone),
            ("a file as a log", vec![clear(&LogName::file(r"C:\a.evtx"), None)], Refusal::Gone),
            ("a view as a log", vec![clear(&LogName::view("x"), None)], Refusal::Gone),
            ("no size", vec![set(&log.0, &now, &|to| to.max_bytes = 0)], Refusal::LogSize),
            ("too large", vec![set(&log.0, &now, &|to| to.max_bytes = u64::MAX)], Refusal::LogSize),
            (
                "other settings than now",
                vec![set(&log.0, &stale, &|to| to.is_on = false)],
                Refusal::Different,
            ),
            ("nothing changes", vec![set(&log.0, &now, &|_| {})], Refusal::NothingToDo),
            ("a relative path", vec![moved(r"..\a.evtx")], path(PathFlaw::NotComplete)),
            ("a variable", vec![moved(r"%TEMP%\a.evtx")], path(PathFlaw::NotComplete)),
            ("another PC", vec![moved(r"\\server\share\a.evtx")], path(PathFlaw::NotComplete)),
            ("a device", vec![moved(r"\\.\C:\a.evtx")], path(PathFlaw::NotComplete)),
            ("a second stream", vec![moved(r"C:\a.txt:b.evtx")], path(PathFlaw::NotComplete)),
            ("a program", vec![moved(r"C:\rsvc-test-logs\a.exe")], path(PathFlaw::NotALog)),
            (
                "in the folder of Windows",
                vec![moved(r"C:\Windows\System32\a.evtx")],
                path(PathFlaw::OfWindows),
            ),
            (
                "where everybody can write",
                vec![moved(r"C:\rsvc-test-open\a.evtx")],
                path(PathFlaw::Replaceable),
            ),
            ("in a folder of it", vec![moved(r"C:\rsvc-test-open\new\a.evtx")], path(PathFlaw::Replaceable)),
            ("two changes at once", vec![clear(log, None), clear(direct, None)], Refusal::Invalid),
            ("nothing", vec![], Refusal::Invalid),
        ];
        for (what, commands, reason) in requests {
            let answer = self.helper.execute(&commands);
            self.check(&format!("refused: {what}"), answer == Ok(Answer::Refused(reason)), &answer);
        }
        let secrets = [
            ToRead::Log(LogName::file(r"C:\Windows\System32\config\SAM")),
            ToRead::Log(LogName("*".into())),
            ToRead::Log(LogName("".into())),
            ToRead::Cleared(r"..\..\..\Windows\System32\config\SAM".into()),
            ToRead::Cleared(r"C:\Windows\System32\config\SAM".into()),
            ToRead::Cleared("".into()),
        ];
        for what in secrets {
            let answer = self.helper.read_log(&what);
            self.check(&format!("refused: {what:?}"), answer == Ok(Answer::Refused(Refusal::Gone)), &answer);
        }
        let after = facts(log);
        self.check("  nothing changed", after == before && count(log) >= events, (&before, &after));
        self.check("  nobody was asked anything", questions() == asked, questions() - asked);
        let _ = fs::remove_dir_all(&open);
    }
}
