//! Tasks that start when an event happens: see `docs/events.md`. Called by `tools/vm/task-events.ps1`, which writes the events and
//! looks at what starts.
//!
//! The starts made here begin in a far year, so no event starts them. Only those of [`make_real`] are ready at once.

use super::{FULL_RIGHTS, Test, draft, far, named, part, start};
use crate::vm::{LAST_QUESTION, QUESTIONS, answer_questions, is_virtual_machine};
use rsvc_core::{
    change::{self, Change, Command, Refusal},
    model::TaskPath,
    protocol::Answer,
    row::EntryId,
    source::{ChangeError, ChangeSource, SourceError, TaskControl as _, TaskSource as _},
    task_draft::{Flaw, Program, RunAs, Schedule, Start, TaskDraft},
    task_event::{
        EventKind, EventQuestion, EventStart, EventValue, SERVICE_MANAGER, Subject, TASK_SCHEDULER,
    },
};
use rsvc_platform::helper::Helper;
use std::{sync::atomic::Ordering, thread};

/// Made by the script, with a question on several lines and with values for the program.
const OTHERS: [(&str, bool); 2] =
    [(r"\rsvc-test\other-event-mine", false), (r"\rsvc-test\other-event-system", true)];
const HISTORY: &str = "Microsoft-Windows-TaskScheduler/Operational";
/// Its events are written by the script.
const SOURCE: &str = "rsvc-test";
/// Of a service and of two tasks of the script.
const SERVICE: (&str, &str) = ("rsvc-test-on-a", "RSVC on: à &b <c> > 'd'");
const ENDS_BADLY: &str = r"\rsvc-test\on-badly";
const ENDS_WELL: &str = r"\rsvc-test\on-well";

fn on(question: EventQuestion) -> Start {
    let schedule = Schedule::Event(EventStart::new(question));
    Start { from: far("2035-03-01T09:30:00"), ..start(schedule) }
}

fn kind(log: &str, source: &str, id: Option<u16>) -> EventQuestion {
    EventQuestion::Kind(EventKind::new(log, source, id))
}

fn about(log: &str, source: &str, id: u16, about: Subject) -> EventQuestion {
    EventQuestion::Kind(EventKind { about: Some(about), ..EventKind::new(log, source, Some(id)) })
}

fn service() -> Subject {
    Subject::Service { name: SERVICE.0.into(), display_name: SERVICE.1.into() }
}

/// As a person would write it.
fn written(events: &str) -> EventQuestion {
    EventQuestion::Written(format!(
        "<QueryList>\n  <!-- more than one -->\n  <Query Id=\"0\" Path=\"Application\">\n    <Select Path=\"Application\">*[System[Provider[@Name='{SOURCE}'] and ({events})]]</Select>\n    <Suppress Path='Application'>*[System[(Level &gt; 4)]]</Suppress>\n  </Query>\n</QueryList>"
    ))
}

/// One of each kind.
fn starts() -> Vec<(&'static str, Vec<Start>)> {
    let task = |path: &str| Subject::Task(path.into());
    vec![
        ("any event of a log", vec![on(kind("Application", "", None))]),
        ("the events of a source", vec![on(kind("System", SERVICE_MANAGER, None))]),
        ("a number of a source", vec![on(kind("Application", SOURCE, Some(9999)))]),
        ("a number of a log with a long name", vec![on(kind(HISTORY, "", Some(0)))]),
        (
            "a source with letters that XML does not hold",
            vec![on(kind("Application", "à &\"b\" <c> > d", Some(1)))],
        ),
        ("a source with an apostrophe", vec![on(kind("Application", "Bob's", Some(65535)))]),
        // It stays a name: this is not another condition.
        ("a source that looks like a condition", vec![on(kind("Application", "x'] or *[System", Some(1)))]),
        ("a service", vec![on(about("System", SERVICE_MANAGER, 7023, service()))]),
        ("a task", vec![on(about(HISTORY, TASK_SCHEDULER, 101, task(ENDS_BADLY)))]),
        (
            "a task that ends with an error",
            vec![on(about(HISTORY, TASK_SCHEDULER, 201, Subject::TaskWithError(ENDS_BADLY.into())))],
        ),
        ("a question in XML", vec![on(written("EventID=9998 or EventID=9999"))]),
        (
            "several, with what goes with them",
            vec![
                Start { delay: Some(45), ..on(kind("Application", SOURCE, Some(9998))) },
                start(Schedule::Daily { every: 2 }),
                Start { enabled: false, ..on(written("EventID=9998")) },
                Start {
                    until: far("2036-03-01T09:30:00"),
                    time_limit: Some(1800),
                    ..on(kind("Setup", "", None))
                },
            ],
        ),
    ]
}

