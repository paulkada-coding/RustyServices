# Requirements

## Users

1. **Curious or annoyed PC owner**: wants to know what runs in the background and switch off what
   is not needed, without breaking Windows.
2. **Developer or administrator**: restarts services often, looks for the task that failed last night.

## Goals

| ID | Requirement | Milestone |
|---|---|---|
| R1 | Services and tasks in one window, each kind in its own tab | M1 |
| R2 | Search as you type on name, display name, path and description | M1 |
| R3 | Filters: running, starts automatically, failed last run, disabled | M1 |
| R4 | Entries that could not be read are shown as such, never silently dropped | M1 |
| R5 | Filter that hides Windows components, based on file signatures | M2 |
| R6 | Details: dependencies, triggers, actions, account, recovery options | M2 |
| R7 | Memory and CPU per service; shared processes are labelled as shared | M2 |
| R8 | Start, stop, restart a service; change its start type, its account and what happens if it fails | M3 |
| R9 | Enable, disable, run and stop a task | M3 |
| R10 | Preview before every change, history and undo after it | M3 |
| R11 | Optional replacement of `services.msc` and `taskschd.msc`, each with its own switch, reversible | M4 |
| R12 | "Open the Windows version" is always available | M1 |
| R13 | Create, edit and delete a task: its starts, one program, its options | M3 |
| R14 | Give the administrator permission once for many changes, and take it back, without restarting the app | M3 |
| R15 | Show what the app itself uses | M3 |
| R16 | A tool of Windows brought into the app offers at least everything that the Windows one offers, reading included | M5 and later |
| R17 | The app finds its new versions, and installs them after a yes. None is published before its tests pass | M3 |

## Out of scope for the first release

- Creating or deleting services, and changing their executable.
- For tasks, what needs more than one program, a saved password or another user, and the starts that are not a time, a sign-in or the
  startup, such as an event or an idle PC. The Windows console can do it, and is one click away.
- Creating, editing or deleting the tasks of Windows, those in `\Microsoft\Windows\`.
- Kernel and file-system drivers.
- Remote computers.
- "Optimize my PC" buttons or automatic advice to disable things.

Services are left out because a mistake there is hard or impossible to undo. For the tasks of the second line the app could not
promise an undo, because Windows does not give a password back.

## Performance targets

Targets to be verified, not results. The reference PC is the one measured in
[windows-apis.md](windows-apis.md): 289 services and 184 visible tasks.

| What | Target |
|---|---|
| Launch to a readable list of services | under 300 ms |
| Launch to all task names | under 1 s |
| Launch to every column filled in | under 4 s |
| Search keystroke to updated list | under 16 ms |
| Longest block of the UI thread | under 16 ms |
| CPU with the window open and idle | under 0.5% |
| CPU when minimized | about 0: no polling |
| Private memory | under 100 MB |

## Platform

- Windows 11, x64. ARM64 later, if there is demand.
- Works without administrator rights for everything that only reads.
- No service of its own and nothing left running after the window is closed.
- No telemetry and no network access, except the search for [new versions](updates.md), which can be turned off.
