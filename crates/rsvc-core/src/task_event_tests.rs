use super::*;

fn kind(log: &str, source: &str, id: Option<u16>, about: Option<Subject>) -> EventKind {
    EventKind { about, ..EventKind::new(log, source, id) }
}

fn service(name: &str, display_name: &str) -> Option<Subject> {
    Some(Subject::Service { name: name.into(), display_name: display_name.into() })
}

/// The first four are what the console of Windows writes, letter by letter.
fn kinds() -> Vec<(EventKind, &'static str, &'static str)> {
    let path = r"\Contoso\Bob's & Ann's".replace('&', "and");
    vec![
        (kind("System", "", None, None), "*", "On any event of the log “System”"),
        (
            kind("System", "", Some(7034), None),
            "*[System[EventID=7034]]",
            "On an event of the log “System”, number 7034",
        ),
        (
            kind("System", SERVICE_MANAGER, None, None),
            "*[System[Provider[@Name='Service Control Manager']]]",
            "On an event of the log “System”, source “Service Control Manager”",
        ),
        (
            kind("System", SERVICE_MANAGER, Some(7034), None),
            "*[System[Provider[@Name='Service Control Manager'] and EventID=7034]]",
            "On an event of the log “System”, source “Service Control Manager”, number 7034",
        ),
        (
            kind("System", SERVICE_MANAGER, Some(7034), service("Spooler", "Print Spooler")),
            "*[System[Provider[@Name='Service Control Manager'] and EventID=7034] and EventData[Data='Spooler' or Data='Print Spooler']]",
            "On an event of the log “System”, source “Service Control Manager”, number 7034, only about the service “Print Spooler” (Spooler)",
        ),
        (
            kind("System", "", None, service("Example", "Example")),
            "*[EventData[Data='Example']]",
            "On an event of the log “System”, only about the service “Example”",
        ),
        (
            kind(TASK_HISTORY, TASK_SCHEDULER, Some(101), Some(Subject::Task(path.clone()))),
            r#"*[System[Provider[@Name='Microsoft-Windows-TaskScheduler'] and EventID=101] and EventData[Data[@Name='TaskName']="\Contoso\Bob's and Ann's" or Data[@Name='TaskPath']="\Contoso\Bob's and Ann's"]]"#,
            r"On an event of the log “Microsoft-Windows-TaskScheduler/Operational”, source “Microsoft-Windows-TaskScheduler”, number 101, only about the task “\Contoso\Bob's and Ann's”",
        ),
        (
            kind(TASK_HISTORY, TASK_SCHEDULER, Some(201), Some(Subject::TaskWithError(path))),
            r#"*[System[Provider[@Name='Microsoft-Windows-TaskScheduler'] and EventID=201] and EventData[Data[@Name='TaskName']="\Contoso\Bob's and Ann's" and Data[@Name='ResultCode']!='0']]"#,
            r"On an event of the log “Microsoft-Windows-TaskScheduler/Operational”, source “Microsoft-Windows-TaskScheduler”, number 201, only when the task “\Contoso\Bob's and Ann's” ends with an error",
        ),
    ]
}

#[test]
fn every_kind_is_written_and_recognized() {
    for (kind, condition, words) in kinds() {
        let log = &kind.log;
        let text = format!(
            r#"<QueryList><Query Id="0" Path="{log}"><Select Path="{log}">{condition}</Select></Query></QueryList>"#
        );
        assert_eq!(kind.text().as_ref(), Ok(&text));
        let question = EventQuestion::Kind(kind);
        assert_eq!(EventQuestion::read(&text), question);
        assert_eq!(question.words(), words);
    }
}

/// Whatever the names say, the question is only about them.
#[test]
fn names_cannot_change_the_question() {
    for name in [
        "x'] or *[System",
        "x\"] or \"",
        "A > B",
        "A &B <C> > 'D'",
        "</Select><Select Path=\"Security\">*",
        "]]>",
    ] {
        for about in [service(name, name), Some(Subject::Task(name.into())), None] {
            let kind = kind("System", name, Some(1), about);
            let text = kind.text().unwrap();
            assert_eq!(text.matches("<Select").count(), 1, "{text}");
            assert_eq!(text.matches("</").count(), 3, "{text}");
            assert_eq!(EventQuestion::read(&text), EventQuestion::Kind(kind), "{text}");
        }
    }
    // Windows would find nothing, without saying it.
    for name in ["a'b\"c", "Bob's & Ann's", "A & B", "A < B", "A ]]> B"] {
        assert_eq!(kind("System", name, None, None).text(), Err(Flaw::EventName));
        for about in [service(name, "a"), service("a", name), Some(Subject::Task(name.into()))] {
            assert_eq!(kind("System", "", None, about).text(), Err(Flaw::EventName));
        }
        let with_error = Some(Subject::TaskWithError(name.into()));
        assert_eq!(kind("System", "", None, with_error).text(), Err(Flaw::EventName));
    }
    for log in ["a\"b", "a'b", "<a>", "a&b", r"C:\a.evtx", "file://a", "Sys*", "a|b"] {
        assert_eq!(kind(log, "", None, None).text(), Err(Flaw::EventName), "{log}");
    }
    assert_eq!(kind("  ", "", None, None).text(), Err(Flaw::NoLog));
    let long = "a".repeat(256);
    for kind in
        [kind(&long, "", None, None), kind("a", &long, None, None), kind("a", "", None, service("a", &long))]
    {
        assert_eq!(kind.check(), Err(Flaw::TooLong));
    }
}

