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
   Creating, editing and deleting [tasks](ui.md#new-task-and-edit) was added too: its automatic tests pass.
   [Unlocking](ui.md#the-right-side-of-the-status-bar) the administrator rights from the status bar is written, and its tests have not run yet.
3. **[Distribution](distribution.md)**: installer in `Program Files` (automatic test passed), code signing (to be chosen).

**Done when**, in a virtual machine, every command and its undo work on the test services and tasks, all hostile requests to
the helper are refused, and closing the app halfway through a change leaves a correct history.

## M4: Replacement of the consoles

`rsvc-launcher` and the two switches in the `⋯` menu are written, and pass their [automatic test](https://github.com/paulkada-coding/RustyServices/actions/runs/51776109123).
On Windows 11, with the permission prompt, `Win+R` and the Start menu, [they pass too](https://github.com/paulkada-coding/RustyServices/actions/runs/51780555041).

**Done when**, in a virtual machine, `services.msc` and `taskschd.msc` open the app from Start and from `Win+R`, every other
console in `System32` still opens as before, and turning the options off or uninstalling restores the original association
exactly.

## M5: Startup apps

The programs that start when the user signs in, in a third tab ([design](startup.md)), in four parts: measurements (done),
a third kind of entry in the code, the read-only tab, the changes. The last three wait for the branch `task-editor` to be in `main`.

**Done when** the tab shows the same entries and states as Windows Settings and, in a virtual machine, an entry turned off here does not start at
the next sign-in, and starts again after the undo.

## Later, if useful

More kinds of starts and several actions for a task, comparison between two moments ("what was added since yesterday?"), translations,
ARM64. Also the errors of the Windows event log in the details of a service, the network ports that a service listens on, and drivers, only
to be read.
