use super::*;
use rsvc_core::{
    registry::{
        path::{KeyPath, Name},
        value::ValueSeen,
    },
    source::Problem,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc::RecvTimeoutError},
    time::Duration,
};

const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Call {
    IsForbidden,
    Key(KeyPath),
    Keys(KeyPath),
    Values(KeyPath, usize),
    Value(KeyPath, Name),
    Security(KeyPath),
    Effective(KeyPath, String),
}

#[derive(Default)]
struct State {
    forbidden: bool,
    calls: Vec<Call>,
    key_errors: HashMap<KeyPath, SourceError>,
    keys_errors: HashMap<KeyPath, SourceError>,
    values_errors: HashMap<KeyPath, SourceError>,
    value_errors: HashMap<(KeyPath, Name), SourceError>,
    /// When set, the next read call reports itself and waits for a signal before finishing.
    pause: Option<(Sender<Call>, Receiver<()>)>,
}

struct Fake {
    world: Arc<Mutex<State>>,
    /// Dropped when the worker thread exits, so tests can wait for it without sleeping.
    _done: Sender<()>,
}

impl Fake {
    fn record_and_wait(&self, call: Call) {
        let pause = {
            let mut state = self.world.lock().unwrap();
            state.calls.push(call.clone());
            state.pause.take()
        };
        if let Some((entered, release)) = pause {
            let _ = entered.send(call);
            let _ = release.recv();
        }
    }
}

impl RegistrySource for Fake {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError> {
        self.record_and_wait(Call::Key(key.clone()));
        if let Some(error) = self.world.lock().unwrap().key_errors.get(key) {
            return Err(error.clone());
        }
        Ok(empty_info())
    }

    fn keys(&mut self, key: &KeyPath) -> Result<Vec<Name>, SourceError> {
        self.record_and_wait(Call::Keys(key.clone()));
        if let Some(error) = self.world.lock().unwrap().keys_errors.get(key) {
            return Err(error.clone());
        }
        Ok(vec![Name::from("child")])
    }

    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError> {
        self.record_and_wait(Call::Values(key.clone(), most));
        if let Some(error) = self.world.lock().unwrap().values_errors.get(key) {
            return Err(error.clone());
        }
        Ok(Vec::new())
    }

    fn value(&mut self, key: &KeyPath, name: &Name) -> Result<ValueSeen, SourceError> {
        self.record_and_wait(Call::Value(key.clone(), name.clone()));
        let error = self
            .world
            .lock()
            .unwrap()
            .value_errors
            .get(&(key.clone(), name.clone()))
            .cloned()
            .unwrap_or(SourceError::NotFound);
        Err(error)
    }

    fn is_forbidden(&mut self) -> bool {
        let mut state = self.world.lock().unwrap();
        state.calls.push(Call::IsForbidden);
        state.forbidden
    }

    fn security(&mut self, key: &KeyPath) -> Result<Descriptor, SourceError> {
        self.record_and_wait(Call::Security(key.clone()));
        Ok(Descriptor::default())
    }

    fn effective(&mut self, key: &KeyPath, account: &str) -> Result<u32, SourceError> {
        self.record_and_wait(Call::Effective(key.clone(), account.to_owned()));
        Ok(0x20019)
    }
}

struct Test {
    world: Arc<Mutex<State>>,
    reader: Option<Reader>,
    answers: Receiver<Answer>,
    done: Receiver<()>,
}

impl Test {
    fn start(state: State) -> Self {
        let world = Arc::new(Mutex::new(state));
        let for_worker = world.clone();
        let (done_tx, done) = channel();
        let (answers_tx, answers) = channel();
        let reader = Reader::start(
            Box::new(move || Box::new(Fake { world: for_worker, _done: done_tx })),
            move |answer| {
                let _ = answers_tx.send(answer);
            },
        );
        Self { world, reader: Some(reader), answers, done }
    }

    fn ask(&self, ask: Ask) {
        self.reader.as_ref().expect("reader alive").ask(ask);
    }

