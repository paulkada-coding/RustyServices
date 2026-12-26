# Why it failed

Design of milestone [M6](roadmap.md#m6-why-it-failed). The first part, read-only, is written; its [tests in a virtual
machine](#tests) are only listed; the changes to the logs are only designed. When a part is done, what it says moves to the document it belongs to, and
here only a link remains.

## Why

The app says that a service "failed" or that the last run of a task ended with an error, with the last code only. When it happened before, how many
times, and for what reason, is in the logs of Windows, among thousands of other events: 12,397 in `System` on the reference PC, of which 461 about
services and 55 about something that went wrong with one.

The details of a service or a task say it: **when, how many times, and why, in words**.

## What is read

| About | Log | Which events |
|---|---|---|
| A service | `System`, source `Service Control Manager` | Critical, error and warning |
| A service that stopped by itself | `Application`, source `Application Error` | Number 1000: which error made its program crash ([why](#the-reason-of-a-crash)) |
| A task | `Microsoft-Windows-TaskScheduler/Operational`, the "history" of the Task Scheduler | Critical, error and warning, plus those of the [table](#tasks) that Windows marks as "information" |

Nothing else: not `Security`, which a normal user cannot open, and not the logs that each program keeps for itself, which nothing links to a service.

### Whose event is it

An event does not always say it in the same way. What was found on the reference PC:

| Where the name is | Events |
|---|---|
| Name of the service, in the binary part (UTF-16 text) | 7000, 7023, 7031, 7034, 7043 |
| Name of the service, among the values | 7009 and 7011 (second value) |
| Only the display name, in the language of Windows | 7032 |

- For the services the app asks Windows for the problems of all of them, which are few, and chooses by itself, looking at the place that belongs to each
  number. So a service called `30000` does not get the timeouts of the others, and the name never goes in the question. This is also faster
  (35 ms instead of 60).
- The display name counts only if there is nothing better, and only if no other service has the same (none of 290 here).
- The [copies of a service for each user](windows-apis.md#services-for-each-user) change their name at each sign-in: the events of the copies of before
  are found by the name of the template, and the details say that they can be of another user.
- For a task the name goes in the question, between double quotes, because the history has every run of every task. A name with a double quote is not
  possible in Windows; if there were one, the question would be made without it. The app checks the name again in the answers.
- For a task the name is its whole path. One deleted and made again with the same name inherits the events of the first, as in the Task Scheduler.

## In words

Windows' own sentences are in the language of the system, long, and repeat the name. The app has words of its own for the known numbers, and the text of the
error is that of Windows, as elsewhere in the app. An event with an unknown number is **not** left out: it is shown with the sentence of Windows.

### Services

| Number | What the app says |
|---|---|
| 7000 | Did not start: *error* |
| 7001, 7002, 7003 | Did not start, because it needs *service*, which did not start, or is not there |
| 7009 | Did not start: it did not answer within 30 s |
| 7011 | Did not answer Windows within 30 s |
| 7022, 7044 | Hung while starting |
| 7023 | Stopped with an error: *error* |
| 7024 | Stopped with an error chosen by the service: *number*. No text: that of Windows for the same number would mislead |
| 7031, 7034 | Stopped by itself, unexpectedly |
| 7032 | Windows could not restart it after a failure: *error* |
| 7038 | Did not start: the password of *account* is wrong or has expired: *error* |
| 7041 | Did not start: *account* does not have the right "Log on as a service" |
| 7043 | Did not stop in time while Windows was shutting down |
| 7046 | Stopped answering several times |

The number of times written inside 7031 and 7034 is not used: on the reference PC it starts again from 1 after a while. The app counts the events.

### Tasks

| Number | What the app says |
|---|---|
| 101, 103, 203 | Did not start: *error* |
| 201 with a code other than 0, 202 | Ended with an error: *error*, with the same rules on the codes as the [last result](windows-apis.md#scheduled-tasks) |
| 329 | Stopped by Windows: it ran longer than its limit |
| 111, 330 | Stopped on request, by *user* if it is known |
| 327, 328 | Stopped, because the PC went on battery, or was in use again |
| 322, 323 | Did not start again, or was stopped, because it was already running |
| 112, 135, 326, 332 | Did not start: no network, PC in use, PC on battery, *user* not signed in |
| 128, 153 | Did not start: past its end date, or its time was missed |
| 130, 131, 133 | Did not start: the Task Scheduler had too much to do |

The descriptions come from Windows; which events really follow each failure has not been seen, because the history is off on the reference PC. The
[tests](#tests) must prove this table.

### One failure, one line

- A failure often leaves more events: 7009 and then 7000; 7038 and then 7000; 101 and 103 for a task. Those of the same run of a task (Windows
  numbers the runs), or of the same service within 5 seconds, count once, with the one that says most.
- Failures with the same reason are one line, with how many times, the last and the first.

## What the details say

```text
│ RECORDED BY WINDOWS                    │
│ 10 problems since 2026-05-26           │
│                                        │
│ Stopped by itself, unexpectedly        │
│ The program crashed. It used memory    │
│ that was not its own. (0xC0000005)     │
│ 8 times, the last 2026-12-26 12:38     │
│ [Show when]                            │
│                                        │
│ Did not answer Windows within 30 s     │
│ 2 times, the last 2026-12-22 23:02     │
│                                        │
│ [Open Event Viewer]                    │
```

- It is the first thing under the actions, for services and tasks. Startup apps do not have it: Windows does not record them.
- Only for a task that failed while the history is off, "Last result" goes above it, because it is all that is known about why.
- At most five kinds, the most recent first, then "And 3 other kinds of problem". "Show when" lists the last 20 times.
- The code of a task that failed is explained by the same rules as its last result: a small number was chosen by the program.
- **"Since" is always there.** It is the date of the oldest event still in the log: before it nobody knows.
- "Open Event Viewer" is always there. If the user is an administrator, Windows asks for permission.
- An event that Windows marks as a problem is shown even if the service then went on: here `WSLService` did not answer in time 14 times and works.
  "Problems", not "failures", because of this. The state of the entry, its symbol and the filter "Failed" do not change.

| Case | What it says |
|---|---|
| Nothing found | "No problem recorded since 2026-05-26". Never "no errors" alone |
| The log is off | "Not known: Windows is not keeping the history of the tasks", and where it can be turned on in the Task Scheduler |
| Off, but with events of before | Those events, and "The log is turned off: what happens after 2026-11-03 is not known" |
| On, but it starts after the last run | The same as the others, and "The history starts after the last run" |
| The crashes could not be read | The problems all the same, and why the reason is missing |
| Events that make no sense | How many were left out |
| Access denied, or an error | The same words as any other failed read, with the number |
| It failed halfway | What was read, and "The rest could not be read" with the reason |
| More than 5,000 events | The most recent 5,000, since when, and that the older ones were not read |

## The reason of a crash

"Stopped by itself, unexpectedly" says when, not why. The reason is in another log, `Application`, written when the program crashes. On the reference PC
**10 of the 11 unexpected stops have it, 1 or 2 seconds before**, with the path of the program and the error; the other one has nothing.

- It is linked only if the path is that of the program of the service and the time is within 10 seconds before the stop. If two crashes fit, none is linked.
- The programs that come with a driver are in a folder of Windows whose name ends with a code, and each update changes it. That code does not count:
  otherwise, after an update, the crashes of before would lose their reason (2 of 10 here).
- For services inside `svchost.exe` the path is not enough: the name of the crash must also hold the name of the service. Otherwise it is not linked.
- **Every program of the user can write in that log** (see [security](#security)). So a line says that the reason is according to the
  Application log, and it never changes the count or the state, which come from `System`.
- The most common codes have words of ours, the others the text of Windows and the number.

## Measurements

Reference PC, 2026-12-26, as a normal user, with a script that calls the same functions of Windows from PowerShell. The logs had been read shortly before; right
after the PC starts it will be slower, and this has not been measured. `rsvc-probe --events` repeats them in Rust, for every service and task.

| What | Result |
|---|---|
| Whether a log is on | 0.1-0.3 ms, once 3 ms |
| Date of the oldest event | 1-3 ms, once 9 ms |
| **Problems of one service**, in `System` (12,397 events, 7 MB) | **57-64 ms**, 8 or 14 events |
| Problems of all the services | 35-38 ms, 55 events |
| The same question on a log of 20 MB, the largest size of `System` | 133-162 ms |
| Read 1,000 events with all they hold | 28-46 ms |
| The whole of `System` | 380-395 ms |
| **Problems of one task** | Not measurable here: the history is off. A question of the same form on another log of 9.5 MB (the largest size of the history is 10) takes 59-69 ms |

The code of the app (debug build, `rsvc-probe --events`), with everything included: the crashes, the "since" and whether the log is on.

| What | Result |
|---|---|
| Each of 290 services | From 22 to 65 ms, half of them under 30-38 ms |
| Each of 184 tasks, with an empty history | Under 4 ms |
| Problems found | 51 of the 55 of `Get-WinEvent`. The other 4 are of a service removed since then (2) and of drivers (2), which the app does not list |
| Crashes with their reason | The same 10 of 11; the one without is of the removed service |

What a normal user, without administrator rights, can do according to the permissions of each log and to the reads done:

| Log | On | Read | Write |
|---|---|---|---|
| `System` | Yes; Windows does not let it be turned off | Yes, whoever is signed in | No, only services and administrators |
| `Application` | Yes; the same | Yes | **Yes** |
| History of the tasks | **No.** 0 events, 0 bytes | Yes | **Yes** |
| `Security` | Yes | **No**: "access denied" | No |

So the history of the tasks will be off for many people. On this PC 14 tasks have an error as their last result, and that code is all that can be known.

Target: under 200 ms from the selection to the answer, and nothing on the UI thread.

## When it is read

- Only for the selected entry, while the details are open, 0.3 s after the selection: who moves through the list with the arrows reads nothing.
- Again with F5, after a change made by the app, and when the entry changes by itself: a new failure, or a new last run. At most once every 10 s.
- **Never on a timer.** The selected entry is already read every 5 s; that read does not touch the logs.
- A worker of its own: a log that does not answer stops neither the services nor the tasks. An answer for an entry no longer selected is thrown away.
- Nothing is kept: neither in memory, except for the selected entry, nor in files.

## What the Event Viewer does

The complete list, and with it the history of the Task Scheduler.

| The Windows tool | Here | Why |
|---|---|---|
| **Reading** | | |
| Lists the events of a log, with columns, order and groups | Only those of the selected entry, grouped by reason | This app starts from a service or a task, not from a log ([decision 86](decisions.md)) |
| Shows one event: sentence, fields, XML, link to the help online | In words | The rest is for who already knows the event. No network |
| Filters, finds, custom views and their import and export | No | They are to find what here is already found |
| Summary of the PC: errors of the last hour, day, week | No, perhaps later a filter "had problems" | It needs a read of all, not of one entry |
| Every other log, also analytic and debug ones | No | They do not say why a service or a task failed |
| History of a task | Yes, only the problems | The steps of a run that went well are many and say nothing |
| Opens a saved log | No | It is of another moment, or another PC |
| Connects to another PC, collects events from others | No | Other computers are [out of scope](requirements.md#out-of-scope-for-the-first-release) |
| **Changes** | | |
| Turns a log on and off | Second part | |
| Largest size, and what happens when it is full | Second part | |
| Moves the file of a log | No | It is of no use here, and a path chosen by others in the hands of the helper is a risk |
| Saves a log, all or in part | Second part, all of it, in the format of Windows | |
| Clears a log | Second part, only with a copy | |
| Starts a task when an event happens | Second part, in the form of the tasks | |

The changes will apply **only to the logs that the app reads**. This is narrower than what decision 92 asks, where the Windows tool works on every log: the
app has no place to show the others, and turning off the log of something else would only serve who wants to hide. To be confirmed before the second part.

## Changes, for the second part

Only designed: no code before the first part is in `main`.

```rust
SetLog   { log: Log, from: LogSettings, to: LogSettings } // on or off, largest size, what to do when it is full
ClearLog { log: Log, last: u64 }                          // the number of the last event that the user saw
```

`Log` is a closed list, never a name. Both are done by the helper: Windows lets only administrators do it.

| Change | Preview | Permission | Undo |
|---|---|---|---|
| Turn the history on | That it writes about each run of each task, up to its size | Prompt | Turns it off. What it recorded stays |
| Turn it off | That from now on nobody will know why a task fails | Prompt, and a yes in the window of the helper | Turns it on. What happened in between is lost |
| Larger size | How much space it can take | Prompt | The previous size |
| Smaller size | That the oldest events can be lost | Prompt and yes | The size, not the events: it says so |
| When it is full: overwrite the oldest, keep a copy and start again, or stop writing | For the last one, that new events will be lost; for the copies, that they pile up | Prompt; and yes for "stop writing" | The previous choice |
| Clear | How many events, since when, where the copy will be | Prompt and yes, always | **None.** Windows cannot put events back in a log |
| Save | None: nothing changes | None: the app does it, with the rights of the user | - |

- `System` and `Application` cannot be turned off: it is Windows that does not allow it. The app says so instead of trying.
- **Clearing.** [`EvtClearLog`](https://learn.microsoft.com/windows/win32/api/winevt/nf-winevt-evtclearlog) saves and clears in one call, so no event is lost between
  the two. The helper always gives the name of the copy, chosen by itself, and refuses if it cannot make it. Then it opens the copy and counts its events.
- **Where the copy goes.** Not in a folder of the user, where a program could prepare a trap for who writes with full rights. Proposal: a folder in
  `ProgramData` made by the installer, where only administrators can write and which uninstalling does not remove. If its permissions are not
  those expected, nothing is cleared.
- Windows itself writes in `System` that a log was cleared, and by whom. The app does not touch that.
- **Start a task when an event happens**: a new kind of start with log, source and number, chosen from a problem in the details ("Do something when it happens
  again…") or written in the form. The app writes the question to Windows; a task with one written by others is shown and not edited, as for every
  part that the app does not know.
  - For a task with full rights, a log where everybody can write means that everybody can start it. The preview and the helper say so.
  - Values of the event passed to the program (`ValueQueries`) are refused: they are text of others that becomes arguments.
  - Whether Windows lets a normal user make such a task is not in the documentation that was read. To be tried.

## Security

Reading needs no rights and no helper, so the [rules of the helper](security.md#the-helper) do not change. The new danger is **believing the text of an event**.

| Threat | Measure |
|---|---|
| Any program of the user writes false events in `Application` or in the history of the tasks (their permissions allow it; not tried) | They are only shown. No state, filter, preview or permission depends on them. What comes from `Application` says so |
| An event that looks as if it were of a service | Those of services are taken only from `System`, where a normal program cannot write, and only if the source is the service manager |
| Very long or very many texts | At most 300 characters for a value and 1,000 for a sentence of Windows, then "…"; at most 5,000 events and 1 MB for each. An event too large, or that makes no sense, is left out and counted |
| Hidden characters, or that reverse the order | Replaced with `?`, with the rule already used for the [tasks with full rights](security.md#tasks-with-full-rights) |
| Text that looks like a link, a command or a line of the app | Shown as text, never opened or run. New lines become spaces |
| Malformed XML | Read as data by the library already in use, which refuses entities. An event that cannot be read is left out, and the details say how many there are |
| The sentence of an unknown event is in a library named by its source | It is asked only for the service manager and the Task Scheduler, which are parts of Windows. Never for a source chosen by the event |
| A name of a task or of a service that changes the question to Windows | Between quotes, never pasted as it is; and the app checks each answer again |
| Accounts and paths in the events | They stay on the screen: not in the history of the app, nor in its logs |

Remaining risk: who already has administrator rights can clear a log, or write what they want in it. "No problem recorded" is not a proof, and the words say only
what the log says.

## Where it goes in the code

| Crate | What |
|---|---|
| `rsvc-core` | `events.rs`: `Records`, the kinds of problem, the grouping and the rules of the tables above. The trait `EventSource`. No Windows code |
| `rsvc-events` (new) | From an entry to the question for Windows, and from the XML to the values. `unsafe` denied |
| `rsvc-platform` | `event_log.rs`: the calls to `wevtapi.dll` (ask, next, read, is it on, sentence). It is where `unsafe` is already allowed, as for the shortcuts and the packages of `rsvc-startup` |
| `rsvc-engine` | `records.rs`: when to read. One more source with its worker, and its part of the snapshot: only the selected entry |
| `rsvc-app` | `records.rs`: the words and the drawing |
| `tools/probe` | `events.rs`, for `--events` |

- **No new rule on `unsafe`, and no new library**: `windows` only needs one more part of it (`Win32_System_EventLog`), and the XML is read by `roxmltree`, used already
  for the tasks.
- The messages between app and helper do not change in the first part.

```rust
pub trait EventSource {
    /// Its name, its display name if no other service has the same, and what it runs.
    fn service(&mut self, service: &ServiceInLogs) -> Result<Records, SourceError>;
    fn task(&mut self, path: &TaskPath) -> Result<Records, SourceError>;
}
```

## Parts

| Part | What | Done when |
|---|---|---|
| 0 (done) | Measurements, this design | The user agreed with the [choices](#choices) |
| 1 (written) | Reading, in the details. Missing: the tests in the virtual machine | On invented data every rule of this page has a test; in the virtual machine the app shows the same problems as the Event Viewer |
| 2 | Turn on and off, size, when it is full, save, clear | The [tests](#tests) of the changes pass |
| 3 | Start a task when an event happens | The same |

## Tests

**On any PC, with invented events**, never by writing in a real log: every line of the two tables; whose event it is, also with names chosen to deceive; one failure
with more events; several logs that are off, denied, empty, cut halfway, too full; texts too long, hidden characters, broken XML; when the
engine reads and when it does not. The real logs are only read, to compare the number of problems with those of `Get-WinEvent`.

**In the virtual machine**, read-only part. To be added to [vm-tests.md](vm-tests.md) with the code. The app is compared with `Get-WinEvent`: number, time, how many times.

| Tested | How |
|---|---|
| Services | A test service that: ends with an error; with an error of its own; crashes; never answers; has no file; needs one that does not start; has a wrong password; has an account without the right; is restarted by Windows and fails again |
| Reason of a crash | The same service crashes; then another program with the same name in another folder crashes in the same second, and must not be linked |
| Tasks, history off | As Windows is after installation: the app says that it is off |
| Tasks, history on | A missing program; a code other than 0, small and large; longer than its limit; already running; stopped by the user; on battery, if the machine allows it. A run that goes well shows nothing |
| Turned off after some runs | The old events are there, with the date after which nothing is known |
| Account without administrator rights | The same answers |
| Not readable | The permissions of the log changed so that the user cannot read it: "access denied", not "no problem" |
| Cleared or full while the app is open | F5 shows the new state and the new "since" |
| False event | A normal program writes one in the history and one in `Application`: is it possible, and what the app shows |
| Windows in another language | Display names with accents, quotes and `&`; the problems are found all the same |
| Many events | A full log of 20 MB, with a service that fails all the time: under 1 s, and the window stays smooth |

**In the virtual machine**, changes: every line of their table and its undo, compared with `wevtutil gl`; the copy of a cleared log opens in the Event Viewer and has as many events
as before; no copy possible, nothing cleared; requests that the app would not make, refused.

Written in `tools/vm/events.ps1`, except for: battery (no machine has one), a log that fills while the app is open, false events, Windows in another
language, many events.

## To be verified

| Question | Part |
|---|---|
| Does the table of the tasks correspond to what Windows really writes? | 1 |
| Do 7001, 7022, 7024, 7038 and 7041 hold the name of the service in the binary part, as the others do? Without it the display name is used | 1 |
| Can events recorded before be read when a log is off? | 1 |
| Can a normal user really write in the history of the tasks? | 1 |
| Does a smaller size lose events at once, or only when the log is cleared? | 2 |
| Can a normal user make a task that starts with an event, and for which logs? | 3 |

## Choices

Confirmed by the user on 2026-12-26 ([decisions](decisions.md) 110 to 115).

| About | Choice | Why |
|---|---|---|
| Reason of a crash | Read `Application` too, only for the services that stopped by themselves, saying where it comes from | Without it, in 10 cases out of 11 here, the app would know when but not why. It goes beyond what the roadmap says |
| What is shown | Only the problems, not the changes of start type nor the runs that went well | They answer "why it failed"; the others were 390 of 461 events here |
| Where | In the details, near the top, grouped by reason | It is the first question about something that failed |
| Words | Ours for the known events, Windows' for the others | Short, and without losing anything |
| History off | The app says so and how to turn it on with Windows. The button comes with the second part | The first part changes nothing |
| New failure while the details are open | The logs are read again, because the entry changed, at most every 10 s | Otherwise the panel would be out of date; it is not a timer |
