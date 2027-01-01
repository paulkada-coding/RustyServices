# Why it failed

Design of milestone [M6](roadmap.md#m6-why-it-failed). The first five parts are done and pass their [tests in a virtual
machine](#tests): what is in the details, the [tab](#the-tab), views, summary, saved logs and saving, the [changes](#changes), and
[starting a task when an event happens](#start-a-task-when-an-event-happens). The last two pass them on [Windows 11 on ordinary PCs](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53181280638) too. All the rest is only designed. When a part is done, what it says moves to the document it belongs to, and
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

The details read nothing else: not `Security`, which a normal user cannot open, and not the logs that each program keeps for itself, which nothing links to a service.
All the others are in the [tab](#the-tab).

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

In 201 Windows writes the number with which a program ended as if it were an error of its own: 3 becomes 0x80070003, "path not found". The app gives back the 3, as in "Last
result". A program that really ends with 0x80070003 cannot be told apart. An action that is not a program gives true errors, and they stay as they are.

The descriptions come from Windows: the history is off on the reference PC. The [tests](#tests) have caused a program that is not there, an
error, a run over its limit, a second start and a stop asked by the user; the other lines have not been seen.

### One failure, one line

- A failure often leaves more events: 7009 and then 7000; 7038 and then 7000; 101 and 103 for a task. Those of the same run of a task (Windows
  numbers the runs), or of the same service within 5 seconds, count once, with the one that says most.
- Failures with the same reason are one line, with how many times, the last and the first.

## What the details say

```text
│ Recorded by Windows           [lens]   │
│ 10 problems since 2026-05-26           │
│                                        │
│ Stopped by itself, unexpectedly        │
│ The program crashed. It used memory    │
│ that was not its own. (0xC0000005)     │
│ 8 times, the last 2026-12-26 12:38     │
│ [Show when] [Do something when it…]    │
│                                        │
│ Did not answer Windows within 30 s     │
│ 2 times, the last 2026-12-22 23:02     │
```

- It is always in sight at the bottom of the details of services and tasks, while the rest scrolls. It shows the summary, in one line; a button opens all the rest, in a third
  of the window, where it scrolls. It is as high for every entry, so nothing moves from one to the other. Startup apps do not have it: Windows does not record them.
- Only for a task that failed while the history is off, "Last result" goes above it, because it is all that is known about why.
- At most five kinds, the most recent first, then "And 3 other kinds of problem". "Show when" lists the last 20 times.
- Each kind has "Do something when it happens again", which opens the form of a [task that starts then](#start-a-task-when-an-event-happens).
- The code of a task that failed is explained by the same rules as its last result: a small number was chosen by the program.
- **"Since" is always there.** It is the date of the oldest event still in the log: before it nobody knows.
- The lens is always there: it shows in the tab "Event logs" every event about the entry, also those that are not problems. It is off only if the log was asked and has none.
- While it is being read, lines that pulse are in its place, which stays as high.
- An event that Windows marks as a problem is shown even if the service then went on: here `WSLService` did not answer in time 14 times and works.
  "Problems", not "failures", because of this. The state of the entry, its symbol and the filter "Failed" do not change.

| Case | What it says |
|---|---|
| Nothing found | "No problem recorded since 2026-05-26". Never "no errors" alone |
| The log is off | "Not known: Windows is not keeping the history of the tasks", and where it can be turned on in the Task Scheduler. The tab "Event logs" can do it too |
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
In the virtual machines it was written from 0.1 to 0.7 seconds before the stop, 16 times out of 16.

- It is linked only if the path is that of the program of the service and the time is from 10 seconds before the stop to 5 after: two
  different parts of Windows write the two events. The crash has always been the first, but nothing guarantees it. If two crashes fit, none is linked.
- A crash belongs to the stop **nearest** to it, among those of every service: another service can run the same program, and one started again by Windows can crash again.
  Without this rule, in the virtual machine, a service ended by hand got the reason of another one. No reason is better than a wrong one.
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

For the tab, with PowerShell, which adds its own cost:

| What | Result |
|---|---|
| Logs that a normal user can list, and open | 430, all of them: 73 administrative and 357 operational. 129 hold events, 143,486 in all, 175 MB |
| Logs whose events Windows refuses | 50, `Security` among them, and 32 analytic or debug ones. Their settings can be read |
| List of the logs, with their settings | 1.7 s |
| Sources of events | 1,165, in 10.8 s: to be read only when the filter needs them |
| Reading 500 events | 6-26 ms |
| Their sentences | 800-1,100 ms the first time, 400-800 ms the second. 21 of 1,500 have none, because the source is not installed any more |
| Errors of the last 7 days in all the administrative logs that hold events | 927 in 17 logs, 187 ms |
| Custom views and subscriptions on this PC | None. The service of the subscriptions is stopped |

The same in Rust (debug build, `rsvc-probe --logs`), 2026-12-26:

| What | Result |
|---|---|
| Names of all the logs, 1,197 with the analytic and debug ones | 45 ms |
| Whether they are on, how many events, how large | 1.4 s |
| First 50 lines of a log, without sentences | 1-2 ms |
| Their sentences | 33-350 ms the first time, 12-17 ms once their sources are open |
| Every line of the largest log (26,336 events, 20 MB) | 0.6 s, less than 3 MB of memory. As XML it would be 2.9 s and 27 MB |
| One event by its number | 6-30 ms: Windows goes through the log. To a position: 1 ms |
| Sentences of the last 100 events of every log, 9,741 of 145 sources | 5.1 s. 254 have none; the longest has 28,477 letters |
| A filter on `System` | 30-140 ms |
| Conditions in one question | At most 23: with 24 Windows says that it is not valid. More need several `Select` |
| Said by Windows that there are new events | About 2 s, without asking. The signal has to be on at the start, or it never comes |
| Number of events, compared with `Get-WinEvent -ListLog` | The same in 355 logs; none different |
| Analytic and debug logs | Only from the oldest; the other way is "not supported", and so is going to one event. Their events are asked again by number |

The lines of the tab compared with `Get-WinEvent` (`rsvc-probe --logs lines <log>`), 2026-12-27: `System` (13,038 events), `Application` (4,682),
`Setup` (795), Wi-Fi (728) and Store (26,397, 20 MB) have the same number, order, time, level, source and ID in every line, and the same sentence in
the 582 compared; for the other 18 Windows has none either. `Security` is denied to both. With `System` open the app uses 61 MB.

The whole events compared in the same way (`rsvc-probe --logs events <log>`), the newest 300 of the same five logs: 21,470 fields, none different. They are the names
of level, task, code and keywords, user, computer, processes, version, activity, date, and the number of values and of bytes. Reading one, with its sentence and XML, takes 1-2 ms.

Every column of the same five logs (`rsvc-probe --logs columns <log>`), 2026-12-27: 158,733 values of 9,023 events, none different. Reading them with every column takes 0.5 to
0.9 s for 26,371 events, against 0.6 s with the usual ones, and ordering them in groups 35 ms. The names of task, operational code and keywords depend on the number and version of
the event too, not only on its source: the same code can have a name in one event and none in another.

Sixteen filters on the same five logs (`rsvc-probe --logs filters <log>`), 2026-12-27, against the same choice made on every event of `Get-WinEvent`: the same events in all the 80
comparisons. They are levels, ID with ranges and exclusions, one source and more, task, keywords, user by name and by SID, computer, last day, a range of dates, and many together. In
50 of them events were found, also with a minute of last May, in summer time; in the other 30 neither finds any. A question written as XML was tried by hand, on one log. The slowest filter takes 0.5 s, on 26,378 events. The names of the 1,178 sources take 16 ms, and the tasks and keywords of
one at most 0.1 s: the 10.8 s above were for all of them, which the filter never needs.

"Find" on the same five logs (`rsvc-probe --logs find <log> <text>`), 2026-12-28, against the lines and messages of `Get-WinEvent`: the same events in all the 8 searches, 6 of which
found something, up to 1,588 events. Looking in every event of a log takes 0.2 to 0.3 s for the small ones, about 2 s for `Application` (4,780), 5 to 7 s for `System` (13,460) and 8 s for Store (26,402).

New events (`rsvc-probe --logs watch`), the same day: Windows accepts to say them for all the 355 logs that are on and can be read, except one that is of the analytic kind. Starting and
stopping takes at most 4 ms. In 20 s four events arrived, in three logs. In the window, two events of `System` were announced, and both were really there.

Properties (`rsvc-probe --logs properties`), the same day, against `EventLogConfiguration` and `GetLogInformation` of .NET: 1,197 logs, 1,115 of them with the data of their file, none
different. All of them take 2.4 s, the slowest 20 ms. Windows also gives an "oldest record number", which was 1 for `System` when its first event had the number 1,616: the app does not show it.

The events about one service (`rsvc-probe --logs about service <name>`), the same day: the same as `Get-WinEvent` for three services, with 190, 49 and 18 events. For a task Windows
accepts the question, but here the history is off and empty: with real runs the events are the same as those of Windows in the [virtual machine](#tests).

One analytic log was on and could be read, with 1,077 events: 119 sentences compared, none different.

Every log with the same comparisons, 2026-12-28: 253 logs, 130 of them with events, 152,349 lines and 11,093 sentences, none different in number, order or content, symbols included. One log
that is full lost its oldest events during the reading, and was the same when read again. Of the newest events of the 130 logs, 25,166 whole ones and 361,810 fields: two are different, both in an event without
source, where Windows writes "none" and the app nothing, and the level is in English. The columns, the 80 filters and "Find" on the five logs above: still the same.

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
- Again with F5, after a change made by the app, and when the entry changes by itself: a new failure, or a new last run. Then it waits 3 s, to give Windows the time to write
  everything about it. At most once every 10 s.
- **Never on a timer.** The selected entry is already read every 5 s; that read does not touch the logs.
- A worker of its own: a log that does not answer stops neither the services nor the tasks. An answer for an entry no longer selected is thrown away.
- Nothing is kept: neither in memory, except for the selected entry, nor in files.

## The tab

Decision 130, "at least everything that the Windows tools do, without exceptions", was made by the user about [M7](network.md#choices) and holds here too.
The first version of this design left out the other logs, the filters, the saved logs, the subscriptions and the other PCs: now they are all offered.

They have no place in the details of a service, so there is a tab, **Event logs**, the fourth one (`Ctrl+4`). As for the rules of the firewall, what is not about a
service or a task stays only there. The details keep what they have, plus "Show in Event logs", which opens the tab with those events already filtered.

| Page | What it lists | Needs the permission |
|---|---|---|
| Summary | Critical events, errors, warnings and failed audits of the last hour, day and week, by source and number; the logs with their size | Only for `Security` |
| Views | "Problems of this PC", ready made: critical, error and warning of every administrative log. Those made by the user, in folders | No |
| Logs | Every log, as a tree: the logs of Windows, those of applications and services, and, if asked, the analytic and debug ones | `Security`, and the others that Windows refuses |
| Saved logs | The files opened by the user | No |
| Subscriptions | What is collected from other PCs, with the state of each | To change them |

- **The list of events** has the columns of Windows, to choose, order and group. Under it, in a panel whose height can be changed, the chosen event: the sentence, every field, the values by name, the XML.
- **Columns, order, groups.** The columns beyond the usual ones are read only if one is shown, or orders or groups the list. While the log is being read the lines stay in their
  order of arrival, and are ordered at the end, or when the user pauses. The columns chosen are [remembered](decisions.md), the order and the groups are not.
- **Filter**: time, level, source, number (also ranges and exclusions), task, keywords, user, computer; or the question written by hand, as XML. It can be [saved as a view](#views-summary-saved-logs).
  - The numbers are written as in Windows: `1, 3, 5-99, -76`. A mistake is told next to its field, and "Apply" stays off.
  - The tasks, and the keywords beyond the usual ones, belong to a source: they are offered when only one is chosen.
  - The XML tab shows the question made from the fields, with the times already in UTC. "Edit by hand" takes it from there, and the fields are no longer used.
  - A user written by name becomes a SID before Windows gets the question. In the XML only the SID works, and the app says so.
  - Each log keeps its filter until the app closes. It is always written above the list, and marked in the tree. If it cannot be used the whole log is shown, with the reason.
  - In a log the XML can only name that log. In a view it can name several, and files of this PC with their whole path.
- **Search**, as it is typed, leaves in the list only the events that have the text in the columns that are shown or in the whole sentence; in the values, for the events
  without a sentence. `Ctrl+F` goes to the box; `Enter` or `F3` goes to the next of those left, with `Shift` to the previous. Case, accents and spaces do not matter.
  - The order and the groups stay; a group with no match is not shown.
  - The sentences have to be asked to Windows: on a large log it takes seconds. Matches appear as they are found, with how far it is, and `Esc` or "Stop" stops it.
    While the log is being read all the events are shown, and the search waits for the end.
  - The end says how many match, how many events were read if they are not all, and how many could not be read. An empty box, or `Esc`, brings all back.
- **New events** do not move the list under the pointer: the refresh button turns yellow with their number, and shows them when pressed. With a filter only those that match count.
  - It is Windows that says it: the app never asks at intervals. It can be a few seconds late. If Windows does not do it for a log, the status bar says so, and there is `F5`.
  - Analytic and debug logs cannot be followed in this way: Windows does not allow it.
- **Show in Event logs**, the magnifier in the details of a service or a task, opens the log with a filter "About" that only comes from there; in the window of the filter it can be taken off, or put
  together with other fields. It takes the place of the filter that the log had.
  - For a service: `System`, what the Service Control Manager wrote with its name or its display name. For the copy of a service made for each user, only this copy; the details also
    count the copies of before. The crashes written in `Application` are only in the details.
  - For a task: its history, every step of every run. As in Windows, the few events that do not have the name of the task are missing. When the history is off and has nothing, the
    tab says that nothing is known, not that there are no events.
- **Properties** of a log: button above the list, `Alt+Enter`, or the menu of the right button in the tree. A file that Windows denies is shown as denied, with the
  settings that can be read. Under them the settings that can be changed: on or off, largest size, what to do when it is full, file. "Continue" opens one preview for all of them;
  what a policy decided, or what Windows does not allow, is off, with the reason.
- **Turn on, turn off, clear** are in the menu of the right button in the tree. "Turn on" is also in the line that says that a log is off, and in its empty list; "Clear the log" in the properties too.
- **Analytic and debug logs** are shown when asked, from the oldest event. With one that is on, a line says that its latest events may be missing until it is turned off.
- **Refresh** (`F5`) reads again the list of the logs and the open one. The chosen event, the filter and the closed groups stay.
- A log that needs the permission has the button "Show with administrator rights". The app never asks by itself. What is shown is [a copy](#reading-what-only-administrators-can-read): a line
  says when it was made, with "Read it again". `F5` makes a new copy only while the helper is running, otherwise it reads the same one again.
  The views and the summary do not use these copies: there the log stays among those that were refused.
- "Hide Windows" does not act here: almost everything is of Windows.
- "Open Event Viewer" goes among the buttons above the events too, as the tool of Windows does in the other tabs.

### Views, summary, saved logs

- **The tree** has "Summary", the views ("Problems of this PC" first, then those of the user in their folders, then those for every user), the logs and the saved logs. The search finds all of them by name.
- **Views** can be made, changed, copied, deleted, imported, exported and put in folders. They are [the files of the Event Viewer](#the-files-of-the-event-viewer), so both programs show the same ones.
  Those for every user, and those of the programs, can only be read, copied and exported.
  - The filter of a view also chooses its logs. A view written as XML, or that asks something that the fields cannot say, is changed only as XML.
  - A view names the users only by SID.
  - A filter used on an open view is temporary, until "Save view". On a log, "Save as view" keeps it.
  - The logs that Windows refuses are named above the events: a view without them is never shown as if it were whole.
- **"Problems of this PC"** is asked once the kind and the state of every log are known.
- **Summary** counts the administrative logs that are on, once, when the logs are known. "Refresh" or `F5` counts again, "Stop" stops. A kind opens its log filtered by level, source and number.
  The logs that are refused are listed with the reason, and without `Security` the failed audits are shown as unknown. The table with the sizes leaves out the analytic and debug logs.
- **Saved logs**: a file is opened where it is, and kept in the tree. Removing it from there does not delete the file. A line says that it is a file, and from which PC.
  A file on the network named inside a view is refused, because reading it would send the name of the user there.
- **Save events** offers all the events, those of the filter in use, or the chosen ones. One saving at a time, with "Stop" above the tab.
  - The file is written next to its place, and put there only when it is whole: stopped or failed, what was there before stays.
  - The window says that every program of the user can read the file, and warns for `Security`. If the app adds the extension and that file exists, it asks before replacing it.
  - The report says how many events could not be read, which logs of a view were refused, and if Windows did not add the sentences for another PC.

**Cost.** Reading an event takes much less than 0.1 ms, its sentence 1-2 ms ([measurements](#measurements)). So the list is read in blocks, and the
sentences are asked only for the lines on the screen. Ordering or grouping by anything but the time needs the whole log: the app says so and counts, up to
a limit that the user can raise.

## What the Event Viewer does

The complete list, and with it the history of the Task Scheduler. **Everything is offered**. "Part" says [when](#parts). It comes from the documentation, from the use of
the console and from the texts inside its libraries (`EventViewer.resources.dll` and `MIGUIControls.resources.dll`).

| The Windows tools | Here | Part |
|---|---|---|
| **Reading** | | |
| Why a service or a task failed, by hand among all the events | In its details, grouped by reason and in words. Windows does not have it | 1 (done) |
| Lists the events of a log, with columns to choose, move and put back, order and groups, all opened or closed at once | Page "Logs" | 2 |
| Properties of a log: full name, file, size, dates, whether it is on | Yes. Changing them is [below](#changes) | 2 |
| Pause and resume the reading of a long log | Yes | 2 |
| Shows one event: sentence, fields, values, XML; goes to the previous and the next | Under the list | 2 |
| Copies one event or several, as text or as a table | Yes | 2 |
| Filter by every field, or written as XML; find | Yes | 2 |
| Analytic and debug logs, hidden until asked | Yes, from the oldest event. For one that is on, it says that the latest events may be missing | 2 |
| Refresh, and "new events available" | Yes | 2 |
| History of a task, with every step, also of the runs that went well | Page "Logs", from the details of the task | 2 |
| "Event Log Online Help" | Opens the browser of the user, only when pressed, and says what it sends: source, number and version of Windows. The address of Windows only leads to the general support site today, so there is also a search on Microsoft Learn | 2 |
| Custom views: create, edit, copy, delete, folders, import and export | Yes. The files are those of Windows, in both directions | 3 |
| "Administrative Events" | "Problems of this PC" | 3 |
| Summary of the PC, sizes of the logs, places seen last | Page "Summary" | 3 |
| Opens a saved log, keeps it in the tree, in folders; removes it from there | Page "Saved logs". Removing does not delete the file, and it says so | 3 |
| Saves all the events of a log, of a view, or the chosen ones: `.evtx`, XML, text, CSV; with the sentences for another PC | Yes | 3 |
| **Changes** | | |
| Turns a log on and off | Yes, every log that Windows lets | 4 |
| Largest size, and what happens when it is full | Yes | 4 |
| Moves the file of a log | Yes | 4 |
| Clears a log, saving it first or not | Yes. A copy is always made | 4 |
| Starts a task when an event of a log, or like this one, happens | Yes, in the form of the tasks | 5 |
| Subscriptions: create, edit, delete, turn on and off, try again, state of each PC, events and delay | Yes | 6 |
| Connects to another PC, also as another user | Yes | 7 |

The texts of the console also name "Delete Selected Events", "Clear Events In This Custom View", "Log Security" and "Add Application View". They are left from an old version: its code, read on
2026-12-28, never puts the first and the last in a menu, hides the second outside the logs, and the button of the third is always invisible. So nothing is missing here.

Only two things are different: a copy is made before clearing even if the user does not ask for it, and the changes to a log written by a policy of a company are only shown,
because Windows would put them back.

### The files of the Event Viewer

Read on 2026-12-29 from the files of one PC and from the code of `MIGUIControls.dll`, without changing anything. Still to be tried with the console: what is marked with (?).

| What | Where |
|---|---|
| For one user | `%LOCALAPPDATA%\Microsoft\Event Viewer` |
| For every user; only administrators can write | `%ProgramData%\Microsoft\Event Viewer` |
| Views | `Views\View_<n>.xml`; a folder of the tree is a folder on the disk. `n` is the first free number, from 0 |
| Saved logs | `ExternalLogs\Log_<n>.xml`, in folders in the same way |
| Others, not to be touched | `Settings.Xml`, `RecentViews.xml`, and `Views\ApplicationViewsRootNode`, the views of the programs, only to read |

The console reads them when it opens its tree, so it sees a file added by others only after it is opened again (?). A view, UTF-8, without XML declaration, on one line:

```xml
<ViewerConfig><QueryConfig>
  <QueryParams><Simple><BySource>False</BySource><Channel>System,Application</Channel><Level>1,2,3</Level><RelativeTimeInfo>0</RelativeTimeInfo></Simple></QueryParams>
  <QueryNode><Name>My view</Name><Description>…</Description>
    <SuppressQueryExecutionErrors>1</SuppressQueryExecutionErrors>
    <QueryList><Query Id="0" Path="System"><Select Path="System">*[System[(Level=1 or Level=2 or Level=3)]]</Select></Query></QueryList>
  </QueryNode></QueryConfig>
  <ResultsConfig><Columns><Column Name="Level" Type="System.String" Path="Event/System/Level" Visible="">217</Column></Columns></ResultsConfig>
</ViewerConfig>
```

- `<Simple>` only fills the fields of the console: `BySource`, `Channel`, `Source`, `Level` ("information" is `4,0`), `Task`, `EventId`, `KeyWords`, `User`, `Computer`, `RelativeTimeInfo` (the
  position in its list: 0 any time, then hour, 12 hours, 24 hours, 7 days, 30 days, and the chosen dates (?)), `FromDate` and `ToDate` (ticks of .NET, as a number). What is asked to Windows is always the `<QueryList>`.
- A question written by hand has `<QueryParams><UserQuery/></QueryParams>`. `Name` and `Description` can have the attributes `LanguageNeutralValue` and `ResourceId` (`dll,-number`, a text in
  the language of the PC). `Query` can be without `Id` and `Path`. `ResultsConfig`, `SortConfig` and `GroupConfig` are optional.
- An exported view is the same file, without `ResultsConfig`. The console also imports a bare `<QueryList>`.
- A saved log: `<ViewerConfig><ExternalLog><Name>…</Name><Description>…</Description><FilePath>C:\…\x.evtx</FilePath></ExternalLog></ViewerConfig>`; whether `ExternalLog` is directly inside the root is to be tried (?).

Saving: `.evtx` is written by Windows; XML is UTF-8, the events one after the other inside `<Events>`; text is UTF-8 with a line of titles, the shown columns and tabs; CSV is the same with a
comma (a text of the library that could be translated: it is a comma in English and in Italian). The sentences for another PC are in `LocaleMetaData\<name>_<language>.MTA`, next to the file.

One question to 89 administrative logs answers in 0.2 s, and to 399 logs in 0.6 s. Windows puts their events in order of time by itself: of 16,638, 49 were out of place, by 14 s at most.

## Changes

The first three commands are written and tested on an invented PC; their [tests in a virtual machine](#tests) [pass](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53160016284). The subscriptions are only designed.

```rust
SetLog   { log: LogName, from: LogSettings, to: LogSettings } // on or off, largest size, what to do when it is full, file
ClearLog { log: LogName, last: Option<u64> }                  // the number of the last event that the user saw, if the log can be read
Order::Read(ToRead::{Log(LogName), Cleared(file name)})       // not a change: a copy for the user, of a log or of the copy of a cleared one
CreateSubscription, EditSubscription, DeleteSubscription, SetSubscriptionEnabled, RetrySubscription
```

All are done by the helper: Windows lets only administrators do them. `LogName` is a text that the app sends, so the helper accepts it only if it is, letter by letter, one of
the names that Windows lists in that moment. A path of a file is never a name of a log.

| Change | Preview | Permission | Undo |
|---|---|---|---|
| Turn a log on | Up to which size it can grow. For analytic and debug ones, that they can slow the PC down and that turning them on deletes what they hold | Prompt; and a yes for an analytic or debug one that holds events | Turns it off. What it recorded stays |
| Turn it off | What will not be known any more; for the history, why a task fails | Prompt, and a yes in the window of the helper | Turns it on. What happened in between is lost |
| Larger size | How much space it can take | Prompt | The previous size, with a yes because it is smaller |
| Smaller size | How much the log takes now: if it is more than the new size, that its oldest events can be lost | Prompt and yes | The size, not the events: it says so |
| When it is full: overwrite the oldest, keep a copy and start again, or stop writing | For the last one, that new events will be lost; for the copies, that they pile up | Prompt; and yes for "stop writing" | The previous choice |
| Move the file | From where to where. That the events written until now stay in the old file | Prompt and yes | The previous place, with a yes |
| Clear | How many events, since when, where the copy will be | Prompt and yes, always | **None.** Windows cannot put events back in a log. The history has "Open the copy" |
| Read or save a log that only administrators can read | None: next to the button, that every program of the user could read the copy until the app closes | Prompt | - |
| Subscriptions | From which PCs, which events, with which account. That the service "Windows Event Collector" will be started and made automatic, if it is not | Prompt and yes | The previous one. Not its password: it is asked again |
| Save, custom views, saved logs | None: nothing changes in Windows | None: the app does it, with the rights of the user | - |

- **One request**, checked four times with the same rules (`rsvc_core::log_change`): by the app for the preview, again before the permission prompt, by the helper before its question and after the
  yes. Then the helper reads the settings back: if Windows did not keep them, it says so.
- `System`, `Application` and `Security` cannot be turned off: it is Windows that does not allow it. The app says so instead of trying, and in the menu "Turn off" is off.
- An analytic or debug log that is on can only be turned off: Windows changes nothing else in it, and does not clear it.
- Windows does not say how many events an analytic or debug log has. Once it is off, the app and the helper count them by reading them all.
- **Sizes** go from 1 MB to 16 TB. Windows rounds them to 64 KB and says 4 KB more than it was given: two sizes that differ only for this are the same, and what is
  written is rounded down, so an undo does not make the log grow.
- **Clearing.** [`EvtClearLog`](https://learn.microsoft.com/windows/win32/api/winevt/nf-winevt-evtclearlog) saves and clears in one call, so no event is lost between
  the two. The helper always gives the name of the copy, chosen by itself, and refuses if it cannot make it. Then it opens the copy and counts its events.
  Whoever does not want the copy deletes it afterwards, as administrator.
  - The analytic and debug logs may not allow it. They are off, so nothing is written meanwhile: the helper tries the copy first, and its question says if there is none. If the
    copy has fewer events than the log nothing is cleared. If the user says no, the copy is deleted.
  - If somebody cleared the log after the user looked at it, the request is refused. Events written in the meantime go in the copy.
- **Where the copy goes.** Not in a folder of the user, where a program could prepare a trap for who writes with full rights, but in
  `%ProgramData%\RustyWinAdmin\Cleared logs`. The helper makes it the first time, with permissions that let only administrators write; uninstalling does not remove it. If its
  permissions are not those expected, or it is a link, nothing is cleared and the message names the folder.
  Who could read the log can read its copy; if the permissions of the log are not understood, only administrators can.
- **Files chosen by the user**, as in M7: the helper never writes where the user says. The app saves a log that only administrators can read from the copy made to show it.
- **Moving the file** is the exception, because the path is part of the setting. Where Windows puts the log by default is always accepted: it is the undo. Any other
  path has to be complete, without variables, at most 240 characters, end with `.evtx`, and not exist yet; on a fixed disk of this PC; outside the folder of Windows. Its folder has to be one where only
  administrators can write, and the service of the logs too. The simplest is a folder that is not there yet: the helper makes it with the right permissions, if nobody else can
  replace those above it.
- Windows itself writes in `System`, or in `Security`, that a log was cleared, and by whom. The app does not touch that.

### Reading what only administrators can read

The helper has Windows export the whole log to a file with a random name in `%ProgramData%\RustyWinAdmin\Reading`, which only administrators and that user can read. The app opens it as it opens any
file, with its own rights: filter, search, details and saving are the same code as for the other logs.

The first design passed the events through the pipe, with a query sent by the app. This way the program with full rights never interprets the text of an event, and no query reaches it.
The price is a file that lasts longer: the app deletes it when a newer one takes its place, when it closes and, if it was left, when it starts again. The helper deletes those older than a day.

### Not written yet

- **Another PC** is read, and changed, with the rights that the user has there: the helper of this PC has no part in it. The name and password of another user are asked with the
  window of Windows and never saved. The app always shows of which PC the events are. The rest is designed before its part, because services and tasks of another PC
  could use the same connection; it stays [out of the first release](requirements.md#out-of-scope-for-the-first-release).

### Start a task when an event happens

Written, but not yet tried in a virtual machine. It is one more kind of start in the [form of the tasks](ui.md#new-task-and-edit), with the preview, the history and the undo of the others.

- **Which events**: those of one kind, with log, source and number, or those of a question in XML, as in the Task Scheduler. An empty source or number means any. While a name is written, up to four
  names of this PC that have those letters appear under the box. Analytic and debug logs are not among them, and if one is written the form says that Windows starts no task from it.
- **From a problem in the details**: "Do something when it happens again" opens the form of a new task that already has this start. The name, the program and the rest are to be chosen.
- **Only about that service or task.** Windows uses the same number for every service, so the question has its name too, as a check that can be taken away: without it the failure of any service would
  start the task. Of 201, which Windows writes also when a task ends well, it takes only those with an error.
- The button is off, and says why, in three cases: the history of the tasks is turned off, so nothing would ever start; the service is the copy for one user, which has another name at each sign-in;
  Windows cannot look for that name.
- Another service with the same display name counts too: most of these events have only that one.
- **From an event of the tab**, with a button in its details: any event with the same log, source and number, whatever it is about. The button is off, and says why, for a saved log, whose events can be of
  another PC, and for an analytic or debug log. In a view the log is the one that the event says.

How the question is written and read:

- The app writes one line, always in the same way. It recognizes as "of one kind" only a question that it would write with exactly those letters. Any other is shown as it is, in XML.
- **A question written by others stays as it is**, letter by letter, unless the user changes it. Changing something else of the task does not touch it, nor the values below.
- A name goes between quotes, so it stays a name even if it looks like a condition. One that cannot be written is refused: with both kinds of quotes, or with a space after `&` or `<`, as in `A & B`, which
  Windows [would not find](#tests) without saying it.
- A new question has to be XML that begins with `<QueryList>`, about logs of this PC and not files. Windows is asked whether it understands it before anything is changed.
- **Values of the event passed to the program** (`ValueQueries`, used as `$(Name)` in the arguments) are text of others that becomes arguments. The app never writes them. In a task that has them they stay,
  and the preview says which. If the start that has them is removed, the preview says that there is no undo.

What the preview says more:

| Case | What it says |
|---|---|
| Full rights, and a log where every program can write | That every program will be able to start the task, with those rights. The app knows it for `Application`, `Setup` and the history of the tasks. For `System` and `Security` it says nothing: there only Windows and the administrators write |
| Full rights, and any other log | "If every program can write in…". The window of the helper, which reads the permissions of the log on this PC, says whether it is so |
| Neither a source nor a number | That everything written in the log starts it, maybe thousands of times a day |
| The history of the tasks, not about another task | That the task could start itself again and again |

A normal user can make such a task on `Application`, `System` and the history of the tasks. On `Security` Windows refuses, and the app asks for the administrator rights, as for every task that
Windows refuses.

## Security

Reading needs no rights and no helper, except for the logs that Windows refuses; the changes are among the [commands of the helper](security.md#event-logs). The new danger is **believing the text of an event**.
The first table is about the part that is written; the second about the others.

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

| Threat, in the other parts | Measure |
|---|---|
| The sentence of any source is in a library named in the registry | Only administrators can register one. Windows reads the text from it and does not run it: after 9,741 sentences of 145 sources no library had been loaded as a program. In the tab every source is allowed, as in Windows; in the details still only the two above |
| A saved log made by others, to deceive or to break who opens it | It is opened by the app, with the rights of the user and never by the helper. The list says that it is a file and from which PC. The same limits for the texts |
| A program that controls the app clears the logs, or turns them off, to hide what it did | A yes in the window of the helper, always, and a copy where only administrators can write |
| It asks the helper to read `Security` | It needs a helper that is running, so a yes to the permission prompt. What it can see then is in the [risks of the unlock](security.md#unlocked). The request has only the name of a log that Windows lists, or of a file in the folder of the copies: never a path |
| A trap in the folders of `ProgramData`: made first by others, with other permissions, or a link | Owner and permissions are checked every time. If they are not right nothing is written there, and nothing is cleared |
| A question written by hand, or in an imported view | It is given to Windows as data, by the app and never by the helper, and can only choose events |
| A log moved where others can write, or over another file | The rules on the path [above](#changes) |
| Any program writes an event only to start a task with full rights | The preview and the window of the helper say it. The helper reads who can write in the log: it does not believe the app. What the task does is that which the person accepted: nothing of the event reaches its program |
| A question for a start with an event that hides something | Shown whole, in several windows if it is long, and at most 2,000 characters for a task with full rights. Hidden characters are refused. It cannot be about a file, nor have entities |
| Values of the event given to a program with full rights | The helper refuses those that the task does not have already. `$(…)` in the arguments of such a task is refused as [any variable](security.md#tasks-with-full-rights) |
| A subscription that sends events to others, or a password in it | It only collects. The password goes from the window of Windows to the helper, never through the app, as for the [account of a service](security.md) |
| A false PC in place of the real one | The connection is made by Windows, with its authentication. The app does not go back to a weaker one |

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

The changes:

| Crate | What |
|---|---|
| `rsvc-core` | `log_change.rs`: the settings, the rules, the previews, the questions of the helper, and the only order in which a change is made. The traits `LogStates` (reads) and `LogControl` (changes) are in `source.rs` |
| `rsvc-events` | `change.rs`: both traits, for this PC |
| `rsvc-platform` | `event_settings.rs`: settings, policies, permissions, clearing. `log_folder.rs`: the two folders in `ProgramData`, and whether a file can be put somewhere |
| `rsvc-engine` | `changes.rs`, `router.rs`: the logs that the window asked about are read by the worker of the changes, and are in the snapshot |
| `rsvc-app` | `event_logs/changes.rs`: the buttons, and the copy that is shown in place of a log. `event_logs/log_properties.rs`: the form |
| `tools/probe` | `vm_log_changes.rs`, for `--vm-log-changes` |

The start with an event:

| Crate | What |
|---|---|
| `rsvc-core` | `task_event.rs`: the kind of events, its question and its words. `task_plan.rs` and `task_change.rs`: what the preview and the helper say |
| `rsvc-tasks` | `question.rs`: which logs a question is about. `draft.rs` and `write.rs`: the start in the definition |
| `rsvc-platform` | `log_access.rs`: who can write in a log, and whether Windows understands a question |
| `rsvc-app` | `task_editor/event.rs`: its part of the form. `records.rs`: the button of a problem |
| `tools/probe` | `vm_tasks/events.rs`, for the tests |

The tab "Event logs":

| Crate | What |
|---|---|
| `rsvc-core` | `logs.rs`: the trait `LogSource`, the tree, a line. `log_event.rs`: a whole event, and its copy. `event_view.rs`: columns, order, groups. `event_filter.rs`, `event_find.rs`, `event_about.rs`, `log_properties.rs`: what their names say. `event_library.rs`, `event_summary.rs`, `event_save.rs`: views and saved logs, the counts, the text formats. `event_work.rs`: the trait `LogWork`, for what is long or occasional |
| `rsvc-events` | `logs.rs`: `WindowsLogs`, the source that reads this PC. `library.rs`: the files of the Event Viewer. `summary.rs`, `save.rs`, `work.rs` |
| `rsvc-platform` | `event_lines.rs`: the calls to `wevtapi.dll` for blocks of lines, sentences, whole events, names and properties. `event_watch.rs`: the signal of Windows for the new ones. `event_export.rs`: has Windows write an `.evtx` |
| `rsvc-engine` | `logs.rs`: a thread of its own, which reads one block at a time and first does what the user is looking at. `logs_work.rs`: four lines that do not wait for each other, for the library, saving, the summary and the sizes |
| `rsvc-app` | `event_logs.rs` and the files in `event_logs/`: the words and the drawing |
| `tools/probe` | `logs.rs`, for `--logs`: the measurements, and the lists to compare with `Get-WinEvent`. `vm_logs.rs`, for `--vm-logs`: what `logs.ps1` asks |

- **No new rule on `unsafe`, and no new library**: `windows` only needs one more part of it (`Win32_System_EventLog`), and the XML is read by `roxmltree`, used already
  for the tasks.
- The messages between app and helper do not change in the first three parts. In the fourth a message is a change or something to read (protocol 6).
- The tab needs one more kind of source, for blocks of events, and files of its own in `rsvc-app`. The subscriptions are in another library of Windows (`wecapi.dll`), also in
  `windows`.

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
| 1 (done) | What went wrong, in the details | On invented data every rule of this page has a test; in the virtual machine the app shows the same problems as the Event Viewer |
| 2 (done) | The tab: every log, one event with everything, filter, search, copy, full history of a task | The same events, in number and content, as `Get-WinEvent`, for every log of the test PCs |
| 3 (done) | Views, summary, saved logs, saving in the four formats | A view and a log saved here open in the Event Viewer, and the other way round |
| 4 (written, not tested in a virtual machine) | Turn on and off, size, when it is full, file, clear; reading `Security` | The [tests](#tests) of the changes pass |
| 5 (written, not tested in a virtual machine) | Start a task when an event happens | The same |
| 6 | Subscriptions | The same, with two virtual machines |
| 7 | Another PC | The same, with two virtual machines |

[M7](network.md) is done between the fifth and the sixth. M6 is finished only with all of them. At the end each line of the [complete list](#what-the-event-viewer-does) is tried next to the console.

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

**In the virtual machine**, the tab: number and content of the events compared with `Get-WinEvent`; every kind of filter against the same made with the console; views and logs saved by one
and opened by the other; a log of 20 MB scrolled, ordered and searched while the window stays smooth; a saved log cut in half, or that is not one.

**In the virtual machine**, changes: every line of their table and its undo, compared with `wevtutil gl`; the copy of a cleared log opens in the Event Viewer and has as many events
as before; no copy possible, nothing cleared; a file moved, with the refusals of the path; `Security` read only after the button; requests that the app would not make, refused.

The tests of the tab are in `tools/vm/logs.ps1` and `tools/vm/windows/hand-logs.ps1` ([steps 47 and 48](vm-tests.md#tests-by-hand)). They [pass](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52774897662) on Windows Server 2025 and
Windows 11 for ARM, and [on ordinary PCs](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52765053056). The [first time](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52541965778) they found two defects of the app, now corrected:

- A filter about a service or a task called `è & 'odd'` found nothing. <a id="spaces"></a>In a question in XML, in what is between quotes, **Windows loses the spaces after a character written as `&amp;`, `&lt;` or
  `&gt;`**: it looks for `A &B` in place of `A & B`, and does not say it. At first the cause seemed to be `&` together with `'`; on 2027-01-01 it was found with the events of a real PC. Numbers such as `&#32;`, CDATA and
  `xml:space` are not accepted, or do not help. `>` can be written as it is, and the app does it. With `&` and `<` the app gives the condition without XML. Where XML is needed, in a view or with events left out, it says
  that Windows does not find that text, instead of showing an empty list.
- The category and the operation could be those of another event. `EvtFormatMessage` repeats the first name that it gave with the same handle of a source, so the app now opens the source
  again for each kind of event. On one PC all the 242 kinds of event in `System` then had the names that Windows gives. `Get-WinEvent` has the same defect: to compare, use a new session for each kind.

The tests had four: they took the categories from one session of `Get-WinEvent`, the text file has the sentence as its last column, the large log was given a limit too close to its size, so it probably lost its oldest events, and the Event Viewer sometimes refuses to be looked at.
Those from the window had two more: the list of the logs is read when the tab is opened the first time, so a log made later is there only after `F5`; and Windows gives the title of a column the same kind as a line.

Those of the changes are at the end of `Test-Logs`, in `tools/vm/logs.ps1` (`Test-LogChanges`), which starts the probe with `--vm-log-changes`. The [first time](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53135275550) all passed on both machines, except that an
analytic log could not be cleared: the app waited for a number of events that Windows never gives. Corrected, and the [second time](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53154086584) they all passed. Windows allows the copy of an analytic log. From the window nothing tries them in a virtual machine: there are only the tests
on invented data.

Those of the details are in `tools/vm/events.ps1`, except for: battery (no machine has one), a log that fills while the app is open, false events, Windows in another
language, many events.

The tests of the tasks that start with an event are in `tools/vm/task-events.ps1` and `tools/probe/src/vm_tasks/events.rs`. The [first time](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53135275550) all passed on both machines, except for two things, now corrected: the third time they [all passed](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53160016284).

- A task on the failure of a service called `RSVC on: à & <b>` never started, because of [the space after `&`](#spaces). The app now refuses such a name. The [second time](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53154086584) it still refused
  only `&` together with `<`, which was wrong, and the test failed again. Now the tests also ask Windows about eight texts, and say if one day it finds also those that the app refuses.
- The test expected that a normal user would only be told that Windows refuses a task on `Security`; the app asks for the administrator rights, and it is right.

| Tested | How |
|---|---|
| Every kind of question, for every account | Made, edited, undone and deleted. What Windows says is asked to its own objects, and in the end the definition is the same text |
| Tasks of others | A question on several lines, with two logs and something left out, and two values: untouched after every edit of the rest |
| The window of the helper | It says who can write in the log, and shows a long question to its end |
| Hostile requests | Values, files, logs that do not exist, hidden characters, names that try to change the question, a question too long: refused, and nobody is asked |
| Real starts | An event with the right number and one with another; one about another service; a task that ends well and one that ends with an error |
| A user without administrator rights | Asks for one on each of four logs. The answer of Windows is printed. Either the task is as it was asked, or the app asks for the administrator rights, nobody gives them, and there is no task |

Not covered: the real start of a task that runs as a user, because there nobody is signed in; and the form, which is tried by hand.

Learned from those of the details, on Windows Server 2025 and Windows 11 for ARM:

- 7000, 7001, 7009, 7023, 7024, 7031 and 7034 hold the name of the service in the binary part. 7038 and 7041 do not: there the name is among the values.
- Windows writes 201, 203 with 101, 322 and 329 as the table of the tasks says. A task ended by the user gives 330 and 111.
- In 201 the code of a program, if it is small, is written as an error of Windows: 3 becomes 0x80070003, while the last result of the task is 3.
- What was recorded before is still read when the log is off.

## To be verified

| Question | Part |
|---|---|
| Do 129, 322 to 332 and the others of the table of the tasks that the tests do not cause correspond to what Windows really writes? | 1 |
| Does 7022 hold the name of the service in the binary part? | 1 |
| Can a normal user really write in the history of the tasks? | 1 |
| Events forwarded by another PC may keep the number that they had there: are the numbers in `ForwardedEvents` unique, and does the sentence arrive? This PC has none | 2 |
| Does Windows read a saved log inside the app or inside its own service? It changes who is at risk from a file made on purpose | 3 |
| Does the console see at once a view added by others, and are the details marked with (?) in [its files](#the-files-of-the-event-viewer) right? | 3 |
| Why does Windows refuse to add the sentences for another PC (error 267 of `EvtArchiveExportedLog`) on the PC where it was written, also with `wevtutil al`? The app saves the events and says it. On the machines of GitHub it does not happen. To be tried as a normal user and as administrator | 3 |
| Does the console list the analytic and debug logs in its table of the sizes, when they are shown? | 3 |
| Does a smaller size lose events at once, or only when the log is cleared? The tests do not say it: their logs were already smaller than the new size | 4 |
| Does Windows let go of the copy made to read `Security` as soon as it is closed? Otherwise it is deleted only at the next start | 4 |
| Can a subscription be read, or its state, without administrator rights? | 6 |

## Choices

Confirmed by the user on 2026-12-26 ([decisions](decisions.md) 110 to 117). The last one is that of [M7](network.md#choices), number 130, applied here.

| About | Choice | Why |
|---|---|---|
| Reason of a crash | Read `Application` too, only for the services that stopped by themselves, saying where it comes from | Without it, in 10 cases out of 11 here, the app would know when but not why. It goes beyond what the roadmap says |
| What is shown | Only the problems, not the changes of start type nor the runs that went well | They answer "why it failed"; the others were 390 of 461 events here |
| Where | In the details, near the top, grouped by reason | It is the first question about something that failed |
| Words | Ours for the known events, Windows' for the others | Short, and without losing anything |
| History off | The app says so and how to turn it on with Windows. The button is in the tab "Event logs" | The first part changes nothing |
| New failure while the details are open | The logs are read again, because the entry changed, at most every 10 s | Otherwise the panel would be out of date; it is not a timer |
| What is offered | At least everything that the Event Viewer and the history of the Task Scheduler do, reading included, without exceptions | Asked by the user for every tool |

About the other parts, confirmed by the user on the same day (118 to 123).

| # | About | Choice | Why |
|---|---|---|---|
| 118 | Where | A new tab, "Event logs". In the details of a service or a task only what is about it, with a link to the tab | 430 logs have no place in the details of a service. It is the same choice as for the firewall |
| 119 | Clearing | A copy is always made, even if not asked, in a folder where only administrators can write | It is the only change without an undo, and also the way to hide what was done |
| 120 | When the helper asks for a yes | Whatever loses events or stops recording them, moves the file, or collects from other PCs. Not turning a log on, nor a larger size | As in 136: a yes asked for everything would be given without reading |
| 121 | `Security`, and the other logs that Windows refuses | A button, "Show with administrator rights" | As in 137 |
| 122 | Sentences | Windows' own in the tab, for every event. Ours only in the details | There the user looks for the event as Windows wrote it. It is also what is found online |
| 123 | Order | The seven parts, with M7 between the fifth and the sixth | Subscriptions and other PCs are useful to few people and need two virtual machines. Until then M6 is not called finished |
