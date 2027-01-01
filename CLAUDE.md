# RustyWinAdmin

Native Windows app in Rust that brings the tools of Computer Management in one window: services, scheduled tasks, startup apps, event logs, registry.
Called RustyServices up to 0.2.0 ([decision 229](docs/decisions.md)); the crates keep the prefix `rsvc`.
Start from [README.md](README.md); the design is in `docs/`.

Repository: https://github.com/paulkada-coding/RustyWinAdmin (public, branch `main`).

**Status:** M2 done ([results](docs/m2-results.md)). M3 in progress: parts 1 (plans and previews) and 2 (real
changes) of 3 done: the automatic [tests in a virtual machine](docs/vm-tests.md) pass on GitHub Actions (workflow "Real changes");
also from the window, with the account of a service, and on Windows 11 for ARM;
the tests by hand (permission prompt, standard account) pass too, done by scripts on Windows 11 (workflow "Windows 11 in a virtual machine").
The confirm button is on (feature `changes`, now default): before `main` the light checks are enough (format, clippy, `cargo test`); before a release everything has to pass "Real changes" and the tests on Windows 11, complete ([decision 240](docs/decisions.md)).
Creating, editing and deleting tasks, and unlocking the administrator rights from the status bar, pass all of them.
Part 3: [installer](docs/distribution.md) passes its test on GitHub, signature to be chosen. [Updates](docs/updates.md) pass their tests in both workflows; the last release is 0.3.0, made only by the workflow "Release". M4 (opening in place
of the Windows consoles) is written and passes its tests, in the workflows "Installer" and "Windows 11 in a virtual machine".
M5 ([startup apps](docs/startup.md)) done: the tab, with turning on and off, passes its tests in both workflows.
M6 ([why it failed](docs/events.md)): its first part, in the details, is done and passes its tests in both workflows. The second and the third part, the tab
"Event logs", with views, summary, saved logs and saving, are done and pass their [own tests](docs/events.md#tests) in both workflows too. The fourth (changes to the logs) and the fifth (starting a task with an event) are written,
but did not pass their first tests in a virtual machine: what was found is corrected and has to run again. No release before they pass. The other parts, and M7 ([who uses the network](docs/network.md)), are only designed.
M9 ([the registry](docs/registry.md)): parts 1 and 2 of 7, all the reading, are written and were looked at in the app; the three defects of 0.2.0 are
corrected, and the print is still to be tried with a printer. See
[docs/roadmap.md](docs/roadmap.md). Existing crates: `rsvc-core`, `rsvc-services`, `rsvc-tasks`, `rsvc-startup`, `rsvc-events`, `rsvc-platform`, `rsvc-engine`,
`rsvc-helper`, `rsvc-launcher`, `rsvc-app`, `tools/probe`; the others are created when needed.

## Way of working

- Talk to the user in Italian. Everything in the repository is in English.
- The user does not know Rust: explain choices in plain terms and ask only about product decisions.
- Record decisions in `docs/decisions.md` and keep the documents in line with the code.

## Rules

- Never start, stop or reconfigure real services or tasks on the user's PC. Changes are tested only in a virtual machine.
- `unsafe` only in `rsvc-services`, `rsvc-tasks`, `rsvc-platform` and `tools/probe`.
- The UI thread never calls Windows services or COM. The app never runs elevated.
- A tool of Windows brought into the app offers at least everything that the Windows one offers, reading included, without exceptions (decisions 92 to 95, 117).
- A failed read is shown as unknown, never as zero or empty.
- Do not put a full read of the scheduled tasks on a short timer: it takes from 0.4 to 6 s.

## Environment

- Rust 1.100, required by GPUI 0.3, is pinned in `rust-toolchain.toml`. Visual Studio Build Tools 2022.
- `cargo` is not on the PATH of Git Bash: use `~/.cargo/bin/cargo`.
- The first build compiles about 800 crates and takes about 11 minutes; run it in the background.
- Each folder has its own `target`, from 3 GB up, and Cargo never deletes the old files: remove a worktree when its branch is in `main`, and
  `target` when it goes over 20 GB.
