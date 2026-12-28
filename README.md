<img src="assets/rustyservices.svg" alt="The logo of RustyServices: a gear with a clock face" width="96" height="96">

# RustyServices

A native Windows app, written in Rust, to **manage services and scheduled tasks in one window**.
It answers a question Windows splits across two tools (`services.msc` and `taskschd.msc`):
*what starts by itself on this PC, and what is it costing me?* Then it lets you act on the answer: task managers can list the
services, here every change shows its effects first and can be undone.

> **Status: early development (M3).** The app lists the real services and scheduled tasks with their memory, CPU, origin and
> details, and can hide what belongs to Windows. It previews changes, makes them after a
> confirmation, and undoes them ([tests](docs/vm-tests.md)). The first version is 0.1.1: [download](https://github.com/paulkada-coding/RustyServices/releases/latest).

## What it will do

- List services and scheduled tasks together, with instant search and filters.
- Hide what belongs to Windows, so third-party entries stand out.
- Show the memory and CPU used by each service, and say so when a process is shared.
- Preview the effects of a change before making it, and undo it afterwards.
- Create, edit and delete scheduled tasks of the common kinds.
- Optionally open in place of the Windows consoles, without touching any system file.

## Documentation

| Document | Contents |
|---|---|
| [Requirements](docs/requirements.md) | Goals, scope, performance targets |
| [Architecture](docs/architecture.md) | Crates, threads, data model, refresh, changes and undo |
| [User interface](docs/ui.md) | Window layout, states, keyboard |
| [Tests in the virtual machine](docs/vm-tests.md) | How the changes are tested, and with what result |
| [Startup apps](docs/startup.md) | The third tab: what it reads, how it turns the entries on and off, and what is not tested |
| [Why it failed](docs/events.md) | What Windows recorded about a service or a task: what it reads, what it says, and what is not tested |
| [Who uses the network](docs/network.md) | Design: the ports, the connections and the firewall, in a tab and in the details of a service |
| [The registry](docs/registry.md) | What `regedit` does, in a tab: reading is there, changes are only designed |
| [Distribution](docs/distribution.md) | Installer and code signing |
| [Updates](docs/updates.md) | How a version is published, and how the app updates itself |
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
