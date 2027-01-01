//! The part of the form about a start with an event: which events, by their log, source and number, or with a whole question in XML.

use super::{Choices, StartForm, TaskEditor, TextBox, block, check, choices, put_in_start};
use crate::{
    properties::{choice_menu, hint, line},
    text,
};
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{IndentInline, InputEvent, OutdentInline, Textarea, TextareaState},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    task_draft::Flaw,
    task_event::{EventKind, EventQuestion, Subject},
};

/// What is written about the events, complete or not.
#[derive(Clone, Debug)]
pub(super) struct EventForm {
    /// The whole question is used, and not the fields.
    pub is_written: bool,
    pub log: String,
    pub source: String,
    /// Empty: any.
    pub id: String,
    /// What the events of this start were about when the form opened. It can only be taken away.
    about: Option<Subject>,
    pub only_about: bool,
    pub question: String,
    /// It stays also if this app would not write it.
    first: Option<String>,
}

/// The log of Windows itself: the most useful one, and not every program can write in it.
const USUAL_LOG: &str = "System";

impl EventForm {
    pub fn new(question: Option<&EventQuestion>) -> Self {
        let mut form = Self {
            is_written: false,
            log: USUAL_LOG.into(),
            source: String::new(),
            id: String::new(),
            about: None,
            only_about: false,
            question: String::new(),
            first: None,
        };
        match question {
            Some(EventQuestion::Kind(kind)) => form.fill(kind.clone()),
            Some(EventQuestion::Written(question)) => {
                (form.is_written, form.question) = (true, question.clone());
                form.first = Some(question.clone());
            }
            None => {}
        }
        form
    }

    fn fill(&mut self, kind: EventKind) {
        (self.log, self.source) = (kind.log, kind.source);
        self.id = kind.id.map(|id| id.to_string()).unwrap_or_default();
        (self.only_about, self.about) = (kind.about.is_some(), kind.about);
    }

    fn kind(&self) -> Result<EventKind, Flaw> {
        let id = match self.id.trim() {
            "" => None,
            id => Some(id.parse().map_err(|_| Flaw::WrongNumber)?),
        };
        let about = self.about.clone().filter(|_| self.only_about);
        Ok(EventKind { about, ..EventKind::new(self.log.trim(), self.source.trim(), id) })
    }

    pub fn result(&self) -> Result<EventQuestion, Flaw> {
        if !self.is_written {
            return self.kind().map(EventQuestion::Kind);
        }
        if self.first.as_ref() != Some(&self.question) && !rsvc_tasks::is_question(&self.question) {
            return Err(Flaw::WrongQuestion);
        }
        Ok(EventQuestion::read(&self.question))
    }

    /// From the fields to the whole question and back. What only one of the two can say stays there.
    pub fn set_written(&mut self, is_written: bool) {
        let kind_of = |question: &str| match EventQuestion::read(question.trim()) {
            EventQuestion::Kind(kind) => Some(kind),
            EventQuestion::Written(_) => None,
        };
        if is_written && !self.is_written {
            let is_own = self.question.trim().is_empty() || kind_of(&self.question).is_some();
            if let Some(question) = self.kind().ok().and_then(|kind| kind.text().ok()).filter(|_| is_own) {
                self.question = question;
            }
        } else if !is_written && let Some(kind) = kind_of(&self.question) {
            self.fill(kind);
        }
        self.is_written = is_written;
    }

    /// Nothing is there yet, which is not an error to point out.
    pub fn is_missing(&self) -> bool {
        if self.is_written { self.question.trim().is_empty() } else { self.log.trim().is_empty() }
    }
}

/// The logs and the sources of this PC, to choose from.
pub(super) struct Names {
    logs: Option<Vec<String>>,
    /// The analytic and debug ones, which are not among `logs`: Windows starts no task from them.
    direct: Vec<String>,
    sources: Option<Vec<String>>,
}

