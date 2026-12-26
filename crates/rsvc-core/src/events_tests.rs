//! With invented events, written as Windows writes them.

use super::*;

const WINDOWS: &str = r"C:\Windows";

fn text(code: u32) -> Arc<str> {
    format!("Words for {code}.").into()
}

fn at(seconds: i64) -> LocalTime {
    let minutes = (seconds / 60) as u32;
    LocalTime { year: 2026, month: 12, day: 24, hour: 9 + minutes / 60, minute: minutes % 60 }
}

/// Of the service manager: the values have names that say nothing.
fn event(id: u32, seconds: i64, values: &[&str], binary: Option<&str>) -> Event {
    let values = values.iter().enumerate().map(|(ix, value)| (format!("param{}", ix + 1), (*value).into()));
    let binary = binary.map(Into::into);
    Event { id, millis: seconds * 1000, time: at(seconds), values: values.collect(), binary, sentence: None }
}

fn named(id: u32, seconds: i64, values: &[(&str, &str)]) -> Event {
    let values = values.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect();
    Event { id, millis: seconds * 1000, time: at(seconds), values, binary: None, sentence: None }
}

fn crash(seconds: i64, name: &str, path: &str, code: &str) -> Event {
    named(1000, seconds, &[("AppName", name), ("ExceptionCode", code), ("AppPath", path)])
}

