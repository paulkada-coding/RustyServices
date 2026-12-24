# M1 results

Measured on 2026-12-24 on the same laptop as [M0](m0-results.md), with its 290 services and 184 visible tasks. The PC was not
compiling anything at the time.

## Completeness

`tools/compare.ps1` compares the app's list with `Win32_Service` and `Get-ScheduledTask`, run by the same user.

| | App | Windows | Missing | Extra |
|---|---|---|---|---|
| Services | 290 | 290 | 0 | 0 |
| Tasks | 184 | 184 | 0 | 0 |

The states of the tasks were all the same. Four services differed: three because WMI reports their start type as "Unknown", while
the app and `sc.exe` read it, and one because it was starting between the two reads. One service (`McmSvc`) denies access to its
configuration: it is in the list, marked "Access denied", and counted in the status bar.

## Speed

Three runs, times from the start of `main`.

| What | Target | Result | |
|---|---|---|---|
| Launch to a readable list of services | Under 300 ms | 345-406 ms, in the first frame | **Not met** |
| Launch to all task names | Under 1 s | 375-417 ms | Met |
| Launch to every column filled in | Under 4 s | 375-417 ms | Met |
| Search keystroke to updated list | Under 16 ms | At most 0.1 ms, plus one frame | Met |
| Scrolling | Smooth | 600 frames in 10 s at 60 Hz, 99% drawn within 9 ms (in two runs; 410 frames in the first, cause unknown) | Met |
| CPU with the window open and idle | Under 0.5% | 0.13% | Met |
| CPU when minimized | About 0 | 0.29% | **Not met**, as in M0 |
| Private memory | Under 100 MB | 43 MB | Met |

Both misses come from GPUI, as in M0. The launch spends 288-328 ms preparing GPUI and its components; by the time the window
exists, the services have already been read. These are launches with the program and the tasks already in the memory of the PC: the
first one after switching it on is slower, and reading the tasks can take [seconds](windows-apis.md#scheduled-tasks) when the PC is busy.

## Slow sources

Checked with invented sources in the tests of `rsvc-engine`: a scheduler that never answers leaves the services working and is
reported after 10 s; one that goes down and comes back loses no entry; nothing is read while the window cannot be seen. The UI thread
never waits for a source, so this does not depend on the PC.

## Not checked yet

- Narrator. The accessibility tree has the table, its cells, the buttons with their counts, the details and the status bar.
- The light theme, and what an administrator sees.

## How to repeat

```
cargo run --release -p rsvc-app --features bench -- --bench results.txt

cargo build --release -p rsvc-app
powershell -ExecutionPolicy Bypass -File tools\measure.ps1

cargo build -p rsvc-probe
powershell -ExecutionPolicy Bypass -File tools\compare.ps1
```