/// As an administrator. Returns the number of failed checks.
pub fn run() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    thread::spawn(answer_questions);
    let mut test = Test::new(Helper::default());
    test.every_event();
    test.events_in_edits();
    test.events_of_other_programs();
    test.who_can_write_is_said();
    test.hostile_events();
    test.end()
}

/// Nobody knew whether Windows lets a user without administrator rights do it. Either answer is good, if the app tells it: the task
/// is as it was asked, or there is none. When Windows refuses, the app asks for the administrator rights, and here nobody gives them.
pub fn run_as_user() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    let mut test = Test::new(super::Nobody);
    let path = named("on-as-user");
    let mut refused = 0;
    for log in ["Application", "System", HISTORY, "Security"] {
        let wanted = TaskDraft { starts: vec![on(kind(log, "", Some(9999)))], ..draft(RunAs::Me) };
        let created = change::plan(
            &test.snapshot(&path),
            &EntryId::Task(path.clone()),
            &[Change::CreateTask(wanted.clone())],
        );
        let Ok(plan) = created else {
            test.check(&format!("{log}: the app offers it"), false, &created);
            continue;
        };
        let answer = test.router.execute(&plan.commands);
        println!("        a normal user asks for a task on an event of {log}: Windows says {answer:?}");
        if answer == Ok(Answer::Done) {
            test.is_as(&path, &wanted);
            let to = TaskDraft { starts: vec![on(written("EventID=9999"))], ..wanted };
            test.there_and_back("  another question", &path, &Change::EditTask(to), false);
            test.delete(&path);
        } else {
            refused += 1;
            let is_asked = answer == Err(ChangeError::Declined);
            test.check(&format!("{log}: the app asks for the administrator rights"), is_asked, &answer);
            let status = test.tasks.status(&path);
            test.check("  it was not made", status == Err(SourceError::NotFound), &status);
        }
    }
    let asked = super::ASKED_NOBODY.load(Ordering::SeqCst);
    test.check("the helper was asked only for what Windows refused", asked == refused, (asked, refused));
    // Theirs run with full rights, whatever starts them.
    for (name, run_as) in FULL_RIGHTS {
        let to = TaskDraft { starts: vec![on(kind("Application", "", None))], ..draft(run_as) };
        let edited = test.tasks.edit(&TaskPath(name.into()), &to);
        test.check(&format!("{name}: the user cannot give it an event"), edited.is_err(), &edited);
    }
    test.end()
}

/// Tasks that start for real, with the names that the script expects.
pub fn make_real() -> usize {
    assert!(is_virtual_machine(), "these tests change the PC: they run only in a virtual machine");
    thread::spawn(answer_questions);
    let mut test = Test::new(Helper::default());
    let failed = |path: &str| about(HISTORY, TASK_SCHEDULER, 201, Subject::TaskWithError(path.into()));
    for (name, question) in [
        ("on-number", kind("Application", SOURCE, Some(77))),
        ("on-xml", written("EventID=79 or EventID=80")),
        ("on-service", about("System", SERVICE_MANAGER, 7023, service())),
        ("on-badly", failed(ENDS_BADLY)),
        ("on-well", failed(ENDS_WELL)),
    ] {
        let program = Program { arguments: "-n 1 127.0.0.1".into(), ..draft(RunAs::System).program };
        let starts = vec![start(Schedule::Event(EventStart::new(question)))];
        test.create(&named(name), &TaskDraft { starts, program, ..draft(RunAs::System) });
    }
    // They stay for the script, which removes them.
    test.failed
}

