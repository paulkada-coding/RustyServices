//! What can be chosen about a task, to create it or to edit it. Nothing is changed from here: the choices become a change like
//! the others, with its preview.

#[path = "task_editor/event.rs"]
mod event;

use crate::{
    icons, look,
    properties::{Choice, LINE, card, choice_menu, heading, hint, line, with},
    text,
};
use event::{EventBoxes, EventForm, Names};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{IndentInline, Input, InputEvent, InputState, OutdentInline, Textarea, TextareaState},
    label::Label,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::{
    change::{self, Change, Command},
    history::Outcome,
    model::{Changes, Snapshot, TaskPath, TriggerKind},
    row::{EntryId, EntryKind},
    task_draft::{
        self, Flaw, IfRunning, Moment, Program, Repeat, RunAs, Schedule, Start, TaskDraft, TaskOptions,
    },
    task_event::{EventKind, EventQuestion, EventStart},
    time::LocalTime,
    words,
};
use rsvc_platform::clock;
use std::rc::Rc;

const MINUTE: u64 = 60;
const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
const REPEATS: [Option<u64>; 10] = [
    None,
    Some(5 * MINUTE),
    Some(10 * MINUTE),
    Some(15 * MINUTE),
    Some(30 * MINUTE),
    Some(HOUR),
    Some(2 * HOUR),
    Some(3 * HOUR),
    Some(6 * HOUR),
    Some(12 * HOUR),
];
const LASTING: [Option<u64>; 6] =
    [Some(30 * MINUTE), Some(HOUR), Some(12 * HOUR), Some(DAY), Some(7 * DAY), None];
const DELAYS: [Option<u64>; 8] = [
    None,
    Some(30),
    Some(MINUTE),
    Some(5 * MINUTE),
    Some(10 * MINUTE),
    Some(15 * MINUTE),
    Some(30 * MINUTE),
    Some(HOUR),
];
const TIME_LIMITS: [Option<u64>; 8] = [
    Some(HOUR),
    Some(2 * HOUR),
    Some(4 * HOUR),
    Some(8 * HOUR),
    Some(12 * HOUR),
    Some(DAY),
    Some(3 * DAY),
    None,
];
/// How far the end of a start is proposed, in minutes: 30 days.
const USUAL_END: i32 = 43_200;

/// Those that this app offers.
const KINDS: [TriggerKind; 7] = [
    TriggerKind::Once,
    TriggerKind::Daily,
    TriggerKind::Weekly,
    TriggerKind::Monthly,
    TriggerKind::SignIn,
    TriggerKind::Startup,
    TriggerKind::Event,
];
/// From Monday. 0 is Sunday.
const WEEK: [u8; 7] = [1, 2, 3, 4, 5, 6, 0];

fn kind_of(schedule: &Schedule) -> TriggerKind {
    match schedule {
        Schedule::Once => TriggerKind::Once,
        Schedule::Daily { .. } => TriggerKind::Daily,
        Schedule::Weekly { .. } => TriggerKind::Weekly,
        Schedule::Monthly { .. } => TriggerKind::Monthly,
        Schedule::SignIn { .. } => TriggerKind::SignIn,
        Schedule::Startup => TriggerKind::Startup,
        Schedule::Event(_) => TriggerKind::Event,
    }
}

/// What is proposed for a kind of start.
fn usual_schedule(kind: TriggerKind) -> Schedule {
    match kind {
        TriggerKind::Daily => Schedule::Daily { every: 1 },
        TriggerKind::Weekly => Schedule::Weekly { every: 1, weekdays: vec![1] },
        TriggerKind::Monthly => Schedule::Monthly { days: vec![1], last: false, months: (1..=12).collect() },
        TriggerKind::SignIn => Schedule::SignIn { anyone: false },
        TriggerKind::Startup => Schedule::Startup,
        // The form writes there what is chosen.
        TriggerKind::Event => {
            let question = EventQuestion::Kind(EventKind::new("System", "", None));
            Schedule::Event(EventStart::new(question))
        }
        _ => Schedule::Once,
    }
}

/// Why a task of this account cannot have this start. Nothing else counts.
fn check_start(run_as: RunAs, start: Start) -> Result<(), Flaw> {
    let command = r"C:\Program Files\Example\example.exe".into();
    TaskDraft {
        description: String::new(),
        enabled: true,
        run_as,
        starts: vec![start],
        program: Program { command, ..Default::default() },
        options: TaskOptions::default(),
    }
    .check()
}

fn check_schedule(run_as: RunAs, schedule: Schedule) -> Result<(), Flaw> {
    let noon = LocalTime { year: 2030, month: 1, day: 1, hour: 12, minute: 0 };
    let from = schedule.has_time().then(|| noon.into());
    check_start(run_as, Start { from, ..empty_start(schedule) })
}

fn empty_start(schedule: Schedule) -> Start {
    Start {
        schedule,
        enabled: true,
        from: None,
        until: None,
        repeat: None,
        delay: None,
        random_delay: None,
        time_limit: None,
    }
}

/// A date and a time as they are written, which may not make sense yet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct When {
    day: String,
    hour: String,
}

impl When {
    fn new(time: LocalTime) -> Self {
        let LocalTime { year, month, day, hour, minute } = time;
        Self { day: format!("{year:04}-{month:02}-{day:02}"), hour: format!("{hour:02}:{minute:02}") }
    }

    /// Seconds and time zone cannot be seen: they stay as they were in `first`, unless the time is another one.
    fn moment(&self, first: Option<Moment>) -> Result<Moment, Flaw> {
        let shown = first.map(|first| Self::new(first.time));
        if let Some(first) = first.filter(|_| shown.as_ref() == Some(self)) {
            return Ok(first);
        }
        let text = format!("{}T{}", self.day.trim(), self.hour.trim());
        // A zone that is typed would be ignored. Whether the date exists is checked with the rest of the start.
        let typed = Moment::parse(&text).filter(|typed| typed.zone.is_none()).ok_or(Flaw::WrongDate)?;
        let same_hour = shown.is_some_and(|shown| shown.hour == self.hour);
        let second = first.filter(|_| same_hour).map_or(typed.second, |first| first.second);
        Ok(Moment { second, zone: first.and_then(|first| first.zone), ..typed })
    }
}

fn number(text: &str) -> Result<u16, Flaw> {
    text.trim().parse::<u16>().ok().filter(|number| *number > 0).ok_or(Flaw::WrongNumber)
}

/// "1, 15". In order, each once.
fn days_of_month(text: &str) -> Result<Vec<u8>, Flaw> {
    let parts = text.split([',', ';', ' ']).filter(|part| !part.is_empty());
    let days: Option<Vec<u8>> =
        parts.map(|part| part.parse::<u8>().ok().filter(|day| (1..=31).contains(day))).collect();
    let mut days = days.ok_or(Flaw::WrongNumber)?;
    days.sort_unstable();
    days.dedup();
    Ok(days)
}

fn set_member(list: &mut Vec<u8>, value: u8, is_in: bool) {
    list.retain(|other| *other != value);
    if is_in {
        list.push(value);
        list.sort_unstable();
    }
}

