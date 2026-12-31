# Architecture

## Overview

```text
 rsvc-app.exe (normal user)                             rsvc-helper.exe (administrator)
┌────────────────────────────────────────────────┐     ┌──────────────────────────────┐
│  UI thread          engine thread              │     │  check the request           │
│ ┌──────────┐ snapshot ┌───────────┐            │pipe │  check the policy again      │
│ │   app    │◄─────────┤  engine   ├────────────┼────►│  execute                     │
│ │          ├─────────►│           │  commands  │     │  read the state back         │
│ └──────────┘ requests └─┬───────┬─┘            │     └──────────────────────────────┘
│                  ┌──────┘       └──────┐       │      started on the first change,
│           services worker        tasks workers │      exits when no longer needed
│           (SCM functions)        (COM, MTA)    │
│                  origin worker                 │
│               (signatures of files)            │
│                  logs worker                   │
│               (what Windows recorded)          │
└────────────────────────────────────────────────┘
```

The helper starts also when the user [unlocks](#administrator-rights) from the status bar, and then it stays.

Three rules hold everywhere:

1. **The UI thread never calls Windows services or COM.** It draws the last snapshot it received.
2. **The app never runs elevated.** Only the helper does, and only for changes.
3. **What we do not know is shown as unknown.** A failed read is never displayed as zero or empty.

## Crates

| Crate | Responsibility | `unsafe` |
|---|---|---|
| `rsvc-core` | Types, filters, search, commands, policy, undo rules. No Windows code | denied |
| `rsvc-services` | Reads and changes services through the Service Control Manager. For the app, not for the helper, also reads their English texts from the files of Windows, opened only as data | allowed |
| `rsvc-tasks` | Reads and changes tasks through the Task Scheduler COM API | allowed |
| `rsvc-startup` | Reads the [startup apps](startup.md) from the registry, the folders and the packages, and turns them on and off | denied |
| `rsvc-events` | Reads from the logs of Windows [what went wrong](events.md) with the selected service or task | denied |
| `rsvc-platform` | Reading the logs, error messages, clock, account names, opening the Windows consoles, memory and CPU of the processes, what opens in place of the consoles, the only window, file signatures, named pipe, elevation, the questions of the helper to the user, download, signature and installation of a [new version](updates.md) | allowed |
| `rsvc-engine` | Workers, refresh schedule, snapshots, change history, search for new versions | denied |
| `rsvc-helper` | Elevated executable: receives, checks and executes commands, installs a new version | denied |
| `rsvc-app` | GPUI interface | denied |
| `rsvc-launcher` | Started by Windows instead of `mmc.exe`, [if the user wants](security.md#replacing-the-windows-consoles): opens the app or passes the request on | denied |

Dependencies point one way: everything may use `rsvc-core`, which uses none of the others, and
`rsvc-services`, `rsvc-tasks`, `rsvc-startup` and `rsvc-events` also use `rsvc-platform`. Only `rsvc-app` puts the engine and the real sources together. The names
carry a prefix because a crate called `core` would clash with Rust's own `core` library.

`rsvc-engine` sees Windows only through some traits, defined in `rsvc-core`, so it can be tested with invented data. A source
is created in the worker thread that uses it and never leaves it, because COM objects cannot. It connects by itself, and again if
the connection breaks.

```rust
pub trait ServiceSource {
    fn list(&mut self) -> Result<Vec<ServiceStatus>, SourceError>;
    fn config(&mut self, name: &ServiceName) -> Result<ServiceConfig, SourceError>;
}

pub trait TaskSource {
    fn paths(&mut self, found: &mut dyn FnMut(TaskPath)) -> Result<Vec<UnreadableFolder>, SourceError>;
    fn running(&mut self) -> Result<Vec<TaskPath>, SourceError>;
    fn status(&mut self, path: &TaskPath) -> Result<TaskStatus, SourceError>;
    fn definition(&mut self, path: &TaskPath) -> Result<TaskDefinition, SourceError>;
}

pub trait ProcessSource {
    fn processes(&mut self) -> Result<Processes, SourceError>;
}

/// Only for the selected entry.
pub trait EventSource {
    fn service(&mut self, service: &ServiceInLogs) -> Result<Records, SourceError>;
    fn task(&mut self, path: &TaskPath) -> Result<Records, SourceError>;
}

pub trait OriginSource {
    fn service(&mut self, name: &ServiceName, command: &str) -> Result<Provenance, SourceError>;
    fn task(&mut self, path: &TaskPath, actions: &[Action]) -> Result<Provenance, SourceError>;
}
```

## Data model

Services and tasks stay two separate types. Forcing them into one would fill it with fields that make
sense for only half of the entries. The list uses a small common projection, `Row`.

```rust
/// Used for every value that arrives after the name.
pub enum Loadable<T> {
    Pending,
    Ready(T),
    Denied,           // access denied: say so, do not guess
    Failed(Problem),  // the number and Windows' own words
}

pub struct Service {
    pub status: ServiceStatus,             // name (identity), display name, state, PID, reason of a failure
    pub config: Loadable<ServiceConfig>,   // start type, account, command, needs, triggers, recovery...
    pub provenance: Loadable<Provenance>,  // origin, and the file it was decided on
}

pub struct Task {
    pub path: TaskPath,             // identity, e.g. \Microsoft\Windows\Defrag\ScheduledDefrag
    pub status: Loadable<TaskStatus>,       // state, last run, last result, next run
    pub definition: Loadable<TaskDefinition>, // parsed from XML: triggers, actions, hidden...
    pub provenance: Loadable<Provenance>,
}

/// From the least to the most known. `Through`: it runs something through a program that says nothing about who made it.
pub enum Origin { Unsigned, Through(Arc<str>), ThirdParty(Arc<str>), Microsoft, Windows }

pub struct Snapshot {
    pub revision: u64,
    pub services: Vec<Arc<Service>>,   // entries that did not change are shared with the previous snapshot
    pub tasks: Vec<Arc<Task>>,
    pub processes: Loadable<Arc<Processes>>, // memory and CPU, by process number
    pub own: Own,                      // what the app and the helper use, and whether the helper is running
    pub recorded: Option<Recorded>,    // what Windows recorded about the selected entry
    pub origins_progress: Progress,
    pub services_progress: Progress,   // names complete? still reading? no answer? why did it fail?
    pub tasks_progress: Progress,
}
```

For the filters each `Row` holds four answers (running, automatic, failed, disabled) that can also be "not known". A filter
shows only the entries whose answer is yes, and the status bar says how many could not be judged.

### Origin

`Origin` comes from the signature of the files that really run, not from the author written in the
entry, which anyone can set. The rules are in `rsvc_core::origin`, without Windows code, and are tested on an invented PC:

- For a service hosted by `svchost.exe` the file is the service's DLL; for a task that uses a component, the file registered for it.
- When an entry involves several files, the least known one decides.
- `rundll32`, `msiexec` and similar programs count for the file they are given; `cmd`, PowerShell and the other shells always
  give `Through`, because a command can do anything.
- A task counts as Windows only inside `\Microsoft\Windows\`, where only administrators can write. Elsewhere anybody can make a
  task that runs a program of Windows, and the answer is `Through`.
- A component registered only for the user never counts as Windows, whatever its file: any program can register one.
- `Windows` needs three things: Microsoft's own root certificate, a certificate reserved to the parts of Windows, and a file in a
  folder where only administrators can write. Drivers of others that Microsoft certified do not qualify.

Only `Windows` is hidden by "Hide Windows". An entry whose origin is `Pending`, `Denied` or `Failed` is **never hidden**.

About 500 entries fit in memory many times over: no database, no search index and no async runtime.
Threads and channels are enough, and filtering is a plain scan on the UI thread.

## Loading in stages

The costs below were measured (see [windows-apis.md](windows-apis.md)). They dictate the order.

| Stage | Services | Tasks |
|---|---|---|
| 1. Names | Name, state and PID of all: ~2 ms | Paths, folder by folder: 0.1-0.6 s, shown as they arrive |
| 2. Columns | Configuration: 0.4-0.9 s | State, run times, result: 0.2-1.5 s |
| 3. The rest | | XML definition: 0.1-0.4 s |
| 4. Origin | 2-7 s for all the entries, in a thread of its own | |

The startup apps are read after the names of the services, by a worker of their own: first the registry and the folders, then the packages, which
take [longer](startup.md#measurements).

Tasks can take several times longer when the PC is busy, so the window must be useful before they are complete.

Within a stage, visible rows go first and the selected row goes before all others. To make this possible, a worker receives
one job at a time and the engine chooses the next one when it answers. Services have one worker; tasks have three, each
with its own connection, because reading them in parallel takes about [half the time](windows-apis.md#scheduled-tasks).
A call that never returns blocks only its worker: after 10 s the status bar says so. The engine groups
results and publishes at most one snapshot every 50 ms, so loading never floods the UI.

## Staying up to date

| Data | When it is read again |
|---|---|
| Service list and states | Every 2 s |
| Memory and CPU, also of the app itself and of the helper | Every 2 s, right after the list of services |
| Origin | With everything else, on F5; for one entry, when its command or its actions change |
| Running tasks | Every 10 s |
| Selected entry | On selection, then every 5 s, while the details are open |
| What Windows recorded about the selected entry | 0.3 s after the selection, with F5, after a change, and when the entry changes, at most every 10 s. [Never on a timer](events.md#when-it-is-read) |
| All task states, all configurations, the startup apps | On F5, and when the window regains focus after more than 60 s |
| An entry just changed | Immediately |

When the window is minimized or completely covered, everything stops. A task is read again when it appears in, or disappears from,
the running ones; if the Task Scheduler was not answering, the 10 s check tries the whole list again. Reading all tasks takes from 0.4 to 6 s
depending on the load, so it must **not** be put on a short timer. Polling was preferred to change notifications for services because
one full read costs 2 ms and has no missed-event cases to handle.

## Making a change

```text
request → plan → preview → confirm → history: "pending" → helper → read back → history: result
```

All of this is written and passes its [tests in a virtual machine](vm-tests.md). A version compiled without the feature `changes` only
shows the previews: it is for commands that are not tested yet.

1. **Plan** (`rsvc_core::change`): lists every effect. Stopping a service includes the running services that
   depend on it, in the right order. Starting one includes those it needs. If something needed to answer is not known, there is no
   plan but a reason. The plan is worked out again at each new snapshot while the preview is open.
2. **Preview**: the user sees the plan and any warning from the [policy](security.md#policy).
3. **Execute** (`rsvc-helper`): commands are a closed list. The helper reads the PC again and works out the plan again with the same
   code: it goes on only if the commands are exactly those. This checks policy, starting point and lists of names all together
   (`change::verify`). It also asks Windows what depends on the service, because Windows knows the drivers too.
4. **Read back**: the result shown is the state read from Windows, not the one requested. The app then reads the entry again.

```rust
pub enum Command {
    StartService   { name: ServiceName, needs: Vec<ServiceName>, then: Vec<ServiceName> },
    StopService    { name: ServiceName, dependents: Vec<ServiceName> },
    RestartService { name: ServiceName, dependents: Vec<ServiceName> },
    SetStartType   { name: ServiceName, from: StartType, to: StartType },
    SetOnFailure   { name: ServiceName, from: OnFailure, to: OnFailure }, // without the command to run
    SetAccount     { name: ServiceName, from: String, to: String }, // the password is asked by the helper
    SetTaskEnabled { path: TaskPath, from: bool, to: bool },
    RunTask        { path: TaskPath },
    StopTask       { path: TaskPath },
    CreateTask     { path: TaskPath, draft: TaskDraft },
    EditTask       { path: TaskPath, from: TaskDraft, to: TaskDraft },
    DeleteTask     { path: TaskPath, was: Option<TaskDraft>, xml: Arc<str> }, // `was`: only if it says everything
    RestoreTask    { path: TaskPath, xml: Arc<str> }, // never accepted by the helper
    SetStartup     { id: StartupId, runs: Option<Arc<str>>, from: bool, to: bool }, // by the helper only for everyone
    SetLog         { log: LogName, from: LogSettings, to: LogSettings },
    ClearLog       { log: LogName, last: Option<u64> }, // the last event that the user saw
}
```

A change can hold up to three commands for the same entry, such as "stop" and "set to manual". Stopping always comes first and starting
last, because a disabled service cannot start. The account comes before the other properties: it is the only one that the user can
still refuse, and nothing has to be left half done. `then` is used only by an undo: the dependents to start again.

The last seven are always alone in their change: see [below](#creating-editing-and-deleting-tasks) for the tasks, and [there](events.md#changes) for the logs. `Router` also decides who
turns a startup app on and off: the app for those of the user, the helper for those of everyone ([why](startup.md#changes)).

`from` and the lists of names record what the user saw. If reality differs when the helper gets there, it
changes nothing and the app says why.

If one of several services does not stop, those already stopped are started again. A service can take a long time to stop: the helper
gives up waiting after a minute. "Still stopping" is a valid outcome and is not reported as a failure.

`SetAccount` waits for the user, without a limit: the app shows the change as in progress in the meantime.

There is one change at a time. A worker of the engine writes it in the history, sends it to the helper and waits; if the history
cannot be written, nothing is changed. A request that could not be sent was not executed. If the connection is lost after sending it,
the result is not known, and the history says so.

If the app closes, the helper completes the change it is making and then ends.

### Administrator rights

The app never has them: the helper does. So "unlocked" means that a helper is running, and there are two kinds:

| Started by | It ends |
|---|---|
| A change that needs it | After 5 minutes without changes, when the user locks, or with the app |
| "Standard" in the status bar | When the user locks, or with the app |

- **Which kind it is, the helper learns from its command line** (`--until-locked`), so before the user answers the permission prompt. No
  message can turn the first kind into the second: whoever wants that has to lock and unlock, with another prompt. The messages between the
  two programs did not change, and neither did their version.
- **The state that is shown is the real one.** `Helper` (`rsvc-platform`) says that it started only after its first answer, and a thread
  waits for the end of its process, whoever caused it. The engine changes `Own::helper` only on these two events, never on a request.
- **Unlocking and locking are done by the worker of the changes**, one thing at a time. A lock asked during a change waits for its end. Until
  then the app still says "Administrator", because it is so.
- **Locking** closes the pipe. The helper has nothing left to do and ends; the app waits for its process, at most 10 s. If it is still there,
  the app says so and goes on saying "Administrator".
- If an unlocked helper ends by itself, a message says it, and the next change asks for permission as usual.
- If the prompt is refused nothing happens, and no message: the user already knows.

### Creating, editing and deleting tasks

What can be chosen about a task is a `TaskDraft` (`rsvc_core::task_draft`): description, enabled or not, who it runs as, starts, one
program with its arguments and its folder, options. `check` says what is wrong with it, with the same words in the form and in a refusal.

A draft is made from an existing task only if it says exactly what its definition says about these things. Otherwise the task cannot be
edited, and the details say why. The other settings do not prevent an edit: they stay as they are, and the preview names them.

There are two ways, and `Router` (`rsvc-engine`) chooses between them after reading the task again:

| | Who writes it | Permission |
|---|---|---|
| **Ordinary task**: it runs as the user of the app, only while signed in, with normal rights | The app, in the worker that makes the changes | None. If Windows refuses, for example because an administrator owns it, the helper |
| **Task with full rights**: the user with administrator rights, Local System, Local Service, Network Service | The helper | The permission prompt, then a [yes in the window of the helper](security.md#tasks-with-full-rights) |

Both use the same code, `rsvc_core::task_change`: read the task again, work out the plan again, ask if needed, check once more after the
answer, write, read back. What would be refused is refused before the permission prompt.

- **Creating** fails if there is already a task with that name.
- **Editing** changes the text of the present definition only where it differs. What comes out is read again before and after giving it
  to Windows: if anything else was lost, the edit is refused or the previous definition is put back.
- **Deleting** comes after writing a copy of the definition in `%LOCALAPPDATA%\RustyWinAdmin\deleted\`, in a file that Windows can
  import, such as `12 Backup.xml`: the number is that of the change in the history. If the copy cannot be written, nothing is deleted.
  The copies are never removed by the app.

### Files of the user

In `%LOCALAPPDATA%\RustyWinAdmin`, written by the app and never by the helper: the history below, and `event-columns.txt`, the columns of the tab "Event logs", one for each
line with its width. At most 16 KB are read; unknown lines are skipped.

### History and undo

The history is a file with one JSON record per line, in `%LOCALAPPDATA%\RustyWinAdmin\history.jsonl`. Lines are only added: a
change is written before it is made, and again with its result. The last line with the same number counts, and a damaged line does
not hide the others.
The app writes it, not the helper: an elevated process should not write to a folder the user controls.
A record left "pending" by a crash is checked against the real state at the next start. A start type, a task that is enabled or the settings of a task
prove what happened. A service that runs or not proves nothing, and the record says that the result is not known.

| Change | Undo |
|---|---|
| Start type, including delayed start | Restores the previous value |
| Task enabled or disabled | Restores the previous value |
| Service started | Stops it. The services started because it needed them stay as they are |
| Service stopped | Starts it, and the dependents that were running |
| Service restarted, task stopped | Nothing to put back |
| Task created | Deletes it, if nobody changed it in the meantime. Enabling or disabling it does not count |
| Task edited | Writes back the previous values, if nobody changed them in the meantime |
| Ordinary task deleted | Puts back its whole definition, from the history |
| Task with full rights deleted | Makes it again from its draft, only if the draft says everything about it. Otherwise it is not possible, and the preview says so before the deletion |
| Task run | Not possible: what it did stays done. The preview says so |

A task that is put back has no past: Windows forgets its last run and its result when it is deleted.

An undo is a normal change: it goes through the same preview, policy and read-back. It does not overwrite what somebody changed
in the meantime: a start type that is no longer the one we set is left alone, and the app says so.

## Errors

- A failed entry shows its error in its row and in the details. The rest of the list keeps working.
- If the Task Scheduler does not respond, services keep working, and the other way round.
- Error codes are shown with Windows' own message and the numeric code, which can be searched online.
- Logs (not written yet) go to `%LOCALAPPDATA%\RustyWinAdmin\logs`, never include command-line arguments (they can hold
  passwords) and are never sent anywhere.

## Testing

| Level | How |
|---|---|
| `rsvc-core` | Unit tests: filters, plans, policy, undo |
| `rsvc-engine` | Fake sources: slow, failing, denied, entries that appear and disappear |
| `rsvc-services`, `rsvc-tasks` | Read-only tests on the real system, safe on any PC |
| `rsvc-helper` | On an invented PC: changes, failures, slow services, out-of-date and malformed requests, a conversation over a real pipe |
| Real changes | **[Only in a virtual machine](vm-tests.md)**, on services and tasks made for the tests |
| UI | gpui-kit headless tests, then by hand |