    fn pause_next(&self) -> (Receiver<Call>, Sender<()>) {
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        self.world.lock().unwrap().pause = Some((entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    fn next(&self) -> Answer {
        self.answers.recv_timeout(PATIENCE).expect("an answer")
    }

    fn calls(&self) -> Vec<Call> {
        self.world.lock().unwrap().calls.clone()
    }
}

fn path(suffix: &str) -> KeyPath {
    KeyPath::parse(&format!(r"HKEY_LOCAL_MACHINE\{suffix}")).unwrap()
}

fn empty_info() -> KeyInfo {
    KeyInfo { keys: 0, values: 0, class: Name::from(""), written: 0, link: None, places: Vec::new() }
}

fn failed(code: u32) -> SourceError {
    SourceError::Failed(Problem { code, message: "Invented.".into() })
}

#[test]
fn waiting_orders_content_then_value_then_keys_then_arrows() {
    let mut waiting = Waiting::default();
    waiting.add(Ask::Arrows(vec![path("A1"), path("A2")]));
    waiting.add(Ask::Keys(path("K1")));
    waiting.add(Ask::Keys(path("K2")));
    waiting.add(Ask::Keys(path("K1")));
    waiting.add(Ask::Value(path("V1"), Name::from("old")));
    waiting.add(Ask::Value(path("V2"), Name::from("new")));
    waiting.add(Ask::Content(path("C1")));
    waiting.add(Ask::Content(path("C2")));

    assert_eq!(waiting.next(), Some(Job::Content(path("C2"))));
    assert_eq!(waiting.next(), Some(Job::Value(path("V2"), Name::from("new"))));
    assert_eq!(waiting.next(), Some(Job::Keys(path("K1"))));
    assert_eq!(waiting.next(), Some(Job::Keys(path("K2"))));
    assert_eq!(waiting.next(), Some(Job::Arrow(path("A1"))));
    assert_eq!(waiting.next(), Some(Job::Arrow(path("A2"))));
    assert_eq!(waiting.next(), None);

    // Once read, the same key can be asked again, and a new arrow list replaces the old one.
    waiting.add(Ask::Arrows(vec![path("A1"), path("A2")]));
    waiting.add(Ask::Arrows(vec![path("A3")]));
    waiting.add(Ask::Keys(path("K1")));
    assert_eq!(waiting.next(), Some(Job::Keys(path("K1"))));
    assert_eq!(waiting.next(), Some(Job::Arrow(path("A3"))));
    assert_eq!(waiting.next(), None);
}

#[test]
fn waiting_arrows_give_way_to_a_click() {
    let mut waiting = Waiting::default();
    waiting.add(Ask::Arrows(vec![path("A1"), path("A2"), path("A3")]));
    assert_eq!(waiting.next(), Some(Job::Arrow(path("A1"))));
    waiting.add(Ask::Content(path("Clicked")));
    assert_eq!(waiting.next(), Some(Job::Content(path("Clicked"))));
    assert_eq!(waiting.next(), Some(Job::Arrow(path("A2"))));
    waiting.add(Ask::Value(path("Clicked"), Name::from("Item")));
    waiting.add(Ask::Keys(path("Opened")));
    assert_eq!(waiting.next(), Some(Job::Value(path("Clicked"), Name::from("Item"))));
    assert_eq!(waiting.next(), Some(Job::Keys(path("Opened"))));
    assert_eq!(waiting.next(), Some(Job::Arrow(path("A3"))));
    assert_eq!(waiting.next(), None);
}

#[test]
fn waiting_forget_empties_everything() {
    let mut waiting = Waiting::default();
    waiting.add(Ask::Content(path("C")));
    waiting.add(Ask::Value(path("V"), Name::from("Item")));
    waiting.add(Ask::Keys(path("K")));
    waiting.add(Ask::Arrows(vec![path("A")]));
    waiting.add(Ask::Forget);
    assert_eq!(waiting.next(), None);

    waiting.add(Ask::Keys(path("K")));
    assert_eq!(waiting.next(), Some(Job::Keys(path("K"))));
    assert_eq!(waiting.next(), None);
}

#[test]
fn nothing_is_read_before_the_first_ask() {
    let mut test = Test::start(State::default());
    assert!(test.calls().is_empty());
    assert_eq!(test.answers.try_recv(), Err(TryRecvError::Empty));
    test.ask(Ask::Forget);
    test.ask(Ask::Arrows(Vec::new()));
    drop(test.reader.take());
    assert_eq!(test.done.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
    assert!(test.calls().is_empty());
    assert_eq!(test.answers.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
}

#[test]
fn order_and_replaced_content_is_never_read() {
    let test = Test::start(State::default());
    let (entered, release) = test.pause_next();
    test.ask(Ask::Keys(path("First")));
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), Call::Keys(path("First")));

    test.ask(Ask::Arrows(vec![path("A1"), path("A2")]));
    test.ask(Ask::Keys(path("K1")));
    test.ask(Ask::Keys(path("K2")));
    test.ask(Ask::Keys(path("K1")));
    test.ask(Ask::Value(path("V"), Name::from("old")));
    test.ask(Ask::Value(path("V"), Name::from("new")));
    test.ask(Ask::Content(path("C1")));
    test.ask(Ask::Content(path("C2")));
    release.send(()).unwrap();

    assert_eq!(test.next(), Answer::Keys(path("First"), Ok(vec![Name::from("child")])));
    assert_eq!(test.next(), Answer::Content(path("C2"), Ok(empty_info()), Ok(Vec::new())));
    assert_eq!(test.next(), Answer::Value(path("V"), Name::from("new"), Err(SourceError::NotFound)));
    assert_eq!(test.next(), Answer::Keys(path("K1"), Ok(vec![Name::from("child")])));
    assert_eq!(test.next(), Answer::Keys(path("K2"), Ok(vec![Name::from("child")])));
    assert_eq!(test.next(), Answer::Inside(path("A1"), Ok(empty_info())));
    assert_eq!(test.next(), Answer::Inside(path("A2"), Ok(empty_info())));

    assert_eq!(
        test.calls(),
        vec![
            Call::IsForbidden,
            Call::Keys(path("First")),
            Call::Key(path("C2")),
            Call::Values(path("C2"), LIST_VALUE_LIMIT),
            Call::Value(path("V"), Name::from("new")),
            Call::Keys(path("K1")),
            Call::Keys(path("K2")),
            Call::Key(path("A1")),
            Call::Key(path("A2")),
        ],
    );
    assert_eq!(LIST_VALUE_LIMIT, 1024);
}

#[test]
fn arrows_give_way_to_a_click() {
    let test = Test::start(State::default());
    let (entered, release) = test.pause_next();
    test.ask(Ask::Arrows(vec![path("A1"), path("A2"), path("A3")]));
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), Call::Key(path("A1")));

    test.ask(Ask::Content(path("Clicked")));
    release.send(()).unwrap();

    assert_eq!(test.next(), Answer::Inside(path("A1"), Ok(empty_info())));
    assert_eq!(test.next(), Answer::Content(path("Clicked"), Ok(empty_info()), Ok(Vec::new())));
    assert_eq!(test.next(), Answer::Inside(path("A2"), Ok(empty_info())));
    assert_eq!(test.next(), Answer::Inside(path("A3"), Ok(empty_info())));
}

#[test]
fn forget_empties_waiting_work_and_rechecks_forbidden() {
    let test = Test::start(State::default());
    let (entered, release) = test.pause_next();
    test.ask(Ask::Keys(path("First")));
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), Call::Keys(path("First")));

    test.ask(Ask::Content(path("C")));
    test.ask(Ask::Value(path("V"), Name::from("Item")));
    test.ask(Ask::Keys(path("K")));
    test.ask(Ask::Arrows(vec![path("A1"), path("A2")]));
    test.ask(Ask::Forget);
    release.send(()).unwrap();

    assert_eq!(test.next(), Answer::Keys(path("First"), Ok(vec![Name::from("child")])));

    test.ask(Ask::Keys(path("After")));
    assert_eq!(test.next(), Answer::Keys(path("After"), Ok(vec![Name::from("child")])));
    assert_eq!(
        test.calls(),
        vec![Call::IsForbidden, Call::Keys(path("First")), Call::IsForbidden, Call::Keys(path("After"))],
    );
}

