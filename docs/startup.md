# Startup apps

Design of milestone [M5](roadmap.md#m5-startup-apps). The tab is written, read-only; the changes are not.
When a part is done, what it says moves to
the document it belongs to, and here only a link remains.

## Why

The app answers "what starts by itself on this PC?", but today it leaves out the programs that start when the user signs in. Windows shows
them in Task Manager and in Settings, without the command they run, without saying who really made them, and without an undo.

A third tab, **Startup apps**, lists them, says who made them, and turns them off and on with the preview, history and undo of the
other changes.

## What is listed

| Place | Applies to | In the first version |
|---|---|---|
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | The user | Listed, can be changed |
| `HKLM\...\Run`, and the one of 32-bit programs in `WOW6432Node` | Every user | Listed, can be changed |
| Startup folder of the user | The user | Listed, can be changed |
| Startup folder of all users | Every user | Listed, can be changed |
| Store apps and other packaged apps | The user | Listed, can be changed ([once proved](#packaged-apps)) |
| `RunOnce`, of the user and of the PC | Once, at the next sign-in | Listed only |
| `Policies\Explorer\Run`, of the user and of the PC | Set by an administrator | Listed only |

- `desktop.ini` in the folders is not an entry.
- `HKCU\Software` has no separate copy for 32-bit programs, so it is read once.
- Scheduled tasks that run at sign-in and automatic services are **not** repeated here: they have their tabs. The status bar says how many
  tasks start at sign-in, and choosing that text opens them (20 on the reference PC, more than the enabled startup apps).
- Out of scope: the other places where a program can hide, such as `Winlogon`, `AppInit_DLLs`, Active Setup or browser extensions.
  They are for finding malware, which is the work of [Autoruns](https://learn.microsoft.com/sysinternals/downloads/autoruns). The
  tab must not suggest that the list is complete in that sense.

## How Windows stores "off"

Task Manager and Settings do not remove an entry that is turned off. They write a value with the same name under
`...\CurrentVersion\Explorer\StartupApproved`:

| Entry | Value in |
|---|---|
| `Run` of the user | `HKCU`, `Run` |
| Startup folder of the user | `HKCU`, `StartupFolder`, with the name of the file |
| `Run` of the PC, 64 and 32 bit | `HKLM`, `Run` and `Run32` |
| Startup folder of all users | `HKLM`, `StartupFolder` |

**Microsoft does not document this value.** What follows comes from other projects
([1](https://github.com/tekikaito/tmop/pull/136), [2](https://github.com/haxllo/nex/pull/452)) and from the reference PC:

- It is 12 bytes: a number of 4, then the time when the entry was turned off, or zeros.
- The entry is **off when the lowest bit of the first byte is 1**. The usual description, "`02` is on and `03` is off", is not enough:
  Settings is said to write `00`/`01`, and `04`/`05` for the PC. On the reference PC there are `01`, `03` and `04`.
- Without a value the entry is on.
- A value can remain after its entry is gone (2 on the reference PC). These are ignored.

Checked on the reference PC on 2026-12-25, by looking at which programs were running: the three entries with `01` or `03` were not, three
of the four entries of the user without a value were. The fourth is an updater, which may close by itself. One case is not explained: the
icon of Windows Security has `04`, so it should be on, but its program was not running. Explorer was not running either at that moment, so
this says little. The rule is likely and not proved: the proof is a [test](#tests) that signs in, also with `04` and `05`.

Rules for the app:

1. A value of another length or type, or with a first byte above `07`, is **unknown**: it is shown as such and cannot be changed.
2. To turn off, the app writes `03 00 00 00` and the present time; to turn on, `02` and zeros, as Task Manager does.
3. The entry itself (command or file) is never touched.

If a future Windows changes the format, rule 1 makes the app say "not known" instead of guessing.

### Packaged apps

What they start is declared in the manifest of the package (`windows.startupTask`), and the state is one of the documented
[`StartupTaskState`](https://learn.microsoft.com/uwp/api/windows.applicationmodel.startuptaskstate): off, off by the user, on, off
by policy, on by policy. But the documented functions work only for the app that calls them. For the others the state is in the registry
(`...\AppModel\SystemAppData\<package>\<task>`, value `State`), and this is not documented either.

**The list comes from the manifests, not from the registry.** A state can remain after a new version of the app no longer declares
anything: on the reference PC there is one, marked as on, that starts nothing. It would be wrong to show it. If an entry is declared but has
no state, its state is not known. A package whose manifest cannot be read (1 here, a part of Windows) is counted among what could not be read.

Task Manager and Settings turn these entries off and on, so the app does it too, with rules of its own:

1. Only the value `State` of an entry that the manifest declares is written: "off by the user" to turn off, "on" to turn on. When turning off, also
   `LastDisabledTime`, the present time in seconds from 1970, which Windows keeps next to it. Nothing else is created: an
   entry without a state cannot be changed.
2. "Off by policy", "on by policy" and any number that is not known are only shown.
3. It is offered only after a [test](#tests) proves that Windows obeys, and that Settings and Task Manager show the same. If it does not, the action
   stays "Open Windows Settings", at the [documented address](https://learn.microsoft.com/windows/apps/develop/launch/launch-settings)
   `ms-settings:startupapps`, and the app says why.

### Policies

An administrator can make Windows ignore the `Run` keys
([`DisableCurrentUserRun`, `DisableLocalMachineRun`](https://learn.microsoft.com/windows/client-management/mdm/policy-csp-admx-logon), and the
same for `RunOnce`). The entries are then shown as "Off, by policy" and cannot be changed.

## Measurements

Reference PC, 2026-12-25, as a normal user, release build. To repeat them: `cargo run --release -p rsvc-probe -- --startup`.

| What | Result |
|---|---|
| Entries in the `Run` keys and in the folders | 10: 7 of the user, 2 of the PC, 1 file. 3 are off |
| `RunOnce` | 1 |
| Entries of packaged apps | 8, of which 2 on |
| **Total** | **19**: 10 on, 9 off |
| Registry and folders | 4-10 ms the first time, 1-3 ms after; 45 ms once |
| Everything | 80-250 ms the first time, 45-180 ms after |
| Listing the packages | 143 in 4-11 ms |
| Reading all their manifests | 200 ms the first time, 11-43 ms after |
| Name and signature of the 8 that start something | 20-180 ms |

"The first time" is the first in a new process, a few minutes after the same files had been read. Right after the PC starts it will be slower: this
has not been measured.

The 10 entries of registry and folders are the same that Windows gives with `Win32_StartupCommand`, which does not say which are off. The
packages are as many as those listed by PowerShell. Both targets are met: 50 ms for registry and folders, 1 s for everything.

## The tab

```text
┌───────────────────────────────────────────────────────────────────────────────────┐
│  Services 289   Scheduled tasks 184   Startup apps 19                             │
│                                       ‾‾‾‾‾‾‾‾‾‾‾‾                                │
├──────────────┬────────────────────────────────────────────────┬───────────────────┤
│ Automatic 10 │ Name              State   Starts      For      │ Example Chat      │
│ Disabled   9 │ ✓ Example Chat    On      At sign-in  You      │ Startup app, on   │
│ File missing │ ⊘ Example Sync    Off     At sign-in  You      │ [⊘]               │
│              │ ✓ Example Audio   On      At sign-in  Everyone │                   │
│              │ ✓ Example Setup   On      Once        Everyone │ Runs: C:\...      │
│              │                                                │ Made by: Example  │
│ History      │                                                │ Written in: ...   │
└──────────────┴────────────────────────────────────────────────┴───────────────────┘
```

- **Columns**: name, state, starts, for whom, made by. No Memory or CPU: many entries start a program that opens another one and closes, so
  the number would often be wrong.
- **States**: On, Off, Off by policy, Unknown. "On" is a new state with a symbol of its own: "Ready" and "Running" would say something else.
- **Filters**: Automatic (it is on), Disabled (it is off), and **File missing**, for entries whose program does not exist any more. "Running" and
  "Failed" are not shown in this tab, because Windows does not say it.
- **Name**: the one of the value or of the file, as Windows writes it. For a packaged app, the one it declares.
- **Details**: the complete command, the program and its arguments, who made it and the file that says so, where the entry is written, since
  when it is off.
- **Views**: groups and list as in the other tabs; in the tree, the entries are under the place where they are written.
- **Actions**: turn off or on, open the folder of the file, copy the name, open Windows Settings. The right button has the same ones.
- `Ctrl+3` opens the tab. Search covers the three tabs, and each says how many entries match.

There is no Windows console to open in place of, so M4 does not change.

## Changes

One new command:

```rust
SetStartup { id: StartupId, runs: Option<Arc<str>>, from: bool, to: bool }
```

`runs` is the command or the file that the user saw, or nothing if it could not be read: then the preview says so. As for the other changes, if `runs` or `from` is no longer what the PC says, nothing is
done.

| Entry | Who writes | Permission |
|---|---|---|
| Of the user, packaged apps too | The app | None |
| Of every user | `rsvc-helper` | The permission prompt |

An entry of the user is **never** sent to the helper: on a standard account the prompt is answered by another person, and `HKCU` in the
helper would be theirs. The app already chooses between the two ways for the tasks (`Router`): this is a second case of
the same choice, not another mechanism.

**The preview says**:

- that it takes effect at the next sign-in, and does not close the program if it is open;
- that an entry of every user changes for all the people who use the PC;
- when turning on, what will run, and a warning if the file is missing or is not signed;
- when the entry is part of Windows, that something may no longer appear, such as the icon of Windows Security;
- that the program can turn itself on again, from its own settings or with an update.

**Undo** goes back to on or off, if the entry still exists and nobody changed it in the meantime. The bytes can differ from those of
before (`02` instead of no value), with the same meaning. A change interrupted by a crash is checked by reading the value: it proves what
happened.

**Not offered**: adding and removing entries, and changing what they run. Task Manager and Settings do not do it either. Turning off is
enough, and can always be undone.

## Security

- The helper does not even open the half of the registry of a user: it could be that of another person. It accepts only the places of the PC, `Run`, `Run32` and the common folder, and only "on" or "off": never bytes, a path or a
  registry key. It looks for the entry by itself, and refuses a name that does not exist.
- Turning on an entry of the PC gives nobody more rights: Windows starts it with those of each user who signs in, and only an
  administrator can have written it. So the permission prompt is enough, without a question of the helper.
- Without the prompt, a program that controls the app could only change the entries of its user, which it can already do.
- Names and commands are written by others: they are only shown. A shortcut is read without asking Windows to look for its target, which could
  contact the network. The rules on [files on the network](security.md#reading) apply here too.
- Commands can contain passwords: they are not written in the logs. `runs` does go in the history, which stays on the PC like the
  arguments of the tasks.

### Origin

The [rules of the origin](architecture.md#origin) apply to the program that is started, with some additions:

- An entry of the user never counts as Windows: any program can write one that runs a program of Windows. The answer is `Through`.
- An entry of the PC counts as Windows only if the program is of Windows **and has no arguments**. Any installer can write there.
- A shortcut counts for its target, with its arguments. A document or a script counts as `Through`, because the program that opens it is
  chosen by the user.
- A packaged app counts as Windows only if Windows says that its signature is
  [`System`](https://learn.microsoft.com/uwp/api/windows.applicationmodel.packagesignaturekind). Otherwise it is of its publisher.

## Where it goes in the code

| Crate | What |
|---|---|
| `rsvc-core` | `StartupEntry`, `StartupId` (place and name), meaning of the 12 bytes, third `EntryKind`, plan, policy, undo. All without Windows code |
| `rsvc-startup` (new) | Reads the places and writes the value. Registry through `windows-registry`, so no `unsafe` |
| `rsvc-platform` | What needs `unsafe` or COM: shortcuts, packages, `ms-settings:` |
| `rsvc-engine` | A fifth source with one worker, its part of the snapshot, the choice between app and helper |
| `rsvc-helper` | The new command, only for the places of the PC |
| `rsvc-app` | The tab, its columns, its details |
| `tools/probe` | Measurements, and the commands for the tests |

About 17 files tell services from tasks today, and some count on there being two (`Counts::all` is `[usize; 2]`). Making them ready for a
third kind is a step of its own, which changes nothing for the user.

A place that cannot be read is reported in the status bar, and the others are shown: an empty tab would say something false.

**When it is read**: at start, after the names of the services and in parallel with the tasks; with F5; when the window comes back after more than 60 s;
an entry just changed, at once. No timer: these entries change rarely.

## Parts

| Part | What | Done when |
|---|---|---|
| 0 (done) | `rsvc-probe --startup`, read-only: times in Rust, list compared with the one of Windows | The questions that needed no virtual machine have an answer |
| 1 (done) | Third kind in the code, without a new tab | All the present tests pass, and nothing changes in the window |
| 2 (written) | The tab, read-only. Missing: the comparison with Settings in the virtual machine | It shows the same entries and states as Windows Settings on the test PCs, plus those that Settings leaves out |
| 3 (written) | Turning on and off, in a branch until the tests pass. The tests are written too, and have never run | The [tests](#tests) below pass in the virtual machine |

**The work is in the branch `startup-tab`.**

## Tests

As for every change, [only in a virtual machine](vm-tests.md). The test entries (`rsvc-test-...`) run a program of ours that writes in a file
its name, the user and the time, and are removed at the end.

| Tested | How |
|---|---|
| Our "off" is obeyed by Windows | Every place, on and off; sign out, sign in, read the file. The virtual machine with Windows 11 already restarts and signs in as two users |
| Windows sees what we write | Settings and Task Manager show the same state |
| We see what Windows writes | Turn off and on from both; the app shows it, and the bytes are kept in the results |
| Undo | On to off, off to on, starting from every form of the value, also when it is missing |
| Packaged apps | A package of ours that declares an entry: on and off from the app, from Settings and from Task Manager; sign out, sign in, read the file |
| Two users | The user without administrator rights changes their own entries without a prompt; an entry of the PC changes for both |
| Prompt answered by another person | The entries of the administrator do not change |
| Requests that the app would not make | Place of the user, missing entry, another command, wrong starting point, strange names: refused |
| Values that make no sense | Wrong length, type or first byte: unknown, and nothing is written |
| Policies | With `DisableCurrentUserRun` and `DisableLocalMachineRun`, Windows ignores the entries and the app says it |

The computers of GitHub with Windows Server do everything that needs no new sign-in (`tools/probe/src/vm_startup.rs`); the rest is done on Windows 11
(`tools/vm/windows/hand-startup.ps1`). Not written:

- Turning off from Settings and from Task Manager. The tests only take a picture of both, to be compared by a person: so they do not answer
  the first question below.
- A sign-in with the policies on. That the app shows and refuses these entries is tested; that Windows ignores them is not.
- "Prompt answered by another person" is tested by asking the helper directly to change an entry of a user, which it refuses.

## To be verified

| Question | Part |
|---|---|
| Without administrator rights, does Task Manager turn off an entry of the PC by writing in `HKCU`? If so, which of the two values counts? | 3 |
| Does Settings obey, and keep, the form written by Task Manager? | 3 |
| Do the policies on the `Run` keys of the PC apply to the one of the 32-bit programs too? Which counts, if the PC and the user have different answers? The app says yes, and that of the PC | 3 |
| Does Windows start an entry with `04`, and not one with `05`? | 3 |
| For a packaged app, does Windows obey a `State` written by another program? Does Task Manager write anything else with it? | 3 |

The first one matters most: until it has an answer the app could show an entry of the PC as on when it is off. Part 2 shows as unknown an entry
that has a value in both places with different answers.

## Choices

Confirmed by the user on 2026-12-25 ([decisions](decisions.md) 87 to 91). The one on packaged apps was changed on the same day (92 and 94).

| About | Choice | Why |
|---|---|---|
| Name of the tab | "Startup apps" | The one Windows uses in English |
| Entries of every user | Can be changed, with the permission prompt | Many programs write there; without them the tab would be half useful |
| Packaged apps | Can be changed, once a test proves that Windows obeys | Windows does it, and this app must not offer less |
| Removing an entry | Not offered | Windows does not offer it in these places. Turning off does the same, and can be undone |
| Tasks that run at sign-in | Not repeated, only counted | The same entry in two tabs would confuse selection, numbers and history |
