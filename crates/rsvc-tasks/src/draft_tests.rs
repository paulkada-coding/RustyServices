use super::*;
use crate::definition::document;
use rsvc_core::task_event::EventKind;

const ME: &str = "S-1-5-21-1-2-3-1001";
const PRINCIPAL: &str = "<UserId>S-1-5-21-1-2-3-1001</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel>";
const ACTION: &str = r"<Exec><Command>C:\a.exe</Command></Exec>";

/// On the invented PC there are Ann, who uses the app, and Bob.
fn find(name: &str) -> Option<String> {
    match name.to_ascii_lowercase().as_str() {
        r"pc\ann" | "ann" => Some(ME.into()),
        r"pc\bob" => Some("S-1-5-21-1-2-3-1002".into()),
        _ => None,
    }
}

const ACCOUNTS: Accounts = Accounts { me: ME, find: &find };

fn task(principal: &str, settings: &str, triggers: &str, actions: &str) -> String {
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
          <RegistrationInfo><URI>\Example</URI></RegistrationInfo>
          <Principals><Principal id="Author">{principal}</Principal></Principals>
          <Settings>{settings}</Settings><Triggers>{triggers}</Triggers>
          <Actions Context="Author">{actions}</Actions></Task>"#
    )
}

fn read(xml: &str) -> Reading<TaskDraft> {
    draft(document(xml).unwrap().root_element(), &ACCOUNTS)
}

fn starts_of(triggers: &str) -> Reading<Vec<Start>> {
    read(&task(PRINCIPAL, "", triggers, ACTION)).map(|draft| draft.starts)
}

fn kept_in(settings: &str) -> Vec<String> {
    let xml = task(PRINCIPAL, settings, "", ACTION);
    kept(document(&xml).unwrap().root_element())
}

fn is_unknown<T: std::fmt::Debug>(result: Reading<T>, part: &str) {
    match result {
        Err(Uneditable::UnknownPart(found)) if found == part => {}
        other => panic!("{part}: {other:?}"),
    }
}

/// Definitions written by Windows leave out what is equal to these.
#[test]
fn what_is_missing_has_the_usual_value() {
    let draft = read(&task(PRINCIPAL, "", "", ACTION)).unwrap();
    assert!(draft.enabled && draft.starts.is_empty() && draft.description.is_empty());
    assert_eq!(draft.run_as, RunAs::Me);
    assert_eq!(draft.program, Program { command: r"C:\a.exe".into(), ..Program::default() });
    let options = TaskOptions {
        run_if_missed: false,
        start_on_battery: false,
        keep_on_battery: false,
        time_limit: Some(USUAL_TIME_LIMIT),
        if_running: IfRunning::Ignore,
    };
    assert_eq!(draft.options, options);
}

#[test]
fn options() {
    let settings = "<Enabled>false</Enabled><StartWhenAvailable>1</StartWhenAvailable>
        <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
        <StopIfGoingOnBatteries> 0 </StopIfGoingOnBatteries>
        <MultipleInstancesPolicy>StopExisting</MultipleInstancesPolicy><ExecutionTimeLimit>PT0S</ExecutionTimeLimit>";
    let draft = read(&task(PRINCIPAL, settings, "", ACTION)).unwrap();
    assert!(!draft.enabled);
    let options = TaskOptions {
        run_if_missed: true,
        start_on_battery: true,
        keep_on_battery: true,
        time_limit: None,
        if_running: IfRunning::StopExisting,
    };
    assert_eq!(draft.options, options);
    for (name, value) in [
        ("Enabled", "maybe"),
        ("MultipleInstancesPolicy", "Other"),
        ("ExecutionTimeLimit", "P1M"),
        ("Enabled", ""),
    ] {
        let settings = format!("<{name}>{value}</{name}>");
        is_unknown(read(&task(PRINCIPAL, &settings, "", ACTION)), name);
    }
}

