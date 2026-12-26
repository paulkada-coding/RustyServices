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

Several connections, each in its own thread, opening every task by path and reading its columns and XML (four
rounds, no failed read; in each round the single connection came first, so it also paid for whatever was not yet in memory):

| Connections | Time for 184 tasks |
|---|---|
| 1 | 180-1230 ms |
| 2 | 116-205 ms |
| 4 | 76-123 ms |

The app uses three: one is busy with the names at first, the other two fill in the columns meanwhile.

`Path` is immediate, while the other properties behave like calls to another process. Their cost depends heavily on
what the PC is doing: the same full read took 0.4 s when idle and 4.5-6 s while other programs were being installed.
The services, measured in the same moments, did not change. This is why tasks are loaded in stages.

These figures cover only the tasks a normal user can see. The number seen by an administrator has not been
measured.

### Processes and signatures

| Operation | Result |
|---|---|
| Memory and CPU times of all processes, in one call | 1.7-2 ms |
| Origin of 473 entries, about 350 different files, not read recently | 6.8 s, at most 0.8 s for one |
| The same, with the files already in memory | 2.3 s |
| The same, in the app, just after a new version was compiled | 13.6 s |

The programs that start at sign-in are measured in [their design](startup.md#measurements).

## Services

| Purpose | Function | Rights |
|---|---|---|
| List | `EnumServicesStatusExW` | `SC_MANAGER_ENUMERATE_SERVICE` |
| Configuration | `QueryServiceConfigW`, `QueryServiceConfig2W` | `SERVICE_QUERY_CONFIG` |
| Dependents | `EnumDependentServicesW` | `SERVICE_ENUMERATE_DEPENDENTS` |
| Start, stop | `StartServiceW`, `ControlService` | `SERVICE_START`, `SERVICE_STOP` |
| Start type | `ChangeServiceConfigW`, `ChangeServiceConfig2W` | `SERVICE_CHANGE_CONFIG` |

`ChangeServiceConfigW` leaves the delayed start as it is, so the app removes it before leaving "automatic (delayed)" and sets it after
going there. Every passage from one start type to another works ([tests](vm-tests.md)).

By default a normal local user may list services and read their configuration, but each service can restrict
this further.

Pitfalls:

- WMI (`Win32_Service`) reports the start type of some services as "Unknown"; `QueryServiceConfigW` reads it.
- A stopped service keeps the error that stopped it. 1077, "never started", is not an error; with 1066 the number is in another
  field and was chosen by the service.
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

### Services for each user

Windows makes a copy of some services for each user who signs in, such as `AarSvc_ac749f` from `AarSvc`.

- The copy says that it needs nothing. Its needs are only in the template, which is not in the list but can be opened by name.
- If the template needs another template, the copy needs the copy for the same user.

### Dependents

`EnumDependentServices` gives a normal user no answer for 14 services of Windows, such as `BFE` (access denied), and also names
templates and drivers. The app works out the dependents from the configurations instead. `tools/compare.ps1` finds the same ones as
Windows for all the others, except `McmSvc`, whose configuration cannot be read.

A driver can need a service too (`applockerfltr` needs `AppIDSvc`). The app does not see it: the helper will have to ask Windows again.

## Scheduled tasks

| Purpose | Method |
|---|---|
| Connect | `ITaskService::Connect` |
| Walk | `ITaskFolder::GetFolders`, `GetTasks(TASK_ENUM_HIDDEN)` |
| State | `IRegisteredTask::State`, `LastRunTime`, `LastTaskResult`, `NextRunTime` |
| Definition | `IRegisteredTask::Xml` |
| Changes | `put_Enabled`, `Run`, `Stop` |
| Create, edit, put back | `ITaskFolder::RegisterTask` with the XML, and `TASK_CREATE` or `TASK_UPDATE` |
| Delete | `ITaskFolder::DeleteTask` |
| Who can do what with a task | `IRegisteredTask::GetSecurityDescriptor`, `SetSecurityDescriptor` |

Pitfalls:

- Without `TASK_ENUM_HIDDEN`, hidden tasks are missing (39 of 184 here).
- Do not read `Enabled`: `State` already says "disabled", and each property is a slow call.
- COM objects stay inside the worker thread that created them; only plain Rust values leave it.
- Collections start at 1, not 0.
- `LastTaskResult` is not always an error when it is not 0: "still running" and "never run" are also reported
  there. Translate the known codes.
- Exported XML does not contain saved passwords, so a deleted task cannot always be restored. This is why the app
  neither edits such a task nor promises an undo after deleting it.
- A code up to 0xFFFF is chosen by the program that ran: Windows' text for the same number would mislead.
- Tasks with `MaintenanceSettings` are started by the automatic maintenance of Windows even without triggers: 42 have nothing else.
- Half of the triggers (98 of 196) are of an undocumented kind, `WnfStateChangeTrigger`: a signal internal to Windows.
- 118 descriptions are references such as `$(@%SystemRoot%\system32\a.dll,-1)`, resolved with `SHLoadIndirectString`. 8 of them
  point to a missing text and are shown as they are. Whoever creates the task chooses the path, so one on the network is
  [never opened](security.md#reading).
- "Never run" arrives as a date of 1899 or 1999.
- An action can be a COM object instead of a program: there is no path to show, only a class identifier.

### What a normal user can do

From the documentation of Microsoft (links at the end). "Normal" means a program without administrator rights, also of an administrator
who has not accepted a permission prompt.

| Task | Normal user | Administrator |
|---|---|---|
| Runs as the same user, only while signed in | Allowed, without a password | Allowed |
| The same, with the highest rights | Refused | Allowed |
| Runs as Local System, Local Service, Network Service or a group | Refused | Allowed |
| Runs as another user | Only with the password | Only with the password, unless it runs only while that user is signed in |
| Starts at the sign-in of the same user | Allowed | Allowed |
| Starts at the sign-in of anybody or of another user | Refused | Allowed |
| Starts at the startup of the PC | Refused | Allowed |

The two ways in which this app writes the tasks follow this table ([decision 68](decisions.md)). A test tries it on a virtual machine,
[as a normal user](vm-tests.md#automatic-tests).

Read on the PC on 2026-12-25, without changing anything:

- Every user can create tasks in the root folder, and gets full control of those that they create. In `\Microsoft\` and
  `\Microsoft\Windows\` a normal user can only read.
- So a task with full rights needs permissions of its own (the `sddl` argument): otherwise any program of the user who created it could
  rewrite it. With `TASK_DONT_ADD_PRINCIPAL_ACE` Windows does not add the account that runs it to those who can read it.
- 175 of 184 visible tasks are in `\Microsoft\Windows\`: the other 9 are those that this app could edit or delete, if their settings allow it.

### The definition of a task

- Windows does not give back the text that it received. The parts are in an order of its own, and a value equal to the usual one is
  left out. So what is missing has the usual value.
- The usual values are not always those that a person would choose:

| Element | If it is missing |
|---|---|
| `DisallowStartIfOnBatteries`, `StopIfGoingOnBatteries` | `true`: on battery the task does not start, and stops |
| `StartWhenAvailable` | `false`: if the PC was off at the right time, that run is lost |
| `ExecutionTimeLimit` | 3 days. No limit is written `PT0S` |
| `MultipleInstancesPolicy` | `IgnoreNew`: if it is already running, it does not start again |

- `IdleSettings` is in every definition, also if nobody wrote it. It has an effect only if the task waits for the PC to be idle.
- With `TASK_UPDATE` and no `sddl` the permissions stay as they are. With `TASK_CREATE` they come from the folder,
  together with those in the `SecurityDescriptor` of the definition, if there is one.
- A time with a zone comes back as the same instant in the zone of the PC: `09:30:00+05:30` becomes `05:00:00+01:00` in Italy. Without a
  zone it stays as it is.
- Who can read a task can also start it, if it runs as them. For a task of Local System a normal user is refused.
- Whether a definition is accepted is known only by registering it: `TASK_VALIDATE_ONLY` checks the text, not the rights.
- The order of the elements in a trigger matters: first what is common to all the kinds, then what belongs to one.

## Processes

`NtQuerySystemInformation(SystemProcessInformation)` gives a normal user the memory and the CPU times of every process, including those
that cannot be opened. The private working set and the times are in the part of the structure that the public headers call "reserved".

- Task Manager shows the private working set. The plain working set also counts memory shared with other programs.
- A process number is used again after the process ends: CPU times are compared only if the start time is the same.

## Logs

`EvtQuery`, `EvtNext` and `EvtRender` read them, `EvtFormatMessage` gives the sentence that the Event Viewer shows, and `EvtGetChannelConfigProperty` says
whether a log is on. None needs administrator rights, except for `Security`. [Measurements](events.md#measurements).

- The history of the tasks is turned off on the reference PC. Asked for its events, Windows answers that there are none, without an error: whether it is on has to be asked apart.
- A question can have at most 20 conditions according to the documentation. Here 23 are accepted, and with 24 it is refused.
- Texts are compared without distinguishing upper and lower case.
- An error is written as `%%1053`, and can also be larger than 0xFFFF. `%%0` is no error.
- The event 201 of the tasks has the number with which a program ended, wrapped in an `HRESULT`: 3 is written 0x80070003. Negative numbers are not wrapped.
- The event of a crash can be written before or after the one of the service that it ended.

## Signatures

`WinVerifyTrust` checks the signature inside a file. Most files of Windows have none: their fingerprint is in a signed catalog, found
with the `CryptCATAdmin` functions.

- "Microsoft Windows" in a certificate is only a name. What counts is the root (`CERT_CHAIN_POLICY_MICROSOFT_ROOT`) and the permitted
  use `1.3.6.1.4.1.311.10.3.6`, reserved to the parts of Windows.
- Microsoft also signs drivers made by others, with the use `1.3.6.1.4.1.311.10.3.5`: they are not its products.
- `lmhosts` and `nsi` let everybody read their configuration but not the registry key with the name of their DLL.
- Some components are registered with an `AppID` that points to a service instead of a file.

## To be verified

| Question | When |
|---|---|
| How many more tasks does an administrator see? Without the rights not even their number can be read: Windows leaves them out of the lists without an error, and the registry key with all of them is closed | M3 |
| If `Duration` is missing in a repetition, does it last forever, as this app says, or one day, as MS-TSCH seems to say? | M3 |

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
- [ITaskFolder::RegisterTask](https://learn.microsoft.com/windows/win32/api/taskschd/nf-taskschd-itaskfolder-registertask)
- [Security contexts for tasks](https://learn.microsoft.com/windows/win32/taskschd/security-contexts-for-running-tasks)
- [MS-TSCH, task registration security checks](https://learn.microsoft.com/openspecs/windows_protocols/ms-tsch/d90eccec-83e9-450c-b144-17633c47be9a)
- [MS-TSCH, SchRpcRegisterTask](https://learn.microsoft.com/openspecs/windows_protocols/ms-tsch/849c131a-64e4-46ef-b015-9d4c599c5167)
- [Settings of a task and their usual values](https://learn.microsoft.com/windows/win32/taskschd/taskschedulerschema-settings-tasktype-element)