fn service() -> ServiceInLogs {
    ServiceInLogs {
        name: ServiceName("ExampleSvc".into()),
        display_name: Some("Example Service".into()),
        command: Some(r#""C:\Program Files\Example\svc.exe" -k run"#.into()),
        is_user_copy: false,
    }
}

fn groups(events: &[Event]) -> Vec<Group> {
    of_service(&service(), WINDOWS, events, &[], &text).0
}

/// The words of the only failure, and its error.
fn only(events: &[Event]) -> (String, Option<String>) {
    let groups = groups(events);
    let [group] = &groups[..] else { panic!("{groups:?}") };
    (group.what.words(), group.why.as_ref().map(ToString::to_string))
}

#[test]
fn every_event_of_a_service_in_words() {
    let known = Some("ExampleSvc");
    let is = |event: Event, words: &str, why: Option<&str>| {
        assert!(knows_service_event(event.id), "{}", event.id);
        assert_eq!(only(&[event]), (words.into(), why.map(Into::into)));
    };
    let one = |id, values: &[&str]| event(id, 0, values, known);
    is(one(7000, &["Example Service", "%%2"]), "Did not start", Some("Words for 2. (error 2)"));
    is(
        one(7001, &["Example Service", "Base", "%%1058"]),
        "Did not start, because it needs “Base”, which did not start",
        Some("Words for 1058. (error 1058)"),
    );
    is(
        one(7002, &["Example Service", "Net"]),
        "Did not start, because it needs a service of the group “Net”, and none started",
        None,
    );
    is(
        one(7003, &["Example Service", "Gone"]),
        "Did not start, because it needs “Gone”, which may not be installed",
        None,
    );
    is(
        event(7009, 0, &["30000", "ExampleSvc"], None),
        "Did not start: it did not answer Windows within 30 s",
        None,
    );
    is(event(7011, 0, &["30000", "ExampleSvc"], None), "Did not answer Windows within 30 s", None);
    is(event(7011, 0, &["?", "ExampleSvc"], None), "Did not answer Windows in time", None);
    is(one(7022, &["Example Service"]), "Hung while starting", None);
    is(one(7044, &["Example Service", "3"]), "Hung while starting", None);
    is(
        one(7023, &["Example Service", "%%3224698910"]),
        "Stopped with an error",
        Some("Words for 3224698910. (0xC035001E)"),
    );
    is(
        one(7024, &["Example Service", "%%5"]),
        "Stopped with an error",
        Some("The service reported (error 5)"),
    );
    // Zero is no error: there is nothing to add.
    is(one(7024, &["Example Service", "%%0"]), "Stopped with an error", None);
    is(one(7023, &["Example Service", "%%0"]), "Stopped with an error", None);
    is(one(7031, &["Example Service", "1", "0", "1", "Restart"]), "Stopped by itself, unexpectedly", None);
    is(one(7034, &["Example Service", "2"]), "Stopped by itself, unexpectedly", None);
    is(
        event(7032, 0, &["1", "Restart", "Example Service", "%%1058"], None),
        "Windows could not restart it after a failure",
        Some("Words for 1058. (error 1058)"),
    );
    is(
        one(7038, &["Example Service", r".\ann", "%%1326"]),
        r"Did not start: Windows could not sign in as “.\ann” with the password it has",
        Some("Words for 1326. (error 1326)"),
    );
    is(
        one(7041, &["Example Service", r".\ann"]),
        r"Did not start: “.\ann” does not have the right “Log on as a service”",
        None,
    );
    is(one(7043, &["Example Service"]), "Did not stop in time while Windows was shutting down", None);
    is(one(7046, &["Example Service"]), "Stopped answering Windows several times", None);
}

#[test]
fn an_unknown_event_is_shown_with_the_words_of_windows() {
    let mut unknown = event(7099, 0, &["Example Service"], Some("ExampleSvc"));
    assert!(!knows_service_event(7099));
    assert_eq!(only(&[unknown.clone()]).0, "Something that this app does not know (event 7099)");
    unknown.sentence = Some("The Example Service\r\nis tired.".into());
    assert_eq!(only(&[unknown]).0, "The Example Service  is tired. (event 7099)");
}

#[test]
fn an_event_without_its_values_still_counts() {
    assert_eq!(only(&[event(7000, 0, &[], Some("ExampleSvc"))]), ("Did not start".into(), None));
    let needs = event(7001, 0, &["Example Service"], Some("ExampleSvc"));
    assert_eq!(only(&[needs]).0, "Did not start, because it needs “?”, which did not start");
    let words = event(7023, 0, &["Example Service", "Out of coffee"], Some("ExampleSvc"));
    assert_eq!(only(&[words]).1.as_deref(), Some("Out of coffee"));
}

#[test]
fn the_name_counts_only_in_its_place() {
    let count = |event| groups(&[event]).len();
    // Upper and lower case are the same for Windows.
    assert_eq!(count(event(7034, 0, &["X", "1"], Some("EXAMPLESVC"))), 1);
    assert_eq!(count(event(7034, 0, &["X", "1"], Some("ExampleSvc/4"))), 1);
    // The name decides, not the display name, which others can have too.
    assert_eq!(count(event(7034, 0, &["Example Service", "1"], Some("Other"))), 0);
    assert_eq!(count(event(7034, 0, &["Example Service", "1"], None)), 1);
    // As a value of another kind it means nothing.
    assert_eq!(count(event(7001, 0, &["Other Service", "ExampleSvc", "%%2"], None)), 0);
    assert_eq!(count(event(7032, 0, &["Example Service", "Restart", "Other", "%%2"], None)), 0);
    let number = ServiceInLogs { name: ServiceName("30000".into()), display_name: None, ..service() };
    let timeout = [event(7011, 0, &["30000", "Other"], None)];
    assert_eq!(of_service(&number, WINDOWS, &timeout, &[], &text).0, []);
    // Of two services with the same display name, nobody knows which one it was.
    let ambiguous = ServiceInLogs { display_name: None, ..service() };
    let nameless = [event(7034, 0, &["Example Service", "1"], None)];
    assert_eq!(of_service(&ambiguous, WINDOWS, &nameless, &[], &text).0, []);
}

#[test]
fn copies_for_a_user_have_the_events_of_the_copies_of_before() {
    let copy = ServiceInLogs {
        name: ServiceName("AarSvc_ac749f".into()),
        display_name: Some("Agent_ac749f".into()),
        command: None,
        is_user_copy: true,
    };
    let of = |service: &ServiceInLogs, name: &str| {
        let (groups, others) =
            of_service(service, WINDOWS, &[event(7034, 0, &["X"], Some(name))], &[], &text);
        (groups.len(), others)
    };
    assert_eq!(of(&copy, "AarSvc_ac749f"), (1, false));
    assert_eq!(of(&copy, "AarSvc_1b2c3"), (1, true));
    assert_eq!(of(&copy, "AarSvc"), (0, false));
    assert_eq!(of(&copy, "BcastSvc_1b2c3"), (0, false));
    // The name of an ordinary service can end in the same way.
    let ordinary = ServiceInLogs { is_user_copy: false, ..copy };
    assert_eq!(of(&ordinary, "AarSvc_1b2c3"), (0, false));
}

#[test]
fn one_failure_of_a_service_counts_once() {
    let slow = event(7009, 100, &["30000", "ExampleSvc"], None);
    let refused = event(7000, 101, &["Example Service", "%%1053"], Some("ExampleSvc"));
    assert_eq!(only(&[slow.clone(), refused.clone()]).0, "Did not start");
    let password = event(7038, 200, &["Example Service", "ann", "%%1326"], Some("ExampleSvc"));
    let not_started = event(7000, 200, &["Example Service", "%%1069"], Some("ExampleSvc"));
    assert!(only(&[not_started.clone(), password.clone()]).0.contains("sign in"));
    // At another moment it is another failure.
    let later = Event { millis: 300_000, ..not_started };
    assert_eq!(groups(&[later, password]).len(), 2);
    let other = event(7000, 101, &["Other", "%%1053"], Some("Other"));
    assert!(only(&[slow, other]).0.contains("30 s"), "another service explains nothing");
}

#[test]
fn failures_for_the_same_reason_are_together_the_most_recent_first() {
    let stopped = |seconds, code: &str| event(7023, seconds, &["Example Service", code], Some("ExampleSvc"));
    let groups = groups(&[stopped(60, "%%5"), stopped(600, "%%5"), stopped(300, "%%6")]);
    let times: Vec<_> = groups.iter().map(|group| (group.why.as_ref().unwrap().code, &group.times)).collect();
    assert_eq!(times, [(5, &vec![at(600), at(60)]), (6, &vec![at(300)])]);
    let records = Records { groups, ..Default::default() };
    assert_eq!(records.count(), 3);
}

#[test]
fn the_reason_of_a_crash() {
    let path = r"C:\Program Files\Example\SVC.exe";
    let reason = |service: &ServiceInLogs, crashes: &[Event]| {
        let stop = event(7034, 100, &["Example Service", "1"], Some("ExampleSvc"));
        let groups = of_service(service, WINDOWS, &[stop], crashes, &text).0;
        groups[0].crash.as_ref().map(ToString::to_string)
    };
    let own = |crashes: &[Event]| reason(&service(), crashes);
    let near = crash(98, "SVC.exe", path, "c0000005");
    assert_eq!(
        own(std::slice::from_ref(&near)).as_deref(),
        Some("It used memory that was not its own. (0xC0000005)")
    );
    assert_eq!(
        own(&[crash(98, "SVC.exe", path, "0xc0ffee00")]).as_deref(),
        Some("Words for 3237998080. (0xC0FFEE00)")
    );
    // The two events are written by different parts of Windows, in any order.
    assert!(own(&[crash(104, "svc.exe", path, "c0000005")]).is_some());
    // Too early, too late, of another program with the same name, or of one whose path only begins in the same way.
    assert_eq!(own(&[crash(89, "svc.exe", path, "c0000005")]), None);
    assert_eq!(own(&[crash(106, "svc.exe", path, "c0000005")]), None);
    assert_eq!(own(&[crash(98, "svc.exe", r"C:\Users\Ann\svc.exe", "c0000005")]), None);
    assert_eq!(own(&[crash(98, "svc.exe", r"C:\Program Files\Example\svc", "c0000005")]), None);
    assert_eq!(own(&[crash(98, "svc.exe", "", "c0000005")]), None);
    // Two at the same time, or a number that makes no sense.
    assert_eq!(own(&[near.clone(), near.clone()]), None);
    assert_eq!(own(&[crash(98, "svc.exe", path, "what?")]), None);
    assert_eq!(reason(&ServiceInLogs { command: None, ..service() }, std::slice::from_ref(&near)), None);
    // As it was written by older versions of Windows.
    let mut values = [("", ""); 11];
    (values[0].1, values[6].1, values[10].1) = ("svc.exe", "c0000374", path);
    assert_eq!(own(&[named(1000, 99, &values)]).as_deref(), Some("It damaged its own memory. (0xC0000374)"));
}

/// Each end of a service, at these milliseconds, with whether it has the reason of a crash.
fn explained(service: &ServiceInLogs, ends: &[(&str, i64)], crashes: &[(&str, &str, i64)]) -> Vec<bool> {
    let end =
        |(name, millis): &(&str, i64)| Event { millis: *millis, ..event(7034, 0, &["?", "1"], Some(name)) };
    let crash = |(name, path, millis): &(&str, &str, i64)| {
        let crash = crash(0, name, path, "c0000005");
        Event { millis: *millis, ..crash }
    };
    let ends: Vec<Event> = ends.iter().map(end).collect();
    let crashes: Vec<Event> = crashes.iter().map(crash).collect();
    let own = ends.iter().filter(|end| service.is_in(end).is_some());
    own.map(|end| service.crash_of(end, WINDOWS, &ends, &crashes, &text).is_some()).collect()
}

#[test]
fn a_crash_belongs_to_the_nearest_end() {
    let path = r"C:\Program Files\Example\svc.exe";
    let crash = |millis| ("svc.exe", path, millis);
    // As seen in the virtual machine: started again by Windows, it crashes again. Each crash is written a little later.
    let twice = [("ExampleSvc", 48_360), ("ExampleSvc", 51_580)];
    assert_eq!(explained(&service(), &twice, &[crash(48_900), crash(52_100)]), [true, true]);
    assert_eq!(explained(&service(), &twice, &[crash(47_900), crash(51_100)]), [true, true]);
    assert_eq!(explained(&service(), &twice, &[crash(52_100)]), [false, true]);
    // Another service with the same program crashed, and this one was ended by hand.
    let both = [("Other", 51_580), ("ExampleSvc", 60_840)];
    assert_eq!(explained(&service(), &both, &[crash(52_100)]), [false]);
    let both = [("ExampleSvc", 51_580), ("Other", 60_840)];
    assert_eq!(explained(&service(), &both, &[crash(52_100)]), [true]);
    // As near to one as to the other: nobody knows.
    let both = [("ExampleSvc", 51_000), ("Other", 52_000)];
    assert_eq!(explained(&service(), &both, &[crash(51_500)]), [false]);
}

#[test]
fn a_crash_that_names_its_service_has_no_rivals() {
    let command = Some(r"C:\Windows\System32\svchost.exe -k netsvcs".into());
    let hosted = ServiceInLogs { command, ..service() };
    let path = r"C:\Windows\System32\svchost.exe";
    // The others in the same process end with it.
    let ends = [("Other", 1_000), ("ExampleSvc", 1_200)];
    assert_eq!(explained(&hosted, &ends, &[("svchost.exe_ExampleSvc", path, 1_000)]), [true]);
    assert_eq!(explained(&hosted, &ends, &[("svchost.exe_Other", path, 1_200)]), [false]);
}

#[test]
fn a_crash_before_the_update_of_a_driver() {
    let store = r"System32\DriverStore\FileRepository";
    let mut updated = service();
    let command = format!(r"\SystemRoot\{store}\example.inf_amd64_bda03f034417c684\svc.exe -k");
    updated.command = Some(command.as_str().into());
    let is_explained_by = |path: String| {
        let crashes = [crash(100, "svc.exe", &path, "c0000005")];
        let stop = event(7034, 100, &["Example Service", "1"], Some("ExampleSvc"));
        of_service(&updated, WINDOWS, &[stop], &crashes, &text).0[0].crash.is_some()
    };
    assert!(is_explained_by(format!(r"{WINDOWS}\{store}\example.inf_amd64_6fc17664345973e0\svc.exe")));
    for other in [
        format!(r"{WINDOWS}\{store}\another.inf_amd64_6fc17664345973e0\svc.exe"),
        format!(r"{WINDOWS}\{store}\example.inf_amd64_6fc17664345973e0\other.exe"),
        format!(r"C:\Users\Ann\{store}\example.inf_amd64_6fc17664345973e0\svc.exe"),
    ] {
        assert!(!is_explained_by(other.clone()), "{other}");
    }
}

#[test]
fn a_crash_in_a_program_with_many_services() {
    let hosted =
        ServiceInLogs { command: Some(r"%SystemRoot%\System32\svchost.exe -k netsvcs".into()), ..service() };
    let path = r"C:\WINDOWS\system32\svchost.exe";
    let stop = event(7034, 100, &["Example Service", "1"], Some("ExampleSvc"));
    let is_known = |name: &str| {
        let crashes = [crash(100, name, path, "c0000005")];
        of_service(&hosted, WINDOWS, std::slice::from_ref(&stop), &crashes, &text).0[0].crash.is_some()
    };
    assert!(is_known("svchost.exe_ExampleSvc"));
    assert!(!is_known("svchost.exe_Other"));
    assert!(!is_known("svchost.exe"));
}

#[test]
fn crashes_are_looked_for_only_when_they_are_needed() {
    let events = [
        event(7034, 100, &["Example Service", "1"], Some("ExampleSvc")),
        event(7034, 200, &["Other", "1"], Some("Other")),
        event(7023, 300, &["Example Service", "%%5"], Some("ExampleSvc")),
    ];
    let windows: Vec<_> = needs_crashes(&service(), &events).map(crash_window).collect();
    assert_eq!(windows, [(90, 105)]);
    let unknown = ServiceInLogs { command: None, ..service() };
    assert_eq!(needs_crashes(&unknown, &events).count(), 0);
}

#[test]
fn ways_to_write_the_same_path() {
    for path in [
        r"C:\Windows\System32\a.exe",
        r#""C:\WINDOWS\system32\a.exe"#,
        r"\??\C:\Windows\System32\a.exe",
        r"\SystemRoot\System32\a.exe",
        r"%windir%\system32\a.exe",
        r"System32\a.exe",
    ] {
        assert_eq!(whole_path(path, WINDOWS), r"c:\windows\system32\a.exe", "{path}");
    }
}

// Tasks.

const TASK: &str = r"\Example\Backup";

fn run(id: u32, seconds: i64, run: &str, more: &[(&str, &str)]) -> Event {
    let name = if matches!(id, 103 | 107 | 111) { "InstanceId" } else { "TaskInstanceId" };
    named(id, seconds, &[&[("TaskName", TASK), (name, run)], more].concat())
}

fn only_task(events: &[Event]) -> (String, Option<String>) {
    let groups = of_task(TASK, events, &text);
    let [group] = &groups[..] else { panic!("{groups:?}") };
    (group.what.words(), group.why.as_ref().map(ToString::to_string))
}

#[test]
fn every_event_of_a_task_in_words() {
    let missing = ("ResultCode", "2147942402");
    let is = |id: u32, more: &[(&str, &str)], words: &str, why: Option<&str>| {
        assert!(knows_task_event(id), "{id}");
        assert_eq!(only_task(&[run(id, 0, "{1}", more)]), (words.into(), why.map(Into::into)), "{id}");
    };
    let not_found = Some("Words for 2147942402. (0x80070002)");
    for id in [101, 103, 126, 151, 203, 305] {
        is(id, &[missing], "Did not start", not_found);
    }
    is(127, &[], "Did not start", None);
    is(202, &[missing], "Ended with an error", not_found);
    is(201, &[("ResultCode", "0x80070002")], "Ended with an error", not_found);
    is(201, &[("ResultCode", "3")], "Ended with an error", Some("The program reported (error 3)"));
    // What a program answered is written as if it were an error of Windows, unless it is a negative number.
    let program = ("ActionName", r"C:\Windows\System32\cmd.exe");
    let reported = |id, code| {
        let events = [run(id, 0, "{1}", &[program, ("ResultCode", code)])];
        only_task(&events).1.unwrap()
    };
    assert_eq!(reported(201, "2147942403"), "The program reported (error 3)");
    assert_eq!(reported(201, "3221225477"), "Words for 3221225477. (0xC0000005)");
    assert_eq!(reported(201, "2147942400"), "Words for 2147942400. (0x80070000)");
    // This action did not run, or is not a program: it is a true error of Windows.
    assert_eq!(reported(202, "2147942403"), "Words for 2147942403. (0x80070003)");
    let class = [("ActionName", "Example Class"), ("ResultCode", "2147943467")];
    is(201, &class, "Ended with an error", Some("Words for 2147943467. (0x8007042B)"));
    is(111, &[], "Stopped before its end", None);
    is(330, &[("UserContext", r"PC\ann")], r"Stopped on request of “PC\ann”", None);
    is(330, &[("UserContext", " ")], "Stopped before its end", None);
    is(329, &[], "Stopped by Windows: it ran longer than its limit", None);
    is(327, &[], "Stopped by Windows, because the PC went on battery", None);
    is(328, &[], "Stopped by Windows, because the PC was in use again", None);
    is(323, &[], "Stopped by Windows, to start it again", None);
    is(322, &[], "Did not start again, because it was already running", None);
    is(112, &[], "Did not start, because there was no network", None);
    is(135, &[], "Did not start, because the PC was in use", None);
    is(326, &[], "Did not start, because the PC was on battery", None);
    is(332, &[("UserName", "ann")], "Did not start, because “ann” was not signed in", None);
    is(332, &[], "Did not start, because its user was not signed in", None);
    is(128, &[], "Did not start, because its last day has passed", None);
    is(153, &[], "Did not start at its time", None);
    for id in [130, 131, 133] {
        is(id, &[], "Did not start, because the Task Scheduler had too much to do", None);
    }
    assert!(!knows_task_event(149));
    assert_eq!(only_task(&[run(149, 0, "{1}", &[])]).0, "Something that this app does not know (event 149)");
}

#[test]
fn what_is_not_a_problem_of_this_task() {
    let good = [
        run(201, 0, "{1}", &[("ResultCode", "0")]),
        // Still running.
        run(201, 9, "{2}", &[("ResultCode", "267009")]),
        run(201, 9, "{2}", &[]),
        run(114, 20, "{3}", &[]),
        run(324, 20, "{3}", &[]),
        run(325, 20, "{3}", &[]),
        named(103, 30, &[("TaskName", r"\Example\Backup 2"), ("ResultCode", "2")]),
        named(103, 30, &[("ResultCode", "2")]),
    ];
    assert_eq!(of_task(TASK, &good, &text), []);
}

#[test]
fn one_run_of_a_task_counts_once() {
    let missing = ("ResultCode", "2147942402");
    let alone = |seconds| named(101, seconds, &[("TaskName", TASK), missing]);
    let events = [run(203, 10, "{A}", &[missing]), run(103, 10, "{a}", &[missing]), alone(11)];
    let groups = of_task(TASK, &events, &text);
    assert_eq!((groups.len(), &groups[0].times), (1, &vec![at(10)]));
    // Two attempts that say nothing about their run, at different moments.
    assert_eq!(of_task(TASK, &[alone(100), alone(200), alone(101)], &text)[0].times.len(), 2);
    // The limit is the reason, the rest follows from it, in whatever order it is read.
    let mut stopped =
        [run(329, 5, "{B}", &[]), run(111, 5, "{B}", &[]), run(201, 6, "{B}", &[("ResultCode", "1")])];
    assert!(only_task(&stopped).0.contains("longer than its limit"));
    stopped.reverse();
    assert!(only_task(&stopped).0.contains("longer than its limit"));
    // The run named here is the one that goes on: its own end is another matter.
    let busy = [run(322, 5, "{C}", &[]), run(201, 90, "{C}", &[("ResultCode", "1")])];
    assert_eq!(of_task(TASK, &busy, &text).len(), 2);
}

#[test]
fn texts_of_others_are_short_and_without_tricks() {
    assert_eq!(clean("  a\r\nb\tc  ", 10), "a  b c");
    assert_eq!(clean("a\u{202e}b\u{200b}c\0", 10), "a?b?c?");
    assert_eq!(clean("abcdef", 3), "abc…");
    assert_eq!(clean("èèè", 3), "èèè");
    let long = "x".repeat(5000);
    let mut unknown = event(7099, 0, &[], Some("ExampleSvc"));
    unknown.sentence = Some(long.clone());
    assert!(only(&[unknown]).0.chars().count() < MAX_SENTENCE + 30);
    let user = event(7038, 0, &["X", &long, &long], Some("ExampleSvc"));
    let (words, why) = only(&[user]);
    assert!(words.chars().count() < MAX_VALUE + 100 && why.unwrap().chars().count() <= MAX_VALUE + 1);
}

#[test]
fn numbers_as_windows_writes_them() {
    assert_eq!(number("%%1053"), Some(1053));
    assert_eq!(number(" 2147942402 "), Some(0x8007_0002));
    assert_eq!(number("0x80070002"), Some(0x8007_0002));
    for wrong in ["", "%%", "0x", "4294967296", "-1", "Out of coffee"] {
        assert_eq!(number(wrong), None, "{wrong}");
    }
}
