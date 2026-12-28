//! What the tab of the logs costs, for its design in `docs/events.md`: the list of the logs, blocks of events, their sentences, the
//! memory, the kinds of question. It only reads: no log is written, cleared or turned on.
//!
//! With `--logs`. `--logs lines <log>` prints what the tab shows of a log, `--logs events <log>` its newest events whole, `--logs columns <log>` every column, `--logs filters <log>` the events that each kind of filter finds. `--logs find <log> <text>` the events that have a text. `--logs properties` the settings and the file of every log, `--logs about service <name> [display name]` or `--logs about task <path>` the events about one of them. `--logs wait` waits for new events; `--logs watch` does it as the app does, on every log; `--logs count` prints instead each log with the number of its events, to be compared with `Get-WinEvent`.

use crate::milliseconds;
use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, HMODULE, WAIT_OBJECT_0},
        System::{
            EventLog::*,
            ProcessStatus::{
                EnumProcessModules, GetModuleFileNameExW, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
            },
            Threading::{CreateEventW, GetCurrentProcess, WaitForSingleObject},
        },
    },
    core::{HSTRING, Owned, PCWSTR, Result},
};

type Handle = Owned<EVT_HANDLE>;

/// Calls again with a longer buffer if the first is too short. In units of `T`.
fn filled<T: Clone + Default>(mut call: impl FnMut(&mut [T], &mut u32) -> Result<()>) -> Result<Vec<T>> {
    let mut buffer = vec![T::default(); 512];
    let mut used = 0;
    if let Err(error) = call(&mut buffer, &mut used) {
        if error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult() {
            return Err(error);
        }
        buffer = vec![T::default(); used as usize + 1];
        call(&mut buffer, &mut used)?;
    }
    buffer.truncate(used as usize);
    Ok(buffer)
}