/// What Windows would understand in the same way, but is written differently, is not ours: it stays as it is.
#[test]
fn the_questions_of_others_stay_as_they_are() {
    let ours = kind("System", "A", Some(1), None).text().unwrap();
    for (from, to) in [
        ("EventID=1", "EventID=01"),
        ("EventID=1", "EventID=70000"),
        ("EventID=1", "(EventID=1)"),
        ("EventID=1", "EventID=1 "),
        ("EventID=1", "EventID=1 or EventID=2"),
        (" and EventID=1", " and"),
        ("'A'", "\"A\""),
        ("'A'", "'A\u{200b}'"),
        ("'A'", "' A'"),
        ("Id=\"0\"", "Id=\"1\""),
        ("<QueryList>", "<QueryList >"),
        ("Select Path=\"System\"", "Select Path=\"Security\""),
        ("*[System", "*[ System"),
        ("*[System[", "*[System[]"),
        ("</Query>", "<Suppress Path=\"System\">*</Suppress></Query>"),
        ("]]</Select>", "]</Select>"),
    ] {
        let text = ours.replacen(from, to, 1);
        assert_ne!(text, ours);
        let question = EventQuestion::read(&text);
        assert_eq!(question, EventQuestion::Written(text.clone()));
        assert_eq!(question.text(), Ok(text));
    }
    for text in ["", "*", "<QueryList>", "<QueryList><Query Id=\"0\" Path=\"", "é", "'"] {
        assert_eq!(EventQuestion::read(text), EventQuestion::Written(text.into()));
    }
}

#[test]
fn only_how_the_lines_are_divided_does_not_count() {
    let one = EventQuestion::Written(
        "<QueryList>\r\n  <Query>\r\n\t<Select>*</Select>\r\n</Query></QueryList>\r\n".into(),
    );
    let same =
        EventQuestion::Written("<QueryList>\n<Query>\n <Select>*</Select>\n</Query></QueryList>".into());
    assert!(one.is_same(&same));
    assert!(!one.is_same(&EventQuestion::Written(
        "<QueryList>\n<Query>\n<Select>* </Select>\n</Query></QueryList>".into()
    )));
    assert_eq!(
        one.words(),
        "On an event chosen by this question: <QueryList> <Query> <Select>*</Select> </Query></QueryList>"
    );
    // One written by hand can be one of ours.
    let kind = kind("System", "A", Some(1), None);
    let typed = EventQuestion::Written(format!("  {}\n", kind.text().unwrap()));
    assert!(typed.is_same(&EventQuestion::Kind(kind)));
}

#[test]
fn what_cannot_be_seen_is_told() {
    let plain = EventQuestion::Written("<QueryList/>".into());
    let hidden = EventQuestion::Written("<Query\u{200b}List/>\u{202e}".into());
    assert_ne!(plain.words(), hidden.words());
    assert!(hidden.words().ends_with("<Query[U+200B]List/>[U+202E]"), "{}", hidden.words());
}

#[test]
fn a_task_that_could_start_itself() {
    let path = TaskPath(r"\Copy".into());
    let on = |about| EventQuestion::Kind(kind(TASK_HISTORY, "", Some(201), about));
    for (question, expected) in [
        (on(None), true),
        (on(Some(Subject::Task(r"\COPY".into()))), true),
        (on(Some(Subject::TaskWithError(r"\Copy".into()))), true),
        (on(Some(Subject::TaskWithError(r"\Other".into()))), false),
        (EventQuestion::Kind(EventKind::new("System", "", None)), false),
        (EventQuestion::Written(format!("<Select Path='{}'>*", TASK_HISTORY.to_uppercase())), true),
        (EventQuestion::Written("<Select Path='System'>*".into()), false),
    ] {
        assert_eq!(question.finds_task(&path), expected, "{question:?}");
    }
}
