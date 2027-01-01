use super::*;
use crate::history::{Outcome, Record};

const MB: u64 = 1 << 20;
const CHAT: &str = "Example-Chat/Operational";
const TRACE: &str = "Example-Chat/Analytic";
const COPY: &str = r"C:\ProgramData\RustyWinAdmin\Cleared logs\copy.evtx";
const MOVED: &str = r"D:\Logs\Chat.evtx";

fn name(text: &str) -> LogName {
    LogName(text.into())
}

fn time() -> LocalTime {
    LocalTime { year: 2026, month: 11, day: 3, hour: 10, minute: 0 }
}

fn events(events: u64) -> Loadable<Contents> {
    let newest = (events > 0).then_some(1000 + events);
    let since = (events > 0).then_some(EventTime { time: time(), second: 7 });
    Loadable::Ready(Contents { events, newest, since })
}

fn state(log: &str) -> LogState {
    let is_direct = log == TRACE;
    LogState {
        kind: if is_direct { LogKind::Analytic } else { LogKind::Operational },
        settings: LogSettings {
            is_on: !is_direct,
            max_bytes: 20 * MB + 4096,
            when_full: WhenFull::Overwrite,
            path: default_path(&name(log)).into(),
        },
        by_policy: ByPolicy::default(),
        contents: events(12_397),
        file_bytes: Some(12 * MB + 4096),
    }
}

/// Invented logs, that write down what is done to them.
struct Pc {
    logs: Vec<(LogName, LogState)>,
    done: Vec<String>,
    questions: Vec<String>,
    says_yes: bool,
    /// What happens on the PC while the question is on the screen.
    meanwhile: fn(&mut LogState),
    place: Result<(), PathFlaw>,
    /// How many events the copy has. `None`: as many as the log.
    copied: Option<u64>,
    /// What fails.
    fails: &'static str,
    ignores_changes: bool,
}

impl Pc {
    fn new() -> Self {
        Self {
            logs: [CHAT, TRACE, "System", "Security"].map(|log| (name(log), state(log))).into(),
            done: Vec::new(),
            questions: Vec::new(),
            says_yes: true,
            meanwhile: |_| {},
            place: Ok(()),
            copied: None,
            fails: "",
            ignores_changes: false,
        }
    }

    fn with(log: &str, change: impl FnOnce(&mut LogState)) -> Self {
        let mut pc = Self::new();
        change(pc.log(log));
        pc
    }

    fn log(&mut self, log: &str) -> &mut LogState {
        &mut self.logs.iter_mut().find(|(known, _)| *known.0 == *log).unwrap().1
    }

    /// As the app sees it, whose user cannot read Security.
    fn snapshot(&self) -> Snapshot {
        let entry = |(name, state): &(LogName, LogState)| {
            let mut state = state.clone();
            if &*name.0 == "Security" {
                state.contents = Loadable::Denied;
            }
            Arc::new(LogEntry { name: name.clone(), state: Loadable::Ready(Some(state)) })
        };
        Snapshot { logs: self.logs.iter().map(entry).collect(), ..Default::default() }
    }

    fn plan(&self, log: &str, change: Change) -> Result<Plan, Refusal> {
        change::plan(&self.snapshot(), &EntryId::Log(name(log)), &[change])
    }

    fn set(&mut self, log: &str, change: impl FnOnce(&mut LogSettings)) -> Result<Plan, Refusal> {
        let mut to = self.log(log).settings.clone();
        change(&mut to);
        self.plan(log, Change::SetLog(to))
    }

    fn step(&mut self, what: &str, more: &str) -> Result<(), SourceError> {
        if self.fails == what {
            return Err(SourceError::Failed(Problem { code: 112, message: "The disk is full.".into() }));
        }
        self.done.push(format!("{what} {more}"));
        Ok(())
    }
}

impl LogStates for Pc {
    fn names(&mut self) -> Result<Vec<LogName>, SourceError> {
        Ok(self.logs.iter().map(|(name, _)| name.clone()).collect())
    }

    fn state(&mut self, log: &LogName) -> Result<LogState, SourceError> {
        // As Windows, which does not look at the case.
        let found = self.logs.iter().find(|(name, _)| name.0.eq_ignore_ascii_case(&log.0));
        found.map(|(_, state)| state.clone()).ok_or(SourceError::NotFound)
    }

