//! Changing and clearing a log, and reading one that Windows shows only to administrators. Nothing is made from here: the
//! window is asked for it, with a preview, and what came of it arrives with the snapshots of the engine.

use super::{EventLogs, words};
use crate::look;
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::Button,
    h_flex,
    menu::{PopupMenu, PopupMenuItem},
};
use gpui_kit::*;
use rsvc_core::{
    change::{Change, Command},
    event_filter::Query,
    log_change::{CLEARED_FOLDER, LogCopy, LogEntry, LogState, ReadCopy, ToRead, is_always_on},
    log_event::EventRead,
    logs::{LogKind, LogName, Place},
    model::{Access, Loadable, Snapshot},
    row::EntryId,
    task_event::EventKind,
    time::LocalTime,
};
use std::{collections::HashMap, sync::Arc};

/// What is asked of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogsEvent {
    /// To know what can be chosen about it.
    Know(LogName),
    /// Shows what the change would do. The number: how many dialogs under the preview close with it.
    Change(LogName, Change, usize),
    /// Has a copy made by the program with administrator rights.
    Read(ToRead),
    /// Opens the form of a new task that starts when an event like this happens.
    Wait(EventKind),
}

impl EventEmitter<LogsEvent> for EventLogs {}

/// What the snapshots of the engine said about the logs.
#[derive(Default)]
pub(super) struct FromEngine {
    logs: Vec<Arc<LogEntry>>,
    /// The last answers. A copy of before is still good while a new one is made, or if it cannot be made.
    asked: Vec<ReadCopy>,
    copies: HashMap<ToRead, (LogCopy, Option<LocalTime>)>,
    /// The program with administrator rights is already there: it can be asked without a prompt.
    is_administrator: bool,
    /// The last change that was seen.
    last: Option<u64>,
}

impl FromEngine {
    fn copy_of(&self, log: &LogName) -> Option<&(LogCopy, Option<LocalTime>)> {
        self.copies.get(&to_read(log)?)
    }

    pub(super) fn is_copy(&self, log: &LogName) -> bool {
        self.copy_of(log).is_some()
    }
}

/// What the empty list offers, under what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyOffer {
    pub label: &'static str,
    pub note: Option<String>,
    pub is_possible: bool,
    what: LogsEvent,
}

/// What to ask to read this place, if administrators can read it.
fn to_read(log: &LogName) -> Option<ToRead> {
    match log.place() {
        Place::Log(_) => Some(ToRead::Log(log.clone())),
        Place::View(_) => None,
        // Any other file is of the user, or of somebody who decided who can read it.
        Place::File(path) => {
            let (folder, name) = path.rsplit_once('\\')?;
            let is_ours = folder.to_lowercase().ends_with(&format!("\\{}", CLEARED_FOLDER.to_lowercase()));
            is_ours.then(|| ToRead::Cleared(name.into()))
        }
    }
}

/// A question written by hand names the log: in the copy that name is the one of the file.
fn on_copy(query: &Arc<Query>, log: &LogName, copy: &LogName) -> Arc<Query> {
    let Query::Xml(xml) = &**query else { return query.clone() };
    let escaped = |name: &str| {
        name.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;").replace('\'', "&apos;")
    };
    let (mut text, to) = (String::with_capacity(xml.len()), format!("\"{}\"", escaped(&copy.0)));
    let mut rest = xml.as_str();
    // Only as the value of a path: the name of the log can be in the conditions too.
    while let Some(at) = rest.find(['"', '\'']) {
        let quote = &rest[at..=at];
        let Some(length) = rest[at + 1..].find(quote) else { break };
        let (before, value) = (&rest[..at], &rest[at + 1..at + 1 + length]);
        let is_path = before.trim_end().strip_suffix('=').is_some_and(|before| {
            let before = before.trim_end().to_ascii_lowercase();
            before.strip_suffix("path").is_some_and(|before| before.ends_with(char::is_whitespace))
        });
        text.push_str(before);
        if is_path && value.trim().eq_ignore_ascii_case(&log.0) {
            text.push_str(&to);
        } else {
            text.push_str(&rest[at..at + length + 2]);
        }
        rest = &rest[at + length + 2..];
    }
    text.push_str(rest);
    Arc::new(Query::Xml(text))
}