fn string(units: &[u16]) -> String {
    let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn names(is_channels: bool) -> Result<Vec<String>> {
    let mut found = Vec::new();
    unsafe {
        let list = if is_channels { EvtOpenChannelEnum(None, 0) } else { EvtOpenPublisherEnum(None, 0) };
        let list = Owned::new(list?);
        while let Ok(name) = filled(|buffer, used| {
            if is_channels {
                EvtNextChannelPath(*list, Some(buffer), used)
            } else {
                EvtNextPublisherId(*list, Some(buffer), used)
            }
        }) {
            found.push(string(&name));
        }
    }
    Ok(found)
}

struct Channel {
    name: String,
    kind: u32,
    is_on: bool,
    publisher: String,
    events: Result<u64>,
    bytes: u64,
}

fn channel(name: &str) -> Result<Channel> {
    unsafe {
        let config = Owned::new(EvtOpenChannelConfig(None, &HSTRING::from(name), 0)?);
        let property = |id| {
            let mut value = [EVT_VARIANT::default(); 64];
            let mut used = 0;
            let size = size_of_val(&value) as u32;
            EvtGetChannelConfigProperty(*config, id, 0, size, Some(value.as_mut_ptr()), &mut used)?;
            Ok::<_, windows::core::Error>(value)
        };
        let publisher = property(EvtChannelConfigOwningPublisher)
            .ok()
            .filter(|value| value[0].Type == EvtVarTypeString.0 as u32)
            .and_then(|value| value[0].Anonymous.StringVal.to_string().ok())
            .unwrap_or_default();
        let log = EvtOpenLog(None, &HSTRING::from(name), EvtOpenChannelPath.0).map(|log| Owned::new(log));
        let info = |id| match &log {
            Ok(log) => {
                let mut value = EVT_VARIANT::default();
                let mut used = 0;
                EvtGetLogInfo(**log, id, size_of::<EVT_VARIANT>() as u32, Some(&mut value), &mut used)?;
                Ok(value.Anonymous.UInt64Val)
            }
            Err(error) => Err(error.clone()),
        };
        Ok(Channel {
            name: name.into(),
            kind: property(EvtChannelConfigType)?[0].Anonymous.UInt32Val,
            is_on: property(EvtChannelConfigEnabled)?[0].Anonymous.BooleanVal.as_bool(),
            publisher,
            events: info(EvtLogNumberOfLogRecords),
            bytes: info(EvtLogFileSize).unwrap_or_default(),
        })
    }
}

fn query(log: &str, query: &str, flags: u32) -> Result<Handle> {
    let path = if query.starts_with("<QueryList") { HSTRING::new() } else { HSTRING::from(log) };
    let path = if path.is_empty() { PCWSTR::null() } else { PCWSTR(path.as_ptr()) };
    unsafe { Ok(Owned::new(EvtQuery(None, path, &HSTRING::from(query), flags)?)) }
}

const NEWEST: u32 = 0x1 | 0x200;
const OLDEST: u32 = 0x1 | 0x100;

fn next(results: &Handle, count: usize) -> Vec<Handle> {
    let mut handles = vec![0isize; count];
    let mut returned = 0;
    unsafe {
        let _ = EvtNext(**results, &mut handles, 60_000, 0, &mut returned);
        handles[..returned as usize].iter().map(|handle| Owned::new(EVT_HANDLE(*handle))).collect()
    }
}

/// How many events, one block after the other.
fn count(results: &Handle, mut each: impl FnMut(&Handle)) -> usize {
    let mut total = 0;
    loop {
        let events = next(results, 256);
        if events.is_empty() {
            return total;
        }
        total += events.len();
        events.iter().for_each(&mut each);
    }
}

#[derive(Default)]
struct Light {
    source: String,
    id: u16,
    level: u8,
    record: u64,
    time: u64,
}

/// The fields of the line of an event, without its XML.
fn light(context: &Handle, event: &Handle, buffer: &mut Vec<u64>) -> Option<Light> {
    unsafe {
        let mut used = 0;
        let mut properties = 0;
        let flags = EvtRenderEventValues.0;
        for _ in 0..2 {
            let size = (buffer.len() * 8) as u32;
            let result = EvtRender(
                Some(**context),
                **event,
                flags,
                size,
                Some(buffer.as_mut_ptr().cast()),
                &mut used,
                &mut properties,
            );
            if result.is_ok() {
                break;
            }
            buffer.resize(used as usize / 8 + 1, 0);
        }
        let values = std::slice::from_raw_parts(buffer.as_ptr().cast::<EVT_VARIANT>(), properties as usize);
        let value = |id: EVT_SYSTEM_PROPERTY_ID| values.get(id.0 as usize);
        Some(Light {
            source: value(EvtSystemProviderName)?.Anonymous.StringVal.to_string().ok()?,
            id: value(EvtSystemEventID)?.Anonymous.UInt16Val,
            level: value(EvtSystemLevel)?.Anonymous.ByteVal,
            record: value(EvtSystemEventRecordId)?.Anonymous.UInt64Val,
            time: value(EvtSystemTimeCreated)?.Anonymous.FileTimeVal,
        })
    }
}

fn xml(event: &Handle) -> Option<String> {
    let mut properties = 0;
    let text = filled::<u16>(|buffer, used| unsafe {
        let size = size_of_val(buffer) as u32;
        let result = EvtRender(
            None,
            **event,
            EvtRenderEventXml.0,
            size,
            Some(buffer.as_mut_ptr().cast()),
            used,
            &mut properties,
        );
        *used /= 2;
        result
    });
    text.ok().map(|text| string(&text))
}

fn publisher(name: &str) -> Result<Handle> {
    unsafe { Ok(Owned::new(EvtOpenPublisherMetadata(None, &HSTRING::from(name), PCWSTR::null(), 0, 0)?)) }
}

fn words(publisher: &Handle, event: &Handle, what: EVT_FORMAT_MESSAGE_FLAGS) -> Result<String> {
    let text = filled(|buffer, used| unsafe {
        EvtFormatMessage(Some(**publisher), Some(**event), 0, None, what.0, Some(buffer), used)
    });
    text.map(|text| string(&text))
}

/// In MB: now, and the most so far.
fn memory() -> (f64, f64) {
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size).expect("this process can be read");
    }
    (memory.WorkingSetSize as f64 / 1e6, memory.PeakWorkingSetSize as f64 / 1e6)
}

/// The libraries loaded as programs, whose code can run. Those opened only as data are not here.
fn modules() -> Vec<String> {
    let mut modules = vec![HMODULE::default(); 1024];
    let mut needed = 0;
    unsafe {
        let size = size_of_val(&modules[..]) as u32;
        EnumProcessModules(GetCurrentProcess(), modules.as_mut_ptr(), size, &mut needed)
            .expect("the libraries");
        modules.truncate(needed as usize / size_of::<HMODULE>());
        let name = |module: &HMODULE| {
            let mut name = [0; 512];
            let used = GetModuleFileNameExW(Some(GetCurrentProcess()), Some(*module), &mut name);
            string(&name[..used as usize])
        };
        modules.iter().map(name).collect()
    }
}

pub fn print_counts() {
    for name in names(true).expect("the logs can be listed") {
        match channel(&name) {
            Err(error) => println!("{name}\tdenied {:08X}", error.code().0),
            Ok(it) => {
                let read = if it.kind >= 2 { OLDEST } else { NEWEST };
                let real = query(&name, "*", read).map(|results| count(&results, |_| {}));
                let real =
                    real.map_or_else(|error| format!("error {:08X}", error.code().0), |it| it.to_string());
                let said =
                    it.events.map_or_else(|error| format!("{:08X}", error.code().0), |it| it.to_string());
                println!("{name}\t{real}\t{said}\t{}\t{}", it.kind, it.is_on);
            }
        }
    }
}