#[test]
fn forbidden_reads_nothing_else_until_forget() {
    let test = Test::start(State { forbidden: true, ..State::default() });
    test.ask(Ask::Content(path("C")));
    assert_eq!(test.next(), Answer::Forbidden);
    test.ask(Ask::Keys(path("K")));
    assert_eq!(test.next(), Answer::Forbidden);
    test.ask(Ask::Arrows(vec![path("A1"), path("A2")]));
    assert_eq!(test.next(), Answer::Forbidden);
    assert_eq!(test.calls(), vec![Call::IsForbidden]);

    // After leaving the tab, the policy is checked again.
    test.world.lock().unwrap().forbidden = false;
    test.ask(Ask::Forget);
    test.ask(Ask::Keys(path("K")));
    assert_eq!(test.next(), Answer::Keys(path("K"), Ok(vec![Name::from("child")])));
    assert_eq!(test.calls(), vec![Call::IsForbidden, Call::IsForbidden, Call::Keys(path("K"))]);
}

#[test]
fn denied_and_failed_go_through_unchanged() {
    let denied = path("Denied");
    let broken = path("Broken");
    let v1 = Name::from("v1");
    let v2 = Name::from("v2");
    let state = State {
        key_errors: HashMap::from([(denied.clone(), SourceError::Denied), (broken.clone(), failed(1))]),
        keys_errors: HashMap::from([(denied.clone(), SourceError::Denied), (broken.clone(), failed(2))]),
        values_errors: HashMap::from([(denied.clone(), failed(3))]),
        value_errors: HashMap::from([
            ((denied.clone(), v1.clone()), SourceError::Denied),
            ((broken.clone(), v2.clone()), failed(4)),
        ]),
        ..State::default()
    };
    let test = Test::start(state);

    test.ask(Ask::Content(denied.clone()));
    assert_eq!(test.next(), Answer::Content(denied.clone(), Err(SourceError::Denied), Err(failed(3))));

    test.ask(Ask::Keys(denied.clone()));
    assert_eq!(test.next(), Answer::Keys(denied.clone(), Err(SourceError::Denied)));
    test.ask(Ask::Keys(broken.clone()));
    assert_eq!(test.next(), Answer::Keys(broken.clone(), Err(failed(2))));

    test.ask(Ask::Value(denied.clone(), v1.clone()));
    assert_eq!(test.next(), Answer::Value(denied.clone(), v1, Err(SourceError::Denied)));
    test.ask(Ask::Value(broken.clone(), v2.clone()));
    assert_eq!(test.next(), Answer::Value(broken.clone(), v2, Err(failed(4))));

    test.ask(Ask::Arrows(vec![denied.clone(), broken.clone()]));
    assert_eq!(test.next(), Answer::Inside(denied, Err(SourceError::Denied)));
    assert_eq!(test.next(), Answer::Inside(broken, Err(failed(1))));
}

