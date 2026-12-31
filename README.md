# RustyWinAdmin

<img src="docs/images/overview.webp" alt="The five pages of RustyWinAdmin in three dimensions: event logs, scheduled tasks, registry and startup apps stand around the window of the services, in the front">

A native Windows app, written in Rust, to **manage Windows from one window**: services, scheduled tasks, startup apps, event logs and
the registry, which Windows splits across as many tools.
It began with one question: *what starts by itself on this PC, and what is it costing me?* Then it lets you act on the answer: every
change shows its effects first, and most can be undone.

The app never runs as administrator: a separate small program does, only for the changes that need it, after the permission prompt of Windows.

> **Status: early development.** Services, scheduled tasks and startup apps can be read and changed ([tests](docs/vm-tests.md)). The event
> logs and the registry can only be read, for now. The last version is 0.3.0:
> [download](https://github.com/paulkada-coding/RustyWinAdmin/releases/latest). Who has RustyServices, its old name, has to
> [install it by hand](docs/distribution.md#from-rustyservices).

## What it does

- Lists services, scheduled tasks and startup apps, with instant search and filters.
- Hides what belongs to Windows, so third-party entries stand out.
- Shows the memory and CPU used by each service, and says so when a process is shared.
- Previews the effects of a change before making it, and undoes it afterwards.
- Creates, edits and deletes scheduled tasks of the common kinds.
- Says why a service or a task failed, and shows the event logs and the registry.
- Optionally opens in place of the Windows consoles, without touching any system file.

Next: changes to the event logs and to the registry, the network and the firewall, the devices ([roadmap](docs/roadmap.md)).

## A look at it

The services, sorted by the memory they use:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/services-dark.png">
  <img src="docs/images/services-light.png" alt="The tab Services: the services sorted by the memory they use, and on the right the details of the first one">
</picture>

Before a change, what it would do:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/preview-dark.png">
  <img src="docs/images/preview-light.png" alt="The preview before stopping the service Print Spooler: it says that the service will be back after a restart, offers to set it to manual, and says that Windows will ask for permission">
</picture>

The event logs, with the details of an event under the list:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/event-logs-dark.png">
  <img src="docs/images/event-logs-light.png" alt="The tab Event logs: the list of the logs, the events of System, and the message and the values of the selected one">
</picture>

The registry, for now only to read, search, export and print:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/registry-dark.png">
  <img src="docs/images/registry-light.png" alt="The tab Registry: the tree of the keys, the values of CurrentVersion and the details of the key">
</picture>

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

[GPL-3.0-or-later](LICENSE). This is an independent project, not affiliated with Microsoft or with Windows Admin Center.