pub fn measure() {
    let start = Instant::now();
    let all = names(true).expect("the logs can be listed");
    println!("\nLogs\n  names: {} in {:.1} ms", all.len(), milliseconds(start));
    let start = Instant::now();
    let read: Vec<_> = all.iter().map(|name| (name, channel(name))).collect();
    println!("  their settings and size: {:.1} ms", milliseconds(start));
    let denied = read.iter().filter(|(_, it)| it.is_err()).count();
    let mut known: Vec<Channel> = read.into_iter().filter_map(|(_, it)| it.ok()).collect();
    for kind in 0..4 {
        let of_kind = || known.iter().filter(|it| it.kind == kind);
        println!(
            "  kind {kind}: {}, on {}, with events {}, not countable {}, without publisher {}",
            of_kind().count(),
            of_kind().filter(|it| it.is_on).count(),
            of_kind().filter(|it| it.events.as_ref().is_ok_and(|count| *count > 0)).count(),
            of_kind().filter(|it| it.events.is_err()).count(),
            of_kind().filter(|it| it.publisher.is_empty()).count(),
        );
    }
    println!("  refused: {denied}");
    known.sort_by_key(|it| std::cmp::Reverse(it.bytes));
    println!("\nThe largest");
    for it in known.iter().take(6) {
        let events = it.events.as_ref().copied().unwrap_or_default();
        println!("  {} {events} events, {:.1} MB", it.name, it.bytes as f64 / 1e6);
    }
    let most = known.iter().max_by_key(|it| it.events.as_ref().copied().unwrap_or_default());
    let most = most.expect("there is a log").name.clone();

    let start = Instant::now();
    let sources = names(false).expect("the sources can be listed");
    println!("\nSources: {} names in {:.1} ms", sources.len(), milliseconds(start));

    let before = modules();
    for log in ["System", "Application", &most] {
        read_log(log);
    }
    println!("\nMemory with all this: {:.1} MB, at most {:.1}", memory().0, memory().1);
    questions();
    every_sentence(&known);
    let after = modules();
    println!("\nLibraries loaded as programs while reading the sentences:");
    after.iter().filter(|it| !before.contains(it)).for_each(|it| println!("  {it}"));
    direct(&known);
}

fn read_log(log: &str) {
    println!("\n{log}");
    let context =
        unsafe { Owned::new(EvtCreateRenderContext(None, EvtRenderContextSystem.0).expect("a context")) };
    let mut buffer = vec![0u64; 1024];
    let start = Instant::now();
    let results = query(log, "*", NEWEST).expect("the log can be read");
    println!("  the question: {:.2} ms", milliseconds(start));
    let start = Instant::now();
    let first = next(&results, 50);
    let lines: Vec<_> = first.iter().filter_map(|event| light(&context, event, &mut buffer)).collect();
    println!("  first {} lines: {:.2} ms", lines.len(), milliseconds(start));

    let start = Instant::now();
    let mut open = HashMap::new();
    let mut missing = 0;
    for (event, line) in first.iter().zip(&lines) {
        let known = open.entry(line.source.clone()).or_insert_with(|| publisher(&line.source));
        let sentence =
            known.as_ref().map_err(Clone::clone).and_then(|it| words(it, event, EvtFormatMessageEvent));
        missing += usize::from(sentence.is_err());
    }
    let sentences = milliseconds(start);
    println!("  their sentences: {sentences:.1} ms, of {} sources, {missing} missing", open.len());
    let start = Instant::now();
    for (event, line) in first.iter().zip(&lines) {
        if let Some(Ok(known)) = open.get(&line.source) {
            let _ = words(known, event, EvtFormatMessageEvent);
        }
    }
    println!("  again, with the sources open: {:.1} ms", milliseconds(start));
    let start = Instant::now();
    for (event, line) in first.iter().zip(&lines) {
        if let Some(Ok(known)) = open.get(&line.source) {
            for what in
                [EvtFormatMessageLevel, EvtFormatMessageTask, EvtFormatMessageOpcode, EvtFormatMessageKeyword]
            {
                let _ = words(known, event, what);
            }
        }
    }
    println!("  names of level, task, opcode, keywords: {:.1} ms", milliseconds(start));

    let before = memory().0;
    let start = Instant::now();
    let results = query(log, "*", NEWEST).expect("the log can be read");
    let mut lines = Vec::new();
    let total = count(&results, |event| lines.extend(light(&context, event, &mut buffer)));
    println!(
        "  all the {total} lines: {:.0} ms, {:.1} MB more, in order of number {}, of time {}",
        milliseconds(start),
        memory().0 - before,
        lines.is_sorted_by_key(|line| std::cmp::Reverse(line.record)),
        lines.is_sorted_by_key(|line| std::cmp::Reverse(line.time)),
    );
    let mut levels = BTreeMap::new();
    lines.iter().for_each(|line| *levels.entry(line.level).or_insert(0) += 1);
    let ids: std::collections::HashSet<_> = lines.iter().map(|line| (&line.source, line.id)).collect();
    println!("  levels {levels:?}, {} different kinds of event", ids.len());

    let start = Instant::now();
    let total = count(&query(log, "*", NEWEST).expect("the log can be read"), |_| {});
    println!("  only counting {total}: {:.0} ms", milliseconds(start));
    let start = Instant::now();
    let mut bytes = 0;
    count(&query(log, "*", NEWEST).expect("the log can be read"), |event| {
        bytes += xml(event).map_or(0, |text| text.len());
    });
    println!("  all as XML: {:.0} ms, {:.1} MB of text", milliseconds(start), bytes as f64 / 1e6);

    let results = query(log, "*", NEWEST).expect("the log can be read");
    for part in [2, 4, 1] {
        let position = (total / part).saturating_sub(50) as i64;
        let start = Instant::now();
        let moved = unsafe { EvtSeek(*results, position, None, None, EvtSeekRelativeToFirst.0) };
        let there = next(&results, 50);
        let line = there.first().and_then(|event| light(&context, event, &mut buffer));
        let is_right = line.map(|line| line.record) == lines.get(position as usize).map(|line| line.record);
        println!("  jump to {position}: {moved:?}, right {is_right}, {:.1} ms", milliseconds(start));
    }
    // One event again, by its number, as when the user selects it.
    let record = lines[lines.len() / 2].record;
    let question = format!("*[System[EventRecordID={record}]]");
    let start = Instant::now();
    let found = query(log, &question, NEWEST).map(|results| next(&results, 1).len());
    println!("  one by its number: {found:?} in {:.1} ms", milliseconds(start));
}

