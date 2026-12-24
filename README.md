# RustyServices

A native Windows app, written in Rust, that shows **services and scheduled tasks in one window**.
It answers a question Windows splits across two tools (`services.msc` and `taskschd.msc`):
*what starts by itself on this PC, and what is it costing me?*

> **Status: early development (M2).** The app lists the real services and scheduled tasks with their memory, CPU, origin and
> details, and can hide what belongs to Windows. It can preview a change, but cannot change anything yet. There is nothing to download.

## What it will do

- List services and scheduled tasks together, with instant search and filters.
- Hide what belongs to Windows, so third-party entries stand out.
- Show the memory and CPU used by each service, and say so when a process is shared.
- Preview the effects of a change before making it, and undo it afterwards.
- Optionally open in place of the Windows consoles, without touching any system file.

## Documentation

| Document | Contents |
|---|---|
| [Requirements](docs/requirements.md) | Goals, scope, performance targets |
| [Architecture](docs/architecture.md) | Crates, threads, data model, refresh, changes and undo |
| [User interface](docs/ui.md) | Window layout, states, keyboard |
| [Tests in the virtual machine](docs/vm-tests.md) | How the changes are tested, and with what result |
| [Security](docs/security.md) | Elevation, helper process, protected services |
| [Windows APIs](docs/windows-apis.md) | APIs used, measured costs, known pitfalls |
| [Decisions](docs/decisions.md) | What was decided and why, open questions |
| [Roadmap](docs/roadmap.md) | Milestones and their acceptance criteria |
| Results of [M0](docs/m0-results.md), [M1](docs/m1-results.md) and [M2](docs/m2-results.md) | Measured speed, memory, CPU and correctness |

## Building

You need [Rust](https://rustup.rs) (the right version is installed automatically) and the Visual Studio Build Tools with the
C++ workload. The first build takes about ten minutes.

```
cargo run --release -p rsvc-app
cargo test --workspace
```

## License

[GPL-3.0-or-later](LICENSE). This is an independent project, not affiliated with Microsoft.
