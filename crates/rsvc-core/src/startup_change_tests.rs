use super::*;
use crate::{
    history::{Outcome, Record},
    model::{Progress, Provenance},
    startup::FILE_NOT_FOUND,
    time::LocalTime,
};

const OFF: StartupState = StartupState::Off { since: None };

fn entry(place: StartupPlace, state: StartupState) -> StartupEntry {
    StartupEntry {
        id: StartupId { place, name: "Example".into() },
        title: "Example Chat".into(),
        runs: Loadable::Ready(r"C:\chat.exe".into()),
        state: Loadable::Ready(state),
        provenance: Loadable::Pending,
    }
}

fn snapshot(entry: &StartupEntry) -> Snapshot {
    let startup_progress = Progress { listed: true, ..Default::default() };
    Snapshot { startup: vec![Arc::new(entry.clone())], startup_progress, ..Default::default() }
}

fn planned(entry: &StartupEntry, change: Change) -> Result<Plan, Refusal> {
    change::plan(&snapshot(entry), &EntryId::Startup(entry.id.clone()), &[change])
}

/// The only entry of an invented PC.
struct Pc {
    entry: Result<StartupEntry, SourceError>,
    fails: bool,
    ignores_changes: bool,
    done: Vec<bool>,
}

impl Pc {
    fn new(entry: StartupEntry) -> Self {
        Self { entry: Ok(entry), fails: false, ignores_changes: false, done: Vec::new() }
    }
}

impl StartupControl for Pc {
    fn entry(&mut self, id: &StartupId) -> Result<StartupEntry, SourceError> {
        let entry = self.entry.clone()?;
        if entry.id == *id { Ok(entry) } else { Err(SourceError::NotFound) }
    }

    fn set(&mut self, _: &StartupId, on: bool) -> Result<(), SourceError> {
        self.done.push(on);
        if self.fails {
            return Err(SourceError::Denied);
        }
        if !self.ignores_changes {
            let state = if on { StartupState::On } else { OFF };
            self.entry.as_mut().unwrap().state = Loadable::Ready(state);
        }
        Ok(())
    }
}

#[test]
fn only_what_makes_sense_is_offered() {
    use StartupPlace::*;
    for place in StartupPlace::ALL {
        let offered = |state| {
            let entry = entry(place, state);
            change::offers(&snapshot(&entry), &EntryId::Startup(entry.id.clone()))
        };
        let refused = |refusal| Offers { refused: vec![refusal], ..Default::default() };
        let possible = |change| Offers { possible: vec![change], ..Default::default() };
        match place {
            UserOnce | PcOnce | PcOnce32 => {
                assert_eq!(offered(StartupState::On), refused(Refusal::OnlyOnce))
            }
            UserPolicy | PcPolicy => {
                assert_eq!(offered(StartupState::OnByPolicy), refused(Refusal::ByPolicy))
            }
            _ => {
                assert_eq!(offered(StartupState::On), possible(Change::TurnOff));
                assert_eq!(offered(OFF), possible(Change::TurnOn));
                assert_eq!(offered(StartupState::OffByPolicy), refused(Refusal::ByPolicy));
                assert_eq!(offered(StartupState::Unknown), refused(Refusal::NotKnown));
            }
        }
    }
}

#[test]
fn an_entry_that_is_not_there() {
    let entry = entry(StartupPlace::UserRun, StartupState::On);
    let id = EntryId::Startup(entry.id.clone());
    let nothing = Snapshot::default();
    assert_eq!(change::plan(&nothing, &id, &[Change::TurnOff]), Err(Refusal::StillReading));
    let listed = Progress { listed: true, ..Default::default() };
    let nothing = Snapshot { startup_progress: listed, ..Default::default() };
    assert_eq!(change::plan(&nothing, &id, &[Change::TurnOff]), Err(Refusal::Gone));
}

#[test]
fn what_the_preview_says() {
    let mut example = entry(StartupPlace::UserRun, OFF);
    let plan = planned(&example, Change::TurnOn).unwrap();
    assert_eq!((plan.title().as_str(), plan.confirm().as_str()), ("Turn on “Example Chat”?", "Turn on"));
    assert_eq!(plan.effects[0].names, [r"C:\chat.exe".into()]);
    assert!(plan.warnings.is_empty());

    example.provenance = Loadable::Failed(Problem { code: FILE_NOT_FOUND, message: "".into() });
    assert!(planned(&example, Change::TurnOn).unwrap().warnings[0].contains("does not exist"));
    let made_by = |origin| Loadable::Ready(Provenance { origin, file: "".into() });
    example.provenance = made_by(Origin::Unsigned);
    assert!(planned(&example, Change::TurnOn).unwrap().warnings[0].contains("no valid signature"));
    example.runs = Loadable::Denied;
    assert!(planned(&example, Change::TurnOn).unwrap().warnings[0].contains("not known"));

    let mut example = entry(StartupPlace::PcRun, StartupState::On);
    example.provenance = made_by(Origin::Windows);
    let plan = planned(&example, Change::TurnOff).unwrap();
    assert!(plan.warnings[0].contains("part of Windows"));
    assert!(plan.notes.iter().any(|note| note.contains("everyone")));
    assert_eq!(planned(&example, Change::TurnOn), Err(Refusal::NothingToDo));
}