impl<H: ChangeSource> Test<H> {
    fn every_event(&mut self) {
        let path = named("on-start");
        for run_as in RunAs::ALL {
            for (what, starts) in starts() {
                let create = Change::CreateTask(TaskDraft { starts, ..draft(run_as) });
                self.there_and_back(&format!("{run_as:?}: {what}"), &path, &create, run_as.has_full_rights());
            }
        }
    }

    fn events_in_edits(&mut self) {
        let path = named("on-edit");
        for run_as in RunAs::ALL {
            let asks = run_as.has_full_rights();
            let from =
                TaskDraft { starts: vec![on(kind("Application", SOURCE, Some(9999)))], ..draft(run_as) };
            self.create(&path, &from);
            let daily = ("a time in the place of an event", vec![start(Schedule::Daily { every: 1 })]);
            for (what, starts) in starts().into_iter().chain([daily]) {
                let to = TaskDraft { starts, ..from.clone() };
                if to != from {
                    self.there_and_back(
                        &format!("{run_as:?}: edit to {what}"),
                        &path,
                        &Change::EditTask(to),
                        asks,
                    );
                }
            }
            self.there_and_back(&format!("{run_as:?}: delete it"), &path, &Change::DeleteTask, asks);
            self.delete(&path);
        }
    }

    /// The question and the values that somebody else wrote stay as they are, letter by letter, whatever else changes.
    fn events_of_other_programs(&mut self) {
        for (name, asks) in OTHERS {
            let path = TaskPath(name.into());
            let found = self.windows.draft(&path);
            let read = self.tasks.definition(&path).map(|definition| definition.draft);
            let is_same = matches!((&found, &read), (Ok(found), Ok(Ok(read))) if found == read);
            self.check(&format!("{name}: Windows and the app say the same"), is_same, (&found, &read));
            let (Ok(from), Ok(before)) = (found, self.look(&path)) else { continue };
            let has_all = from
                .events()
                .any(|event| matches!(event.question, EventQuestion::Written(_)) && event.values.len() == 2);
            self.check("  the question and the values are there", has_all, &from);
            let values = part(&before.xml, "ValueQueries").to_owned();
            let question = part(&before.xml, "Subscription").to_owned();
            println!("        Windows keeps the question as {question:?}");
            self.check("  the definition has them too", !values.is_empty() && !question.is_empty(), &before);

            let edit = |change: &dyn Fn(&mut TaskDraft)| {
                let mut to = from.clone();
                change(&mut to);
                to
            };
            let another = kind("Application", SOURCE, Some(9998));
            for (what, keeps_question, to) in [
                ("the description", true, edit(&|to| to.description = "Another <one>".into())),
                ("the arguments", true, edit(&|to| to.program.arguments = "-n 5 $(Name) $(Text)".into())),
                ("the delay", true, edit(&|to| to.starts[0].delay = Some(75))),
                ("whether the start is enabled", true, edit(&|to| to.starts[0].enabled ^= true)),
                ("the end of the start", true, edit(&|to| to.starts[0].until = far("2037-01-01T00:00:00"))),
                ("one more start, before", true, edit(&|to| to.starts.insert(0, on(another.clone())))),
                ("one more start, after", true, edit(&|to| to.starts.push(on(another.clone())))),
                (
                    "the question",
                    false,
                    edit(&|to| {
                        if let Schedule::Event(event) = &mut to.starts[0].schedule {
                            event.question = another.clone();
                        }
                    }),
                ),
            ] {
                let commands = match self.commands(&path, &Change::EditTask(to.clone())) {
                    // A variable is not good for a task with full rights, wherever its value comes from.
                    Err(Refusal::Flaw(Flaw::Variable)) if asks && what == "the arguments" => continue,
                    Err(refusal) => {
                        self.check(&format!("{name}: edit {what}"), false, &refusal);
                        continue;
                    }
                    Ok(commands) => commands,
                };
                self.ask(&format!("{name}: edit {what}"), &commands, asks);
                self.is_as(&path, &to);
                let after = self.look(&path);
                let xml = after.as_ref().map_or("", |after| after.xml.as_str());
                self.check("  the values are untouched", xml.contains(&values), xml);
                if keeps_question {
                    self.check("  the question is untouched", xml.contains(&question), xml);
                }
                self.undo(&path, &commands, asks);
                let after = self.look(&path);
                self.check("  as before", after.as_ref() == Ok(&before), (&before, &after));
            }

            // This app would not know how to write the values again.
            let snapshot = self.snapshot(&path);
            let gone = Change::EditTask(TaskDraft { starts: Vec::new(), ..from.clone() });
            let plan = change::plan(&snapshot, &EntryId::Task(path.clone()), &[gone]);
            let is_said = plan
                .as_ref()
                .is_ok_and(|plan| plan.notes.iter().any(|note| note.contains("cannot be undone")));
            self.check("  without its start: the preview says that there is no undo", is_said, &plan);
        }
    }