#[test]
fn who_it_runs_as() {
    let read = |principal: &str| {
        let xml = task(principal, "", "", ACTION);
        let document = document(&xml).unwrap();
        let run_as = draft(document.root_element(), &ACCOUNTS).map(|draft| draft.run_as);
        assert_eq!(is_ordinary(document.root_element(), &ACCOUNTS), run_as == Ok(RunAs::Me), "{principal}");
        run_as
    };
    const SIGNED_IN: &str = "<LogonType>InteractiveToken</LogonType>";
    const HIGHEST: &str = "<RunLevel>HighestAvailable</RunLevel>";
    assert_eq!(read(PRINCIPAL), Ok(RunAs::Me));
    for me in [r"PC\Ann", r"pc\ANN", "s-1-5-21-1-2-3-1001", "\n ann "] {
        assert_eq!(read(&format!("<UserId>{me}</UserId>{SIGNED_IN}")), Ok(RunAs::Me), "{me}");
    }
    let me = format!("<UserId>{ME}</UserId>");
    assert_eq!(read(&format!("{me}{SIGNED_IN}{HIGHEST}")), Ok(RunAs::MeWithFullRights));
    for (names, run_as) in [
        (["S-1-5-18", "SYSTEM", r"NT AUTHORITY\System"], RunAs::System),
        (["S-1-5-19", "LOCAL SERVICE", r"NT AUTHORITY\Local Service"], RunAs::LocalService),
        (["S-1-5-20", "NETWORK SERVICE", r"NT AUTHORITY\Network Service"], RunAs::NetworkService),
    ] {
        for name in names {
            assert_eq!(read(&format!("<UserId>{name}</UserId>")), Ok(run_as), "{name}");
            assert_eq!(read(&format!("<UserId>{name}</UserId>{HIGHEST}")), Ok(run_as), "{name}");
        }
    }
    for kind in ["Password", "S4U", "InteractiveTokenOrPassword"] {
        assert_eq!(read(&format!("{me}<LogonType>{kind}</LogonType>")), Err(Uneditable::Password), "{kind}");
    }
    for other in [r"<UserId>PC\Bob</UserId>", "<UserId>Nobody</UserId>", "<GroupId>S-1-5-32-545</GroupId>"] {
        assert_eq!(read(&format!("{other}{SIGNED_IN}")), Err(Uneditable::OtherAccount), "{other}");
    }
    is_unknown(read(&me), "LogonType");
    is_unknown(read(SIGNED_IN), "UserId");
    is_unknown(
        read(&format!("{PRINCIPAL}<ProcessTokenSidType>None</ProcessTokenSidType>")),
        "ProcessTokenSidType",
    );
    let privileges = "<RequiredPrivileges><Privilege>SeDebugPrivilege</Privilege></RequiredPrivileges>";
    is_unknown(read(&format!("{PRINCIPAL}{privileges}")), "RequiredPrivileges");
    is_unknown(read(&format!("{me}{SIGNED_IN}<RunLevel>Other</RunLevel>")), "RunLevel");
    is_unknown(read(&format!("{me}{me}{SIGNED_IN}")), "UserId");
}

