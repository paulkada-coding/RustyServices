# M2 results

Measured on 2026-12-24 on the same laptop as [M1](m1-results.md), with 290 services and 184 visible tasks.

## Correctness

`tools/compare.ps1` compares what the app shows with what Windows tells the same user by other means.

| What | Compared with | Result |
|---|---|---|
| Entries | `Win32_Service`, `Get-ScheduledTask` | 290 and 184, none missing, none extra |
| What a service needs | `Get-Service` | 289 of 289 the same; `McmSvc` denies access |
| What a task does | `Get-ScheduledTask` | 184 of 184 the same |
| Memory of a process | The counter "Working Set - Private", the one of Task Manager | 260 of 268 identical, 267 within 1 MB or 5% |
| Files of the entries called "Windows" | `Get-AuthenticodeSignature` | 343 of 343 are signed as parts of Windows |

The process that differed was the PowerShell that made the comparison, busy between the two reads. Task Manager itself was not opened.

## Origin

| Origin | Entries |
|---|---|
| Windows, hidden by the filter | 419 |
| Third party | 26 |
| Microsoft, but not part of Windows | 10 |
| Known only as "runs something through" another program | 9 |
| Not known, because something could not be read | 7 |
| Without a valid signature | 2 |

With the filter on, 55 entries stay: those not called Windows, plus `McmSvc`, whose configuration cannot be read. The services outside
the Windows folder and the tasks outside `\Microsoft\` were also checked by hand: none of the third-party ones is hidden. A few parts of
Windows stay visible, such as the .NET maintenance tasks; that is the [safe side](decisions.md) of the choice.

This was checked on one PC only.

## Speed

Three runs, times from the start of `main`.

| What | Target | Result | |
|---|---|---|---|
| Launch to a readable list of services | Under 300 ms | 339-425 ms, in the first frame | **Not met**, as in M1 |
| Launch to all task names | Under 1 s | 347-437 ms | Met |
| Launch to every column filled in | Under 4 s | 362-437 ms; the CPU column needs a second reading, 2 s later | Met |
| Launch to every origin known | None | 2.4-2.5 s; 13.6 s in the first run, with the files not yet in memory | |
| Search keystroke to updated list | Under 16 ms | At most 0.3 ms, plus one frame | Met |
| Scrolling | Smooth | 580-600 frames in 10 s at 60 Hz; one pause of 0.3 s, in the first run while files were being checked | Met |
| CPU with the window open and idle | Under 0.5% | 0.13-0.26%, after the first seconds | Met |
| CPU when minimized | About 0 | 0.03% and 0.26% in two readings; it was 0.29% in M1 | **Not met** always; the reason is not known |
| Private memory | Under 100 MB | 50 MB | Met |

Until its origin is known an entry stays in the list, so with "Hide Windows" on the list gets shorter during the first seconds.

## Not checked yet

- Narrator, the light theme, and what an administrator sees.
- The triggers and the recovery options in words were checked with invented data and a few real services, not one by one.

## How to repeat

```
cargo run --release -p rsvc-app --features bench -- --bench results.txt

cargo build --release -p rsvc-app
powershell -ExecutionPolicy Bypass -File tools\measure.ps1

cargo build -p rsvc-probe
powershell -ExecutionPolicy Bypass -File tools\compare.ps1
target\debug\rsvc-probe.exe --origins
```