/// Every kind of filter of the console, as it writes it.
fn questions() {
    println!("\nQuestions to System");
    let list =
        |select: &str| format!("<QueryList><Query Id=\"0\" Path=\"System\">{select}</Query></QueryList>");
    let one = |rule: &str| list(&format!("<Select Path=\"System\">*[System[{rule}]]</Select>"));
    let many = |count: u32| {
        let ids: Vec<_> = (1..=count).map(|id| format!("EventID={id}")).collect();
        one(&format!("({})", ids.join(" or ")))
    };
    for (what, question) in [
        ("levels", one("(Level=1 or Level=2 or Level=3)")),
        ("last 24 hours", one("TimeCreated[timediff(@SystemTime) &lt;= 86400000]")),
        (
            "between two times",
            one(
                "TimeCreated[@SystemTime&gt;='2026-12-01T00:00:00.000Z' and @SystemTime&lt;='2026-12-20T00:00:00.999Z']",
            ),
        ),
        ("source", one("Provider[@Name='Service Control Manager' or @Name='EventLog']")),
        ("range", one("((EventID &gt;= 7000 and EventID &lt;= 7045))")),
        ("task", one("(Task = 1 or Task = 2)")),
        ("keywords", one("(band(Keywords,36028797018963968))")),
        ("user", one("Security[@UserID='S-1-5-18']")),
        ("computer", one("(Computer='none')")),
        (
            "range without some",
            list(
                "<Select Path=\"System\">*[System[(EventID &gt;= 7000 and EventID &lt;= 7045)]]</Select>\
                 <Suppress Path=\"System\">*[System[(EventID=7040)]]</Suppress>",
            ),
        ),
        (
            "two logs",
            "<QueryList><Query Id=\"0\" Path=\"System\"><Select Path=\"System\">*</Select>\
             <Select Path=\"Application\">*</Select></Query></QueryList>"
                .into(),
        ),
        ("20 numbers", many(20)),
        ("22 numbers", many(22)),
        ("23 numbers", many(23)),
        ("24 numbers", many(24)),
        ("50 numbers", many(50)),
        ("broken", list("<Select Path=\"System\">*[System[</Select>")),
        ("not XML", "<QueryList><Query".into()),
        (
            "a log that is not there",
            "<QueryList><Query Id=\"0\" Path=\"No\"><Select Path=\"No\">*</Select></Query></QueryList>"
                .into(),
        ),
    ] {
        let start = Instant::now();
        match query("System", &question, NEWEST) {
            Ok(results) => {
                let total = count(&results, |_| {});
                println!("  {what}: {total} in {:.0} ms", milliseconds(start));
            }
            Err(error) => println!("  {what}: {:08X} {}", error.code().0, error.message()),
        }
    }
}