#[test]
fn accounts_that_cannot_be_joined_to_the_action() {
    let xml = task(PRINCIPAL, "", "", ACTION);
    is_unknown(read(&xml.replace(r#"Context="Author""#, r#"Context="Other""#)), "Context");
    let two =
        xml.replace("</Principals>", r#"<Principal id="B"><UserId>SYSTEM</UserId></Principal></Principals>"#);
    is_unknown(read(&two), "Principal");
    assert!(!is_ordinary(document(&two).unwrap().root_element(), &ACCOUNTS));
    is_unknown(read("<Task><Actions/></Task>"), "Principals");
}

#[test]
fn programs() {
    let program = |actions: &str| read(&task(PRINCIPAL, "", "", actions)).map(|draft| draft.program);
    let found = program(
        r#"<Exec id="a"><Command>"C:\My Tools\a.exe"</Command><Arguments> -x &lt;"y"&gt;<!-- z --> &amp; 1</Arguments>
           <WorkingDirectory>C:\My Tools</WorkingDirectory></Exec>"#,
    );
    let expected = Program {
        command: r"C:\My Tools\a.exe".into(),
        arguments: r#" -x <"y"> & 1"#.into(),
        folder: r"C:\My Tools".into(),
    };
    assert_eq!(found, Ok(expected));
    assert_eq!(program(&ACTION.repeat(2)), Err(Uneditable::SeveralActions));
    assert_eq!(program("<ComHandler><ClassId>{0}</ClassId></ComHandler>"), Err(Uneditable::OtherAction));
    is_unknown(program(""), "Actions");
    is_unknown(program("<Exec><Arguments>x</Arguments></Exec>"), "Command");
    is_unknown(program("<Exec><Command>a</Command><Other/></Exec>"), "Other");
    is_unknown(program(r#"<Exec other="1"><Command>a</Command></Exec>"#), "other");
    is_unknown(program(r#"<Exec><Command other="1">a</Command></Exec>"#), "other");
    is_unknown(program(r#"<Exec><x:Command xmlns:x="other">a</x:Command></Exec>"#), "Command");
}

const FROM: &str = "<StartBoundary>2026-12-24T14:05:09</StartBoundary>";

fn at(schedule: Schedule) -> Start {
    Start {
        schedule,
        enabled: true,
        from: Moment::parse("2026-12-24T14:05:09"),
        until: None,
        repeat: None,
        delay: None,
        random_delay: None,
        time_limit: None,
    }
}

#[test]
fn schedules() {
    let one = |trigger: &str| starts_of(trigger).map(|mut starts| starts.remove(0));
    let calendar = |schedule: &str| one(&format!("<CalendarTrigger>{FROM}{schedule}</CalendarTrigger>"));
    assert_eq!(one(&format!("<TimeTrigger>{FROM}</TimeTrigger>")), Ok(at(Schedule::Once)));
    assert_eq!(calendar("<ScheduleByDay/>"), Ok(at(Schedule::Daily { every: 1 })));
    assert_eq!(
        calendar(
            "<ScheduleByWeek><DaysOfWeek><Friday/><Sunday/></DaysOfWeek><WeeksInterval>2</WeeksInterval></ScheduleByWeek>"
        ),
        Ok(at(Schedule::Weekly { every: 2, weekdays: vec![0, 5] }))
    );
    let days = "<DaysOfMonth><Day>31</Day><Day>Last</Day><Day>1</Day></DaysOfMonth>";
    assert_eq!(
        calendar(&format!(
            "<ScheduleByMonth>{days}<Months><December></December><January/></Months></ScheduleByMonth>"
        )),
        Ok(at(Schedule::Monthly { days: vec![1, 31], last: true, months: vec![1, 12] }))
    );
    assert_eq!(
        calendar(&format!("<ScheduleByMonth>{days}</ScheduleByMonth>")).map(|start| start.schedule),
        Ok(Schedule::Monthly { days: vec![1, 31], last: true, months: (1..=12).collect() })
    );
    let weeks = "<Weeks><Week>2</Week></Weeks><DaysOfWeek><Tuesday/></DaysOfWeek>";
    assert_eq!(
        calendar(&format!("<ScheduleByMonthDayOfWeek>{weeks}</ScheduleByMonthDayOfWeek>")),
        Err(Uneditable::OtherStart)
    );
    is_unknown(calendar(""), "CalendarTrigger");
    is_unknown(calendar("<ScheduleByDay/><ScheduleByWeek/>"), "CalendarTrigger");
    is_unknown(calendar("<ScheduleByWeek/>"), "DaysOfWeek");
    is_unknown(calendar("<ScheduleByWeek><DaysOfWeek><Someday/></DaysOfWeek></ScheduleByWeek>"), "Someday");
    is_unknown(
        calendar("<ScheduleByMonth><DaysOfMonth><Day>32</Day></DaysOfMonth></ScheduleByMonth>"),
        "Day",
    );
    is_unknown(one("<TimeTrigger/>"), "TimeTrigger");
    is_unknown(
        one("<TimeTrigger><StartBoundary>2026-12-24T14:05:09.5</StartBoundary></TimeTrigger>"),
        "StartBoundary",
    );
}

#[test]
fn starts_without_a_time() {
    let expected = |schedule, delay| Start { from: None, delay, ..at(schedule) };
    let found = starts_of(
        r#"<LogonTrigger id="x"><UserId>PC\Ann</UserId><Delay>PT1M30S</Delay></LogonTrigger>
           <LogonTrigger><Delay>PT0S</Delay></LogonTrigger><BootTrigger><Delay>PT5M</Delay></BootTrigger>"#,
    );
    assert_eq!(
        found,
        Ok(vec![
            expected(Schedule::SignIn { anyone: false }, Some(90)),
            expected(Schedule::SignIn { anyone: true }, None),
            expected(Schedule::Startup, Some(300)),
        ])
    );
    for other in [
        r"<LogonTrigger><UserId>PC\Bob</UserId></LogonTrigger>",
        "<IdleTrigger/>",
        "<RegistrationTrigger/>",
        "<SessionStateChangeTrigger><StateChange>SessionLock</StateChange></SessionStateChangeTrigger>",
        "<WnfStateChangeTrigger><StateName>1</StateName></WnfStateChangeTrigger>",
    ] {
        assert_eq!(starts_of(other), Err(Uneditable::OtherStart), "{other}");
    }
}

fn on_event(inside: &str) -> Reading<Start> {
    starts_of(&format!("<EventTrigger>{inside}</EventTrigger>")).map(|mut starts| starts.remove(0))
}

/// As it is inside a definition.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[test]
fn starts_with_an_event() {
    let ours = r#"<QueryList><Query Id="0" Path="System"><Select Path="System">*[System[Provider[@Name='A &amp;B > C'] and EventID=7034]]</Select></Query></QueryList>"#;
    let kind = EventQuestion::Kind(EventKind::new("System", "A &B > C", Some(7034)));
    let expected = |question, values, delay| Start {
        from: None,
        delay,
        ..at(Schedule::Event(EventStart { question, values }))
    };
    let subscription = format!("<Subscription>{}</Subscription>", escaped(ours));
    assert_eq!(on_event(&subscription), Ok(expected(kind.clone(), vec![], None)));
    let delay = "<Delay>PT30S</Delay>";
    assert_eq!(on_event(&format!("{subscription}{delay}")), Ok(expected(kind.clone(), vec![], Some(30))));

    // Everything of the question of somebody else stays, also the lines.
    let others = "<QueryList>\n  <Query Id=\"0\">\n    <Select Path=\"System\">*[System[(EventID=7034)]]</Select>\n  </Query>\n</QueryList>";
    let written = on_event(&format!("<Subscription>{}</Subscription>", escaped(others)));
    assert_eq!(written, Ok(expected(EventQuestion::Written(others.into()), vec![], None)));
    let inside = format!("<Subscription><![CDATA[{others}]]></Subscription>");
    assert_eq!(on_event(&inside), written, "it is only another way to write it");

    let values =
        r#"<ValueQueries><Value name="Text">Event/EventData/Data</Value><Value name="a"/></ValueQueries>"#;
    let value = |name: &str, query: &str| EventValue { name: name.into(), query: query.into() };
    let read = vec![value("Text", "Event/EventData/Data"), value("a", "")];
    assert_eq!(on_event(&format!("{subscription}{values}")), Ok(expected(kind, read, None)));

    is_unknown(on_event(""), "Subscription");
    is_unknown(
        on_event(&format!("{subscription}<NumberOfOccurrences>3</NumberOfOccurrences>")),
        "NumberOfOccurrences",
    );
    is_unknown(on_event(&format!("{subscription}<MatchingElement>a</MatchingElement>")), "MatchingElement");
    is_unknown(on_event(&format!("{subscription}<RandomDelay>PT1M</RandomDelay>")), "RandomDelay");
    for (values, part) in [
        ("<Value>a</Value>", "Value"),
        ("<Other/>", "Other"),
        (r#"<Value name="a" b="c">a</Value>"#, "b"),
        (r#"<Value name="a"><Inner/></Value>"#, "Inner"),
    ] {
        is_unknown(on_event(&format!("{subscription}<ValueQueries>{values}</ValueQueries>")), part);
    }
}

#[test]
fn what_every_start_can_have() {
    let trigger = |inside: &str| {
        starts_of(&format!("<TimeTrigger>{FROM}{inside}</TimeTrigger>")).map(|mut starts| starts.remove(0))
    };
    let found = trigger(
        "<EndBoundary>2027-01-01T00:00:00Z</EndBoundary><Enabled>false</Enabled><RandomDelay>PT1H</RandomDelay>
         <Repetition><Interval>PT15M</Interval><Duration>P1D</Duration><StopAtDurationEnd>true</StopAtDurationEnd></Repetition>
         <ExecutionTimeLimit>PT2H</ExecutionTimeLimit>",
    );
    let expected = Start {
        enabled: false,
        until: Moment::parse("2027-01-01T00:00:00Z"),
        repeat: Some(Repeat { every: 900, lasting: Some(86_400), stop_at_end: true }),
        random_delay: Some(3600),
        time_limit: Some(7200),
        ..at(Schedule::Once)
    };
    assert_eq!(found, Ok(expected));
    let without_end = trigger("<Repetition><Interval>PT1H</Interval></Repetition>").unwrap();
    assert_eq!(without_end.repeat, Some(Repeat { every: 3600, lasting: None, stop_at_end: false }));
    is_unknown(trigger("<Repetition><Duration>P1D</Duration></Repetition>"), "Interval");
    is_unknown(trigger("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"), "ExecutionTimeLimit");
    is_unknown(trigger("<Delay>PT1M</Delay>"), "Delay");
    is_unknown(trigger("<New/>"), "New");
    is_unknown(starts_of(&format!(r#"<TimeTrigger new="1">{FROM}</TimeTrigger>"#)), "new");
}

/// A start that is not written among the others: without it the draft would not say everything.
#[test]
fn tasks_of_the_maintenance() {
    let settings = "<MaintenanceSettings><Period>P1D</Period></MaintenanceSettings>";
    assert_eq!(read(&task(PRINCIPAL, settings, "", ACTION)), Err(Uneditable::OtherStart));
}

#[test]
fn a_description_kept_in_a_library_stays_a_reference() {
    let xml = task(PRINCIPAL, "", "", ACTION)
        .replace("<URI>", "<Description>$(@%SystemRoot%\\system32\\a.dll,-1)</Description><URI>");
    assert_eq!(read(&xml).unwrap().description, r"$(@%SystemRoot%\system32\a.dll,-1)");
}

#[test]
fn settings_that_are_kept() {
    let usual = "<AllowStartOnDemand>true</AllowStartOnDemand><AllowHardTerminate>1</AllowHardTerminate>
        <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable><WakeToRun>false</WakeToRun><Hidden>false</Hidden>
        <Priority>7</Priority><RunOnlyIfIdle>false</RunOnlyIfIdle><Volatile>false</Volatile>
        <UseUnifiedSchedulingEngine>true</UseUnifiedSchedulingEngine>
        <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>";
    assert!(kept_in(usual).is_empty(), "{:?}", kept_in(usual));
    // Those of a draft are never among them.
    assert!(kept_in("<Enabled>false</Enabled><ExecutionTimeLimit>PT1H</ExecutionTimeLimit>").is_empty());
    let others = "<WakeToRun>true</WakeToRun><Priority>4</Priority><New>1</New>
        <RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure>
        <DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter>";
    assert_eq!(
        kept_in(others),
        ["DeleteExpiredTaskAfter", "New", "Priority", "RestartOnFailure", "WakeToRun"]
    );
    let idle = |inside: &str| {
        kept_in(&format!("<RunOnlyIfIdle>true</RunOnlyIfIdle><IdleSettings>{inside}</IdleSettings>"))
    };
    assert_eq!(idle("<Duration>PT10M</Duration><StopOnIdleEnd>true</StopOnIdleEnd>"), ["RunOnlyIfIdle"]);
    assert_eq!(idle("<StopOnIdleEnd>false</StopOnIdleEnd>"), ["IdleSettings", "RunOnlyIfIdle"]);
}

#[test]
fn other_parts_that_are_kept() {
    let xml = task(&format!("<DisplayName>x</DisplayName>{PRINCIPAL}"), "", "", ACTION)
        .replace("<URI>", "<Author>a</Author><Date>2026-12-24T14:05:09</Date><Source>b</Source><New/><URI>")
        .replace("<Actions", "<Data>x</Data><Actions");
    let document = document(&xml).unwrap();
    assert_eq!(kept(document.root_element()), ["Data", "DisplayName", "New"]);
    assert!(is_ordinary(document.root_element(), &ACCOUNTS));
}
