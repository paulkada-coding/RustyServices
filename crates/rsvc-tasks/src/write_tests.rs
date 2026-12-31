use super::*;
use rsvc_core::{
    task_draft::{Moment, Program, TaskOptions},
    task_event::{EventKind, EventQuestion, EventStart, Subject},
    time::LocalTime,
};

const ME: &str = "S-1-5-21-1-2-3-1001";

fn find(name: &str) -> Option<String> {
    name.eq_ignore_ascii_case(r"PC\Ann").then(|| ME.into())
}

const ACCOUNTS: Accounts = Accounts { me: ME, find: &find };

/// As Windows writes it, with something that this app does not know and a comment, which Windows would not keep.
const XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.6" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Date>2026-01-01T10:00:00</Date>
    <Author>Contoso &amp; sons</Author>
    <URI>\Example</URI>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>PC\Ann</UserId>
      <LogonType>InteractiveToken</LogonType>
    </Principal>
  </Principals>
  <Settings>
    <!-- a note -->
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <Priority>4</Priority>
    <NewSetting mode="a">  <Inner/>x</NewSetting>
  </Settings>
  <Triggers>
    <TimeTrigger id="first">
      <StartBoundary>2026-12-24T14:05:00</StartBoundary>
    </TimeTrigger>
    <LogonTrigger id="second">
      <Enabled>true</Enabled>
      <UserId>PC\Ann</UserId>
    </LogonTrigger>
    <CalendarTrigger>
      <StartBoundary>2026-12-24T14:05:00+01:00</StartBoundary>
      <ScheduleByDay>
        <DaysInterval>1</DaysInterval>
      </ScheduleByDay>
    </CalendarTrigger>
  </Triggers>
  <Actions Context="Author">
    <Exec>
      <Command>"C:\My Tools\a.exe"</Command>
      <Arguments>-a &quot;b&quot;</Arguments>
    </Exec>
  </Actions>
</Task>"#;

