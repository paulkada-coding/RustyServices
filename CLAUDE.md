# RustyServices

Native Windows app in Rust that shows and, later, manages services and scheduled tasks in one window.
Start from [README.md](README.md); the design is in `docs/`.

Repository: https://github.com/paulkada-coding/RustyServices (public, branch `main`).

**Status:** M2 done ([results](docs/m2-results.md)). M3 in progress: part 1 of 3 done (plans and previews); part 2 (real
changes) written, and the automatic [tests in a virtual machine](docs/vm-tests.md) pass on GitHub Actions (workflow "Real changes");
also from the window, with the account of a service, and on Windows 11 for ARM;
missing are the tests by hand (permission prompt, standard account). Creating, editing and deleting tasks passes
its automatic tests too, and misses those by hand. Until they pass, the confirm button works only with the feature `changes`.
Unlocking the administrator rights from the status bar is written, and its tests have not run yet.
Part 3: [installer](docs/distribution.md) passes its test on GitHub, signature to be chosen. M4 (opening in place
of the Windows consoles) is written; its test, in the workflow "Installer", has not run yet. See
[docs/roadmap.md](docs/roadmap.md). Existing crates: `rsvc-core`, `rsvc-services`, `rsvc-tasks`, `rsvc-platform`, `rsvc-engine`,
`rsvc-helper`, `rsvc-launcher`, `rsvc-app`, `tools/probe`; the others are created when needed.

## Way of working

- Talk to the user in Italian. Everything in the repository is in English.
- The user does not know Rust: explain choices in plain terms and ask only about product decisions.
- Record decisions in `docs/decisions.md` and keep the documents in line with the code.

## Rules

- Never start, stop or reconfigure real services or tasks on the user's PC. Changes are tested only in a virtual machine.
- `unsafe` only in `rsvc-services`, `rsvc-tasks`, `rsvc-platform` and `tools/probe`.
- The UI thread never calls Windows services or COM. The app never runs elevated.
- A failed read is shown as unknown, never as zero or empty.
- Do not put a full read of the scheduled tasks on a short timer: it takes from 0.4 to 6 s.

## Environment

- Rust 1.100, required by GPUI 0.3, is pinned in `rust-toolchain.toml`. Visual Studio Build Tools 2022.
- `cargo` is not on the PATH of Git Bash: use `~/.cargo/bin/cargo`.
- The first build compiles about 800 crates and takes about 11 minutes; run it in the background.
