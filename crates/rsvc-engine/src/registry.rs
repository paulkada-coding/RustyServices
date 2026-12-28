//! Reads the registry in a thread of its own, apart from the snapshots of [`Engine`](crate::Engine).
//!
//! Nothing is read before the first request, and there is no timer. Before each read the worker takes every
//! request that arrived and chooses what the user is waiting for first.

use rsvc_core::{
    registry::{
        KeyInfo, RegistrySource,
        path::{KeyPath, Name},
        security::Descriptor,
        value::ValueSeen,
    },
    source::SourceError,
};
use std::{
    collections::{HashSet, VecDeque},
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
};

/// At most this many bytes of each value are read for the list. Selecting a value reads all of it.
pub const LIST_VALUE_LIMIT: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The keys inside it.
    Keys(KeyPath),
    /// What the right side shows: replaces the previous one that has not been read yet.
    Content(KeyPath),
    /// All the data of the selected value: replaces the previous one.
    Value(KeyPath, Name),
    /// The keys on the screen whose arrow is not known: replaces the previous list.
    Arrows(Vec<KeyPath>),
    /// Owner, group, and DACL of one key: replaces the previous pending security request.
    Security(KeyPath),
    /// Effective access mask for one account on one key: replaces the previous pending request.
    Effective(KeyPath, String),
    /// The tab was left: what is waiting is not needed any more.
    Forget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// `regedit` is forbidden by an administrator: nothing else is read, and this is the answer to
    /// everything.
    Forbidden,
    Keys(KeyPath, Result<Vec<Name>, SourceError>),
    Content(KeyPath, Result<KeyInfo, SourceError>, Result<Vec<ValueSeen>, SourceError>),
    Value(KeyPath, Name, Result<ValueSeen, SourceError>),
    Inside(KeyPath, Result<KeyInfo, SourceError>),
    Security(KeyPath, Result<Descriptor, SourceError>),
    Effective(KeyPath, String, Result<u32, SourceError>),
}

/// Reads the registry on one thread until it is dropped.
pub struct Reader {
    asks: Sender<Ask>,
}

impl Reader {
    /// `answer` is called from the worker thread and must not block.
    pub fn start(
        source: Box<dyn FnOnce() -> Box<dyn RegistrySource> + Send>,
        answer: impl FnMut(Answer) + Send + 'static,
    ) -> Self {
        let (asks, inbox) = channel();
        crate::spawn("registry", move || run(source, answer, inbox));
        Self { asks }
    }

    pub fn ask(&self, ask: Ask) {
        // It fails only if the worker thread is gone, and then nobody can answer.
        let _ = self.asks.send(ask);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Job {
    Content(KeyPath),
    Value(KeyPath, Name),
    Keys(KeyPath),
    Security(KeyPath),
    Effective(KeyPath, String),
    Arrow(KeyPath),
}

/// What has been asked and not read yet, in the order the user feels it.
#[derive(Default)]
struct Waiting {
    content: Option<KeyPath>,
    value: Option<(KeyPath, Name)>,
    keys: VecDeque<KeyPath>,
    keys_seen: HashSet<KeyPath>,
    security: Option<KeyPath>,
    effective: Option<(KeyPath, String)>,
    arrows: VecDeque<KeyPath>,
}

impl Waiting {
    fn add(&mut self, ask: Ask) {
        match ask {
            Ask::Content(key) => self.content = Some(key),
            Ask::Value(key, name) => self.value = Some((key, name)),
            Ask::Keys(key) => {
                if self.keys_seen.insert(key.clone()) {
                    self.keys.push_back(key);
                }
            }
            Ask::Arrows(keys) => self.arrows = keys.into(),
            Ask::Security(key) => self.security = Some(key),
            Ask::Effective(key, account) => self.effective = Some((key, account)),
            Ask::Forget => self.clear(),
        }
    }

    /// Clicks and expansions run ahead of security/domain lookups and background arrows.
    fn next(&mut self) -> Option<Job> {
        if let Some(key) = self.content.take() {
            return Some(Job::Content(key));
        }
        if let Some((key, name)) = self.value.take() {
            return Some(Job::Value(key, name));
        }
        if let Some(key) = self.keys.pop_front() {
            self.keys_seen.remove(&key);
            return Some(Job::Keys(key));
        }
        if let Some(key) = self.security.take() {
            return Some(Job::Security(key));
        }
        if let Some((key, account)) = self.effective.take() {
            return Some(Job::Effective(key, account));
        }
        self.arrows.pop_front().map(Job::Arrow)
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

fn run(
    source: Box<dyn FnOnce() -> Box<dyn RegistrySource> + Send>,
    mut answer: impl FnMut(Answer),
    inbox: Receiver<Ask>,
) {
    let mut make_source = Some(source);
    let mut source: Option<Box<dyn RegistrySource>> = None;
    let mut waiting = Waiting::default();
    let mut forbidden: Option<bool> = None;

    loop {
        loop {
            match inbox.try_recv() {
                Ok(ask) => record(ask, &mut waiting, &mut forbidden),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }

        let Some(job) = waiting.next() else {
            let Ok(ask) = inbox.recv() else { return };
            record(ask, &mut waiting, &mut forbidden);
            continue;
        };

        if source.is_none() {
            let Some(make) = make_source.take() else { return };
            source = Some(make());
        }
        let Some(source) = source.as_deref_mut() else { return };

        if *forbidden.get_or_insert_with(|| source.is_forbidden()) {
            waiting.clear();
            answer(Answer::Forbidden);
            continue;
        }

        let reply = match job {
            Job::Content(key) => {
                let info = source.key(&key);
                let values = source.values(&key, LIST_VALUE_LIMIT);
                Answer::Content(key, info, values)
            }
            Job::Value(key, name) => {
                let value = source.value(&key, &name);
                Answer::Value(key, name, value)
            }
            Job::Keys(key) => {
                let keys = source.keys(&key);
                Answer::Keys(key, keys)
            }
            Job::Security(key) => {
                let security = source.security(&key);
                Answer::Security(key, security)
            }
            Job::Effective(key, account) => {
                let rights = source.effective(&key, &account);
                Answer::Effective(key, account, rights)
            }
            Job::Arrow(key) => {
                let info = source.key(&key);
                Answer::Inside(key, info)
            }
        };
        answer(reply);
    }
}

fn record(ask: Ask, waiting: &mut Waiting, forbidden: &mut Option<bool>) {
    if matches!(ask, Ask::Forget) {
        *forbidden = None;
    }
    waiting.add(ask);
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