#[test]
fn a_change_and_its_undo() {
    for (from, to) in [(StartupState::On, Change::TurnOff), (OFF, Change::TurnOn)] {
        let mut pc = Pc::new(entry(StartupPlace::UserRun, from));
        let commands = planned(&entry(StartupPlace::UserRun, from), to).unwrap().commands;
        assert_eq!(make(&mut pc, Side::App, &commands), Answer::Done);
        let after = snapshot(pc.entry.as_ref().unwrap());
        assert_eq!(change::is_in_place(&after, &commands[0]), Some(true));
        assert!(change::is_undoable(&commands[0]));

        let undo = change::undo(&after, &commands).unwrap().unwrap();
        assert_eq!(make(&mut pc, Side::App, &undo.commands), Answer::Done);
        let before = snapshot(pc.entry.as_ref().unwrap());
        assert_eq!(before.startup[0].state, Loadable::Ready(from));
        assert_eq!(change::undo(&before, &commands), Err(Refusal::NothingToDo));
    }
}

#[test]
fn an_unreadable_shortcut_can_be_turned_off_too() {
    let mut broken = entry(StartupPlace::UserFolder, StartupState::On);
    broken.runs = Loadable::Denied;
    let commands = planned(&broken, Change::TurnOff).unwrap().commands;
    let mut pc = Pc::new(broken);
    assert_eq!(make(&mut pc, Side::App, &commands), Answer::Done);
}

#[test]
fn what_the_app_would_not_ask_is_refused() {
    let user = entry(StartupPlace::UserRun, StartupState::On);
    let everyone = entry(StartupPlace::PcRun, StartupState::On);
    let set = |entry: &StartupEntry, runs: &str, from, to| Command::SetStartup {
        id: entry.id.clone(),
        runs: Some(runs.into()),
        from,
        to,
    };
    let good = set(&everyone, r"C:\chat.exe", true, false);
    let other = Command::SetStartup {
        id: StartupId { place: StartupPlace::PcRun, name: "EXAMPLE".into() },
        runs: None,
        from: true,
        to: false,
    };
    let requests = [
        (&everyone, vec![], Refusal::Invalid),
        (&everyone, vec![good.clone(), good.clone()], Refusal::Invalid),
        (&user, vec![set(&user, r"C:\chat.exe", true, false)], Refusal::Invalid),
        (&everyone, vec![other], Refusal::Gone),
        (&everyone, vec![set(&everyone, r"C:\other.exe", true, false)], Refusal::Different),
        (&everyone, vec![set(&everyone, r"C:\chat.exe", false, false)], Refusal::Different),
        (&everyone, vec![set(&everyone, r"C:\chat.exe", false, true)], Refusal::NothingToDo),
    ];
    for (entry, commands, refusal) in requests {
        let mut pc = Pc::new(entry.clone());
        assert_eq!(make(&mut pc, Side::Helper, &commands), Answer::Refused(refusal), "{commands:?}");
        assert!(pc.done.is_empty());
    }
    assert_eq!(make(&mut Pc::new(everyone), Side::Helper, &[good]), Answer::Done);
}

#[test]
fn a_change_that_does_not_work_is_not_done() {
    let entry = entry(StartupPlace::UserRun, StartupState::On);
    let commands = planned(&entry, Change::TurnOff).unwrap().commands;
    let mut pc = Pc::new(entry.clone());
    pc.ignores_changes = true;
    assert!(matches!(make(&mut pc, Side::App, &commands), Answer::Failed { done: 0, .. }));
    let mut pc = Pc::new(entry.clone());
    pc.fails = true;
    assert!(matches!(make(&mut pc, Side::App, &commands), Answer::Failed { done: 0, .. }));
    let mut pc = Pc::new(entry);
    pc.entry = Err(SourceError::Denied);
    assert!(matches!(make(&mut pc, Side::App, &commands), Answer::Failed { done: 0, .. }));
    assert!(pc.done.is_empty(), "nothing is written without reading first");
}

#[test]
fn what_a_crash_left_without_an_answer() {
    let before = entry(StartupPlace::UserRun, StartupState::On);
    let time = LocalTime { year: 2026, month: 12, day: 26, hour: 12, minute: 0 };
    let commands = planned(&before, Change::TurnOff).unwrap().commands;
    let record = Record {
        id: 1,
        time,
        name: "Example Chat".into(),
        commands,
        outcome: Outcome::Pending,
        undoes: None,
    };
    assert_eq!(record.reconcile(&Snapshot::default()), None, "it is still being read");
    assert_eq!(record.reconcile(&snapshot(&before)), Some(Outcome::NotDone));
    assert_eq!(record.reconcile(&snapshot(&entry(StartupPlace::UserRun, OFF))), Some(Outcome::Done));
    let line = crate::history::line(&record);
    assert!(line.contains(r#""place":"user_run""#), "{line}");
    assert_eq!(serde_json::from_str::<Record>(&line).unwrap(), record);
}
