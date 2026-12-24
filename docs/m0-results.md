# M0 results

Measured on 2026-12-24 on the development laptop: 6 logical cores, Intel integrated graphics, 1920x1200 at 60 Hz,
Windows 11 build 26300. The app shows 500 invented rows; about one in five changes twice a second.

| What | Target | Result | |
|---|---|---|---|
| Scrolling | Smooth | 600 frames in 10 s at 60 Hz; 95% of them within 18.7 ms, the worst after 21 ms | Met |
| Drawing a frame | Under 16 ms | Median 1.7-2.4 ms, 99% under 5 ms; the first one takes 26-47 ms | Met, except the first |
| Private memory | Under 100 MB | 37 MB | Met |
| CPU with the window open | Under 0.5% | 0.26% | Met |
| CPU when minimized | About 0 | 0.2-0.4% | **Not met** |
| Launch to the first frame | Under 300 ms | About 650 ms; 1.5 s the very first time | **Not met** |
| Screen reader | Reads the rows | Table, rows, cells and buttons are exposed with their names. Not yet tried with Narrator | Partly checked |
| No flicker on the user's monitors | None | None seen by the user | Met |

## What is not met

**CPU when minimized.** Our refresh stops: its threads use no CPU. What remains is GPUI, whose `VSyncProvider` thread wakes
every window at each refresh of the monitor, even a minimized one. The cost should grow with the refresh rate. It is not
worth maintaining a modified GPUI for this; to be reported to the project, and measured on a faster monitor.

**Launch.** Of 647 ms, GPUI takes 326 to start, `gpui-kit` takes 190 to prepare its components, and our window and first frame
take 131. The first two are outside our code. In M1 the services will be read while GPUI starts, so the first
frame already shows them.

## How to repeat

```
cargo run --release -p rsvc-app --features bench -- --bench results.txt

cargo build --release -p rsvc-app
powershell -ExecutionPolicy Bypass -File tools\measure.ps1
```

The first command measures frames and launch, the script measures memory, CPU and accessibility. Use the build without `bench` for
the second: the frame profiler has a cost of its own.