/// It asks Windows: never in the thread of the window.
#[cfg(not(test))]
pub(super) fn read_names() -> Names {
    use rsvc_core::logs::LogSource as _;
    let mut windows = rsvc_events::logs::WindowsLogs::default();
    let names = windows.names().ok();
    // One whose kind cannot be read stays among the others.
    let is_direct = |name: &String| rsvc_events::logs::kind(name).is_ok_and(|kind| kind.is_direct());
    let (direct, logs) = names.iter().flatten().map(|name| name.0.to_string()).partition(is_direct);
    let logs = names.is_some().then_some(logs);
    let sources = windows.publishers().ok().map(|names| names.iter().map(ToString::to_string).collect());
    Names { logs, direct, sources }
}

#[cfg(test)]
pub(super) fn read_names() -> Names {
    let names = |names: &[&str]| Some(names.iter().map(|name| (*name).to_owned()).collect());
    Names {
        logs: names(&["Application", "Contoso/Admin", "System"]),
        direct: vec!["Contoso/Debug".into()],
        sources: names(&["Contoso Agent", "Contoso Backup", "Example"]),
    }
}

/// Those that have what is written, first those that begin with it. None when one is already written whole.
fn similar<'a>(names: &'a [String], written: &str) -> Vec<&'a str> {
    const MOST: usize = 4;
    let written = written.trim().to_lowercase();
    if written.is_empty() || names.iter().any(|name| name.to_lowercase() == written) {
        return Vec::new();
    }
    let mut found: Vec<(bool, &str)> = names
        .iter()
        .map(|name| (name.to_lowercase(), name.as_str()))
        .filter(|(lower, _)| lower.contains(&written))
        .map(|(lower, name)| (!lower.starts_with(&written), name))
        .collect();
    found.sort_by_key(|(is_inside, _)| *is_inside);
    found.into_iter().take(MOST).map(|(_, name)| name).collect()
}

/// Those of the start that is open.
pub(super) struct EventBoxes {
    log: TextBox,
    source: TextBox,
    id: TextBox,
    question: Entity<TextareaState>,
    _writing: Subscription,
}

impl EventBoxes {
    pub fn new(start: &StartForm, window: &mut Window, cx: &mut Context<TaskEditor>) -> Self {
        let id = start.id;
        let mut text_box = |value: &str, example, write: fn(&mut EventForm, &str)| {
            let write = move |choices: &mut Choices, text: &str| {
                choices.change_start(id, |start| write(&mut start.event, text));
            };
            TextBox::new(value, example, write, window, cx)
        };
        let event = &start.event;
        let log = text_box(&event.log, "System", |event, text| event.log = text.into());
        let source = text_box(&event.source, text::ANY, |event, text| event.source = text.into());
        let number = text_box(&event.id, text::ANY, |event, text| event.id = text.into());
        let present = event.question.clone();
        let question = cx.new(|cx| {
            let state = TextareaState::new(window, cx).placeholder("<QueryList>");
            state.auto_grow(4, 10).default_value(present)
        });
        let writing = cx.subscribe(
            &question,
            move |this: &mut TaskEditor, state: Entity<TextareaState>, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = state.read(cx).value().to_string();
                    this.choices.change_start(id, |start| start.event.question = text);
                    cx.notify();
                }
            },
        );
        Self { log, source, id: number, question, _writing: writing }
    }
}