    /// Whoever can write in the log can start the task: the person who says yes has to know it.
    fn who_can_write_is_said(&mut self) {
        let path = named("on-question");
        // As long as it can be, with something to recognize at the end.
        let mut long = String::from("<QueryList><Query Id=\"0\" Path=\"System\">");
        for id in 9001..9020 {
            long += &format!("<Select Path=\"System\">*[System[(EventID={id})]]</Select>");
        }
        long += "<Select Path=\"Application\">*[System[Provider[@Name='the-very-end']]]</Select></Query></QueryList>";
        for (what, question, everybody, end) in [
            (
                "Application",
                kind("Application", SOURCE, Some(9999)),
                Some("log “Application”"),
                "number 9999",
            ),
            ("the history of the tasks", kind(HISTORY, "", Some(9999)), Some(HISTORY), "number 9999"),
            ("System", kind("System", "", Some(9999)), None, "number 9999"),
            ("Security", kind("Security", "", Some(9999)), None, "number 9999"),
            (
                "a long question on two logs",
                EventQuestion::Written(long),
                Some("log “Application”"),
                "the-very-end",
            ),
        ] {
            self.create(&path, &TaskDraft { starts: vec![on(question)], ..draft(RunAs::System) });
            let said = LAST_QUESTION.lock().unwrap().clone();
            let warnings: Vec<&str> = said.lines().filter(|line| line.contains("can write in")).collect();
            let is_right = match everybody {
                Some(log) => warnings.len() == 1 && warnings[0].contains(log),
                None => warnings.is_empty(),
            };
            self.check(&format!("{what}: the question says who can start it"), is_right, &said);
            self.check("  and which events, whole", said.contains(end), &said);
            self.delete(&path);
        }
    }