    fn place(&mut self, _path: &str) -> Result<Result<(), PathFlaw>, SourceError> {
        Ok(self.place)
    }
}

impl LogControl for Pc {
    fn set(&mut self, log: &LogName, _from: &LogSettings, to: &LogSettings) -> Result<(), SourceError> {
        self.step("set", &log.0)?;
        if !self.ignores_changes {
            // Windows rounds it.
            self.log(&log.0).settings = LogSettings { max_bytes: to.max_bytes + 4096, ..to.clone() };
        }
        Ok(())
    }

    fn new_copy(&mut self, _log: &LogName) -> Result<Arc<str>, SourceError> {
        self.step("name", "").map(|()| COPY.into())
    }

    fn clear(&mut self, log: &LogName, copy: Option<&str>) -> Result<(), SourceError> {
        self.step("clear", copy.unwrap_or("without copy"))?;
        self.log(&log.0).contents = events(0);
        Ok(())
    }

    fn export(&mut self, _log: &LogName, copy: &str) -> Result<(), SourceError> {
        self.step("export", copy)
    }

    fn finish_copy(&mut self, _log: &LogName, _copy: &str) -> Result<u64, SourceError> {
        self.step("finish", "")?;
        Ok(self.copied.unwrap_or(12_397))
    }

    fn discard_copy(&mut self, _copy: &str) {
        self.done.push("discard".into());
    }

    fn cleared(&mut self) -> Result<Vec<Arc<str>>, SourceError> {
        Ok(vec!["copy.evtx".into()])
    }

    fn copy_to_read(&mut self, what: &ToRead) -> Result<LogCopy, SourceError> {
        self.step("read", &format!("{what:?}"))?;
        Ok(LogCopy { file: r"C:\read.evtx".into(), events: 5 })
    }

    fn confirm(&mut self, question: &str) -> bool {
        self.questions.push(question.into());
        let meanwhile = self.meanwhile;
        self.logs.iter_mut().for_each(|(_, state)| meanwhile(state));
        self.says_yes
    }
}