/// The lines of the form, and what to say under them.
pub(super) fn lines(
    start: &StartForm,
    boxes: &EventBoxes,
    names: Option<&Names>,
    has_values: bool,
    form: &Entity<TaskEditor>,
    cx: &App,
) -> (Vec<Div>, Vec<Div>) {
    const WIDTH: f32 = 380.;
    let (id, event) = (start.id, &start.event);
    let ways = choices(vec![false, true], |is_written| text::events_by(*is_written).into());
    let set = {
        let form = form.clone();
        move |is_written: bool, window: &mut Window, cx: &mut App| {
            change(&form, id, window, cx, |event| event.set_written(is_written));
        }
    };
    let way = choice_menu(text::WHICH_EVENTS, ways, event.is_written, |_| true, set);
    let mut lines = vec![line(text::WHICH_EVENTS, way)];
    let mut hints: Vec<Div> = Vec::new();
    let mut say = |id, text: String| hints.push(div().child(hint(id, text, cx)));
    if event.is_written {
        let question = div()
            .w_full()
            .debug_selector(|| "event-question".into())
            // The key goes to the next box, as in the description.
            .capture_action(|_: &IndentInline, window: &mut Window, cx: &mut App| {
                window.focus_next(cx);
                cx.stop_propagation();
            })
            .capture_action(|_: &OutdentInline, window: &mut Window, cx: &mut App| {
                window.focus_prev(cx);
                cx.stop_propagation();
            })
            .child(Textarea::new(&boxes.question).small().aria_label(text::EVENT_QUESTION));
        lines.push(block(text::EVENT_QUESTION, question));
        say("question-hint", text::EVENT_QUESTION_HINT.into());
    } else {
        let suggested = |which: &'static str, names: Option<&Vec<String>>, written: &str, set: SetText| {
            let found = names.map(|names| similar(names, written)).unwrap_or_default();
            let buttons = found.into_iter().enumerate().map(|(ix, name)| {
                let (form, name) = (form.clone(), name.to_owned());
                let button = Button::new((which, ix)).ghost().xsmall().label(name.clone()).on_click(
                    move |_, window, cx| change(&form, id, window, cx, |event| set(event, name.clone())),
                );
                div().max_w_full().debug_selector(move || format!("{which}-{ix}")).child(button)
            });
            let buttons: Vec<Div> = buttons.collect();
            (!buttons.is_empty()).then(|| h_flex().max_w(px(WIDTH)).flex_wrap().children(buttons))
        };
        let (logs, sources) = names.map_or((None, None), |it| (it.logs.as_ref(), it.sources.as_ref()));
        let log = boxes.log.show("event-log", text::EVENT_LOG, WIDTH);
        let others = suggested("similar-log", logs, &event.log, |event, name| event.log = name);
        lines.push(line(text::EVENT_LOG, v_flex().py_1().gap_1().child(log).children(others)));
        let source = boxes.source.show("event-source", text::EVENT_SOURCE, WIDTH);
        let others = suggested("similar-source", sources, &event.source, |event, name| event.source = name);
        lines.push(line(text::EVENT_SOURCE, v_flex().py_1().gap_1().child(source).children(others)));
        lines.push(line(text::EVENT_NUMBER, boxes.id.show("event-number", text::EVENT_NUMBER, 90.)));
        if let Some(about) = &event.about {
            let set = put_in_start(form.clone(), id, |start, only| start.event.only_about = only);
            let only = check("only-about", text::only(&about.words()), event.only_about, set);
            lines.push(h_flex().w_full().py_2().child(only));
        }
        let written = event.log.trim().to_lowercase();
        let is_written = |logs: &Vec<String>| logs.iter().any(|log| log.to_lowercase() == written);
        let is_there = |logs: &Vec<String>| written.is_empty() || is_written(logs);
        match names {
            Some(Names { logs: None, .. } | Names { sources: None, .. }) => {
                say("names-unknown", text::NAMES_UNKNOWN.into());
            }
            Some(Names { direct, .. }) if is_written(direct) => {
                say("direct-log", text::DIRECT_LOG.into());
            }
            _ if !logs.is_none_or(is_there) => say("no-such-log", text::NO_SUCH_LOG.into()),
            _ => {}
        }
        if event.source.trim().is_empty() && event.id.trim().is_empty() && !event.only_about {
            say("any-event", text::ANY_EVENT.into());
        }
    }
    if has_values {
        say("event-values", text::EVENT_VALUES_KEPT.into());
    }
    (lines, hints)
}

type SetText = fn(&mut EventForm, String);