/// As "Copy as path" of Windows gives it, a path has quotes around it.
fn without_quotes(text: &str) -> String {
    let text = text.trim();
    let inside = text.strip_prefix('"').and_then(|text| text.strip_suffix('"'));
    inside.unwrap_or(text).into()
}

/// A start with what is written about it.
#[derive(Clone, Debug)]
struct StartForm {
    /// Stays the same when others are removed.
    id: usize,
    /// As it was when the form opened. What is not offered, or not touched, comes back from here.
    first: Start,
    /// Without what is written in the texts below.
    start: Start,
    every: String,
    days: String,
    from: When,
    until: Option<When>,
    event: EventForm,
}

impl StartForm {
    /// `now` is for a start that has no time, in case the user gives it one.
    fn new(id: usize, start: Start, now: LocalTime) -> Self {
        let every = match &start.schedule {
            Schedule::Daily { every } | Schedule::Weekly { every, .. } => *every,
            _ => 1,
        };
        let days = match &start.schedule {
            Schedule::Monthly { days, .. } => days.iter().map(u8::to_string).collect::<Vec<_>>().join(", "),
            _ => "1".into(),
        };
        let question = match &start.schedule {
            Schedule::Event(event) => Some(&event.question),
            _ => None,
        };
        Self {
            event: EventForm::new(question),
            id,
            every: every.to_string(),
            days,
            from: When::new(start.from.map_or_else(|| next_hour(now), |from| from.time)),
            until: start.until.map(|until| When::new(until.time)),
            first: start.clone(),
            start,
        }
    }

    fn result(&self) -> Result<Start, Flaw> {
        let mut start = self.start.clone();
        match &mut start.schedule {
            Schedule::Daily { every } | Schedule::Weekly { every, .. } => *every = number(&self.every)?,
            Schedule::Monthly { days, .. } => *days = days_of_month(&self.days)?,
            Schedule::Event(event) => event.question = self.event.result()?,
            Schedule::Once | Schedule::SignIn { .. } | Schedule::Startup => {}
        }
        if start.schedule.has_time() {
            start.from = Some(self.from.moment(self.first.from)?);
        }
        start.until = match &self.until {
            Some(until) => Some(until.moment(self.first.until)?),
            None => None,
        };
        Ok(start)
    }

    fn set_kind(&mut self, kind: TriggerKind) {
        if kind_of(&self.start.schedule) == kind {
            return;
        }
        let first = &self.first;
        // Going back to the first kind gives back what it had.
        let is_first = kind_of(&first.schedule) == kind;
        let schedule = if is_first { first.schedule.clone() } else { usual_schedule(kind) };
        let has_time = schedule.has_time();
        self.start = Start {
            // For the others it is not a time to choose, but the moment from which they count.
            from: first.from.filter(|_| has_time || !first.schedule.has_time()),
            delay: first.delay.filter(|_| !has_time),
            random_delay: first.random_delay.filter(|_| has_time),
            schedule,
            ..self.start.clone()
        };
    }

    fn set_repeat(&mut self, every: Option<u64>) {
        let before = self.start.repeat.or(self.first.repeat);
        self.start.repeat = every.map(|every| {
            let repeat = before.unwrap_or(Repeat { every, lasting: Some(DAY), stop_at_end: false });
            // It has to last more than the time between two runs.
            let lasting = repeat.lasting.map(|lasting| if lasting > every { lasting } else { DAY });
            Repeat { every, lasting, ..repeat }
        });
    }

    fn set_end(&mut self, ends: bool, now: LocalTime) {
        self.until = ends.then(|| match self.first.until {
            Some(until) => When::new(until.time),
            None => {
                let from = self.from.moment(None).map_or(now, |from| from.time);
                When::new(from.plus_minutes(USUAL_END))
            }
        });
    }
}

fn next_hour(now: LocalTime) -> LocalTime {
    LocalTime { minute: 0, ..now }.plus_minutes(60)
}

/// All that is chosen, complete or not.
#[derive(Clone, Debug)]
pub struct Choices {
    /// `None`: the task is a new one.
    path: Option<TaskPath>,
    name: String,
    before: Option<TaskDraft>,
    /// Its starts are in `starts`.
    draft: TaskDraft,
    starts: Vec<StartForm>,
    next_id: usize,
}

impl Choices {
    /// For a new task. It runs only when asked, until the user adds a start.
    pub fn create() -> Self {
        Self {
            path: None,
            name: String::new(),
            before: None,
            draft: TaskDraft {
                description: String::new(),
                enabled: true,
                run_as: RunAs::Me,
                starts: Vec::new(),
                program: Program::default(),
                options: TaskOptions::default(),
            },
            starts: Vec::new(),
            next_id: 0,
        }
    }

    /// For a new task that starts when this event happens again: the rest is still to be chosen. The user chooses also the name,
    /// because a sentence about the event would say little about what the task does.
    pub fn for_event(event: EventKind, now: LocalTime) -> Self {
        let schedule = Schedule::Event(EventStart::new(EventQuestion::Kind(event)));
        let starts = vec![StartForm::new(0, empty_start(schedule), now)];
        Self { starts, next_id: 1, ..Self::create() }
    }

    /// `None` if the task cannot be edited, or is gone. The details say why.
    pub fn edit(snapshot: &Snapshot, path: &TaskPath, now: LocalTime) -> Option<Self> {
        if !change::offers(snapshot, &EntryId::Task(path.clone())).edit {
            return None;
        }
        let task = snapshot.tasks.iter().find(|task| task.path == *path)?;
        let draft = task.definition.ready()?.draft.as_ref().ok()?;
        Some(Self::of(path.clone(), draft, now))
    }

    fn of(path: TaskPath, before: &TaskDraft, now: LocalTime) -> Self {
        let starts = before.starts.iter().cloned().enumerate();
        Self {
            name: path.name().into(),
            path: Some(path),
            starts: starts.map(|(id, start)| StartForm::new(id, start, now)).collect(),
            next_id: before.starts.len(),
            draft: before.clone(),
            before: Some(before.clone()),
        }
    }

    fn draft(&self) -> Result<TaskDraft, Flaw> {
        let starts: Result<Vec<Start>, Flaw> = self.starts.iter().map(StartForm::result).collect();
        Ok(TaskDraft { starts: starts?, ..self.draft.clone() })
    }

    /// What to ask. An error if something is missing or wrong, with `None` if nothing is different from before.
    pub fn change(&self) -> Result<(EntryId, Change), Option<Flaw>> {
        let draft = self.draft()?;
        if self.before.as_ref().is_some_and(|before| before.is_same(&draft)) {
            return Err(None);
        }
        let path = match &self.path {
            Some(path) => path.clone(),
            None => task_draft::new_path(&self.name)?,
        };
        draft.check()?;
        let change = if self.before.is_some() { Change::EditTask(draft) } else { Change::CreateTask(draft) };
        Ok((EntryId::Task(path), change))
    }