impl EventLogs {
    /// Called for every snapshot, also while another tab is shown.
    pub fn on_snapshot(&mut self, snapshot: &Snapshot, cx: &mut Context<Self>) {
        self.engine.is_administrator = matches!(snapshot.own.access(), Access::Administrator { .. });
        if self.engine.logs != snapshot.logs {
            self.engine.logs = snapshot.logs.clone();
            self.fill_form(cx);
            cx.notify();
        }
        if self.engine.asked != snapshot.read_logs {
            let before = std::mem::replace(&mut self.engine.asked, snapshot.read_logs.clone());
            for read in &snapshot.read_logs {
                if let Loadable::Ready(copy) = &read.copy
                    && !before.contains(read)
                {
                    self.engine.copies.insert(read.what.clone(), (copy.clone(), read.time));
                    if let Some(log) =
                        self.open_log.clone().filter(|log| to_read(log).as_ref() == Some(&read.what))
                    {
                        self.open(log, true, cx);
                    }
                }
            }
            cx.notify();
        }
        let changes = &snapshot.changes;
        if self.engine.last != changes.last {
            self.engine.last = changes.last;
            let record = changes.history.records.iter().rev().find(|record| Some(record.id) == changes.last);
            for command in record.iter().flat_map(|record| &record.commands) {
                if let EntryId::Log(log) = command.entry() {
                    self.on_log_changed(&log, matches!(command, Command::ClearLog { .. }), cx);
                }
            }
        }
    }

    /// What was asked was made, or was tried.
    fn on_log_changed(&mut self, log: &LogName, is_cleared: bool, cx: &mut Context<Self>) {
        if !self.loaded {
            return;
        }
        self.refresh_info(log);
        let is_open = self.open_log.as_ref() == Some(log);
        if is_open && self.read_again(cx) {
            return;
        }
        if is_cleared && let Some(what) = to_read(log) {
            // It would show events that are no longer in the log.
            self.engine.copies.remove(&what);
        }
        if is_open {
            self.open(log.clone(), true, cx);
        }
    }

    pub(super) fn state_of(&self, log: &LogName) -> Option<&LogState> {
        self.engine.logs.iter().find(|entry| entry.name == *log)?.state.ready()?.as_ref()
    }

    /// Why nothing can be chosen about it, if the answer has arrived.
    pub(super) fn trouble_of(&self, log: &LogName) -> Option<String> {
        let entry = self.engine.logs.iter().find(|entry| entry.name == *log)?;
        match &entry.state {
            Loadable::Pending | Loadable::Ready(Some(_)) => None,
            Loadable::Ready(None) => Some(words::LOG_GONE.into()),
            state => Some(crate::text::loadable(state, |_| String::new())),
        }
    }

    fn asked(&self, what: &ToRead) -> Option<&ReadCopy> {
        self.engine.asked.iter().find(|read| read.what == *what)
    }

    fn copy_of(&self, log: &LogName) -> Option<&(LogCopy, Option<LocalTime>)> {
        self.engine.copy_of(log)
    }

    /// Where its events are really read, how, and with which question.
    pub(super) fn source_of(
        &self,
        log: &LogName,
        kind: LogKind,
        query: Option<Arc<Query>>,
    ) -> (LogName, LogKind, Option<Arc<Query>>) {
        match self.copy_of(log) {
            Some((copy, _)) => {
                let file = LogName::file(&copy.file);
                let query = query.map(|query| on_copy(&query, log, &file));
                // A saved log can always be read from the newest event.
                (file, LogKind::Operational, query)
            }
            None => (log.clone(), kind, query),
        }
    }

    pub(super) fn is_copy(&self, log: &LogName) -> bool {
        self.engine.is_copy(log)
    }

    /// F5 on a copy: a new one, if nobody has to be asked for it. Whether it was asked.
    pub(super) fn read_again(&mut self, cx: &mut Context<Self>) -> bool {
        let what = self.open_log.as_ref().filter(|log| self.is_copy(log)).and_then(to_read);
        let what = what.filter(|_| self.engine.is_administrator);
        what.map(|what| cx.emit(LogsEvent::Read(what))).is_some()
    }

    /// Opens the copy of a log that was cleared.
    pub fn show_copy(&mut self, file: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_place(LogName::file(file), cx);
        self.rebuild_tree(cx);
        self.focus_table(window, cx);
    }

