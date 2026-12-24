# Windows APIs

## Measurements

Taken on 2026-12-24 with a small read-only Rust program (`windows` crate 0.101, release build), as a normal
user, on Windows 11 Home build 26300, 6 logical cores, 15.5 GB of memory. The PC was in use, so
single values vary; the orders of magnitude are what matters. To repeat them:

```
cargo run --release -p rsvc-probe
```

### Services

| Operation | Result |
|---|---|
| List all services with state and PID | 289 services in 1.3-2.1 ms |
| Read the configuration of all of them | 0.4-0.9 s in total, about 1.4-3 ms each |
| Access denied | 1 service (`McmSvc`) |
| Description not readable | 3 services: the text they point to is missing |
| Launch-protected | 11 |
| With triggers | 112 |
| Delayed automatic start | 21 |
| Running | 136, in 128 processes |
| Processes shared by several services | 4, hosting 12 services |

So 124 of 136 running services have a process of their own, and their memory can be stated exactly.

### Scheduled tasks

| Operation | Result |
|---|---|
| Connect to the Task Scheduler | 0.01-0.1 s |
| Read everything | 184 tasks in 145 folders, **from 0.4 to 6 s** |
| Walk the folders (`GetFolders` + `GetTasks`) | 0.1-0.6 s |
| Read one property of one task (state, run times, result) | 0.2-3 ms each |
| Read the XML of one task | 0.5-2 ms |
| `GetRunningTasks` | 3-4 tasks in 70-140 ms |
| Disabled / hidden tasks | 29 / 39 |

`Path` is immediate, while the other properties behave like calls to another process. Their cost depends heavily on
what the PC is doing: the same full read took 0.4 s when idle and 4.5-6 s while other programs were being installed.
The services, measured in the same moments, did not change. This is why tasks are loaded in stages.

These figures cover only the tasks a normal user can see. The number seen by an administrator has not been
measured.

## Services

| Purpose | Function | Rights |
|---|---|---|
| List | `EnumServicesStatusExW` | `SC_MANAGER_ENUMERATE_SERVICE` |
| Configuration | `QueryServiceConfigW`, `QueryServiceConfig2W` | `SERVICE_QUERY_CONFIG` |
| Dependents | `EnumDependentServicesW` | `SERVICE_ENUMERATE_DEPENDENTS` |
| Start, stop | `StartServiceW`, `ControlService` | `SERVICE_START`, `SERVICE_STOP` |
| Start type | `ChangeServiceConfigW`, `ChangeServiceConfig2W` | `SERVICE_CHANGE_CONFIG` |

By default a normal local user may list services and read their configuration, but each service can restrict
this further.

Pitfalls:

- `ControlService` fails with `ERROR_DEPENDENT_SERVICES_RUNNING` if dependents are running: stop those first.
- `ControlService` can block for 30 seconds when the service is busy. Never call it from a thread that
  something else is waiting for.
- Launch-protected services reject `ControlService` and `ChangeServiceConfig` from unprotected processes, even
  elevated ones.
- "Automatic" and "Automatic (delayed)" are two separate settings, written with two calls. Read both back.
- A service with triggers can start even when its start type is manual. The UI must say so.
- `svchost.exe` is only the host: the real file is `ServiceDll` in the service's registry key.
- Per-user services have an instance name with a suffix that can change at each sign-in. History must refer to
  the template name. *To be verified in M3.*

## Scheduled tasks

| Purpose | Method |
|---|---|
| Connect | `ITaskService::Connect` |
| Walk | `ITaskFolder::GetFolders`, `GetTasks(TASK_ENUM_HIDDEN)` |
| State | `IRegisteredTask::State`, `LastRunTime`, `LastTaskResult`, `NextRunTime` |
| Definition | `IRegisteredTask::Xml` |
| Changes | `put_Enabled`, `Run`, `Stop` |

Pitfalls:

- Without `TASK_ENUM_HIDDEN`, hidden tasks are missing (39 of 184 here).
- Do not read `Enabled`: `State` already says "disabled", and each property is a slow call.
- COM objects stay inside the worker thread that created them; only plain Rust values leave it.
- Collections start at 1, not 0.
- `LastTaskResult` is not always an error when it is not 0: "still running" and "never run" are also reported
  there. Translate the known codes.
- Exported XML does not contain saved passwords, so a deleted task cannot always be restored. This is one
  reason why deletion is out of scope.
- An action can be a COM object instead of a program: there is no path to show, only a class identifier.

## To be verified

| Question | When |
|---|---|
| Do several COM connections in parallel shorten a slow read? | M1 |
| Which source gives memory and CPU of all processes without elevation? | M2 |
| Cost of checking signatures, including Windows files signed through catalogs | M2 |
| How many more tasks does an administrator see? | M3 |

## Libraries

Versions checked on crates.io on 2026-12-24.

| Crate | Version | License | Use |
|---|---|---|---|
| `windows` | 0.101.0 | MIT or Apache-2.0 | Windows APIs |
| `gpui-kit` | 1.1.0 | Apache-2.0 | Interface; it pins the matching GPUI release (0.3.x) |

## References

- [Service security and access rights](https://learn.microsoft.com/windows/win32/services/service-security-and-access-rights)
- [ControlService](https://learn.microsoft.com/windows/win32/api/winsvc/nf-winsvc-controlservice)
- [Protected services](https://learn.microsoft.com/windows/win32/api/winsvc/ns-winsvc-service_launch_protected_info)
- [ITaskFolder::GetTasks](https://learn.microsoft.com/windows/win32/api/taskschd/nf-taskschd-itaskfolder-gettasks)