/// The sentences of the last events of every log: which cannot be had, and how much memory the sources take.
fn every_sentence(known: &[Channel]) {
    let context =
        unsafe { Owned::new(EvtCreateRenderContext(None, EvtRenderContextSystem.0).expect("a context")) };
    let mut buffer = vec![0u64; 1024];
    let mut open: HashMap<String, Result<Handle>> = HashMap::new();
    let (mut total, mut slowest, mut longest) = (0, (0., String::new()), 0);
    let mut errors: BTreeMap<String, usize> = BTreeMap::new();
    let before = memory().0;
    let mut opening = Vec::new();
    let start = Instant::now();
    for it in known.iter().filter(|it| it.kind < 2 && it.events.as_ref().is_ok_and(|count| *count > 0)) {
        let Ok(results) = query(&it.name, "*", NEWEST) else { continue };
        for event in next(&results, 100) {
            let Some(line) = light(&context, &event, &mut buffer) else { continue };
            total += 1;
            let known = open.entry(line.source.clone()).or_insert_with(|| {
                let start = Instant::now();
                let known = publisher(&line.source);
                opening.push(milliseconds(start));
                known
            });
            let start = Instant::now();
            let sentence =
                known.as_ref().map_err(Clone::clone).and_then(|it| words(it, &event, EvtFormatMessageEvent));
            let time = milliseconds(start);
            if time > slowest.0 {
                slowest = (time, format!("{} {}", line.source, line.id));
            }
            match sentence {
                Ok(text) => longest = longest.max(text.chars().count()),
                Err(error) => {
                    *errors.entry(format!("{:08X} {}", error.code().0, error.message())).or_default() += 1
                }
            }
        }
    }
    println!("\nSentences of the last 100 of every log: {total} in {:.0} ms", milliseconds(start));
    println!("  {} sources, {:.1} MB more", open.len(), memory().0 - before);
    opening.sort_by(f64::total_cmp);
    if let (Some(middle), Some(last)) = (opening.get(opening.len() / 2), opening.last()) {
        println!("  opening one: half under {middle:.1} ms, at most {last:.1} ms");
    }
    println!("  the slowest: {:.1} ms, {}; the longest: {longest} letters", slowest.0, slowest.1);
    errors.iter().for_each(|(error, count)| println!("  {count} x {error}"));
}

/// The analytic and debug logs.
fn direct(known: &[Channel]) {
    println!("\nAnalytic and debug logs");
    let mut answers: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for it in known.iter().filter(|it| it.kind >= 2) {
        for (how, flags) in [("oldest first", OLDEST), ("newest first", NEWEST)] {
            let answer = match query(&it.name, "*", flags) {
                Ok(results) if count(&results, |_| {}) > 0 => "events".into(),
                Ok(_) => "empty".into(),
                Err(error) => format!("{:08X} {}", error.code().0, error.message()),
            };
            let answer = answers.entry(format!("on {}, {how}: {answer}", it.is_on)).or_default();
            *answer = (answer.0 + 1, it.name.clone());
        }
    }
    answers.iter().for_each(|(answer, (count, example))| println!("  {count} x {answer}, such as {example}"));
}

/// Whether Windows says that there are new events, without asking it all the time. All the logs at once, for 15 s.
pub fn wait_for_new_ones() {
    println!("New events, waiting for Windows to say it");
    let logs = ["System", "Application", "Windows PowerShell", "Microsoft-Windows-PowerShell/Operational"];
    let waits = logs.map(|log| std::thread::spawn(move || wait_for(log)));
    waits.into_iter().for_each(|wait| println!("  {}", wait.join().expect("no wait fails")));
}

fn wait_for(log: &str) -> String {
    unsafe {
        // On from the start: Windows turns it on again only after a read that found nothing more.
        let signal = Owned::new(CreateEventW(None, false, true, PCWSTR::null()).expect("a signal"));
        let start = Instant::now();
        let flags = EvtSubscribeToFutureEvents.0;
        let name = HSTRING::from(log);
        let on = match EvtSubscribe(None, Some(*signal), &name, &HSTRING::from("*"), None, None, None, flags)
        {
            Ok(on) => Owned::new(on),
            Err(error) => return format!("{log}: {:08X} {}", error.code().0, error.message()),
        };
        let ready = milliseconds(start);
        let (mut new, mut first) = (0, None);
        while start.elapsed() < Duration::from_secs(15) {
            if WaitForSingleObject(*signal, 1000) == WAIT_OBJECT_0 {
                new += count(&on, |_| {});
                first = first.or_else(|| (new > 0).then(|| milliseconds(start)));
            }
        }
        format!("{log}: ready in {ready:.1} ms, {new} new, the first after {first:.0?} ms")
    }
}

/// What the tab shows of a log, to be compared with `Get-WinEvent`: every line, then the sentences of some, as a table.
pub fn lines(name: &str) {
    use rsvc_core::logs::{LogKind, LogName, LogSource as _, Sentence};
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let log = LogName(name.into());
    let kind = logs.info(&log).map_or(LogKind::Operational, |info| info.kind);
    if let Err(error) = logs.open(&log, kind) {
        return println!("refused\t{error:?}");
    }
    let (mut numbers, mut unreadable) = (Vec::new(), 0);
    loop {
        let block = match logs.next(2_000) {
            Ok(block) => block,
            Err(error) => return println!("failed\t{error:?}"),
        };
        for line in &block.lines {
            let level = line.level.label();
            println!(
                "line\t{}\t{}:{:02}\t{level}\t{}\t{}",
                line.number, line.time, line.second, line.source, line.id
            );
        }
        numbers.extend(block.lines.iter().map(|line| line.number));
        unreadable += block.unreadable;
        if block.is_end {
            break;
        }
    }
    println!("unreadable\t{unreadable}");
    // The first ones, some in the middle and the last ones, as when the list is moved.
    let middle = numbers.len() / 2;
    let last = numbers.len().saturating_sub(40);
    for from in [0, middle, last] {
        let asked = &numbers[from.min(numbers.len())..(from + 40).min(numbers.len())];
        let start = Instant::now();
        let found = logs.sentences(asked).unwrap_or_default();
        eprintln!("{name}: {} sentences from {from} in {:.1} ms", found.len(), milliseconds(start));
        for (number, sentence) in found {
            match sentence {
                Sentence::Text(text) => println!("text\t{number}\t{text}"),
                Sentence::Missing(problem) => println!("missing\t{number}\t{problem}"),
                Sentence::Gone => println!("gone\t{number}"),
            }
        }
    }
}