    /// What a task would wait for, to start when an event like the open one happens. An error says why there can be none.
    pub(super) fn to_wait_for(&self) -> Result<EventKind, &'static str> {
        let (Some(open), Some(line)) = (&self.open_log, &self.lead) else {
            return Err(words::TASK_AFTER_READING);
        };
        let log = match open.place() {
            Place::Log(log) => log,
            // Those cleared here are of this PC.
            Place::File(_) if to_read(open).is_none() => return Err(words::TASK_NOT_OF_FILE),
            // The event says its own. While it is read, the one of before is still on the screen.
            Place::File(_) | Place::View(_) => match &self.lead_read {
                Some((number, EventRead::Ready(event))) if *number == line.number => &event.log,
                _ => return Err(words::TASK_AFTER_READING),
            },
        };
        let kind = self.infos.get(&LogName(log.into())).and_then(Loadable::ready).map(|info| info.kind);
        if kind.is_some_and(LogKind::is_direct) {
            return Err(words::TASK_NOT_OF_DIRECT);
        }
        // Without a number it would be any event.
        let id = u16::try_from(line.id).map_err(|_| words::TASK_NOT_POSSIBLE)?;
        let event = EventKind::new(log, &line.source, Some(id));
        if event.text().is_ok() { Ok(event) } else { Err(words::TASK_NOT_POSSIBLE) }
    }

    pub(super) fn ask_task(&mut self, cx: &mut Context<Self>) {
        if let Ok(event) = self.to_wait_for() {
            cx.emit(LogsEvent::Wait(event));
        }
    }

    pub(super) fn ask_change(&mut self, log: LogName, change: Change, below: usize, cx: &mut Context<Self>) {
        cx.emit(LogsEvent::Change(log, change, below));
    }

    pub(super) fn empty_offer(&self) -> Option<EmptyOffer> {
        let log = self.open_log.as_ref()?;
        if matches!(&self.reading, super::Reading::Failed(rsvc_core::source::SourceError::Denied)) {
            let what = to_read(log)?;
            let asked = self.asked(&what).map(|read| &read.copy);
            let is_possible = !asked.is_some_and(Loadable::is_pending);
            let note = match asked {
                Some(Loadable::Pending) => words::WAITING_FOR_COPY.into(),
                Some(Loadable::Denied) => words::NO_PERMISSION_GIVEN.into(),
                Some(Loadable::Failed(problem)) => words::copy_failed(problem),
                Some(Loadable::Ready(_)) | None => words::ABOUT_COPY.into(),
            };
            let what = LogsEvent::Read(what);
            return Some(EmptyOffer {
                label: words::SHOW_AS_ADMINISTRATOR,
                note: Some(note),
                is_possible,
                what,
            });
        }
        let is_off = matches!(
            self.empty_state(),
            words::EmptyState::EmptyOff | words::EmptyState::NoMatchOff | words::EmptyState::NoHistory
        );
        (is_off && log.is_log()).then(|| EmptyOffer {
            label: words::TURN_ON,
            note: None,
            is_possible: true,
            what: LogsEvent::Change(log.clone(), Change::TurnOn, 0),
        })
    }

    pub(super) fn accept(&mut self, offer: &EmptyOffer, cx: &mut Context<Self>) {
        cx.emit(offer.what.clone());
    }

    /// Above the events of a copy: of when it is, and why there is no new one.
    pub(super) fn render_copy_note(&self, cx: &mut Context<Self>) -> Option<Div> {
        let log = self.open_log.as_ref()?;
        let (copy, time) = self.copy_of(log)?;
        let what = to_read(log)?;
        let asked = self.asked(&what).map(|read| &read.copy);
        let is_pending = asked.is_some_and(Loadable::is_pending);
        let mut note = words::copy_note(copy.events, *time);
        match asked {
            Some(Loadable::Denied) => note = format!("{note} {}", words::NO_NEW_COPY),
            Some(Loadable::Failed(problem)) => note = format!("{note} {}", words::copy_failed(problem)),
            _ => {}
        }
        // What is in the copy of a cleared log does not change.
        let again = matches!(what, ToRead::Log(_)).then(|| {
            Button::new("copy-again")
                .debug_selector(|| "copy-again".into())
                .outline()
                .small()
                .label(if is_pending { words::MAKING_COPY } else { words::COPY_AGAIN })
                .accessibility_label(words::COPY_AGAIN)
                .disabled(is_pending)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(LogsEvent::Read(what.clone()))))
        });
        let warns = asked.is_some_and(Loadable::is_unreadable);
        Some(
            h_flex()
                .px_3()
                .pt_2()
                .gap_2()
                .debug_selector(|| "copy-note".into())
                .child(div().flex_1().min_w_0().child(look::notice("copy-note", note, warns, cx)))
                .children(again),
        )
    }

    /// Next to what says that the open log is off.
    pub(super) fn render_turn_on(&self, cx: &mut Context<Self>) -> Option<Button> {
        let log = self.open_log.clone().filter(LogName::is_log)?;
        Some(
            Button::new("turn-on-log")
                .debug_selector(|| "turn-on-log".into())
                .outline()
                .small()
                .label(words::TURN_ON)
                .accessibility_label(words::TURN_ON)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask_change(log.clone(), Change::TurnOn, 0, cx);
                })),
        )
    }
}