    /// Gives the number of the new start.
    fn add_start(&mut self, now: LocalTime) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let start = Start { from: Some(next_hour(now).into()), ..empty_start(Schedule::Daily { every: 1 }) };
        self.starts.push(StartForm::new(id, start, now));
        id
    }

    fn remove_start(&mut self, id: usize) {
        self.starts.retain(|start| start.id != id);
    }

    fn start(&self, id: usize) -> Option<&StartForm> {
        self.starts.iter().find(|start| start.id == id)
    }

    fn change_start(&mut self, id: usize, change: impl FnOnce(&mut StartForm)) {
        if let Some(start) = self.starts.iter_mut().find(|start| start.id == id) {
            change(start);
        }
    }

    /// A name or a program that is still to be written is not an error to point out.
    fn is_missing(&self, flaw: &Flaw) -> bool {
        match flaw {
            Flaw::Name => self.name.trim().is_empty(),
            Flaw::NoProgram | Flaw::NoLog => true,
            Flaw::WrongQuestion => self
                .starts
                .iter()
                .any(|start| matches!(start.start.schedule, Schedule::Event(_)) && start.event.is_missing()),
            _ => false,
        }
    }

    #[cfg(test)]
    pub fn set(&mut self, name: &str, run_as: RunAs, program: Program) {
        (self.name, self.draft.run_as, self.draft.program) = (name.into(), run_as, program);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Starts,
    Program,
    Options,
}

impl Page {
    const ALL: [Self; 4] = [Self::General, Self::Starts, Self::Program, Self::Options];

    fn name(self) -> &'static str {
        match self {
            Self::General => text::GENERAL,
            Self::Starts => text::PAGE_STARTS,
            Self::Program => text::PAGE_PROGRAM,
            Self::Options => text::PAGE_OPTIONS,
        }
    }

    /// Where to look for what is wrong. `None`: in more than one.
    fn of(flaw: &Flaw) -> Option<Self> {
        match flaw {
            Flaw::Name => Some(Self::General),
            Flaw::NoProgram | Flaw::IncompletePath | Flaw::Variable => Some(Self::Program),
            Flaw::TooLong | Flaw::HiddenCharacter => None,
            _ => Some(Self::Starts),
        }
    }
}

/// A box for a line of text.
struct TextBox {
    state: Entity<InputState>,
    _typing: Subscription,
}

impl TextBox {
    /// `write` puts what the user types in the choices: until then they keep exactly what they had.
    fn new(
        value: &str,
        example: &'static str,
        write: impl Fn(&mut Choices, &str) + 'static,
        window: &mut Window,
        cx: &mut Context<TaskEditor>,
    ) -> Self {
        let value = value.to_owned();
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(example).default_value(value));
        let typing = cx.subscribe(
            &state,
            move |this: &mut TaskEditor, state: Entity<InputState>, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = state.read(cx).value();
                    write(&mut this.choices, &text);
                    cx.notify();
                }
            },
        );
        Self { state, _typing: typing }
    }

    /// `id` is for the tests, `name` for a screen reader.
    fn show(&self, id: &'static str, name: &'static str, width: f32) -> Div {
        let input = Input::new(&self.state).small().aria_label(name);
        div().w(px(width)).max_w_full().debug_selector(move || id.into()).child(input)
    }
}

/// Those of the start that is open.
struct StartBoxes {
    id: usize,
    every: TextBox,
    days: TextBox,
    day: TextBox,
    hour: TextBox,
    end_day: TextBox,
    end_hour: TextBox,
    event: EventBoxes,
}

impl StartBoxes {
    fn new(start: &StartForm, window: &mut Window, cx: &mut Context<TaskEditor>) -> Self {
        let id = start.id;
        let mut text_box = |value: &str, example, write: fn(&mut StartForm, &str)| {
            let write = move |choices: &mut Choices, text: &str| {
                choices.change_start(id, |start| write(start, text));
            };
            TextBox::new(value, example, write, window, cx)
        };
        let until = start.until.as_ref();
        let (end_day, end_hour) = until.map_or(("", ""), |until| (until.day.as_str(), until.hour.as_str()));
        Self {
            id,
            every: text_box(&start.every, "1", |start, text| start.every = text.into()),
            days: text_box(&start.days, text::ON_DAYS_EXAMPLE, |start, text| start.days = text.into()),
            day: text_box(&start.from.day, text::DAY_EXAMPLE, |start, text| start.from.day = text.into()),
            hour: text_box(&start.from.hour, text::HOUR_EXAMPLE, |start, text| start.from.hour = text.into()),
            end_day: text_box(end_day, text::DAY_EXAMPLE, |start, text| {
                if let Some(until) = &mut start.until {
                    until.day = text.into();
                }
            }),
            end_hour: text_box(end_hour, text::HOUR_EXAMPLE, |start, text| {
                if let Some(until) = &mut start.until {
                    until.hour = text.into();
                }
            }),
            event: EventBoxes::new(start, window, cx),
        }
    }
}

pub struct TaskEditor {
    page: Page,
    choices: Choices,
    name: TextBox,
    description: Entity<TextareaState>,
    command: TextBox,
    arguments: TextBox,
    folder: TextBox,
    /// `None`: only the list of the starts can be seen.
    start: Option<StartBoxes>,
    /// `None`: not read yet.
    names: Option<Names>,
    _describing: Subscription,
    _reading: Task<()>,
}

impl TaskEditor {
    fn new(choices: Choices, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let present = choices.draft.description.clone();
        let description = cx.new(|cx| {
            let state = TextareaState::new(window, cx).placeholder(text::DESCRIPTION_EXAMPLE);
            state.auto_grow(2, 4).default_value(present)
        });
        let describing = cx.subscribe(
            &description,
            |this: &mut Self, state: Entity<TextareaState>, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.choices.draft.description = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let program = &choices.draft.program;
        let name = TextBox::new(
            &choices.name,
            text::TASK_NAME_EXAMPLE,
            |choices, text| choices.name = text.into(),
            window,
            cx,
        );
        let command = TextBox::new(
            &program.command,
            text::PROGRAM_EXAMPLE,
            |choices, text| choices.draft.program.command = without_quotes(text),
            window,
            cx,
        );
        let arguments = TextBox::new(
            &program.arguments,
            "",
            |choices, text| choices.draft.program.arguments = text.into(),
            window,
            cx,
        );
        let folder = TextBox::new(
            &program.folder,
            "",
            |choices, text| choices.draft.program.folder = without_quotes(text),
            window,
            cx,
        );
        let names = cx.background_executor().spawn(async { event::read_names() });
        let reading = cx.spawn(async move |this, cx| {
            let names = names.await;
            this.update(cx, |this, cx| {
                this.names = Some(names);
                cx.notify();
            })
            .ok();
        });
        // With only one there is nothing to choose from.
        let start = match &choices.starts[..] {
            [start] => Some(StartBoxes::new(start, window, cx)),
            _ => None,
        };
        Self {
            page: Page::General,
            choices,
            name,
            description,
            command,
            arguments,
            folder,
            start,
            names: None,
            _describing: describing,
            _reading: reading,
        }
    }

    pub fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    /// Shows what can be chosen about a start, or only the list.
    fn open_start(&mut self, id: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let start = id.and_then(|id| self.choices.start(id)).cloned();
        self.start = start.map(|start| StartBoxes::new(&start, window, cx));
        cx.notify();
    }

    fn add_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.choices.add_start(clock::now());
        self.open_start(Some(id), window, cx);
    }