/// The fields of the newest events of a log, as the tab shows them, to be compared with `Get-WinEvent`.
pub fn whole_events(name: &str) {
    use rsvc_core::{
        log_event::EventRead,
        logs::{LogKind, LogName, LogSource as _},
    };
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let log = LogName(name.into());
    let kind = logs.info(&log).map_or(LogKind::Operational, |info| info.kind);
    if let Err(error) = logs.open(&log, kind) {
        return println!("refused\t{error:?}");
    }
    let lines = logs.next(400).unwrap_or_default().lines;
    let numbers: Vec<u64> = lines.iter().map(|line| line.number).collect();
    let start = Instant::now();
    let read = logs.events(&numbers).unwrap_or_default();
    eprintln!("{name}: {} whole events in {:.1} ms", read.len(), milliseconds(start));
    for (number, event) in read {
        match event {
            EventRead::Ready(event) => {
                for (field, value) in event.fields() {
                    println!("field\t{number}\t{field}\t{value}");
                }
                for (field, value) in event.named_values() {
                    println!("value\t{number}\t{field}\t{}", value.escape_debug());
                }
                println!("binary\t{number}\t{}", event.binary.len());
            }
            EventRead::Gone => println!("gone\t{number}"),
            EventRead::Failed(problem) => println!("failed\t{number}\t{problem}"),
        }
    }
}

/// The columns of every event of a log, as the tab reads them, and what they cost.
pub fn columns(name: &str) {
    use rsvc_core::{
        event_view::{self, EventColumn, EventSort},
        logs::{LogKind, LogName, LogSource as _},
    };
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let log = LogName(name.into());
    let kind = logs.info(&log).map_or(LogKind::Operational, |info| info.kind);
    let start = Instant::now();
    if let Err(error) = logs.open_more(&log, kind, true) {
        return println!("refused\t{error:?}");
    }
    let mut lines = Vec::new();
    while let Ok(block) = logs.next(2_000) {
        lines.extend(block.lines);
        if block.is_end {
            break;
        }
    }
    let read = milliseconds(start);
    let start = Instant::now();
    let sort = EventSort { column: EventColumn::Source, descending: false };
    let arranged = event_view::arrange(&lines, Some(sort), Some(EventColumn::Task));
    eprintln!(
        "{name}: {} events in {read:.0} ms, ordered in {} groups in {:.0} ms",
        lines.len(),
        arranged.headings.len(),
        milliseconds(start)
    );
    let columns = EventColumn::ALL.into_iter().filter(|column| column.can_sort());
    let columns: Vec<EventColumn> = columns.collect();
    println!("Record\t{}", columns.iter().map(|column| column.key()).collect::<Vec<_>>().join("\t"));
    for line in &lines {
        let values: Vec<_> = columns.iter().map(|column| event_view::value(line, *column)).collect();
        println!("{}\t{}", line.number, values.join("\t"));
    }
}