#[test]
fn dropping_ends_the_thread_after_the_present_job() {
    let mut test = Test::start(State::default());
    let (entered, release) = test.pause_next();
    test.ask(Ask::Keys(path("Running")));
    assert_eq!(entered.recv_timeout(PATIENCE).unwrap(), Call::Keys(path("Running")));

    test.ask(Ask::Keys(path("Queued")));
    drop(test.reader.take());
    release.send(()).unwrap();

    assert_eq!(test.done.recv_timeout(PATIENCE), Err(RecvTimeoutError::Disconnected));
    assert_eq!(test.calls(), vec![Call::IsForbidden, Call::Keys(path("Running"))]);
}

#[test]
fn security_and_effective_yield_to_clicks_and_replace_older_requests() {
    let mut waiting = Waiting::default();
    waiting.add(Ask::Arrows(vec![path("A1")]));
    waiting.add(Ask::Effective(path("E1"), "old".into()));
    waiting.add(Ask::Effective(path("E2"), "new".into()));
    waiting.add(Ask::Security(path("S1")));
    waiting.add(Ask::Security(path("S2")));
    waiting.add(Ask::Content(path("Clicked")));

    assert_eq!(waiting.next(), Some(Job::Content(path("Clicked"))));
    assert_eq!(waiting.next(), Some(Job::Security(path("S2"))));
    assert_eq!(waiting.next(), Some(Job::Effective(path("E2"), "new".into())));
    assert_eq!(waiting.next(), Some(Job::Arrow(path("A1"))));
    assert_eq!(waiting.next(), None);

    let test = Test::start(State::default());
    test.ask(Ask::Security(path("Sec")));
    assert_eq!(test.next(), Answer::Security(path("Sec"), Ok(Descriptor::default())));
    test.ask(Ask::Effective(path("Sec"), "Users".into()));
    assert_eq!(test.next(), Answer::Effective(path("Sec"), "Users".into(), Ok(0x20019)));
}