/// What can be done with a log, in its menu in the tree. `is_on`: `None` if it is not known.
pub(super) fn fill_menu(
    menu: PopupMenu,
    log: &LogName,
    is_on: Option<bool>,
    view: &WeakEntity<EventLogs>,
) -> PopupMenu {
    let line = |label: &'static str, change: Change| {
        let (log, view) = (log.clone(), view.clone());
        let is_possible = is_offered(&log, &change);
        let item = PopupMenuItem::new(label).icon(crate::icons::change(&change)).disabled(!is_possible);
        item.on_click(move |_, _, cx| {
            view.update(cx, |this, cx| this.ask_change(log.clone(), change.clone(), 0, cx)).ok();
        })
    };
    let menu = match is_on {
        Some(true) => menu.item(line(words::TURN_OFF, Change::TurnOff)),
        Some(false) => menu.item(line(words::TURN_ON, Change::TurnOn)),
        None => menu,
    };
    menu.item(line(words::CLEAR_LOG, Change::ClearLog)).separator()
}

/// Not what Windows would refuse whoever asks.
fn is_offered(log: &LogName, change: &Change) -> bool {
    !(matches!(change, Change::TurnOff) && is_always_on(log))
}

#[cfg(test)]
mod tests {
    use super::{Change, LogName, Query, ToRead, is_offered, on_copy, to_read};
    use std::sync::Arc;

    #[test]
    fn only_the_logs_and_the_copies_of_the_cleared_ones_are_asked_to_administrators() {
        let security = LogName("Security".into());
        assert_eq!(to_read(&security), Some(ToRead::Log(security.clone())));
        let cleared = LogName::file(r"C:\ProgramData\rustywinadmin\Cleared logs\Chat 2026-12-31 14.05.evtx");
        assert_eq!(to_read(&cleared), Some(ToRead::Cleared("Chat 2026-12-31 14.05.evtx".into())));
        for other in [LogName::file(r"C:\Cleared logs\a.evtx"), LogName::file("a.evtx"), LogName::view("1")] {
            assert_eq!(to_read(&other), None, "{other}");
        }
    }

    #[test]
    fn a_log_that_windows_keeps_on_cannot_be_turned_off_from_the_menu() {
        let (system, chat) = (LogName("System".into()), LogName("Example-Chat/Operational".into()));
        assert!(!is_offered(&system, &Change::TurnOff));
        assert!(is_offered(&system, &Change::ClearLog) && is_offered(&chat, &Change::TurnOff));
    }

    #[test]
    fn a_question_written_by_hand_is_asked_to_the_copy() {
        let (log, copy) = (LogName("Security".into()), LogName::file(r"C:\R&D\it's.evtx"));
        let on = |xml: &str| match &*on_copy(&Arc::new(Query::Xml(xml.into())), &log, &copy) {
            Query::Xml(xml) => xml.clone(),
            Query::Fields(_) => unreachable!(),
        };
        let file = r#""file://C:\R&amp;D\it&apos;s.evtx""#;
        assert_eq!(
            on(
                r#"<Query Path="security"><Select Path = 'Security'>*[Data="Security" or @OldPath="Security"]</Select>"#
            ),
            format!(
                r#"<Query Path={file}><Select Path = {file}>*[Data="Security" or @OldPath="Security"]</Select>"#
            )
        );
        for same in ["*", r#"<Select Path="System">it's</Select>"#, r#"Path="Security"#, ""] {
            assert_eq!(on(same), same);
        }
    }
}