    /// Straight to the helper, and to the app for a task without full rights. Nothing is made, and nobody is asked.
    fn hostile_events(&mut self) {
        let (hostile, full) = (named("on-hostile"), named("on-full"));
        let from = TaskDraft { starts: vec![on(kind("System", "", Some(9999)))], ..draft(RunAs::System) };
        self.create(&full, &from);
        let with_values = |question| {
            let value = EventValue { name: "Name".into(), query: "Event/EventData/Data".into() };
            let schedule = Schedule::Event(EventStart { question, values: vec![value] });
            Start { schedule, ..on(kind("System", "", None)) }
        };
        let create = |run_as, start: Start| {
            let draft = TaskDraft { starts: vec![start], ..draft(run_as) };
            Command::CreateTask { path: hostile.clone(), draft }
        };
        let question = |text: &str| on(EventQuestion::Written(text.into()));
        let one = |path: &str| {
            question(&format!("<QueryList><Query><Select Path=\"{path}\">*</Select></Query></QueryList>"))
        };
        let flaw = |flaw| Some(Refusal::Flaw(flaw));
        let other_source = |source: &str| on(kind("Application", source, Some(1)));
        // Without a reason, it is enough that nothing is done. The last column: it is wrong also without full rights.
        let starts: Vec<(&str, Start, Option<Refusal>, bool)> = vec![
            (
                "values of the event for the program",
                with_values(kind("System", "", Some(1))),
                flaw(Flaw::EventValues),
                true,
            ),
            ("no log", on(kind(" ", "", Some(1))), flaw(Flaw::NoLog), true),
            ("a log that does not exist", on(kind("rsvc-none/Operational", "", Some(1))), None, true),
            (
                "a log that adds a condition",
                on(kind("Application\"><Select Path=\"Security", "", None)),
                flaw(Flaw::EventName),
                true,
            ),
            (
                "a file in the place of a log",
                on(kind(r"C:\Windows\a.evtx", "", None)),
                flaw(Flaw::EventName),
                true,
            ),
            (
                "a source with every kind of quotes",
                other_source("a\"'] or *[System"),
                flaw(Flaw::EventName),
                true,
            ),
            (
                "a source with characters that cannot be seen",
                other_source("a\u{200B}b"),
                flaw(Flaw::HiddenCharacter),
                true,
            ),
            (
                "a log written in the other direction",
                on(kind("\u{202E}noitacilppA", "", None)),
                flaw(Flaw::HiddenCharacter),
                true,
            ),
            ("a very long source", other_source(&"x".repeat(300)), flaw(Flaw::TooLong), true),
            ("a question that is not XML", question("*[System[EventID=1]]"), None, true),
            ("a question that is not complete", question("<QueryList><Query Path=\"System\">"), None, true),
            ("an empty question", question(" "), flaw(Flaw::WrongQuestion), true),
            ("a question about a file", one(r"file://C:\Windows\a.evtx"), None, true),
            ("a question about a log that does not exist", one("rsvc-none/Operational"), None, true),
            (
                "a question with a condition that Windows does not have",
                question(
                    "<QueryList><Query Path=\"System\"><Select>*[nothing(]</Select></Query></QueryList>",
                ),
                None,
                true,
            ),
            (
                "a question with names of its own",
                question(
                    "<!DOCTYPE a [<!ENTITY b \"System\">]><QueryList><Query Path=\"System\"><Select>*</Select></Query></QueryList>",
                ),
                None,
                true,
            ),
            (
                "a question with characters that cannot be seen",
                one("System\u{200B}"),
                flaw(Flaw::HiddenCharacter),
                false,
            ),
            (
                "a question too long to be read",
                question(&format!(
                    "<QueryList><!--{}--><Query><Select Path=\"System\">*</Select></Query></QueryList>",
                    "x".repeat(2500)
                )),
                flaw(Flaw::TooLong),
                false,
            ),
        ];
        let before = self.look(&full);
        let asked = QUESTIONS.load(Ordering::SeqCst);
        let is_right = |answer: &Result<Answer, _>, reason: &Option<Refusal>| match reason {
            Some(reason) => *answer == Ok(Answer::Refused(reason.clone())),
            None => matches!(answer, Ok(Answer::Refused(_) | Answer::Failed { done: 0, .. })),
        };
        let mut helper = Helper::default();
        for (what, start, reason, always) in starts {
            let answer = helper.execute(&[create(RunAs::System, start.clone())]);
            self.check(&format!("refused by the helper: {what}"), is_right(&answer, &reason), &answer);
            if always {
                let answer = self.router.execute(&[create(RunAs::Me, start)]);
                self.check("  refused by the app, for me", is_right(&answer, &None), &answer);
            }
            let status = self.tasks.status(&hostile);
            self.check("  it was not made", status == Err(SourceError::NotFound), &status);
        }
        // Also into a task that is there: a value would come from whoever writes the event.
        let to = TaskDraft { starts: vec![with_values(kind("System", "", Some(9999)))], ..from.clone() };
        for (what, from) in [("said", from), ("hidden in what was there", to.clone())] {
            let edit = Command::EditTask { path: full.clone(), from, to: to.clone() };
            let answer = helper.execute(&[edit]);
            self.check(
                &format!("refused by the helper: new values, {what}"),
                is_right(&answer, &None),
                &answer,
            );
        }
        let after = self.look(&full);
        self.check("  nothing changed", after == before, (&before, &after));
        let questions = QUESTIONS.load(Ordering::SeqCst) - asked;
        self.check("  nobody was asked anything", questions == 0, questions);
        self.delete(&full);
    }
}