/// The numbers of the events that each kind of filter finds in a log.
pub fn filters(name: &str) {
    use rsvc_core::{
        event_filter::{self, EventIds, Filter, FilterLevel, Logged, Query},
        logs::{LogKind, LogName, LogSource as _},
    };
    let time = |date: &str, time: &str| event_filter::parse_date_time(date, time).ok();
    let ids = |text: &str| EventIds::parse(text).unwrap_or_default();
    let scm = || vec![String::from("Service Control Manager")];
    let none = Filter::default;
    let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    let winter = Logged::Custom { from: time("2026-12-20", "12:00:00"), to: time("2026-12-24", "18:30:15") };
    let summer = Logged::Custom { from: time("2026-05-26", "03:29:00"), to: time("2026-05-26", "03:29:59") };
    let all = Filter {
        logged: Logged::Last30Days,
        levels: vec![FilterLevel::Information, FilterLevel::Error],
        sources: scm(),
        event_ids: ids("7000-7045,-7036"),
        keywords: 0x0080_0000_0000_0000,
        computers: vec![computer.clone()],
        ..none()
    };
    let cases = [
        ("information", Filter { levels: vec![FilterLevel::Information], ..none() }),
        ("problems", Filter { levels: FilterLevel::ALL[..3].to_vec(), ..none() }),
        ("ids", Filter { event_ids: ids("1-20,7040,-7"), ..none() }),
        ("not ids", Filter { event_ids: ids("-1,-10-20"), ..none() }),
        ("source", Filter { sources: scm(), ..none() }),
        (
            "two sources",
            Filter { sources: vec![scm().remove(0), "Microsoft-Windows-Kernel-General".into()], ..none() },
        ),
        (
            "task",
            Filter { sources: vec!["Microsoft-Windows-Kernel-General".into()], tasks: vec![5, 11], ..none() },
        ),
        ("classic", Filter { keywords: 0x0080_0000_0000_0000, ..none() }),
        ("sid", Filter { users: vec!["S-1-5-18".into()], ..none() }),
        ("user", Filter { users: vec!["SYSTEM".into()], ..none() }),
        ("computer", Filter { computers: vec![computer], ..none() }),
        ("quote", Filter { sources: vec!["it's] or *[System".into()], ..none() }),
        ("day", Filter { logged: Logged::Last24Hours, ..none() }),
        ("winter", Filter { logged: winter, ..none() }),
        ("summer", Filter { logged: summer, ..none() }),
        ("all", all),
    ];
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let log = LogName(name.into());
    let kind = logs.info(&log).map_or(LogKind::Operational, |info| info.kind);
    for (case, filter) in cases {
        let start = Instant::now();
        if let Err(error) = logs.open_query(&log, kind, false, Some(&Query::Fields(filter))) {
            println!("{case}\trefused {error:?}");
            continue;
        }
        let mut numbers = Vec::new();
        while let Ok(block) = logs.next(2_000) {
            numbers.extend(block.lines.iter().map(|line| line.number.to_string()));
            if block.is_end {
                break;
            }
        }
        eprintln!("{case}: {} events in {:.0} ms", numbers.len(), milliseconds(start));
        println!("{case}\t{}", numbers.join(","));
    }
    let start = Instant::now();
    let sources = logs.publishers().unwrap_or_default();
    eprintln!("{} sources in {:.0} ms", sources.len(), milliseconds(start));
    let start = Instant::now();
    let (mut tasks, mut keywords, mut refused, mut slowest) = (0, 0, 0, 0.0_f64);
    for source in &sources {
        let one = Instant::now();
        match logs.publisher_details(source) {
            Ok(details) => {
                tasks += details.tasks.len();
                keywords += details.keywords.len();
            }
            Err(_) => refused += 1,
        }
        slowest = slowest.max(milliseconds(one));
    }
    eprintln!(
        "{tasks} tasks, {keywords} keywords, {refused} sources without in {:.0} ms, slowest {slowest:.0} ms",
        milliseconds(start)
    );
}

/// Every event of a log that has a text, in its line or in its sentence, as "Find" of the tab sees them.
pub fn find(name: &str, text: &str) {
    use rsvc_core::{
        event_find::{self, Wanted, Way},
        event_view,
        logs::{LogKind, LogName, LogSource as _},
    };
    let Some(wanted) = Wanted::new(text) else { return println!("nothing to find") };
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let log = LogName(name.into());
    let kind = logs.info(&log).map_or(LogKind::Operational, |info| info.kind);
    if let Err(error) = logs.open(&log, kind) {
        return println!("refused\t{error:?}");
    }
    let mut lines = Vec::new();
    while let Ok(block) = logs.next(2_000) {
        lines.extend(block.lines);
        if block.is_end {
            break;
        }
    }
    let start = Instant::now();
    let columns = event_view::default_columns();
    let (mut in_line, mut in_text, mut unreadable) = (Vec::new(), Vec::new(), 0);
    for group in lines.chunks(50) {
        let numbers: Vec<u64> = group.iter().map(|line| line.number).collect();
        let texts = logs.texts(&numbers).unwrap_or_default();
        for (line, text) in group.iter().zip(texts) {
            // As when the search starts from the event before this one.
            let one = std::slice::from_ref(line);
            if event_find::search(one, None, &columns, &wanted, None, Way::Next).otherwise.is_some() {
                in_line.push(line.number.to_string());
            }
            match text {
                Some(text) if wanted.is_in(&text) => in_text.push(line.number.to_string()),
                Some(_) => {}
                None => unreadable += 1,
            }
        }
    }
    let took = milliseconds(start);
    eprintln!("{name}: looked in {} events in {took:.0} ms, {unreadable} unreadable", lines.len());
    println!("newest\t{}", lines.iter().map(|line| line.number).max().unwrap_or_default());
    println!("line\t{}", in_line.join(","));
    println!("text\t{}", in_text.join(","));
}