fn failure(answer: Answer) -> (usize, String) {
    match answer {
        Answer::Failed { done, problem } => (done, problem.to_string()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_log_is_turned_off_after_a_yes_and_on_without() {
    let mut pc = Pc::new();
    let plan = pc.set(CHAT, |to| to.is_on = false).unwrap();
    assert_eq!((plan.title(), plan.confirm()), (format!("Turn off “{CHAT}”?"), "Turn off".into()));
    assert!(plan.commands[0].asks_user() && plan.notes.iter().any(|note| note == ASKED_AGAIN));
    assert_eq!(plan.commands[0].describe(), "Turned off");
    assert_eq!(make(&mut pc, &plan.commands), Answer::Done);
    assert!(pc.questions[0].contains(CHAT) && pc.questions[0].contains("State: from on to off"));

    let undo = change::undo(&pc.snapshot(), &plan.commands).unwrap().unwrap();
    assert_eq!((undo.title(), undo.confirm()), (format!("Turn on “{CHAT}”?"), "Turn on".into()));
    assert!(!undo.commands[0].asks_user() || undo.warnings.is_empty());
    assert_eq!(make(&mut pc, &undo.commands), Answer::Done);
    assert_eq!(pc.questions.len(), 1, "turning on loses nothing");
    assert_eq!(change::undo(&pc.snapshot(), &plan.commands), Err(Refusal::NothingToDo));
}

#[test]
fn the_history_of_the_tasks_says_what_is_lost() {
    let mut pc = Pc::new();
    pc.logs.push((name(TASK_HISTORY), state(CHAT)));
    let plan = pc.set(TASK_HISTORY, |to| to.is_on = false).unwrap();
    assert!(plan.warnings[0].contains("history of the tasks"), "{:?}", plan.warnings);
}

#[test]
fn turning_on_an_analytic_log_says_that_it_deletes_what_it_holds() {
    let mut pc = Pc::new();
    let plan = pc.set(TRACE, |to| to.is_on = true).unwrap();
    assert!(plan.warnings.iter().any(|warning| warning == DELETES_ON_START));
    assert_eq!(make(&mut pc, &plan.commands), Answer::Done);
    assert!(pc.questions[0].contains(DELETES_ON_START));

    let mut empty = Pc::with(TRACE, |log| log.contents = events(0));
    let plan = empty.set(TRACE, |to| to.is_on = true).unwrap();
    assert!(!plan.warnings.iter().any(|warning| warning == DELETES_ON_START));
    assert_eq!(make(&mut empty, &plan.commands), Answer::Done);
    assert!(empty.questions.is_empty());
}

#[test]
fn what_loses_events_is_asked_again_and_the_rest_is_not() {
    let asks = |change: fn(&mut LogSettings)| {
        let mut pc = Pc::new();
        let plan = pc.set(CHAT, change).unwrap();
        assert_eq!(make(&mut pc, &plan.commands), Answer::Done);
        assert_eq!(plan.commands[0].asks_user(), !pc.questions.is_empty());
        assert_eq!(plan.notes.iter().any(|note| note == ASKED_AGAIN), !pc.questions.is_empty());
        !pc.questions.is_empty()
    };
    assert!(!asks(|to| to.max_bytes = 64 * MB));
    assert!(asks(|to| to.max_bytes = 4 * MB));
    assert!(!asks(|to| to.when_full = WhenFull::Archive));
    assert!(asks(|to| to.when_full = WhenFull::Stop));
    assert!(asks(|to| to.path = MOVED.into()));
}

#[test]
fn without_a_yes_nothing_is_done() {
    let mut pc = Pc { says_yes: false, ..Pc::new() };
    let plan = pc.set(CHAT, |to| to.is_on = false).unwrap();
    assert_eq!(make(&mut pc, &plan.commands), Answer::Refused(Refusal::Declined));
    let plan = pc.plan(CHAT, Change::ClearLog).unwrap();
    assert_eq!(make(&mut pc, &plan.commands), Answer::Refused(Refusal::Declined));
    assert_eq!(pc.done, ["name "]);
}

#[test]
fn the_log_is_checked_again_after_the_yes() {
    let mut pc = Pc { meanwhile: |log| log.settings.max_bytes = 200 * MB, ..Pc::new() };
    let plan = pc.set(CHAT, |to| to.max_bytes = 4 * MB).unwrap();
    assert_eq!(make(&mut pc, &plan.commands), Answer::Refused(Refusal::Different));
    assert!(pc.done.is_empty());

    // Somebody clears it while the question is there: its last number is lower.
    let mut pc = Pc { meanwhile: |log| log.contents = events(3), ..Pc::new() };
    let plan = pc.plan(CHAT, Change::ClearLog).unwrap();
    assert_eq!(make(&mut pc, &plan.commands), Answer::Refused(Refusal::Different));
    let mut pc = Pc { meanwhile: |log| log.contents = events(20_000), ..Pc::new() };
    assert!(matches!(make(&mut pc, &plan.commands), Answer::Copied(_)), "new events go in the copy");
}

#[test]
fn a_change_that_windows_ignores_is_not_done() {
    let mut pc = Pc { ignores_changes: true, ..Pc::new() };
    let plan = pc.set(CHAT, |to| to.max_bytes = 64 * MB).unwrap();
    assert_eq!(failure(make(&mut pc, &plan.commands)), (0, "Windows did not keep the change.".into()));
}

#[test]
fn what_cannot_be_changed() {
    let mut pc = Pc::new();
    assert_eq!(pc.set("System", |to| to.is_on = false), Err(Refusal::AlwaysOn));
    assert!(pc.set("System", |to| to.max_bytes = 64 * MB).is_ok());
    assert_eq!(pc.set(CHAT, |to| to.max_bytes += 60 * 1024), Err(Refusal::NothingToDo), "Windows rounds it");
    assert_eq!(pc.set(CHAT, |to| to.max_bytes = MB - 1), Err(Refusal::LogSize));
    assert_eq!(pc.set(CHAT, |to| to.max_bytes = u64::MAX), Err(Refusal::LogSize));
    assert_eq!(pc.plan("Nothing", Change::ClearLog), Err(Refusal::StillReading));
    assert_eq!(pc.plan(CHAT, Change::Stop), Err(Refusal::Invalid));
    // The menu asks for it without knowing the other settings.
    assert_eq!(pc.plan(CHAT, Change::TurnOff), pc.set(CHAT, |to| to.is_on = false));
    assert_eq!(pc.plan(CHAT, Change::TurnOn), Err(Refusal::NothingToDo));
    assert_eq!(pc.plan("System", Change::TurnOff), Err(Refusal::AlwaysOn));

    pc.log(TRACE).settings.is_on = true;
    assert_eq!(pc.set(TRACE, |to| to.max_bytes = 64 * MB), Err(Refusal::TurnOffFirst));
    assert_eq!(pc.plan(TRACE, Change::ClearLog), Err(Refusal::TurnOffFirst));
    assert!(pc.set(TRACE, |to| to.is_on = false).is_ok());

    pc.log(CHAT).by_policy.max_bytes = true;
    assert_eq!(pc.set(CHAT, |to| to.max_bytes = 64 * MB), Err(Refusal::ByPolicy));
    assert!(pc.set(CHAT, |to| to.is_on = false).is_ok(), "the policy says nothing of it");
    pc.log(CHAT).contents = events(0);
    assert_eq!(pc.plan(CHAT, Change::ClearLog), Err(Refusal::NothingToDo));
}

#[test]
fn a_failed_read_is_not_an_empty_log() {
    let problem = Problem { code: 1, message: "".into() };
    let pc = Pc::with(CHAT, |log| log.contents = Loadable::Failed(problem.clone()));
    assert_eq!(pc.plan(CHAT, Change::ClearLog), Err(Refusal::NotKnown));
    let entry = LogEntry { name: name(CHAT), state: Loadable::Failed(problem) };
    let snapshot = Snapshot { logs: vec![Arc::new(entry)], ..Default::default() };
    let entry = EntryId::Log(name(CHAT));
    assert_eq!(change::plan(&snapshot, &entry, &[Change::ClearLog]), Err(Refusal::NotKnown));
}

#[test]
fn paths_of_the_file_of_a_log() {
    let check = |path: &str| check_path(&name(CHAT), path);
    for good in [MOVED, r"d:\My logs\sub.folder\Società.EVTX", &default_path(&name(CHAT))] {
        assert_eq!(check(good), Ok(()), "{good}");
    }
    for bad in [
        "",
        "Chat.evtx",
        r"\Logs\Chat.evtx",
        r"D:Chat.evtx",
        r"\\server\share\Chat.evtx",
        r"\\?\D:\Chat.evtx",
        r"\\.\pipe\Chat.evtx",
        r"D:\Logs\..\Chat.evtx",
        r"D:\Logs\.\Chat.evtx",
        r"D:\Logs\\Chat.evtx",
        r"D:\Logs \Chat.evtx",
        r"D:\Logs/Chat.evtx",
        r"D:\Logs\Chat.evtx.",
        r"D:\Logs\a.txt:Chat.evtx",
        r"D:\Logs\nul.evtx",
        r"D:\COM1\Chat.evtx",
        r"D:\Lpt9.old\Chat.evtx",
        r"%TEMP%\Chat.evtx",
        r"D:\%TEMP%\Chat.evtx",
        "D:\\Logs\\Chat\u{202e}.evtx",
        "D:\\Logs\\Chat\n.evtx",
        "D:\\Logs\\Chat\0.evtx",
        &format!(r"D:\{}.evtx", "x".repeat(300)),
        // The one of another log.
        r"%SystemRoot%\System32\Winevt\Logs\System.evtx",
    ] {
        assert_eq!(check(bad), Err(PathFlaw::NotComplete), "{bad:?}");
    }
    for bad in [r"D:\Logs\Chat.exe", r"D:\Logs\evtx", r"D:\Logs\.evtx", r"D:\"] {
        assert!(check(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_file_is_moved_only_where_the_folder_is_good_and_can_come_back() {
    let mut pc = Pc { place: Err(PathFlaw::Replaceable), ..Pc::new() };
    let plan = pc.set(CHAT, |to| to.path = MOVED.into()).unwrap();
    assert!(plan.warnings[0].contains("stay in the old file"));
    let refused = Refusal::LogPath(PathFlaw::Replaceable);
    assert_eq!(check(&mut pc, &plan.commands), Ok(Err(refused.clone())));
    assert_eq!(make(&mut pc, &plan.commands), Answer::Refused(refused));
    assert!(pc.done.is_empty() && pc.questions.is_empty());

    pc.place = Ok(());
    assert_eq!(make(&mut pc, &plan.commands), Answer::Done);
    // Where Windows put it there is already the old one.
    pc.place = Err(PathFlaw::Taken);
    let undo = change::undo(&pc.snapshot(), &plan.commands).unwrap().unwrap();
    assert_eq!(make(&mut pc, &undo.commands), Answer::Done);
}

#[test]
fn a_log_is_cleared_with_its_copy_in_one_call() {
    let mut pc = Pc::new();
    let plan = pc.plan(CHAT, Change::ClearLog).unwrap();
    assert_eq!((plan.title(), plan.confirm()), (format!("Clear “{CHAT}”?"), "Clear".into()));
    assert_eq!(&*plan.effects[0].names[0], "12,397 events, since 2026-11-03 10:00:07");
    assert_eq!(plan.commands, [Command::ClearLog { log: name(CHAT), last: Some(13_397) }]);
    let copy = LogCopy { file: COPY.into(), events: 12_397 };
    assert_eq!(make(&mut pc, &plan.commands), Answer::Copied(copy));
    assert_eq!(pc.done, ["name ".into(), format!("clear {COPY}"), "finish ".into()]);
    assert!(pc.questions[0].contains(COPY) && pc.questions[0].contains("12,397 events"));
    assert_eq!(change::undo(&pc.snapshot(), &plan.commands), Ok(None), "Windows cannot put events back");
}

#[test]
fn without_a_copy_nothing_is_cleared() {
    for fails in ["name", "clear"] {
        let mut pc = Pc { fails, ..Pc::new() };
        let plan = pc.plan(CHAT, Change::ClearLog).unwrap();
        let (done, text) = failure(make(&mut pc, &plan.commands));
        assert!(done == 0 && text.starts_with("Nothing was deleted."), "{text}");
        assert!(!pc.done.iter().any(|step| step.starts_with("clear")));
    }
    let mut pc = Pc { fails: "finish", ..Pc::new() };
    let plan = pc.plan(CHAT, Change::ClearLog).unwrap();
    let (done, text) = failure(make(&mut pc, &plan.commands));
    assert!(done == 1 && text.contains("was cleared") && text.contains(COPY), "{text}");
}

#[test]
fn who_cannot_read_a_log_can_clear_it_and_the_window_says_what_is_in_it() {
    let mut pc = Pc::new();
    let plan = pc.plan("Security", Change::ClearLog).unwrap();
    assert_eq!(plan.commands, [Command::ClearLog { log: name("Security"), last: None }]);
    assert!(plan.effects.is_empty() && plan.notes[0].contains("only administrators can read it"));
    assert!(matches!(make(&mut pc, &plan.commands), Answer::Copied(_)));
    assert!(pc.questions[0].contains("12,397 events"));
}

#[test]
fn an_analytic_log_is_copied_before_asking() {
    let clear = |mut pc: Pc| {
        let plan = pc.plan(TRACE, Change::ClearLog).unwrap();
        assert!(plan.warnings.iter().any(|warning| warning.contains("may not allow a copy")));
        (make(&mut pc, &plan.commands), pc)
    };
    let (answer, pc) = clear(Pc::new());
    assert!(matches!(answer, Answer::Copied(_)));
    assert_eq!(pc.done[1..], [format!("export {COPY}"), "finish ".into(), "clear without copy".into()]);
    assert!(pc.questions[0].contains(COPY));

    let (answer, pc) = clear(Pc { fails: "export", ..Pc::new() });
    assert_eq!(answer, Answer::Done);
    assert!(pc.questions[0].contains("THERE IS NO COPY") && pc.questions[0].contains("The disk is full."));

    let (answer, pc) = clear(Pc { says_yes: false, ..Pc::new() });
    assert_eq!(answer, Answer::Refused(Refusal::Declined));
    assert_eq!(pc.done.last().unwrap(), "discard");

    let (answer, pc) = clear(Pc { copied: Some(12), ..Pc::new() });
    assert!(failure(answer).1.contains("does not have all the events"));
    assert!(pc.questions.is_empty() && pc.done.last().unwrap() == "discard");

    let (answer, pc) = clear(Pc { meanwhile: |log| log.contents = events(20_000), ..Pc::new() });
    assert_eq!(answer, Answer::Refused(Refusal::Different));
    assert_eq!(pc.done.last().unwrap(), "discard");
}

#[test]
fn hostile_requests_are_refused() {
    let to = LogSettings { max_bytes: 64 * MB, ..state(CHAT).settings };
    let set = |log: &str, from: &LogSettings, to: &LogSettings| Command::SetLog {
        log: name(log),
        from: from.clone(),
        to: to.clone(),
    };
    let clear = |log: &str, last| Command::ClearLog { log: name(log), last };
    let from = state(CHAT).settings;
    let turn_on =
        Command::SetTaskEnabled { path: crate::model::TaskPath("\\a".into()), from: true, to: false };
    let requests = [
        // Not letter by letter a name of Windows.
        (vec![clear("example-chat/operational", None)], Refusal::Gone),
        (vec![clear("Example-Chat/Operational ", None)], Refusal::Gone),
        (vec![clear("Example-Chat/Operational\0", None)], Refusal::Gone),
        (vec![clear("", None)], Refusal::Gone),
        // Files and views.
        (vec![clear(r"file://C:\Windows\System32\Winevt\Logs\System.evtx", None)], Refusal::Gone),
        (vec![clear(r"C:\Windows\System32\Winevt\Logs\System.evtx", None)], Refusal::Gone),
        (vec![clear(r"view:1", None)], Refusal::Gone),
        // More than one.
        (vec![clear(CHAT, None), clear("System", None)], Refusal::Invalid),
        (vec![clear(CHAT, None), clear(CHAT, None)], Refusal::Invalid),
        (vec![set(CHAT, &from, &to), clear(CHAT, None)], Refusal::Invalid),
        (vec![set(CHAT, &from, &to), turn_on], Refusal::Invalid),
        (vec![], Refusal::Invalid),
        // Something that the user did not see.
        (vec![set(CHAT, &LogSettings { is_on: false, ..from.clone() }, &to)], Refusal::Different),
        (vec![clear(CHAT, Some(u64::MAX))], Refusal::Different),
        // What the app would never plan.
        (
            vec![set(
                "System",
                &state("System").settings,
                &LogSettings { is_on: false, ..state("System").settings },
            )],
            Refusal::AlwaysOn,
        ),
        (vec![set(CHAT, &from, &LogSettings { max_bytes: 0, ..from.clone() })], Refusal::LogSize),
        (
            vec![set(
                CHAT,
                &from,
                &LogSettings { path: r"C:\Windows\System32\drivers\etc\hosts".into(), ..from.clone() },
            )],
            Refusal::LogPath(PathFlaw::NotALog),
        ),
        (
            vec![set(CHAT, &from, &LogSettings { path: r"\\server\share\Chat.evtx".into(), ..from.clone() })],
            Refusal::LogPath(PathFlaw::NotComplete),
        ),
    ];
    for (commands, refusal) in requests {
        let mut pc = Pc::new();
        assert_eq!(make(&mut pc, &commands), Answer::Refused(refusal.clone()), "{commands:?}");
        assert_eq!(check(&mut pc, &commands), Ok(Err(refusal)));
        assert!(pc.done.is_empty() && pc.questions.is_empty(), "{commands:?}");
    }
}

#[test]
fn only_listed_logs_and_copies_are_read() {
    let mut pc = Pc::new();
    for bad in [
        ToRead::Log(name("security")),
        ToRead::Log(name(r"file://C:\secret.evtx")),
        ToRead::Log(name("view:1")),
        ToRead::Cleared(r"..\copy.evtx".into()),
        ToRead::Cleared(r"C:\ProgramData\RustyWinAdmin\Cleared logs\copy.evtx".into()),
        ToRead::Cleared("COPY.evtx".into()),
        ToRead::Cleared("copy.evtx:stream".into()),
        ToRead::Cleared("".into()),
    ] {
        assert_eq!(read(&mut pc, &bad), Answer::Refused(Refusal::Gone), "{bad:?}");
    }
    assert!(pc.done.is_empty());
    for good in [ToRead::Log(name("Security")), ToRead::Cleared("copy.evtx".into())] {
        assert!(matches!(read(&mut pc, &good), Answer::Copied(_)));
    }
    pc.fails = "read";
    assert_eq!(failure(read(&mut pc, &ToRead::Log(name("Security")))).0, 0);
}

#[test]
fn who_can_read_a_log_can_read_its_copy() {
    const CLOSED: &str = "O:BAG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)";
    let of = |list: &str| copy_permissions(&format!("O:BAG:SYD:{list}"));
    // Security: administrators, and a group that can only read.
    assert_eq!(
        of("(A;;0xf0005;;;SY)(A;;0x5;;;BA)(A;;0x1;;;S-1-5-32-573)"),
        format!("{CLOSED}(A;;FR;;;SY)(A;;FR;;;BA)(A;;FR;;;S-1-5-32-573)")
    );
    assert_eq!(of("(A;;0x3;;;IU)(A;;0x2;;;WD)"), format!("{CLOSED}(A;;FR;;;IU)"), "writing is not reading");
    assert_eq!(of("(A;;7;;;BU)S:(ML;;NR;;;ME)"), format!("{CLOSED}(A;;FR;;;BU)"));
    for strange in [
        "",
        "(D;;0x1;;;AN)(A;;0x1;;;WD)",
        "(A;CIOI;0x1;;;WD)",
        "(A;;0x1;;;WD",
        "(A;;0x1;;;W)(D)",
        "(XA;;0x1;;;WD;(@User.x))",
        "(OA;;0x1;a;;WD)",
        "(A;;0xzz;;;WD)(X;;1;;;WD)",
    ] {
        assert!(of(strange).starts_with(CLOSED) && !of(strange).contains("WD"), "{strange}: {}", of(strange));
    }
    assert_eq!(copy_permissions("nonsense"), CLOSED);
}

#[test]
fn a_change_without_an_answer_is_understood_later() {
    let mut pc = Pc::new();
    let plan = pc.set(CHAT, |to| to.max_bytes = 64 * MB).unwrap();
    let clear = pc.plan(CHAT, Change::ClearLog).unwrap();
    let record = |plan: &Plan| Record {
        id: 1,
        time: time(),
        name: plan.name.clone(),
        commands: plan.commands.clone(),
        outcome: Outcome::Pending,
        undoes: None,
    };
    assert_eq!(record(&plan).reconcile(&Snapshot::default()), None, "not read yet");
    assert_eq!(record(&plan).reconcile(&pc.snapshot()), Some(Outcome::NotDone));
    assert_eq!(make(&mut pc, &plan.commands), Answer::Done);
    assert_eq!(record(&plan).reconcile(&pc.snapshot()), Some(Outcome::Done));
    assert_eq!(record(&clear).reconcile(&pc.snapshot()), Some(Outcome::Interrupted));
    let text = serde_json::to_string(&plan.commands).unwrap();
    assert_eq!(serde_json::from_str::<Vec<Command>>(&text).unwrap(), plan.commands);
}

#[test]
fn a_smaller_size_says_how_much_the_log_takes_now() {
    let unknown = "The oldest events can be lost, if the log is already larger than this.";
    for (bytes, warnings, note) in [
        (
            Some(4_263_936),
            vec!["This log already takes 4.1 MB, more than 2 MB: its oldest events can be lost."],
            None,
        ),
        (Some(MB + 69_632), vec![], Some("This log takes 1.1 MB now: all its events fit in the new size.")),
        // Full, with the 4 KB that Windows adds.
        (Some(2 * MB + 4096), vec![unknown], None),
        (None, vec![unknown], None),
    ] {
        let mut state = state(CHAT);
        state.file_bytes = bytes;
        let to = LogSettings { max_bytes: 2 * MB, ..state.settings.clone() };
        let entry = LogEntry { name: name(CHAT), state: Loadable::Ready(Some(state.clone())) };
        let snapshot = Snapshot { logs: vec![Arc::new(entry)], ..Default::default() };
        let plan = plan(&snapshot, &name(CHAT), &[Change::SetLog(to.clone())]).unwrap();
        assert_eq!(plan.warnings, warnings);
        let undo = "Undoing it puts back the size, not the events.";
        let notes: Vec<_> = note.into_iter().chain([undo, ASKED_AGAIN]).collect();
        assert_eq!(plan.notes, notes);
        // The program with administrator rights says the same.
        let question = question_about_settings(&name(CHAT), &state, &to);
        assert!(question.contains(warnings.first().copied().or(note).unwrap()), "{question}");
    }
}

#[test]
fn sizes_in_words() {
    assert_eq!([MB + 4096, 20 * MB, 1536 * 1024, 4 << 30].map(size), ["1 MB", "20 MB", "1.5 MB", "4 GB"]);
}