    fn remove_start(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.choices.remove_start(id);
        let open = self.start.as_ref().map(|start| start.id);
        self.open_start(open, window, cx);
    }

    fn set_end(&mut self, id: usize, ends: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.choices.change_start(id, |start| start.set_end(ends, clock::now()));
        // The boxes have to show the end that is proposed.
        self.open_start(Some(id), window, cx);
    }

    #[cfg(test)]
    pub fn choices(&self) -> &Choices {
        &self.choices
    }

    #[cfg(test)]
    pub fn choose(&mut self, choose: impl FnOnce(&mut Choices), cx: &mut Context<Self>) {
        choose(&mut self.choices);
        cx.notify();
    }
}

/// The last change, if it made a new task: the window selects it.
pub fn created(changes: &Changes) -> Option<(u64, EntryId)> {
    let last = changes.last?;
    let record = changes.history.records.iter().rev().find(|record| record.id == last)?;
    let command = record.commands.first()?;
    let is_new = matches!(command, Command::CreateTask { .. }) && record.outcome == Outcome::Done;
    is_new.then(|| (last, command.entry()))
}

/// `preview` gets what the user chose.
pub fn open(
    choices: Choices,
    preview: impl Fn(EntryId, Change, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TaskEditor> {
    let is_new = choices.before.is_none();
    let form = cx.new(|cx| TaskEditor::new(choices, window, cx));
    let (shown, preview) = (form.clone(), Rc::new(preview));
    window.open_dialog(cx, move |dialog, window, cx| {
        let editor = shown.read(cx);
        let change = editor.choices.change();
        let problem = change.as_ref().err().and_then(Option::as_ref).map(|flaw| problem(editor, flaw, cx));
        let is_possible = change.is_ok();
        let preview = preview.clone();
        let on_continue = move |window: &mut Window, cx: &mut App| {
            if let Ok((entry, change)) = &change {
                preview(entry.clone(), change.clone(), window, cx);
            }
        };
        let footer = DialogFooter::new()
            .child(
                Button::new("close-editor")
                    .outline()
                    .label(text::CLOSE)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                div().debug_selector(|| "continue".into()).child(
                    look::evident(Button::new("continue"), cx)
                        .label(text::CONTINUE)
                        .disabled(!is_possible)
                        .on_click(move |_, window, cx| on_continue(window, cx)),
                ),
            );
        let page = match editor.page {
            Page::General => general(editor, &shown, cx),
            Page::Starts => starts(editor, &shown, cx),
            Page::Program => program(editor, cx),
            Page::Options => options(editor, &shown, cx),
        };
        let choices = &editor.choices;
        let title = match &choices.path {
            Some(_) => text::edit_task(&choices.name),
            None => text::NEW_TASK_TITLE.into(),
        };
        let path = choices.path.as_ref().map(ToString::to_string);
        let body = v_flex().gap_3().text_sm().child(tabs(editor, &shown));
        dialog
            .title(look::dialog_heading(heading(EntryKind::Task, title, path, cx), cx))
            .close_button(false)
            .w(px(620.))
            .margin_top(look::DIALOG_TOP)
            .bg(cx.theme().popover)
            // Only the buttons and Esc close it: a click outside would lose all that is written.
            .overlay_closable(false)
            .on_ok(|_, _, _| false)
            // The buttons do not move when another page is shown.
            .child(look::dialog_body(body.child(page.min_h(px(300.))).children(problem), window, cx))
            .footer(footer)
    });
    if is_new {
        let name = form.read(cx).name.state.clone();
        name.update(cx, |name, cx| name.focus(window, cx));
    }
    form
}

/// Why "Continue" is switched off.
fn problem(editor: &TaskEditor, flaw: &Flaw, cx: &App) -> AnyElement {
    let message = text::in_page(Page::of(flaw).map(Page::name), flaw);
    if editor.choices.is_missing(flaw) {
        hint("problem", message, cx).into_any_element()
    } else {
        look::notice("problem", message, true, cx).into_any_element()
    }
}

fn tabs(editor: &TaskEditor, form: &Entity<TaskEditor>) -> TabBar {
    let form = form.clone();
    let tabs = Page::ALL.map(|page| Tab::new().label(page.name()).aria_label(page.name()));
    TabBar::new("pages")
        .underline()
        .selected_index(editor.page as usize)
        .children(tabs)
        .on_click(move |ix: &usize, _, cx| form.update(cx, |form, cx| form.show(Page::ALL[*ix], cx)))
}

/// Puts what the user chooses in the form.
fn put<T: 'static>(
    form: Entity<TaskEditor>,
    set: impl Fn(&mut Choices, T) + 'static,
) -> impl Fn(T, &mut Window, &mut App) + 'static {
    move |value: T, _: &mut Window, cx: &mut App| {
        form.update(cx, |form, cx| {
            set(&mut form.choices, value);
            cx.notify();
        });
    }
}

/// The same, about one of the starts.
fn put_in_start<T: 'static>(
    form: Entity<TaskEditor>,
    id: usize,
    set: impl Fn(&mut StartForm, T) + 'static,
) -> impl Fn(T, &mut Window, &mut App) + 'static {
    put(form, move |choices, value| choices.change_start(id, |start| set(start, value)))
}