/// Changes what the boxes have: they are made again.
fn change(
    form: &Entity<TaskEditor>,
    id: usize,
    window: &mut Window,
    cx: &mut App,
    change: impl FnOnce(&mut EventForm),
) {
    form.update(cx, |form, cx| {
        form.choices.change_start(id, |start| change(&mut start.event));
        form.open_start(Some(id), window, cx);
    });
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{EventForm, EventKind, EventQuestion, Flaw, Subject, similar};

    fn failed_task() -> EventKind {
        let about = Some(Subject::TaskWithError(r"\Copy".into()));
        EventKind { about, ..EventKind::new("Contoso/Admin", "Contoso", Some(201)) }
    }

    #[test]
    fn what_is_written_becomes_a_question() {
        let mut form = EventForm::new(None);
        assert_eq!(form.result(), Ok(EventQuestion::Kind(EventKind::new("System", "", None))));
        (form.log, form.source, form.id) = (" Application ".into(), " A ".into(), " 7 ".into());
        assert_eq!(form.result(), Ok(EventQuestion::Kind(EventKind::new("Application", "A", Some(7)))));
        for wrong in ["x", "-1", "65536", "7, 8"] {
            form.id = wrong.into();
            assert_eq!(form.result(), Err(Flaw::WrongNumber), "{wrong}");
        }
        let question = EventQuestion::Kind(failed_task());
        let mut form = EventForm::new(Some(&question));
        assert_eq!(form.result(), Ok(question));
        form.only_about = false;
        assert_eq!(
            form.result(),
            Ok(EventQuestion::Kind(EventKind::new("Contoso/Admin", "Contoso", Some(201))))
        );
    }

    #[test]
    fn from_the_fields_to_the_question_and_back() {
        let question = EventQuestion::Kind(failed_task());
        let mut form = EventForm::new(Some(&question));
        form.set_written(true);
        assert_eq!(form.question, failed_task().text().unwrap());
        assert_eq!(form.result().as_ref(), Ok(&question), "it says the same");
        form.question = EventKind::new("Setup", "B", None).text().unwrap();
        form.set_written(false);
        assert_eq!(form.result(), Ok(EventQuestion::Kind(EventKind::new("Setup", "B", None))));
        form.source = "C".into();
        form.set_written(true);
        assert_eq!(form.result(), Ok(EventQuestion::Kind(EventKind::new("Setup", "C", None))));
    }

    #[test]
    fn a_question_of_others_is_never_lost() {
        // This app would not accept it if it was new.
        let strange = "<QueryList>\n  <New/>\r\n</QueryList> ";
        let question = EventQuestion::Written(strange.into());
        let mut form = EventForm::new(Some(&question));
        assert_eq!(form.result().as_ref(), Ok(&question));
        form.set_written(false);
        assert_ne!(form.result().as_ref(), Ok(&question));
        form.set_written(true);
        assert_eq!(form.result().as_ref(), Ok(&question));
        form.question.push(' ');
        assert_eq!(form.result(), Err(Flaw::WrongQuestion));
        assert!(!form.is_missing());
        form.question = " ".into();
        assert!(form.is_missing());
        form.question = "<QueryList><Query><Select Path='System'>*</Select></Query></QueryList>".into();
        assert_eq!(form.result(), Ok(EventQuestion::Written(form.question.clone())));
    }

    #[test]
    fn names_that_are_suggested() {
        let names = ["My System", "Setup", "System", "Systematic"].map(String::from);
        assert_eq!(similar(&names, "sys"), ["System", "Systematic", "My System"]);
        assert_eq!(similar(&names, " SYSTEM "), [] as [&str; 0], "it is there");
        assert_eq!(similar(&names, ""), [] as [&str; 0]);
        assert_eq!(similar(&vec!["a".to_owned(); 9], "").len(), 0);
        assert_eq!(similar(&["ab", "ac", "ad", "ae", "af"].map(String::from), "a").len(), 4);
    }
}
