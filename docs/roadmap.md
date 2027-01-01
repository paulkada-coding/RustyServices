# Roadmap

Each milestone ends with something the user can try. The next one starts when the criteria are met.

## M0: Foundations (done)

Results in [m0-results.md](m0-results.md). Launch time and CPU when minimized missed their targets; both depend on GPUI and
were accepted.

- Cargo workspace, lints, formatting, automatic checks.
- Window with a table of 500 invented rows that change twice a second.
- The API measurement program, kept in `tools/probe`.

**Done when** the table scrolls smoothly, memory and idle CPU are within the
[targets](requirements.md#performance-targets), a screen reader reads the rows, and there is no flicker on the
user's monitors. Otherwise decision 5 (GPUI) is reconsidered here, while changing it is cheap.

## M1: Read-only list (done)

Results in [m1-results.md](m1-results.md).

- `rsvc-services`, `rsvc-tasks` and `rsvc-engine` with staged loading.
- Search, filters, sorting, basic details, link to the Windows consoles.

**Done when** every service and task that the Windows consoles show to the same user is in the list, unreadable entries
are reported, the speed targets are met, and the window stays responsive while the sources are slow.

## M2: Understanding (done)

Results in [m2-results.md](m2-results.md).

- Full details: dependencies in both directions, triggers in words, actions, recovery options.
- Origin of each entry and the "Hide Windows" filter.
- Memory and CPU, with shared processes labelled.

**Done when** the memory shown matches Task Manager on a sample, and no third-party entry is hidden by the filter on the
test PCs.

## M3: Changes

1. **Plans and previews (done)**: policy, effects of every change, history file, undo. The app shows the preview and cannot confirm it.
2. **Real changes (done)**: `rsvc-helper`, the pipe, reading the state back, the History view. On since 2026-12-25,
   when the [tests in a virtual machine](vm-tests.md) passed. The [properties of a service](ui.md#properties-of-a-service) were added
   later: start type, account and what happens if it fails. All pass their tests.
   Creating, editing and deleting [tasks](ui.md#new-task-and-edit) was added too, and
   [unlocking](ui.md#the-right-side-of-the-status-bar) the administrator rights from the status bar. All their tests pass.
3. **[Distribution](distribution.md)**: installer in `Program Files` (automatic test passed), code signing (to be chosen).

**Done when**, in a virtual machine, every command and its undo work on the test services and tasks, all hostile requests to
the helper are refused, and closing the app halfway through a change leaves a correct history.

## M4: Replacement of the consoles

`rsvc-launcher` and the two switches (now in the settings) are written, and pass their [automatic test](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51776109123).
On Windows 11, with the permission prompt, `Win+R` and the Start menu, [they pass too](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51780555041).

**Done when**, in a virtual machine, `services.msc` and `taskschd.msc` open the app from Start and from `Win+R`, every other
console in `System32` still opens as before, and turning the options off or uninstalling restores the original association
exactly.

## The next tools

Each of the milestones from M5 on brings a tool of Windows into the app. The rule is the same for all: **at least everything that the
Windows one offers**, reading included ([decisions](decisions.md) 92 to 95, 117). Each comes in two parts, first read-only and then with the changes, and is done only with both.

| Milestone | Compared with | Changes to offer |
|---|---|---|
| M5 | Startup apps in Task Manager and in Settings | Turn on and off, packaged apps too |
| M6 | Event Viewer, and the history in the Task Scheduler | Every log: turn it on and off, its size, its file and what happens when it is full, save it, clear it; start a task when an event happens; views and subscriptions |
| M7 | Windows Defender Firewall with Advanced Security, and the ports in Resource Monitor | Turn a rule on and off, create, edit and delete it; turn the firewall on and off for each kind of network |
| M8 | Device Manager | Turn a device on and off, update its driver, go back to the previous one, uninstall it |
| M9 | Registry Editor | Create, edit, rename and delete keys and values; import; permissions, owner and auditing; hives |

Before the code, each has a design like that of the [startup apps](startup.md), which starts from the complete list of what the Windows tool can
do, says what is offered and why the rest is not, and adds its threats to the [security](security.md) rules. As for every change, the tests are in a
virtual machine.

## M5: Startup apps

The programs that start when the user signs in, in a third tab ([design](startup.md)), in four parts: measurements (done),
a third kind of entry in the code (done), the read-only tab (done), the changes (done: their tests pass).

**Done when** the tab shows the same entries and states as Windows Settings and, in a virtual machine, an entry of any kind turned off here does not start at
the next sign-in, and starts again after the undo.

## M6: Why it failed

What Windows recorded about a service or a task, in its details: when, how many times and in words, instead of a code to look up in the
Event Viewer. And, in a tab, everything that the Event Viewer does, as asked by the user. In seven [parts](events.md#parts): the first, in the details, the second, the tab,
and the third, with views, summary, saved logs and saving, are done and pass their tests in a virtual machine; the fourth, the changes, and the fifth, starting a task when an event happens, are written and pass them on GitHub, not yet on Windows 11 on ordinary PCs; the others are designed. M7 comes after the fifth part, and the last two after M7 ([decision 123](decisions.md)).

- For services, what the service manager writes in the `System` log: did not start, stopped by itself, wrong account.
- For tasks, the history of the Task Scheduler. Windows can keep it turned off: then the details say so, do not say "no errors", and offer
  to turn it on.
- In the details, read only for the selected entry, and never on a timer.
- Clearing a log cannot be undone, and is also a way to hide what was done. So a copy is saved first, without which nothing is cleared, and
  the helper always asks for a yes.
- Starting a task when an event happens needs a new kind of start in the form of the tasks.

**Done when**, in a virtual machine, a service and a task made to fail show the same errors as the Event Viewer, a log that is off or cannot be
read is shown as such, every change in the table above gives the same result as the one made with Windows, and each line of the
[complete list](events.md#what-the-event-viewer-does) has been tried next to the console.

## M7: Who uses the network

The ports on which a service waits for connections, and the rules of the firewall about it, in its details, with a filter for the services that
have any. The [design](network.md) and the measurements are done; the code is not written.

- Says whether a port can be reached from the network or only from this PC. Whether the firewall lets it through is shown only if it can be
  known for certain.
- When several services share a process, the port belongs to the process, unless Windows says which service opened it.
- An edit writes only what differs. A rule that holds something the app does not know is not edited, as for the tasks. The rules set by an
  administrator of a company are only shown.
- The undo of a deletion makes the same rule again.
- Opening the PC to the network, or turning the firewall off, needs a yes in the window of the helper: a program that controls the app must
  not be able to do it by itself.
- First, measure how often Windows can name the service, and without administrator rights.

**Done when** the ports are the same as those of `netstat -abno` on the test PCs, no port is given to a service without being sure and, in a
virtual machine, every change in the table and its undo give the same rules as those made with Windows.

## M8: Devices and drivers

The devices of the PC and the drivers that Windows loads, with file, publisher and state, also to find those left behind by programs that
are no longer there.

- Hidden by default, or in a place of their own: they must not make the list of the services longer. To be decided before starting.
- It is the riskiest: a wrong change can stop the PC from starting, and then the undo of this app cannot run. So it comes last. A device can be
  turned off only if Windows says that it can, and the preview says what would stop working: the screen, the keyboard, the disk, the network.
- Before a driver is uninstalled or replaced, a copy of it is kept.
- A driver runs with more rights than an administrator. Only those that Windows accepts by itself are installed, and the helper asks for a yes.

**Done when** the list is the same as those of Device Manager and `driverquery` on the test PCs and, in a virtual machine, every change in the
table and its undo work, also after a restart.

## M9: The registry

What `regedit` does, in a tab, asked by the user on 2026-12-27 ([decision 180](decisions.md)). The [design](registry.md) and part 1, the tab that
reads, are done; part 2 is written, and the three defects known in [0.2.0](releases/0.2.0.md) are corrected; the print is still to be tried with a printer. In seven [parts](registry.md#parts): the first two only read, and come before the rest of the other milestones ([decision 185](decisions.md)).

- Nothing is read before the tab is opened, and the keys inside a key only when it is opened: here there are 400,000, and one has 26,750.
- A key that Windows refuses is shown as such, never as empty.
- Each change has a preview and a copy of what was there. A key is not deleted if it cannot be copied, unless the user accepts that there is no undo.
- Who can write any value with administrator rights controls the PC. So the helper asks for a yes for every change outside the part of the user, also when unlocked.

**Done when** names, kinds and data are the same as those of `regedit`, a file exported by one is read by the other and, in a virtual machine, every change and
its undo give the same registry as `regedit`, no request is executed without the yes, and each line of the [complete list](registry.md#what-regedit-does) has been
tried next to it.

## Later, if useful

More kinds of starts and several actions for a task, comparison between two moments ("what was added since yesterday?"), translations,
ARM64.

## Left out

Disks, certificates, users and policies: they do not help to understand what starts by itself, what it does or why it failed (the
rule is among the [decisions](decisions.md)). The registry editor was here too, until the user asked for it ([M9](#m9-the-registry)).
