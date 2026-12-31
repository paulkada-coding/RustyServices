use super::*;
use crate::task_event::{EventKind, EventValue};
use Flaw::*;

fn draft(run_as: RunAs) -> TaskDraft {
    TaskDraft {
        description: "Copies the files\nevery night".into(),
        enabled: true,
        run_as,
        starts: Vec::new(),
        program: Program {
            command: r"C:\Program Files\Example\copy.exe".into(),
            arguments: r#"/from "C:\Data" /all"#.into(),
            folder: r"C:\Program Files\Example".into(),
        },
        options: TaskOptions::default(),
    }
}

fn moment(text: &str) -> Option<Moment> {
    Some(Moment::parse(text).unwrap())
}

fn start(schedule: Schedule) -> Start {
    let from = if schedule.has_time() { moment("2026-12-24T09:05:00") } else { None };
    Start {
        schedule,
        enabled: true,
        from,
        until: None,
        repeat: None,
        delay: None,
        random_delay: None,
        time_limit: None,
    }
}

fn event(question: &str) -> EventStart {
    let value = EventValue { name: "Text".into(), query: "Event/EventData/Data".into() };
    EventStart { question: EventQuestion::Written(question.into()), values: vec![value] }
}

/// What is wrong with a task that has this start.
fn with_start(run_as: RunAs, start: Start) -> Result<(), Flaw> {
    TaskDraft { starts: vec![start], ..draft(run_as) }.check()
}

/// The same, whatever the account.
fn at(schedule: Schedule) -> Result<(), Flaw> {
    let result = with_start(RunAs::Me, start(schedule.clone()));
    assert_eq!(with_start(RunAs::System, start(schedule)), result);
    result
}

#[test]
fn the_usual_drafts_are_accepted() {
    for run_as in RunAs::ALL {
        assert_eq!(draft(run_as).check(), Ok(()), "{run_as:?}");
    }
}