fn check(
    id: impl Into<ElementId>,
    label: String,
    checked: bool,
    set: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Checkbox {
    Checkbox::new(id)
        .label(label)
        .checked(checked)
        .on_change(move |checked: &bool, window: &mut Window, cx: &mut App| set(*checked, window, cx))
}

fn choices<T>(values: Vec<T>, label: impl Fn(&T) -> String) -> Vec<Choice<T>> {
    let choice = |value: T| Choice { label: label(&value).into(), icon: None, value };
    values.into_iter().map(choice).collect()
}

/// The name above and, under it, a choice that needs the whole width.
fn block(name: &'static str, value: impl IntoElement) -> Div {
    v_flex().w_full().py_2().gap_2().child(name).child(value)
}

fn general(editor: &TaskEditor, form: &Entity<TaskEditor>, cx: &App) -> Div {
    let choices = &editor.choices;
    let is_new = choices.path.is_none();
    let run_as = choices.draft.run_as;
    let name = is_new.then(|| line(text::TASK_NAME, editor.name.show("task-name", text::TASK_NAME, 380.)));
    let description = div()
        .w_full()
        .debug_selector(|| "task-description".into())
        // The key goes to the next box, as everywhere else: here it would write a tab.
        .capture_action(|_: &IndentInline, window: &mut Window, cx: &mut App| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .capture_action(|_: &OutdentInline, window: &mut Window, cx: &mut App| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
        .child(Textarea::new(&editor.description).small().aria_label(text::DESCRIPTION));
    let account = if is_new {
        let options = RunAs::ALL.map(|run_as| Choice {
            value: run_as,
            icon: Some(icons::run_as(run_as)),
            label: words::run_as(run_as).into(),
        });
        let set = put(form.clone(), |choices, run_as| choices.draft.run_as = run_as);
        choice_menu(text::RUNS_AS, Vec::from(options), run_as, |_| true, set).into_any_element()
    } else {
        Label::new(words::run_as(run_as)).id("account").into_any_element()
    };
    let what = name.into_iter().chain([block(text::DESCRIPTION, description)]).collect();
    // Chosen before the form opened: without this, nobody would know it here.
    let start = choices.starts.first().filter(|_| is_new).and_then(|start| start.result().ok());
    let start = start.map(|start| hint("start-chosen", text::start_chosen(&words::start(&start)), cx));
    let hints = [
        Some(("account-hint", text::run_as_hint(run_as))),
        (!is_new).then_some(("account-kept", text::ACCOUNT_KEPT)),
        run_as.has_full_rights().then_some(("full-rights-program", text::FULL_RIGHTS_PROGRAM)),
        run_as.has_full_rights().then_some(("full-rights-confirm", text::FULL_RIGHTS_CONFIRM)),
    ];
    let hints = hints.into_iter().flatten().map(|(id, text)| hint(id, text.into(), cx));
    v_flex()
        .gap_3()
        .child(card(what, cx))
        .child(card(vec![line(text::RUNS_AS, account)], cx))
        .child(v_flex().px_1().gap_1().children(start).children(hints))
}

fn starts(editor: &TaskEditor, form: &Entity<TaskEditor>, cx: &App) -> Div {
    let choices = &editor.choices;
    let open = editor.start.as_ref().map(|boxes| boxes.id);
    let lines = choices.starts.iter().map(|start| start_line(start, open, choices.draft.run_as, form, cx));
    let lines: Vec<Div> = lines.collect();
    let list = if lines.is_empty() {
        hint("no-starts", text::NO_STARTS.into(), cx).px_1().into_any_element()
    } else {
        card(lines, cx).into_any_element()
    };
    let add = {
        let form = form.clone();
        Button::new("add-start")
            .outline()
            .small()
            .icon(Icon::new(icons::NEW))
            .label(text::ADD_START)
            .on_click(move |_, window, cx| form.update(cx, |form, cx| form.add_start(window, cx)))
    };
    let shown = editor.start.as_ref().and_then(|boxes| {
        let start = choices.start(boxes.id)?;
        Some(start_page(start, boxes, choices.draft.run_as, editor.names.as_ref(), form, cx))
    });
    let add = h_flex().child(div().debug_selector(|| "add-start".into()).child(add));
    v_flex().gap_3().child(list).child(add).children(shown)
}

/// A start in the list: what it says, and what is wrong with it.
fn start_line(
    start: &StartForm,
    open: Option<usize>,
    run_as: RunAs,
    form: &Entity<TaskEditor>,
    cx: &App,
) -> Div {
    let id = start.id;
    let is_open = open == Some(id);
    let result = start.result();
    let label = result.as_ref().map_or_else(|_| text::UNCLEAR_START.into(), words::start);
    let flaw = result.and_then(|start| check_start(run_as, start)).err();
    let flaw = flaw.map(|flaw| {
        Label::new(flaw.to_string()).id(("start-flaw", id)).text_xs().text_color(cx.theme().danger)
    });
    let enabled = check(
        ("start-enabled", id),
        label.clone(),
        start.start.enabled,
        put_in_start(form.clone(), id, |start, enabled| start.start.enabled = enabled),
    );
    let button = |name: &'static str, icon| {
        Button::new((name, id))
            .ghost()
            .small()
            .icon(Icon::new(icon))
            .tooltip(name)
            .accessibility_label(format!("{name}: {label}"))
    };
    let edit = {
        let form = form.clone();
        // Again closes it.
        let to = (!is_open).then_some(id);
        button(text::EDIT_START, icons::EDIT)
            .selected(is_open)
            .toggled(is_open)
            .on_click(move |_, window, cx| form.update(cx, |form, cx| form.open_start(to, window, cx)))
    };
    let remove = {
        let form = form.clone();
        button(text::REMOVE_START, icons::DELETE)
            .on_click(move |_, window, cx| form.update(cx, |form, cx| form.remove_start(id, window, cx)))
    };
    let what = v_flex().flex_1().min_w_0().py_2().gap_1().child(enabled).children(flaw);
    let remove = div().debug_selector(move || format!("remove-start-{id}")).child(remove);
    h_flex().w_full().min_h(LINE).gap_2().child(what).child(edit).child(remove)
}

/// What can be chosen about a start.
fn start_page(
    start: &StartForm,
    boxes: &StartBoxes,
    run_as: RunAs,
    names: Option<&Names>,
    form: &Entity<TaskEditor>,
    cx: &App,
) -> Div {
    let id = start.id;
    let schedule = &start.start.schedule;
    let kind = kind_of(schedule);
    let checked = KINDS.map(|kind| (kind, check_schedule(run_as, usual_schedule(kind))));
    let kinds = choices(KINDS.to_vec(), |kind| {
        let name = text::start_kind(*kind);
        let is_possible = checked.iter().any(|(other, result)| other == kind && result.is_ok());
        if is_possible { name.into() } else { text::not_with_account(name) }
    });
    let mut reasons: Vec<String> = Vec::new();
    checked.iter().for_each(|(_, result)| add_reason(&mut reasons, result));
    let possible = checked.map(|(kind, result)| (kind, result.is_ok()));
    let set = put_in_start(form.clone(), id, StartForm::set_kind);
    let is_possible = move |kind: TriggerKind| possible.contains(&(kind, true));
    let mut lines = vec![line(text::WHEN, choice_menu(text::WHEN, kinds, kind, is_possible, set))];

    if schedule.has_time() {
        let name = if kind == TriggerKind::Once { text::DATE } else { text::FROM };
        let day = boxes.day.show("start-day", text::DAY, 110.);
        let hour = boxes.hour.show("start-hour", text::HOUR, 70.);
        lines.push(line(name, h_flex().gap_2().child(day).child(hour)));
    }
    let every = |name, unit: &'static str| {
        line(text::EVERY, h_flex().gap_2().child(boxes.every.show("start-every", name, 60.)).child(unit))
    };
    let mut hints: Vec<Div> = Vec::new();
    match schedule {
        Schedule::Once | Schedule::Startup => {}
        Schedule::Event(event) => {
            let more;
            (more, hints) = event::lines(start, &boxes.event, names, !event.values.is_empty(), form, cx);
            lines.extend(more);
        }
        Schedule::Daily { .. } => lines.push(every(text::EVERY_DAYS, "days")),
        Schedule::Weekly { weekdays, .. } => {
            lines.push(every(text::EVERY_WEEKS, "weeks"));
            lines.push(block(text::ON_WEEKDAYS, weekday_boxes(weekdays, id, form)));
        }
        Schedule::Monthly { last, months, .. } => {
            let set = put_in_start(form.clone(), id, |start, last| {
                if let Schedule::Monthly { last: present, .. } = &mut start.start.schedule {
                    *present = last;
                }
            });
            let last = check("last-day", text::LAST_DAY.into(), *last, set);
            let days = boxes.days.show("start-days", text::ON_DAYS, 140.);
            lines.push(line(text::ON_DAYS, h_flex().gap_4().child(days).child(last)));
            lines.push(block(text::IN_MONTHS, month_boxes(months, id, form)));
        }
        Schedule::SignIn { anyone } => {
            let check = [false, true].map(|anyone| check_schedule(run_as, Schedule::SignIn { anyone }));
            let options = choices(vec![false, true], |anyone| {
                let name = text::sign_in_of(*anyone);
                if check[usize::from(*anyone)].is_ok() { name.into() } else { text::not_with_account(name) }
            });
            check.iter().for_each(|result| add_reason(&mut reasons, result));
            let possible = check.map(|result| result.is_ok());
            let set = put_in_start(form.clone(), id, |start, anyone| {
                start.start.schedule = Schedule::SignIn { anyone };
            });
            let is_possible = move |anyone: bool| possible[usize::from(anyone)];
            lines.push(line(text::OF_WHOM, choice_menu(text::OF_WHOM, options, *anyone, is_possible, set)));
        }
    }
    if !schedule.has_time() {
        let delay = start.start.delay;
        let options = choices(with(&DELAYS, delay), |delay| text::start_delay(*delay));
        let set = put_in_start(form.clone(), id, |start, delay| start.start.delay = delay);
        lines.push(line(text::DELAY, choice_menu(text::DELAY, options, delay, |_| true, set)));
    }
    lines.push(repeat_line(start, form));
    lines.push(end_line(start, boxes, form));

    let zones = [start.first.from.filter(|_| schedule.has_time()), start.first.until];
    let zone = zones.into_iter().flatten().find_map(|moment| moment.zone);
    let zone = zone.map(|zone| hint("time-zone", text::time_zone(zone), cx));
    let reasons = reasons.into_iter().enumerate().map(|(ix, reason)| {
        Label::new(reason).id(("why-not", ix)).text_xs().text_color(cx.theme().muted_foreground)
    });
    v_flex()
        .gap_3()
        .child(card(lines, cx))
        .child(v_flex().px_1().gap_1().children(hints).children(reasons).children(zone))
}

/// Each once.
fn add_reason(reasons: &mut Vec<String>, result: &Result<(), Flaw>) {
    let reason = result.as_ref().err().map(ToString::to_string);
    reasons.extend(reason.filter(|reason| !reasons.contains(reason)));
}

fn weekday_boxes(weekdays: &[u8], id: usize, form: &Entity<TaskEditor>) -> Div {
    let boxes = WEEK.map(|day| {
        let name = text::weekday(day);
        let set = put_in_start(form.clone(), id, move |start, is_in| {
            if let Schedule::Weekly { weekdays, .. } = &mut start.start.schedule {
                set_member(weekdays, day, is_in);
            }
        });
        check(("weekday", usize::from(day)), text::short(name).into(), weekdays.contains(&day), set)
            .accessibility_label(name)
            .w(px(72.))
    });
    h_flex().w_full().flex_wrap().gap_y_2().children(boxes)
}

fn month_boxes(months: &[u8], id: usize, form: &Entity<TaskEditor>) -> Div {
    let boxes = (1..=12_u8).map(|month| {
        let name = text::month(month);
        let set = put_in_start(form.clone(), id, move |start, is_in| {
            if let Schedule::Monthly { months, .. } = &mut start.start.schedule {
                set_member(months, month, is_in);
            }
        });
        check(("month", usize::from(month)), text::short(name).into(), months.contains(&month), set)
            .accessibility_label(name)
            .w(px(84.))
    });
    let set_all = put_in_start(form.clone(), id, |start, all: bool| {
        if let Schedule::Monthly { months, .. } = &mut start.start.schedule {
            *months = if all { (1..=12).collect() } else { Vec::new() };
        }
    });
    let all = check("all-months", text::ALL_MONTHS.into(), months.len() == 12, set_all)
        .indeterminate((1..12).contains(&months.len()));
    v_flex().gap_2().child(all).child(h_flex().w_full().flex_wrap().gap_y_2().children(boxes))
}

fn repeat_line(start: &StartForm, form: &Entity<TaskEditor>) -> Div {
    let every = start.start.repeat.map(|repeat| repeat.every);
    let options = choices(with(&REPEATS, every), |every| text::repeat(*every));
    let set = put_in_start(form.clone(), start.id, StartForm::set_repeat);
    let how_often = choice_menu(text::REPEAT, options, every, |_| true, set);
    let how_long = start.start.repeat.map(|repeat| {
        // It has to last more than the time between two runs.
        let usual = LASTING.into_iter().filter(|time| time.is_none_or(|time| time > repeat.every));
        let usual: Vec<Option<u64>> = usual.collect();
        let options = choices(with(&usual, repeat.lasting), |time| text::repeat_lasting(*time));
        let set = put_in_start(form.clone(), start.id, |start, lasting| {
            if let Some(repeat) = &mut start.start.repeat {
                repeat.lasting = lasting;
            }
        });
        choice_menu(text::REPEAT_LASTING, options, repeat.lasting, |_| true, set)
    });
    line(text::REPEAT, h_flex().gap_2().child(how_often).children(how_long))
}

fn end_line(start: &StartForm, boxes: &StartBoxes, form: &Entity<TaskEditor>) -> Div {
    let (id, form) = (start.id, form.clone());
    let ends = check("ends", text::ENDS_AT.into(), start.until.is_some(), move |ends, window, cx| {
        form.update(cx, |form, cx| form.set_end(id, ends, window, cx));
    });
    let when = start.until.is_some().then(|| {
        let day = boxes.end_day.show("end-day", text::LAST_DATE, 110.);
        h_flex().gap_2().child(day).child(boxes.end_hour.show("end-hour", text::LAST_HOUR, 70.))
    });
    line(text::ENDS, h_flex().gap_4().child(ends).children(when))
}

fn program(editor: &TaskEditor, cx: &App) -> Div {
    const WIDTH: f32 = 430.;
    let has_full_rights = editor.choices.draft.run_as.has_full_rights();
    let command = editor.command.show("task-program", text::PROGRAM, WIDTH);
    let arguments = editor.arguments.show("task-arguments", text::ARGUMENTS, WIDTH);
    let folder = editor.folder.show("task-folder", text::START_FOLDER, WIDTH);
    let lines = vec![
        line(text::PROGRAM, command),
        line(text::ARGUMENTS, arguments),
        line(text::START_FOLDER, folder),
    ];
    let hints = [
        Some(("arguments-hint", text::ARGUMENTS_HINT)),
        Some(("folder-hint", text::START_FOLDER_HINT)),
        has_full_rights.then_some(("full-rights-program", text::FULL_RIGHTS_PROGRAM)),
        has_full_rights.then_some(("full-rights-confirm", text::FULL_RIGHTS_CONFIRM)),
    ];
    let hints = hints.into_iter().flatten().map(|(id, text)| hint(id, text.into(), cx));
    v_flex().gap_3().child(card(lines, cx)).child(v_flex().px_1().gap_1().children(hints))
}

fn options(editor: &TaskEditor, form: &Entity<TaskEditor>, cx: &App) -> Div {
    let options = editor.choices.draft.options;
    type Set = fn(&mut TaskOptions, bool);
    let checks: [(&'static str, &'static str, bool, Set); 3] = [
        ("run-if-missed", text::RUN_IF_MISSED, options.run_if_missed, |options, on| {
            options.run_if_missed = on;
        }),
        ("start-on-battery", text::START_ON_BATTERY, options.start_on_battery, |options, on| {
            options.start_on_battery = on;
        }),
        ("keep-on-battery", text::KEEP_ON_BATTERY, options.keep_on_battery, |options, on| {
            options.keep_on_battery = on;
        }),
    ];
    let mut lines: Vec<Div> = Vec::new();
    for (id, label, checked, set) in checks {
        let set = put(form.clone(), move |choices, on| set(&mut choices.draft.options, on));
        lines.push(h_flex().w_full().min_h(LINE).child(check(id, label.into(), checked, set)));
    }
    let limits = choices(with(&TIME_LIMITS, options.time_limit), |limit| text::time_limit(*limit));
    let set_limit = put(form.clone(), |choices, limit| choices.draft.options.time_limit = limit);
    let limit = choice_menu(text::TIME_LIMIT, limits, options.time_limit, |_| true, set_limit);
    lines.push(line(text::TIME_LIMIT, limit));
    let ways = [IfRunning::Ignore, IfRunning::Parallel, IfRunning::Queue, IfRunning::StopExisting];
    let ways = choices(ways.to_vec(), |way| words::if_running(*way).into());
    let set_way = put(form.clone(), |choices, way| choices.draft.options.if_running = way);
    let way = choice_menu(text::IF_RUNNING, ways, options.if_running, |_| true, set_way);
    lines.push(line(text::IF_RUNNING, way));
    v_flex().child(card(lines, cx))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{
        Change, Choices, DAY, EntryId, EventKind, EventQuestion, EventStart, Flaw, HOUR, KINDS, LocalTime,
        Moment, Program, Repeat, RunAs, Schedule, Start, StartForm, TaskDraft, TaskOptions, TaskPath, When,
        check_schedule, check_start, days_of_month, empty_start, kind_of, set_member, usual_schedule,
        without_quotes,
    };

    use rsvc_core::task_event::EventValue;

    const NOW: LocalTime = LocalTime { year: 2026, month: 12, day: 31, hour: 23, minute: 40 };

    fn moment(text: &str) -> Option<Moment> {
        Some(Moment::parse(text).unwrap())
    }

    fn event() -> EventQuestion {
        EventQuestion::Kind(EventKind::new("Contoso/Admin", "Contoso", Some(7)))
    }

    /// Every kind of start, with all that the form keeps without showing it.
    fn all_starts() -> Vec<Start> {
        let from = moment("2026-12-24T09:05:30+01:00");
        let timed = |schedule| Start {
            from,
            until: moment("2027-12-24T09:05:07"),
            repeat: Some(Repeat { every: 77, lasting: Some(DAY), stop_at_end: true }),
            random_delay: Some(90),
            time_limit: Some(HOUR),
            ..empty_start(schedule)
        };
        vec![
            timed(Schedule::Once),
            timed(Schedule::Daily { every: 45 }),
            timed(Schedule::Weekly { every: 2, weekdays: vec![0, 3, 6] }),
            timed(Schedule::Monthly { days: vec![1, 30, 31], last: true, months: vec![2, 7] }),
            timed(Schedule::Monthly { days: Vec::new(), last: true, months: (1..=12).collect() }),
            Start { from, delay: Some(45), ..empty_start(Schedule::SignIn { anyone: false }) },
            Start { enabled: false, ..empty_start(Schedule::Startup) },
            Start { delay: Some(45), ..empty_start(Schedule::Event(EventStart::new(event()))) },
            Start {
                enabled: false,
                ..empty_start(Schedule::Event(EventStart {
                    question: EventQuestion::Written(
                        "<QueryList>\n\t<!-- of others -->\r\n</QueryList> ".into(),
                    ),
                    values: vec![EventValue { name: "Text".into(), query: "Event/EventData/Data".into() }],
                }))
            },
        ]
    }

    fn draft(starts: Vec<Start>) -> TaskDraft {
        TaskDraft {
            description: "Two\r\nlines".into(),
            enabled: false,
            run_as: RunAs::Me,
            starts,
            program: Program {
                command: " \"odd\" ".into(),
                arguments: "a\tb ".into(),
                folder: r"C:\Example ".into(),
            },
            options: TaskOptions { time_limit: Some(77), ..Default::default() },
        }
    }

    fn good_program() -> Program {
        Program { command: r"C:\Program Files\Example\example.exe".into(), ..Default::default() }
    }

    #[test]
    fn what_is_not_touched_stays_as_it_is() {
        let before = draft(all_starts());
        let form = Choices::of(TaskPath(r"\Example".into()), &before, NOW);
        assert_eq!(form.draft(), Ok(before));
        assert_eq!(form.change(), Err(None), "there is nothing to continue with");
    }

    #[test]
    fn one_choice_changes_only_itself() {
        let mut before = draft(all_starts());
        before.program = good_program();
        let mut form = Choices::of(TaskPath(r"\Example".into()), &before, NOW);
        form.change_start(1, |start| start.every = "3".into());
        let mut expected = before.clone();
        expected.starts[1].schedule = Schedule::Daily { every: 3 };
        assert_eq!(form.draft().as_ref(), Ok(&expected));

        // Another time has its own seconds, another day has the same as before.
        form.change_start(1, |start| start.from.day = "2027-01-02".into());
        expected.starts[1].from = moment("2027-01-02T09:05:30+01:00");
        assert_eq!(form.draft().as_ref(), Ok(&expected));
        form.change_start(1, |start| start.from.hour = "10:00".into());
        expected.starts[1].from = moment("2027-01-02T10:00:00+01:00");
        assert_eq!(form.draft().as_ref(), Ok(&expected));

        form.remove_start(0);
        expected.starts.remove(0);
        assert_eq!(form.draft(), Ok(expected));
    }

    #[test]
    fn a_kind_and_back() {
        for first in all_starts() {
            let kind = kind_of(&first.schedule);
            let mut form = StartForm::new(0, first.clone(), NOW);
            for other in KINDS {
                form.set_kind(other);
                let start = form.result().unwrap();
                assert_eq!(kind_of(&start.schedule), other);
                assert!(start.from.is_some() || !start.schedule.has_time(), "{other:?}");
                assert!(start.delay.is_none() || !start.schedule.has_time(), "{other:?}");
                assert!(start.random_delay.is_none() || start.schedule.has_time(), "{other:?}");
                form.set_kind(kind);
                assert_eq!(form.result().as_ref(), Ok(&first), "through {other:?}");
            }
        }
    }

    #[test]
    fn dates_that_do_not_exist() {
        let written = |day: &str, hour: &str| {
            let from = When { day: day.into(), hour: hour.into() }.moment(None)?;
            let start = Start { from: Some(from), ..empty_start(Schedule::Once) };
            check_start(RunAs::Me, start).map(|()| from)
        };
        assert_eq!(written(" 2028-02-29 ", "9:5").ok(), moment("2028-02-29T09:05:00"));
        for (day, hour) in [
            ("2027-02-29", "09:00"),
            ("2027-04-31", "09:00"),
            ("26-12-25", "09:00"),
            ("2027-04-01", "24:00"),
            ("2027-04-01", "09:00Z"),
            ("2027-04-01", ""),
            ("", "09:00"),
            ("tomorrow", "09:00"),
        ] {
            assert_eq!(written(day, hour), Err(Flaw::WrongDate), "{day} {hour}");
        }
    }

    #[test]
    fn what_is_written() {
        assert_eq!(days_of_month("15, 1;1 31"), Ok(vec![1, 15, 31]));
        assert_eq!(days_of_month(" "), Ok(Vec::new()));
        assert_eq!(days_of_month("0"), Err(Flaw::WrongNumber));
        assert_eq!(days_of_month("1, x"), Err(Flaw::WrongNumber));
        assert_eq!(without_quotes(r#" "C:\A B\c.exe" "#), r"C:\A B\c.exe");
        assert_eq!(without_quotes(r#"""#), r#"""#);
        let mut days = vec![1, 3];
        set_member(&mut days, 2, true);
        set_member(&mut days, 2, true);
        set_member(&mut days, 1, false);
        assert_eq!(days, [2, 3]);
    }

    #[test]
    fn a_repeat_lasts_more_than_its_interval() {
        let start =
            Start { from: moment("2027-01-01T09:00:00"), ..empty_start(Schedule::Daily { every: 1 }) };
        let mut form = StartForm::new(0, start, NOW);
        form.set_repeat(Some(HOUR));
        assert_eq!(form.start.repeat, Some(Repeat { every: HOUR, lasting: Some(DAY), stop_at_end: false }));
        form.start.repeat = Some(Repeat { every: HOUR, lasting: Some(2 * HOUR), stop_at_end: true });
        form.set_repeat(Some(12 * HOUR));
        assert_eq!(
            form.start.repeat,
            Some(Repeat { every: 12 * HOUR, lasting: Some(DAY), stop_at_end: true })
        );
        form.set_repeat(None);
        assert_eq!(form.start.repeat, None);
    }

    #[test]
    fn the_end_that_is_proposed_comes_after_the_start() {
        let mut form = Choices::create();
        let id = form.add_start(NOW);
        let from = form.start(id).unwrap().result().unwrap().from;
        assert_eq!(from, moment("2027-01-01T00:00:00"), "the next hour, also in another year");
        form.change_start(id, |start| start.set_end(true, NOW));
        let end = |form: &Choices| form.start(id).unwrap().result().unwrap().until;
        assert_eq!(end(&form), moment("2027-01-31T00:00:00"));
        form.change_start(id, |start| start.set_end(false, NOW));
        assert_eq!(end(&form), None);
    }

    #[test]
    fn a_new_task_with_each_account_and_each_start() {
        for run_as in RunAs::ALL {
            let mut possible = 0;
            for kind in KINDS {
                let mut form = Choices::create();
                form.set("Example", run_as, good_program());
                let id = form.add_start(NOW);
                form.change_start(id, |start| start.set_kind(kind));
                if check_schedule(run_as, usual_schedule(kind)).is_err() {
                    assert!(matches!(form.change(), Err(Some(_))), "{run_as:?} {kind:?}");
                    continue;
                }
                possible += 1;
                let (entry, change) = form.change().unwrap();
                assert_eq!(entry, EntryId::Task(TaskPath(r"\Example".into())));
                let Change::CreateTask(draft) = change else { panic!("{change:?}") };
                assert_eq!((draft.run_as, draft.enabled), (run_as, true));
                assert_eq!(draft.starts.len(), 1);
                assert_eq!(kind_of(&draft.starts[0].schedule), kind);
            }
            assert!(possible >= 4, "{run_as:?}: the schedules are always possible");
        }
    }

    #[test]
    fn a_new_task_that_waits_for_an_event() {
        let EventQuestion::Kind(kind) = event() else { panic!("it is a kind") };
        let mut form = Choices::for_event(kind, NOW);
        assert!(matches!(form.change(), Err(Some(Flaw::Name))), "only the start is chosen");
        form.set("Example", RunAs::Me, good_program());
        let (_, change) = form.change().unwrap();
        let Change::CreateTask(draft) = change else { panic!("{change:?}") };
        assert_eq!(draft.starts, [empty_start(Schedule::Event(EventStart::new(event())))]);
        assert_ne!(form.add_start(NOW), 0, "each start has its own number");

        form.change_start(0, |start| start.event.log = " ".into());
        let flaw = form.change().unwrap_err().unwrap();
        assert!(flaw == Flaw::NoLog && form.is_missing(&flaw));
        form.change_start(0, |start| {
            start.event.set_written(true);
            start.event.question = "*".into();
        });
        assert_eq!(form.change(), Err(Some(Flaw::WrongQuestion)));
        assert!(!form.is_missing(&Flaw::WrongQuestion));
        form.change_start(0, |start| start.event.question.clear());
        assert!(form.is_missing(&Flaw::WrongQuestion));
    }

    #[test]
    fn starts_that_an_account_cannot_have() {
        let anybody = || Schedule::SignIn { anyone: true };
        let me = || Schedule::SignIn { anyone: false };
        for run_as in RunAs::ALL {
            assert_eq!(check_schedule(run_as, me()), Ok(()), "{run_as:?}");
            assert_eq!(check_schedule(run_as, anybody()).is_ok(), run_as.has_full_rights(), "{run_as:?}");
            let at_startup = check_schedule(run_as, Schedule::Startup);
            assert_eq!(at_startup.is_ok(), run_as.is_service_account(), "{run_as:?}");
        }
    }

    #[test]
    fn what_is_missing_or_wrong() {
        let mut form = Choices::create();
        let missing = |form: &Choices| {
            let flaw = form.change().unwrap_err().unwrap();
            form.is_missing(&flaw)
        };
        assert_eq!(form.change(), Err(Some(Flaw::Name)));
        assert!(missing(&form));
        form.set(r"a\b", RunAs::Me, Program::default());
        assert_eq!(form.change(), Err(Some(Flaw::Name)));
        assert!(!missing(&form), "it is there, but Windows does not accept it");
        form.set("Example", RunAs::Me, Program::default());
        assert_eq!(form.change(), Err(Some(Flaw::NoProgram)));
        form.set("Example", RunAs::Me, good_program());
        assert!(form.change().is_ok(), "without starts it runs on request");
        let id = form.add_start(NOW);
        form.change_start(id, |start| start.from.day = "x".into());
        assert_eq!(form.change(), Err(Some(Flaw::WrongDate)));
        assert!(!missing(&form));
        form.remove_start(id);
        let tool = Program { command: "tool.exe".into(), ..Default::default() };
        form.set("Example", RunAs::System, tool);
        assert_eq!(form.change(), Err(Some(Flaw::IncompletePath)));
        let variable = Program { command: r"%windir%\a.exe".into(), ..Default::default() };
        form.set("Example", RunAs::System, variable);
        assert!(matches!(form.change(), Err(Some(Flaw::Variable | Flaw::IncompletePath))));
    }
}
