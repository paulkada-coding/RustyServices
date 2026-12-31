use crate::Executor;
use rsvc_core::{
    log_change,
    protocol::{self, Order},
    source::{LogControl, ServiceControl, StartupControl, TaskControl},
};
use std::{
    io::{self, Read, Write},
    sync::Mutex,
    time::{Duration, Instant},
};

/// When the last request was completed. `None` while one is being executed.
pub struct Activity(Mutex<Option<Instant>>);

impl Default for Activity {
    fn default() -> Self {
        Self(Mutex::new(Some(Instant::now())))
    }
}

impl Activity {
    /// No request can begin during `then`: ending the program there cannot cut a change in half.
    pub fn if_idle_for(&self, time: Duration, then: impl FnOnce()) {
        let idle_since = self.0.lock().unwrap();
        if idle_since.is_some_and(|since| since.elapsed() >= time) {
            then();
        }
    }

    fn set(&self, idle_since: Option<Instant>) {
        *self.0.lock().unwrap() = idle_since;
    }
}

/// Answers one request at a time, until the app goes away or says something that is not a request. A change that was
/// started is always completed, even if nobody is there to hear the answer.
pub fn serve<S: ServiceControl, T: TaskControl, A: StartupControl, L: LogControl>(
    stream: &mut (impl Read + Write),
    executor: &mut Executor<S, T, A, L>,
    activity: &Activity,
) -> io::Result<()> {
    protocol::greet(stream)?;
    loop {
        let order: Order = protocol::receive(stream)?;
        activity.set(None);
        let answer = match &order {
            Order::Change { commands } => executor.execute(commands),
            Order::Read(what) => log_change::read(&mut executor.logs, what),
        };
        activity.set(Some(Instant::now()));
        protocol::send(stream, &answer)?;
    }
}