#[test]
fn the_program_of_an_ordinary_task_can_be_written_in_any_way() {
    let runs = |command: &str, arguments: &str| {
        let program = Program { command: command.into(), arguments: arguments.into(), folder: String::new() };
        TaskDraft { program, ..draft(RunAs::Me) }.check()
    };
    for command in ["notepad", r"%windir%\notepad.exe", r"\\server\share\a.exe", "C:\\\u{5e9}\u{200d}.exe"] {
        assert_eq!(runs(command, "%TEMP% $(Arg0)"), Ok(()), "{command}");
    }
    assert_eq!(runs(" ", ""), Err(NoProgram));
    assert_eq!(runs(r#""C:\a.exe""#, ""), Err(IncompletePath), "the quotes are not a part of it");
    assert_eq!(runs("a.exe", "a\nb"), Err(HiddenCharacter));
    assert_eq!(runs("a.exe", &"a".repeat(8001)), Err(TooLong));
}

#[test]
fn with_full_rights_the_program_is_exactly_what_is_read() {
    for run_as in RunAs::ALL.into_iter().filter(|run_as| run_as.has_full_rights()) {
        let check = |command: &str, arguments: &str, folder: &str| {
            let program =
                Program { command: command.into(), arguments: arguments.into(), folder: folder.into() };
            TaskDraft { program, ..draft(run_as) }.check()
        };
        assert_eq!(check(r"c:\a.exe", "", r"D:\"), Ok(()));
        assert_eq!(check(r"C:\Città\è.exe", "100 & 'a' $(Get-Date)", r"C:\A\"), Ok(()));
        for variable in ["%windir%", "%", "$(Arg0)", "$(arg1)"] {
            assert_eq!(check(&format!(r"{variable}\a.exe"), "", ""), Err(Variable), "{variable}");
            assert_eq!(check(r"C:\a.exe", variable, ""), Err(Variable), "{variable}");
            assert_eq!(check(r"C:\a.exe", "", variable), Err(Variable), "{variable}");
        }
        for path in [
            "a.exe",
            r"\a.exe",
            r"C:a.exe",
            "C:/a.exe",
            r"CC:\a.exe",
            r"1:\a.exe",
            r" C:\a.exe",
            r"C:\a.exe ",
            r"C:\a.exe.",
            r"C:\A\..\a.exe",
            r"C:\A\.\a.exe",
            r"C:\A\\a.exe",
            r"C:\a.exe:hidden",
            r"C:\a*.exe",
            r"\\server\share\a.exe",
            r"\\?\C:\a.exe",
            r#""C:\a.exe""#,
        ] {
            assert_eq!(check(path, "", ""), Err(IncompletePath), "{path}");
            assert_eq!(check(r"C:\a.exe", "", path), Err(IncompletePath), "{path}");
        }
        for not_a_file in [r"C:\", r"C:\A\"] {
            assert_eq!(check(not_a_file, "", ""), Err(IncompletePath));
        }
        assert_eq!(check("", "", ""), Err(NoProgram));
        for hidden in ['\0', '\n', '\t', '\u{a0}', '\u{200b}', '\u{202e}', '\u{2066}', '\u{3164}', '\u{feff}']
        {
            let text = format!("a{hidden}b");
            assert_eq!(check(&format!(r"C:\{text}.exe"), "", ""), Err(HiddenCharacter), "{hidden:?}");
            assert_eq!(check(r"C:\a.exe", &text, ""), Err(HiddenCharacter), "{hidden:?}");
            assert_eq!(check(r"C:\a.exe", "", &format!(r"C:\{text}")), Err(HiddenCharacter), "{hidden:?}");
        }
        assert_eq!(check(r"C:\a.exe", &"a ".repeat(250), ""), Ok(()));
        assert_eq!(check(r"C:\a.exe", &"a ".repeat(251), ""), Err(TooLong));
        assert_eq!(check(&format!(r"C:\{}.exe", "a".repeat(260)), "", ""), Err(TooLong));
        assert_eq!(check(r"C:\a.exe", "", &format!(r"C:\{}", "a".repeat(260))), Err(TooLong));
    }
}

#[test]
fn descriptions() {
    let describe = |run_as, text: &str| TaskDraft { description: text.into(), ..draft(run_as) }.check();
    for run_as in RunAs::ALL {
        assert_eq!(describe(run_as, "a\r\n\tb"), Ok(()));
        assert_eq!(describe(run_as, "a\0"), Err(HiddenCharacter));
        assert_eq!(describe(run_as, &"a".repeat(8001)), Err(TooLong));
    }
    assert_eq!(describe(RunAs::Me, "\u{202e}"), Ok(()), "it is only a text");
    assert_eq!(describe(RunAs::System, "\u{202e}"), Err(HiddenCharacter));
}

#[test]
fn who_can_have_each_start() {
    for run_as in RunAs::ALL {
        let of = |schedule| with_start(run_as, start(schedule));
        assert_eq!(of(Schedule::SignIn { anyone: false }), Ok(()));
        let full = if run_as.has_full_rights() { Ok(()) } else { Err(StartNeedsFullRights) };
        assert_eq!(of(Schedule::SignIn { anyone: true }), full, "{run_as:?}");
        let startup = match run_as {
            RunAs::Me => Err(StartNeedsFullRights),
            RunAs::MeWithFullRights => Err(StartNotPossible),
            _ => Ok(()),
        };
        assert_eq!(of(Schedule::Startup), startup, "{run_as:?}");
    }
}

#[test]
fn schedules() {
    let monthly = |days: &[u8], last, months: &[u8]| {
        at(Schedule::Monthly { days: days.into(), last, months: months.into() })
    };
    let weekly = |every, weekdays: &[u8]| at(Schedule::Weekly { every, weekdays: weekdays.into() });
    assert_eq!(at(Schedule::Once), Ok(()));
    for (every, expected) in [(0, Err(WrongNumber)), (1, Ok(())), (365, Ok(())), (366, Err(WrongNumber))] {
        assert_eq!(at(Schedule::Daily { every }), expected, "{every}");
    }
    assert_eq!(weekly(52, &[0, 6]), Ok(()));
    assert_eq!(weekly(1, &[]), Err(NoDays));
    let wrong: [(u16, &[u8]); 5] = [(0, &[1]), (53, &[1]), (1, &[7]), (1, &[2, 1]), (1, &[1, 1])];
    for (every, weekdays) in wrong {
        assert_eq!(weekly(every, weekdays), Err(WrongNumber), "{every} {weekdays:?}");
    }
    assert_eq!(monthly(&[1, 31], false, &[1, 2]), Ok(()));
    assert_eq!(monthly(&[], true, &[2]), Ok(()));
    assert_eq!(monthly(&[29], false, &[2]), Ok(()), "every four years");
    assert_eq!(monthly(&[30], false, &[2]), Err(WrongDate), "never");
    assert_eq!(monthly(&[31], false, &[4, 6, 9]), Err(WrongDate));
    assert_eq!(monthly(&[], false, &[1]), Err(NoDays));
    assert_eq!(monthly(&[1], false, &[]), Err(NoMonths));
    let wrong: [(&[u8], &[u8]); 5] =
        [(&[0], &[1]), (&[32], &[1]), (&[1], &[0]), (&[1], &[13]), (&[2, 1], &[1])];
    for (days, months) in wrong {
        assert_eq!(monthly(days, true, months), Err(WrongNumber), "{days:?} {months:?}");
    }
}

#[test]
fn dates_exist_and_the_end_comes_after() {
    let between = |from: &str, until: &str| {
        let from = moment(from);
        with_start(RunAs::Me, Start { from, until: moment(until), ..start(Schedule::Once) })
    };
    assert_eq!(between("2026-12-24T09:05:00", "2026-12-24T09:05:01"), Ok(()));
    assert_eq!(between("2026-12-24T09:05:00", "2026-12-24T09:05:00"), Err(EndsBeforeStart));
    assert_eq!(between("2026-12-24T09:05:00", "2025-12-24T09:05:00"), Err(EndsBeforeStart));
    // 10:00 in Rome is 9:00 in London.
    assert_eq!(between("2026-12-24T09:30:00Z", "2026-12-24T10:00:00+01:00"), Err(EndsBeforeStart));
    assert_eq!(between("2026-12-24T09:30:00+01:00", "2026-12-24T09:00:00Z"), Ok(()));
    assert_eq!(between("2024-02-29T00:00:00", "2026-01-01T00:00:00"), Ok(()));
    for wrong in
        ["2026-02-29T00:00:00", "2026-04-31T00:00:00", "1600-01-01T00:00:00", "2026-01-01T00:00:00+15:00"]
    {
        assert_eq!(between(wrong, "2030-01-01T00:00:00"), Err(WrongDate), "{wrong}");
        assert_eq!(between("2000-01-01T00:00:00", wrong), Err(WrongDate), "{wrong}");
    }
    // A program can send anything, also what cannot be written as a text.
    let strange = LocalTime { year: i32::MAX, month: 0, day: 99, hour: 99, minute: 99 };
    let strange = Some(Moment { time: strange, second: 99, zone: Some(i32::MIN) });
    assert_eq!(with_start(RunAs::Me, Start { from: strange, ..start(Schedule::Once) }), Err(WrongDate));
    let schedule = Schedule::Daily { every: 1 };
    assert_eq!(with_start(RunAs::Me, Start { from: None, ..start(schedule) }), Err(WrongDate));
    let sign_in = Schedule::SignIn { anyone: false };
    assert_eq!(with_start(RunAs::Me, Start { until: strange, ..start(sign_in) }), Err(WrongDate));
}

#[test]
fn repetitions_and_other_times() {
    let repeat = |every, lasting| {
        let repeat = Some(Repeat { every, lasting, stop_at_end: false });
        with_start(RunAs::Me, Start { repeat, ..start(Schedule::Once) })
    };
    for (every, lasting) in [(60, None), (31 * DAY, None), (3600, Some(DAY)), (60, Some(61))] {
        assert_eq!(repeat(every, lasting), Ok(()), "{every} {lasting:?}");
    }
    for (every, lasting) in [
        (0, None),
        (59, None),
        (31 * DAY + 1, None),
        (3600, Some(3600)),
        (60, Some(0)),
        (60, Some(u64::MAX)),
        (u64::MAX, Some(u64::MAX)),
    ] {
        assert_eq!(repeat(every, lasting), Err(WrongRepeat), "{every} {lasting:?}");
    }

    let sign_in = || start(Schedule::SignIn { anyone: false });
    let check = |start: Start| with_start(RunAs::Me, start);
    assert_eq!(check(Start { delay: Some(30), ..sign_in() }), Ok(()));
    assert_eq!(check(Start { delay: Some(0), ..sign_in() }), Err(WrongNumber));
    assert_eq!(check(Start { random_delay: Some(30), ..sign_in() }), Err(WrongNumber));
    assert_eq!(check(Start { random_delay: Some(30), ..start(Schedule::Once) }), Ok(()));
    assert_eq!(check(Start { delay: Some(30), ..start(Schedule::Once) }), Err(WrongNumber));
    assert_eq!(check(Start { time_limit: Some(u64::MAX), ..start(Schedule::Once) }), Err(WrongNumber));

    let limit = |time_limit| {
        let options = TaskOptions { time_limit, ..TaskOptions::default() };
        TaskDraft { options, ..draft(RunAs::Me) }.check()
    };
    assert_eq!((limit(None), limit(Some(3600)), limit(Some(0))), (Ok(()), Ok(()), Err(WrongNumber)));
}

#[test]
fn with_full_rights_all_the_starts_can_be_read() {
    let check =
        |run_as, count| TaskDraft { starts: vec![start(Schedule::Once); count], ..draft(run_as) }.check();
    assert_eq!(check(RunAs::System, 8), Ok(()));
    assert_eq!(check(RunAs::System, 9), Err(TooManyStarts));
    assert_eq!(check(RunAs::Me, 48), Ok(()));
    assert_eq!(check(RunAs::Me, 49), Err(TooManyStarts));
}

#[test]
fn names_of_new_tasks() {
    assert_eq!(new_path(" Copia di società "), Ok(TaskPath(r"\Copia di società".into())));
    for wrong in ["", " ", r"A\B", r"\A", "a/b", "a:b", "a*", "a?", "a\"", "<a>", "a|b", "a.", "..", "a\nb"] {
        assert_eq!(new_path(wrong), Err(Name), "{wrong:?}");
    }
    assert_eq!(new_path("a\u{202e}b"), Err(HiddenCharacter));
    assert!(new_path(&"a".repeat(200)).is_ok());
    assert_eq!(new_path(&"a".repeat(201)), Err(Name));
}

#[test]
fn paths_of_tasks_that_go_back() {
    let check = |path: &str| check_path(&TaskPath(path.into()));
    assert_eq!(check(r"\Contoso\Sub\Report"), Ok(()));
    for wrong in ["", "Report", r"\", r"\A\", r"\A\\B", r"\A\..\B", r"\A \B", r"\A/B"] {
        assert_eq!(check(wrong), Err(Name), "{wrong}");
    }
}

#[test]
fn what_windows_does_not_keep_is_not_a_difference() {
    let one = draft(RunAs::Me);
    let mut other = one.clone();
    other.description = format!(" {}\r\n", one.description.replace('\n', "\r\n"));
    other.program.arguments += " ";
    assert!(one.is_same(&other) && one != other);
    other.enabled = false;
    assert!(!one.is_same(&other) && one.is_same_but_enabled(&other));
    other.program.arguments += "/more";
    assert!(!one.is_same_but_enabled(&other));
}

#[test]
fn a_time_in_another_zone_can_be_the_same_time() {
    let at = |text: &str| {
        let start = Start { from: moment(text), until: moment(text), ..start(Schedule::Once) };
        TaskDraft { starts: vec![start], ..draft(RunAs::Me) }
    };
    let one = at("2035-03-01T01:30:15+05:30");
    assert!(one.is_same(&at("2035-02-28T20:00:15Z")) && one.is_same(&at("2035-02-28T12:00:15-08:00")));
    // Without a zone it is the time of the PC, which is not known here.
    for other in ["2035-03-01T01:30:15", "2035-03-01T01:30:15Z", "2035-02-28T20:00:16Z"] {
        assert!(!one.is_same(&at(other)), "{other}");
    }
    let strange = Moment { zone: Some(i32::MIN), ..Moment::parse("2035-03-01T01:30:15Z").unwrap() };
    let mut wrong = one.clone();
    wrong.starts[0].from = Some(strange);
    assert!(wrong.is_same(&wrong) && !wrong.is_same(&one));
}

#[test]
fn a_draft_is_written_and_read_again() {
    let starts = [
        Start {
            until: moment("2027-12-24T09:05:07+01:00"),
            repeat: Some(Repeat { every: 60, lasting: Some(120), stop_at_end: true }),
            random_delay: Some(5),
            time_limit: Some(6),
            ..start(Schedule::Monthly { days: vec![1], last: true, months: vec![2] })
        },
        start(Schedule::Startup),
        start(Schedule::Event(event("<QueryList>\n</QueryList>"))),
    ];
    let draft = TaskDraft { starts: starts.into(), ..draft(RunAs::System) };
    let text = serde_json::to_string(&draft).unwrap();
    assert_eq!(serde_json::from_str::<TaskDraft>(&text).unwrap(), draft);
    let unknown = text.replacen("\"description\"", "\"xml\":\"<Task/>\",\"description\"", 1);
    assert!(serde_json::from_str::<TaskDraft>(&unknown).is_err(), "nothing else is accepted");
}

#[test]
fn every_text_is_a_sentence() {
    let flaws = [
        Name,
        NoProgram,
        IncompletePath,
        Variable,
        TooLong,
        HiddenCharacter,
        StartNotPossible,
        StartNeedsFullRights,
        NoDays,
        NoMonths,
        WrongDate,
        EndsBeforeStart,
        WrongRepeat,
        WrongNumber,
        TooManyStarts,
        NoLog,
        EventName,
        WrongQuestion,
        EventValues,
    ];
    let reasons = [
        Uneditable::Password,
        Uneditable::OtherAccount,
        Uneditable::SeveralActions,
        Uneditable::OtherAction,
        Uneditable::OtherStart,
        Uneditable::UnknownPart("Invented".into()),
    ];
    let texts = flaws.iter().map(Flaw::to_string).chain(reasons.iter().map(Uneditable::to_string));
    for text in texts {
        assert!(text.starts_with(char::is_uppercase) && text.ends_with(['.', '|']), "{text}");
    }
}

#[test]
fn a_start_with_an_event() {
    let on = |log: &str| {
        let kind = EventKind::new(log, "Example", Some(7));
        start(Schedule::Event(EventStart::new(EventQuestion::Kind(kind))))
    };
    for run_as in RunAs::ALL {
        assert_eq!(with_start(run_as, Start { delay: Some(30), ..on("Application") }), Ok(()), "{run_as:?}");
        let random = Start { random_delay: Some(30), ..on("Application") };
        assert_eq!(with_start(run_as, random), Err(WrongNumber));
        assert_eq!(with_start(run_as, on(" ")), Err(NoLog));
        assert_eq!(with_start(run_as, on("a\"b")), Err(EventName));
        assert_eq!(with_start(run_as, on("a\u{200b}b")), Err(HiddenCharacter), "a person chooses the names");
        let empty = start(Schedule::Event(event(" \n ")));
        assert_eq!(with_start(run_as, empty), Err(WrongQuestion));
        let lines = start(Schedule::Event(event("<QueryList>\r\n\t<Query/></QueryList>")));
        assert_eq!(with_start(run_as, lines), Ok(()), "{run_as:?}");
        let control = start(Schedule::Event(event("<QueryList>\u{7}</QueryList>")));
        assert_eq!(with_start(run_as, control), Err(HiddenCharacter));
        // What others wrote in an ordinary task can have anything that XML can.
        let hidden = with_start(run_as, start(Schedule::Event(event("<QueryList>\u{202e}</QueryList>"))));
        assert_eq!(hidden, if run_as.has_full_rights() { Err(HiddenCharacter) } else { Ok(()) });
        // The questions of all the starts count together.
        let long = start(Schedule::Event(event(&"a".repeat(600))));
        let several = |count| TaskDraft { starts: vec![long.clone(); count], ..draft(run_as) }.check();
        assert_eq!(several(3), Ok(()));
        assert_eq!(several(4), if run_as.has_full_rights() { Err(TooLong) } else { Ok(()) });
        // With full rights there cannot be so many, however short.
        assert_eq!(several(14), Err(if run_as.has_full_rights() { TooManyStarts } else { TooLong }));
    }
}