/// Windows ends the lines in this way.
fn xml() -> String {
    XML.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn read(xml: &str) -> TaskDraft {
    draft::draft(document(xml).unwrap().root_element(), &ACCOUNTS).unwrap()
}

/// The text after an edit, and what differs: the lines taken away and the lines added.
fn edited(xml: &str, change: impl FnOnce(&mut TaskDraft)) -> (String, Vec<String>, Vec<String>) {
    let mut draft = read(xml);
    change(&mut draft);
    let new = edit(xml, &draft, &ACCOUNTS).unwrap();
    assert_eq!(read(&new), draft);
    let lines =
        |text: &str| -> Vec<String> { text.split("\r\n").map(|line| line.trim().to_owned()).collect() };
    let (mut before, mut after) = (Vec::new(), lines(&new));
    for line in lines(xml) {
        match after.iter().position(|other| *other == line) {
            Some(found) => drop(after.remove(found)),
            None => before.push(line),
        }
    }
    (new, before, after)
}

fn at(schedule: Schedule) -> Start {
    let from = Some(Moment::from(LocalTime { year: 2026, month: 12, day: 24, hour: 14, minute: 5 }));
    Start {
        from: from.filter(|_| schedule.has_time()),
        schedule,
        enabled: true,
        until: None,
        repeat: None,
        delay: None,
        random_delay: None,
        time_limit: None,
    }
}

fn on(question: EventQuestion) -> Start {
    at(Schedule::Event(EventStart::new(question)))
}

/// With names that try to be a part of the question, or of the definition.
fn kind() -> EventKind {
    let about = Some(Subject::Task(r"\Bob's > ]]>".into()));
    EventKind { about, ..EventKind::new("Application", "A & B] or *</Select></Subscription>", Some(1)) }
}

/// As somebody else could write it: this app would write none of these.
const OTHERS: &str = "<QueryList>
  <!-- of others -->
  <Query Id=\"0\" Path=\"System\">
    <Select Path=\"System\">*[System[(Level=1  or Level=2) and TimeCreated[timediff(@SystemTime) &lt;= 1000]]]</Select>
    <Suppress Path=\"System\">*[EventData[Data=\"Bob's &amp; Ann's \u{200b}\"]]</Suppress>
  </Query>
</QueryList>";

fn example() -> TaskDraft {
    TaskDraft {
        description: "Two lines:\n<&> \u{1f600} \"'".into(),
        enabled: false,
        run_as: RunAs::System,
        starts: vec![
            Start {
                enabled: false,
                until: Moment::parse("2027-01-01T00:00:01Z"),
                repeat: Some(Repeat { every: 900, lasting: Some(93_784), stop_at_end: true }),
                random_delay: Some(60),
                time_limit: Some(7200),
                ..at(Schedule::Once)
            },
            Start {
                repeat: Some(Repeat { every: 60, lasting: None, stop_at_end: false }),
                ..at(Schedule::Daily { every: 3 })
            },
            Start { random_delay: Some(5), ..at(Schedule::Weekly { every: 2, weekdays: vec![0, 6] }) },
            at(Schedule::Monthly { days: vec![1, 31], last: true, months: vec![1, 12] }),
            at(Schedule::Monthly { days: vec![], last: true, months: vec![2] }),
            Start { delay: Some(90), ..at(Schedule::SignIn { anyone: false }) },
            at(Schedule::SignIn { anyone: true }),
            Start { delay: Some(3600), ..at(Schedule::Startup) },
            Start { delay: Some(30), ..on(EventQuestion::Kind(kind())) },
            on(EventQuestion::Written(OTHERS.into())),
        ],
        program: Program {
            command: r"C:\R&D\a.exe".into(),
            arguments: r#"-x "<y>" & 'z' ]]>"#.into(),
            folder: r"C:\R&D".into(),
        },
        options: TaskOptions {
            run_if_missed: false,
            start_on_battery: false,
            keep_on_battery: true,
            time_limit: None,
            if_running: IfRunning::Queue,
        },
    }
}

#[test]
fn a_draft_comes_back_from_a_new_task() {
    let mut draft = example();
    for run_as in RunAs::ALL {
        for if_running in [IfRunning::Ignore, IfRunning::Parallel, IfRunning::Queue, IfRunning::StopExisting]
        {
            draft.run_as = run_as;
            draft.options.if_running = if_running;
            let xml = new(&draft, ME).unwrap();
            assert_eq!(read(&xml), draft);
            let document = document(&xml).unwrap();
            assert!(draft::kept(document.root_element()).is_empty());
            assert_eq!(draft::is_ordinary(document.root_element(), &ACCOUNTS), run_as == RunAs::Me);
        }
    }
}

#[test]
fn a_simple_task() {
    let draft = TaskDraft {
        description: String::new(),
        enabled: true,
        run_as: RunAs::Me,
        starts: vec![at(Schedule::SignIn { anyone: false })],
        program: Program { command: "a.exe".into(), ..Program::default() },
        options: TaskOptions::default(),
    };
    let expected = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo />
  <Triggers>
    <LogonTrigger>
      <UserId>S-1-5-21-1-2-3-1001</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-21-1-2-3-1001</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <Enabled>true</Enabled>
    <StartWhenAvailable>true</StartWhenAvailable>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>P3D</ExecutionTimeLimit>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>a.exe</Command>
    </Exec>
  </Actions>
</Task>"#;
    assert_eq!(new(&draft, ME).unwrap().replace("\r\n", "\n"), expected.replace("\r\n", "\n"));
}

/// The part common to all the starts has to come before the rest, or Windows refuses the definition.
#[test]
fn the_order_that_windows_wants() {
    let xml = new(&example(), ME).unwrap();
    let document = document(&xml).unwrap();
    for trigger in elements(child(document.root_element(), "Triggers").unwrap()) {
        let positions: Vec<usize> = elements(trigger)
            .map(|node| START_PARTS.iter().position(|name| *name == node.tag_name().name()).unwrap())
            .collect();
        assert!(positions.is_sorted(), "{positions:?}");
    }
}

#[test]
fn characters_that_cannot_be_written() {
    for wrong in ["\0", "a\u{1b}", "\u{ffff}"] {
        let draft = TaskDraft { description: wrong.into(), ..example() };
        assert!(new(&draft, ME).is_err(), "{wrong:?}");
        let draft = TaskDraft { description: wrong.into(), ..read(&xml()) };
        assert!(edit(&xml(), &draft, &ACCOUNTS).is_err(), "{wrong:?}");
    }
}

#[test]
fn durations() {
    for seconds in [1, 59, 60, 3600, 3661, 86_400, 90_061, 259_200, 31 * 86_400 + 5] {
        assert_eq!(rsvc_core::time::parse_duration(&duration(seconds)), Some(seconds));
    }
    assert_eq!((duration(0).as_str(), duration(90_000).as_str()), ("PT0S", "P1DT1H"));
}

#[test]
fn without_differences_the_text_is_the_same() {
    let new = new(&example(), ME).unwrap();
    for xml in [XML.to_owned(), xml(), new, xml().replace("  ", "\t"), XML.replace('\n', "")] {
        assert_eq!(edit(&xml, &read(&xml), &ACCOUNTS).unwrap(), xml);
    }
}

#[test]
fn only_what_differs_is_written() {
    let (_, before, after) = edited(&xml(), |draft| draft.options.start_on_battery = false);
    assert_eq!(before, ["<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"]);
    assert_eq!(after, ["<DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>"]);

    let (_, before, after) = edited(&xml(), |draft| {
        draft.enabled = false;
        draft.description = "a < b".into();
        draft.options.time_limit = None;
    });
    assert!(before.is_empty(), "{before:?}");
    assert_eq!(
        after,
        [
            "<Description>a &lt; b</Description>",
            "<Enabled>false</Enabled>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"
        ]
    );

    let (_, before, after) = edited(&xml(), |draft| {
        draft.program.arguments.clear();
        draft.program.folder = r"C:\x".into();
    });
    assert_eq!(before, ["<Arguments>-a &quot;b&quot;</Arguments>"]);
    assert_eq!(after, [r"<WorkingDirectory>C:\x</WorkingDirectory>"]);
}

#[test]
fn a_change_and_its_opposite() {
    let original = xml();
    let from = read(&original);
    let (new, ..) = edited(&original, |draft| {
        draft.description = "New".into();
        draft.program.folder = r"C:\x".into();
        draft.starts.push(at(Schedule::Once));
    });
    assert_eq!(edit(&new, &from, &ACCOUNTS).unwrap(), original);
}

#[test]
fn one_start_changes() {
    let (new, before, after) = edited(&xml(), |draft| {
        draft.starts[1].enabled = false;
        draft.starts[1].delay = Some(30);
        draft.starts[2].schedule = Schedule::Weekly { every: 1, weekdays: vec![1] };
        draft.starts[2].repeat = Some(Repeat { every: 3600, lasting: None, stop_at_end: false });
    });
    let day = ["<ScheduleByDay>", "<DaysInterval>1</DaysInterval>", "</ScheduleByDay>"];
    assert_eq!(before, [&["<Enabled>true</Enabled>"][..], &day].concat());
    assert_eq!(
        after,
        [
            "<Enabled>false</Enabled>",
            "<Delay>PT30S</Delay>",
            "<Repetition>",
            "<Interval>PT1H</Interval>",
            "</Repetition>",
            "<ScheduleByWeek>",
            "<WeeksInterval>1</WeeksInterval>",
            "<DaysOfWeek>",
            "<Monday />",
            "</DaysOfWeek>",
            "</ScheduleByWeek>"
        ]
    );
    assert!(new.contains(r#"<TimeTrigger id="first">"#) && new.contains(r#"<LogonTrigger id="second">"#));
}

#[test]
fn starts_are_added_and_removed() {
    // The others keep their own attributes, also if their place changes.
    let (new, before, after) = edited(&xml(), |draft| drop(draft.starts.remove(0)));
    assert!(after.is_empty() && before[0] == r#"<TimeTrigger id="first">"#, "{before:?} {after:?}");
    assert!(new.contains(r#"<LogonTrigger id="second">"#));

    let (_, before, after) = edited(&xml(), |draft| draft.starts.insert(1, at(Schedule::Startup)));
    assert!(before.is_empty());
    assert_eq!(after, ["<BootTrigger />"]);

    let (new, ..) = edited(&xml(), |draft| draft.starts.clear());
    assert!(!new.contains("Trigger>"));
    let (new, ..) = edited(&new, |draft| draft.starts = example().starts);
    assert!(new.contains(
        "\r\n    <BootTrigger>\r\n      <Delay>PT1H</Delay>\r\n    </BootTrigger>\r\n    <EventTrigger>"
    ));
    assert!(new.contains("</Subscription>\r\n    </EventTrigger>\r\n  </Triggers>"));

    let (new, ..) = edited(&xml(), |draft| draft.starts[0] = at(Schedule::Startup));
    assert!(new.contains("<BootTrigger />") && !new.contains("first"));
}

/// Windows leaves out what is empty, or writes it in a short form.
#[test]
fn parts_that_are_not_there() {
    let xml = |rest: &str| {
        format!(
            r#"<Task xmlns="a">{rest}<Principals><Principal><UserId>PC\Ann</UserId><LogonType>InteractiveToken</LogonType></Principal></Principals><Actions><Exec><Command>a</Command></Exec></Actions></Task>"#
        )
    };
    let empty =
        "\r\n  <RegistrationInfo />\r\n  <Triggers></Triggers>\r\n  <Settings>\r\n  </Settings>\r\n  ";
    for rest in ["", "<RegistrationInfo/><Triggers/><Settings/>", empty] {
        let (new, ..) = edited(&xml(rest), |draft| {
            draft.description = "New".into();
            draft.enabled = false;
            draft.options = example().options;
            draft.starts = example().starts;
        });
        let (again, ..) = edited(&new, |draft| {
            draft.description.clear();
            draft.starts.clear();
        });
        assert!(!again.contains("Description"), "{again}");
    }
}

#[test]
fn what_cannot_be_edited() {
    let draft = read(&xml());
    let other = TaskDraft { run_as: RunAs::MeWithFullRights, ..draft.clone() };
    assert!(edit(&xml(), &other, &ACCOUNTS).is_err(), "the account");
    let two = xml().replace("</Exec>", "</Exec><Exec><Command>b</Command></Exec>");
    assert!(edit(&two, &draft, &ACCOUNTS).is_err(), "several actions");
    let start = r#"<Task version="1.6" xmlns="#;
    let prefixed = xml()
        .replace(start, r#"<Task version="1.6" xmlns:t="#)
        .replace("</", "</t:")
        .replace('<', "<t:")
        .replace("<t:/t:", "</t:")
        .replace("<t:?", "<?")
        .replace("<t:!", "<!");
    assert_eq!(read(&prefixed), draft);
    assert!(edit(&prefixed, &draft, &ACCOUNTS).is_err(), "names with a prefix");
}

#[test]
fn what_windows_loses_is_noticed() {
    let (before, wanted) = (xml(), read(&xml()));
    let lost = |after: &str| lost(&before, after, &wanted, &ACCOUNTS).unwrap();
    assert_eq!(lost(&before), None);
    // Windows can write the same things in another order, add what is usual and change who made the task.
    let other = before
        .replace("    <Priority>4</Priority>\r\n", "")
        .replace(
            "  </Settings>",
            "    <Priority>4</Priority>\r\n    <WakeToRun>false</WakeToRun>\r\n  </Settings>",
        )
        .replace("    <!-- a note -->\r\n", "")
        .replace("2026-01-01T10:00:00", "2026-01-02T10:00:00");
    assert_eq!(lost(&other), None);
    assert_eq!(lost(&before.replace("<Priority>4</Priority>", "")).as_deref(), Some("Priority"));
    assert_eq!(lost(&before.replace(r#"mode="a""#, r#"mode="b""#)).as_deref(), Some("NewSetting"));
    assert_eq!(lost(&before.replace("<Inner/>", "")).as_deref(), Some("NewSetting"));
    assert_eq!(lost(&before.replace("DaysInterval>1", "DaysInterval>2")).as_deref(), Some("what was asked"));
    assert!(lost(&before.replace("InteractiveToken", "Password")).is_some());
}

/// A task with starts of others: one with values for the program, among two without.
fn with_events() -> String {
    let question = |text: &str| escape(text).replace('\n', "\r\n");
    let triggers = format!(
        r#"  <Triggers>
    <EventTrigger id="a">
      <Subscription>{others}</Subscription>
    </EventTrigger>
    <EventTrigger id="b">
      <Enabled>true</Enabled>
      <Subscription>{others}</Subscription>
      <Delay>PT1M</Delay>
      <ValueQueries>
        <Value name="Text">Event/EventData/Data[@Name="x"]</Value>
        <!-- another -->
        <Value name="Number">Event/System/EventRecordID</Value>
      </ValueQueries>
    </EventTrigger>
    <EventTrigger id="c">
      <Subscription>{ours}</Subscription>
    </EventTrigger>
"#,
        others = question(OTHERS),
        ours = question(&EventKind::new("System", "", Some(5)).text().unwrap()),
    );
    let xml = xml();
    let (before, rest) = xml.split_once("  <Triggers>").unwrap();
    let (_, after) = rest.split_once("  </Triggers>").unwrap();
    let triggers = triggers.replace("\r\n", "\n").replace('\n', "\r\n");
    format!("{before}{triggers}  </Triggers>{after}")
}

/// The definition of the start with that identifier.
fn trigger<'a>(xml: &'a str, id: &str) -> &'a str {
    let start = xml.find(&format!(r#"<EventTrigger id="{id}">"#)).unwrap();
    let end = xml[start..].find("</EventTrigger>").unwrap();
    &xml[start..start + end]
}

#[test]
fn the_question_of_others_stays_when_something_else_changes() {
    let xml = with_events();
    assert_eq!(edit(&xml, &read(&xml), &ACCOUNTS).unwrap(), xml);
    let written = EventQuestion::Written(OTHERS.into());
    assert_eq!(read(&xml).questions().next(), Some(&written), "nothing is lost");

    let (new, before, after) = edited(&xml, |draft| {
        draft.description = "New".into();
        draft.starts[0].enabled = false;
        draft.starts[1].delay = Some(5);
    });
    assert_eq!(before, ["<Delay>PT1M</Delay>"]);
    assert_eq!(after, ["<Description>New</Description>", "<Enabled>false</Enabled>", "<Delay>PT5S</Delay>"]);
    let subscription = |xml: &str, id| {
        let (_, rest) = trigger(xml, id).split_once("<Subscription>").unwrap();
        rest.split_once("</Subscription>").unwrap().0.to_owned()
    };
    for id in ["a", "b", "c"] {
        assert_eq!(subscription(&new, id), subscription(&xml, id));
    }
    // Only the question that was changed is written.
    let (new, before, after) = edited(&xml, |draft| draft.starts[2] = on(EventQuestion::Kind(kind())));
    assert!(before.len() == 1 && after.len() == 1, "{before:?} {after:?}");
    assert_eq!((trigger(&new, "a"), trigger(&new, "b")), (trigger(&xml, "a"), trigger(&xml, "b")));
}

/// This app cannot write the values of an event, so it never touches the start that has them, wherever the others go.
#[test]
fn the_values_of_an_event_stay_or_go_with_their_start() {
    let xml = with_events();
    let values = |xml: &str| {
        let (_, rest) = xml.split_once("<ValueQueries>").unwrap();
        rest.split_once("</ValueQueries>").unwrap().0.to_owned()
    };
    let changes: [fn(&mut Vec<Start>); 9] = [
        |starts| drop(starts.remove(0)),
        |starts| drop(starts.remove(2)),
        |starts| drop(starts.drain(..1)),
        |starts| starts.insert(0, at(Schedule::Startup)),
        |starts| starts.insert(1, at(Schedule::Startup)),
        |starts| starts.insert(2, at(Schedule::Startup)),
        |starts| starts.extend([at(Schedule::Startup), at(Schedule::Once)]),
        |starts| {
            starts[0] = at(Schedule::SignIn { anyone: true });
            starts.drain(2..);
            starts[1].enabled = false;
        },
        |starts| {
            let Schedule::Event(event) = &mut starts[1].schedule else { panic!("it is an event") };
            event.question = EventQuestion::Kind(EventKind::new("System", "", Some(9)));
            starts.remove(0);
            starts.insert(0, at(Schedule::Once));
            starts.insert(0, at(Schedule::Once));
        },
    ];
    for (ix, change) in changes.into_iter().enumerate() {
        let (new, ..) = edited(&xml, |draft| change(&mut draft.starts));
        assert_eq!(values(&new), values(&xml), "{ix}");
        assert!(trigger(&new, "b").contains("ValueQueries"), "{ix}");
    }

    let (new, _, after) = edited(&xml, |draft| drop(draft.starts.remove(1)));
    assert!(after.is_empty() && !new.contains("ValueQueries"), "{new}");
    let Schedule::Event(own) = read(&xml).starts[1].schedule.clone() else { panic!("it is an event") };
    let (new, ..) = edited(&xml, |draft| draft.starts[1] = on(own.question.clone()));
    assert!(!new.contains("ValueQueries"), "the same start without them is another one: {new}");

    let mut twice = read(&xml);
    twice.starts.push(twice.starts[1].clone());
    let mut other = read(&xml);
    other.starts.swap(0, 1);
    let Schedule::Event(event) = &mut other.starts[0].schedule else { panic!("it is an event") };
    event.values[0].query = "Event".into();
    for draft in [twice.clone(), other] {
        assert!(edit(&xml, &draft, &ACCOUNTS).is_err());
    }
    assert!(self::new(&twice, ME).is_err(), "not in a new task either");
}

#[test]
fn what_cannot_be_a_question_is_not_written() {
    let control = EventQuestion::Written("<QueryList>\u{1}</QueryList>".into());
    let no_log = EventQuestion::Kind(EventKind::new("", "", None));
    for question in [control, no_log] {
        let draft = TaskDraft { starts: vec![on(question)], ..example() };
        assert!(new(&draft, ME).is_err());
        assert!(edit(&xml(), &TaskDraft { run_as: RunAs::Me, ..draft }, &ACCOUNTS).is_err());
    }
}