/// Which logs Windows lets this user watch, how long it takes to start and stop, and what arrives in 20 s.
pub fn watch_every_log() {
    use rsvc_core::logs::{Arrived, LogKind, LogSource as _};
    use std::sync::{Arc, Mutex};
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let mut answers: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut slowest = 0.0_f64;
    for log in logs.names().unwrap_or_default() {
        let info = logs.info(&log);
        let (kind, is_on) = info.map_or((LogKind::Operational, None), |info| (info.kind, Some(info.is_on)));
        let start = Instant::now();
        let answer = match logs.watch(&log, kind, None, Box::new(|_| {})) {
            Ok(Some(watching)) => {
                drop(watching);
                slowest = slowest.max(milliseconds(start));
                "watched".into()
            }
            Ok(None) => "not possible".into(),
            Err(error) => format!("{error:?}"),
        };
        let can_open = logs.open(&log, kind).is_ok();
        let entry = answers.entry(format!("on {is_on:?}, opens {can_open}: {answer}")).or_default();
        *entry = (entry.0 + 1, log.0.to_string());
    }
    answers.iter().for_each(|(answer, (count, example))| println!("  {count} x {answer}, such as {example}"));
    println!("  started and stopped in {slowest:.1} ms at most");
    let found = Arc::new(Mutex::new(BTreeMap::<String, (usize, f64)>::new()));
    let start = Instant::now();
    let names = logs.names().unwrap_or_default();
    let watching: Vec<_> = names
        .iter()
        .filter_map(|log| {
            let (found, name) = (found.clone(), log.0.to_string());
            let arrived: Arrived = Box::new(move |numbers| {
                let mut found = found.lock().expect("nobody fails with it");
                let entry = found.entry(name.clone()).or_insert((0, milliseconds(start)));
                entry.0 += numbers.map_or(0, |numbers| numbers.len());
            });
            let kind = logs.info(log).ok().filter(|info| info.is_on)?.kind;
            logs.watch(log, kind, None, arrived).ok().flatten()
        })
        .collect();
    println!("  {} logs watched together, ready after {:.0} ms", watching.len(), milliseconds(start));
    std::thread::sleep(Duration::from_secs(20));
    drop(watching);
    for (log, (count, first)) in found.lock().expect("nobody fails with it").iter() {
        println!("  {log}: {count} new, the first after {first:.0} ms");
    }
}

/// The settings of every log and what Windows says of its file, as the app reads them.
pub fn properties() {
    use rsvc_core::{logs::LogSource as _, model::Loadable};
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let names = logs.names().unwrap_or_default();
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    for name in &names {
        let one = Instant::now();
        let read = logs.properties(name);
        slowest = slowest.max(one.elapsed());
        let Ok(log) = read else {
            println!("{name}\t{read:?}");
            continue;
        };
        let file = match &log.file {
            Loadable::Ready(file) => {
                let time = |time: Option<rsvc_core::log_event::EventTime>| time.map(|time| time.format());
                let number = |number: Option<u64>| number.map(|number| number.to_string());
                let full = file.is_full.map(|full| full.to_string());
                let all =
                    [number(file.bytes), time(file.created), time(file.written), number(file.events), full];
                all.map(Option::unwrap_or_default).join("\t")
            }
            other => format!("{other:?}"),
        };
        println!(
            "{name}\t{:?}\t{}\t{}\t{:?}\t{}\t{}\t{}\t{file}",
            log.kind,
            log.is_on,
            log.is_classic,
            log.when_full,
            log.max_bytes,
            log.path.unwrap_or_default(),
            log.publisher.unwrap_or_default(),
        );
    }
    eprintln!(
        "{} logs in {:.0} ms, the slowest {:.1} ms",
        names.len(),
        milliseconds(start),
        slowest.as_secs_f64() * 1000.0
    );
}

/// The numbers of the events about a service or a task, as "Show in Event logs" finds them.
pub fn about(arguments: &[String]) {
    use rsvc_core::{
        event_about::About,
        event_filter::{Filter, Query},
        logs::{LogKind, LogSource as _},
    };
    let about = match arguments {
        [kind, path] if kind == "task" => About::Task(path.as_str().into()),
        [kind, name, rest @ ..] if kind == "service" => About::Service {
            name: name.as_str().into(),
            display_name: rest.first().map(|name| name.as_str().into()),
        },
        _ => return println!("--logs about service <name> [display name], or --logs about task <path>"),
    };
    let mut logs = rsvc_events::logs::WindowsLogs::default();
    let start = Instant::now();
    let log = about.log();
    let query = Query::Fields(Filter { about: Some(about), ..Default::default() });
    if let Err(error) = logs.open_query(&log, LogKind::Operational, false, Some(&query)) {
        return println!("refused\t{error:?}");
    }
    let mut numbers = Vec::new();
    while let Ok(block) = logs.next(2_000) {
        numbers.extend(block.lines.iter().map(|line| line.number.to_string()));
        if block.is_end {
            break;
        }
    }
    eprintln!("{log}: {} events in {:.0} ms", numbers.len(), milliseconds(start));
    println!("{}", numbers.join(","));
}
