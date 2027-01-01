# The registry

Design of milestone [M9](roadmap.md#m9-the-registry): what `regedit` does, inside the app. The user has confirmed the [choices](#choices).
[Part](#parts) 1, the tab that reads, is written, and so is part 2, the rest of the reading ([what is missing](#parts)). When a part is done, what it says moves to the document it belongs to, and here only a link remains.

## Why

A service, a startup app, a rule of the firewall are all entries of the registry. Who looks for why something starts ends up there sooner or later, with a tool that
has no preview, no undo and no history: a wrong key deleted in `regedit` is gone.

The user asked for it on 2026-12-27 ([decision 180](decisions.md)), with the rule of every other tool: **at least everything that `regedit` does, without exceptions**. What
the app adds is what it adds everywhere: what a change will do, a copy of what was there, the way back.

It is also the most dangerous tool of all. Who can write any value of the registry with administrator rights controls the PC. This page says openly
[what that changes](#the-helper-and-the-closed-list) in the rules of the helper.

## The tab

A sixth tab, **Registry** (`Ctrl+6`), after "Network and firewall". Until that one is made, it takes its place and its number: `Ctrl+5`.

```text
┌───────────────────────────────────────────────────────────────────────────────────────┐
│  Services 289   Scheduled tasks 184   Startup apps 19   Event logs   Registry         │
│                                                                      ‾‾‾‾‾‾‾‾         │
│  [←] [→] [ HKEY_LOCAL_MACHINE\SOFTWARE\Example\Sync            ] [☆] [Find] [↻] [⋯]   │
├──────────────────────────────┬────────────────────────────────────────────────────────┤
│ ▸ HKEY_CLASSES_ROOT          │ Name           Kind            Data                    │
│ ▸ HKEY_CURRENT_USER          │ (Default)      Text            (not set)               │
│ ▾ HKEY_LOCAL_MACHINE         │ Folder         Text            C:\Example              │
│   ▸ HARDWARE                 │ Interval       Number, 32 bit  0x0000003c (60)         │
│   ⊘ SECURITY  Access denied  │ Key            Binary          3f 00 a1 …  2,048 bytes │
│   ▾ SOFTWARE                 ├────────────────────────────────────────────────────────┤
│     ▾ Example                │ Interval                                               │
│       ▪ Sync                 │ REG_DWORD, 4 bytes                                     │
│     ▸ Microsoft              │ Decimal 60 · Hexadecimal 3c · Binary 3c 00 00 00       │
│   ▸ SYSTEM                   │                                                        │
│ ▸ HKEY_USERS                 │ Key: 4 values, 0 keys, written 2026-12-20 09:12        │
│ ▸ HKEY_CURRENT_CONFIG        │                                                        │
├──────────────────────────────┴────────────────────────────────────────────────────────┤
│ 4 values · read 09:41:07                               CPU 0.1% · 48 MB  ⛨ Standard   │
└───────────────────────────────────────────────────────────────────────────────────────┘
```

- **Its search is separate.** That of the other tabs filters lists that are already in memory; the registry is read only on request. In this tab the search box is that of
  [Find](#find), on the first line with the commands. The second line has back, forward and the address, which is also the title of what is shown.
- "Hide Windows" and the filters of the lists do not act here.
- The kinds have words, with the name that Windows uses (`REG_DWORD`) in the details and under the pointer.
- In the details of a service, "Show in Registry", an icon next to the actions, opens its key; the same for a startup app, where it is off if the app is not in the registry.
- "Open Registry Editor" is the last button of the first line, as for the other tools. The `⋯` menu has what is seldom needed: going to the other half, favorites, new window, print and font. Windows then asks for permission, if the user is an administrator.

| Case | What it says |
|---|---|
| Key that cannot be opened | "Access denied", on its line, always visible once it was tried. Never an empty key |
| Key that opens, but whose keys or values cannot be listed | The part that was read, and why the other is missing |
| Value never written | "(not set)", as Windows says of `(Default)`. Different from an empty text, shown as such |
| Data that does not match its kind: a number of 32 bits that is not 4 bytes, a text with an odd length | "Not a valid …", the bytes, and their number. Nothing is corrected |
| Kind that Windows does not name | "Unknown kind 0x00000012", and the bytes |
| Key deleted while it is open | "This key is not there any more", and the nearest one above it that is |
| Key that is a [link](#links-and-views) | A symbol, and where it goes |
| `regedit` forbidden by an administrator (`DisableRegistryTools`) | The tab says so and reads nothing, as `regedit` does |

## What `regedit` does

The list comes from the menus, the windows and the sentences inside `regedit.exe` itself (Windows 11, build 26300), read as data and without starting it. The behaviours
that are not written there, such as the keys of the keyboard, [are to be checked](#to-be-verified) next to it. "Part" says [when](#parts).

| `regedit` | Here | Part |
|---|---|---|
| **Moving around** | | |
| Tree with the five roots, expand and collapse | The same roots, with the same names | 1 |
| Address bar, that can be written in and hidden | Yes. It accepts `HKLM` and the other short names, `Computer\` in front, and a path of the kernel (`\REGISTRY\MACHINE\…`) | 1 |
| "Go to HKEY_LOCAL_MACHINE" / "HKEY_CURRENT_USER" on the same key | Yes | 1 |
| Copy Key Name | Yes. Also the name and the data of a value, which `regedit` only copies from inside an editor | 1 |
| Refresh | `F5`: the open keys, not the whole registry | 1 |
| Moves the division between the two sides | Yes | 1 |
| Opens where it was closed; remembers columns and font | Yes, in a file of the app. Only the last key, never the ones before | 2 |
| Font | Family and size for this tab | 2 |
| Favorites: add, remove | The same list as `regedit`, so each sees those of the other. Shown in part 2; to add or remove writes in the registry, so it comes with the changes | 2, 3 |
| Another window (`/m`) | Yes, for this tab: two keys side by side | 2 |
| **Reading** | | |
| Name, kind and data of every value, by column | Yes, and they can be ordered | 1 |
| Shows data in binary form, as bytes, words, 32 and 64 bits | Yes | 2 |
| Resource lists of the hardware, in windows of their own: interrupts, ports, memory, DMA, and the two other kinds of the same family | Yes, in the details | 2 |
| Find in keys, values and data, whole text only, from this key or from the start; Find Next | Yes, and also as [a list of everything found](#find) | 2 |
| Prints a branch or everything, with class and time of the last write | Yes, with the window of Windows to choose the printer. The class and the time are also on the screen, where `regedit` does not show them | 2 |
| Permissions, owner, auditing, effective access: reading | Permissions, owner and effective access. Auditing is shown by Windows only with administrator rights | 2, 5 |
| **Files** | | |
| Exports a branch or everything: `.reg` of today, `.reg` of Windows 9x and NT 4, text | Yes, the same formats | 2 |
| Exports a hive | Yes. Windows wants administrator rights | 6 |
| Imports a `.reg`, both formats | Yes, and first it says everything that it would change | 4 |
| Imports a hive over a key, deleting what is there | Yes | 6 |
| Imports a `.reg` in a PC among those connected | Yes | 7 |
| **Changes** | | |
| New key; new value of the six kinds | Yes | 3 |
| Edits a text, a list of texts, a number of 32 or 64 bits in decimal or hexadecimal, bytes | Yes. The kind stays the same, also if it is one that Windows does not name: then as bytes | 3 |
| Modify Binary Data, for any kind | Yes | 3 |
| Renames a key or a value | Yes | 3 |
| Deletes a key with everything in it, one or more values | Yes, with a copy first | 3 |
| Changes permissions and owner, also on everything below; auditing | Yes | 5 |
| Loads and unloads a hive, under `HKEY_LOCAL_MACHINE` and `HKEY_USERS` | Yes | 6 |
| **Other PCs** | | |
| Connects to the registry of another PC, and disconnects | Yes | 7 |
| **Command line** | | |
| `regedit file.reg`, also with a double click on the file | Opens the preview of the import. The double click stays with `regedit`; the app can be chosen in "Open with" | 4 |
| `regedit /e file key` | Exports without opening a window | 2 |
| `regedit /s file.reg`, without questions | **Not as it is**: see below | 4 |

### What cannot be the same

- **Importing without questions.** `regedit /s` started by a normal program of an administrator still opens the permission prompt. Here the same command, while the app is [unlocked](security.md#unlocked), would let every
  program write anything with administrator rights and without a word. So the command opens the preview, and never writes by itself. `regedit /s` stays in Windows for the scripts that use it. The user
  [agreed](#choices).
- **Taking the place of `regedit`.** The consoles open here because of the association of the `.msc` files. `regedit.exe` is a program, and the only way to replace it is the one that the
  [security rules](security.md#replacing-the-windows-consoles) exclude. `regedit` does not need it to be equalled, so it is not proposed.
- **What `regedit` cannot do either**: open the keys that belong to Windows alone (`SAM`, `SECURITY`), unless their permissions are changed first.

## What is read

### When

- **Nothing until the tab is opened**, and then only the five roots.
- The keys inside a key when it is opened, its values when it is selected. A key that is closed is forgotten, with all that is below it.
- The arrow says whether there is something inside. Knowing it means opening each key, so it is asked only for the lines on the screen.
- **Never on a timer.** `F5`, a change made by the app, or going back to a key read more than 60 s before.
- A worker of its own, which receives one job at a time: the visible part first, and an answer for a key that is no longer selected is thrown away. A search has another worker, because it lasts long.
- The data of a value is read whole only for the selected one. The list keeps the first 260 characters or 64 bytes, and the length.
- When the tab is left everything is forgotten, except which keys were open.

### Measurements

Reference PC, 2026-12-27, as a normal user, **only reading**, with scripts that call the functions of Windows from PowerShell, which add their own cost. Times in Rust, with a cold cache and
right after the PC starts have not been measured.

| What | Result |
|---|---|
| Keys that can be read | 400,099: 387,115 of the PC and 12,984 of the users |
| Values | 726,061, with 47 MB of data |
| Keys that a normal user cannot open | **1,442**, with an unknown number of others inside. 1,328 are under `SYSTEM`; then, among the others, `SAM\SAM`, `SECURITY`, `BCD00000000`, and one inside `HKEY_CURRENT_USER` |
| Reading everything, once | 41 s the first time and 28 s the second for the PC, 9 s for the users |
| Key with most keys | `HKEY_CLASSES_ROOT\Interface`: 26,750, listed in **217-310 ms**, 2 MB of names |
| `SideBySide\Winners` | 19,574 in 135 ms, 3 MB of names |
| `HKEY_CLASSES_ROOT` | 4,447 in 62-71 ms |
| `Services` | 806 in 5 ms |
| The 14 keys with most keys | From 2,708 up |
| **Arrows of 50 lines** | 1-7 ms, 29 ms once |
| Key with most values | 2,907. One with 1,988 takes 96 ms |
| Largest value | 369,131 bytes; 37 are over 64 KB |
| Longest path, name of a key, name of a value | 458, 223 and 252 characters. 25 levels |
| Find a text in the names of the keys | `SYSTEM`, 44,089 keys: 1.8 s. `SOFTWARE\Classes`, 186,549: 5.9 s |
| The same in names, values and data | **9.6 s and 22.5 s**. The searches were running together, so alone each can be faster |

The same with the code of the app (`rsvc-probe --registry`, built without optimizations), on the same day: `Interface` 26,750 keys in 97-105 ms, `Winners` 19,574 in 70-106 ms, `HKEY_CLASSES_ROOT` 29 ms,
`Services` 2.5 ms, 50 arrows 7 ms, the key with 1,988 values 10-50 ms. The app used 57-58 MB with the tab just opened, and 66 MB with `Interface` open, more than 31,000 lines in the tree. The memory after closing it has not been measured.

What is strange, and so has to be in the tests:

| What | How many |
|---|---|
| Values of a kind that Windows does not name | 1,077, of 18 different numbers |
| Values of kind 0, "none" | 10,531 |
| Texts without the final zero / with an odd number of bytes / with a zero in the middle | 99 / 15 / 1 |
| Numbers of 32 bits that are not 4 bytes | 15 |
| Texts with control or invisible characters / with new lines | 3 / 15 |
| Names of keys with control or invisible characters | 1 |
| Names with a zero character, which the usual functions cannot open | None, of keys or of values |
| Links | 87 |
| Keys that the kernel does not open by path | 3, under `Perflib`. How `regedit` shows them is to be seen |

Targets: a key under 50 ms, `Interface` under 500 ms while the window stays smooth; nothing on the UI thread; under 5 MB more with `Interface` open, and back to where it was once closed.

### Links and views

- **64 and 32 bits.** `regedit` shows the view of 64 bits, where that of the 32-bit programs is the key `WOW6432Node`. The app does the same: `SOFTWARE` has 28 keys, and 15 seen from a 32-bit program. On a
  key that has its double, "Go to the 32-bit one" and back.
- **Links.** 87 keys lead elsewhere, such as `WOW6432Node\AppID` inside the classes. They open like any key, and say where they go. Find and export go through a link, because Windows does ([decision 187](decisions.md)): only one that leads back to a key above it, or that was already
  followed on the same path, is left out, and counted. A deletion does not go through: it would empty another place. Deleting a link removes the link.
- **`HKEY_CLASSES_ROOT` is not a place**: Windows makes it from the classes of the PC and those of the user (4,026 and 636 here). `regedit` does not say which. The app says for each key and value where it is really written, and a change
  names the real place, because it decides [who can make it](#who-makes-a-change).
- `HKEY_CURRENT_USER` is `HKEY_USERS\` and the identifier of the user of the app, never of who answered the permission prompt.

### Find

- From the selected key or from the start; keys, values, data; whole text only. Texts are looked for in the names, and in data that is text. Numbers and bytes too, if what is written can be read as such: it is
  to be checked what `regedit` does.
- "Find Next" (`F3`) goes to the next, as in `regedit`. The list has all of them, up to 10,000, while the search goes on: it says how many keys it has read, and can be stopped.
- It counts the keys that could not be opened: "Not found in what could be read. 1,328 keys are closed".
- Changing tab does not stop it. Closing the list does.

### What only administrators can read

`regedit` starts with the permission prompt for who is an administrator, so it sees more than this app. To be on a par, a key with "Access denied" has the button
"Show with administrator rights", as in [M6](events.md#the-tab) and [M7](network.md#the-tab). The helper reads that key, and only lists of names and values.

These keys can hold secrets, and a program that controls the app could ask for them too. So the helper asks for **one yes in its own window** at the first request of this kind, valid until it ends. `SAM` and
`SECURITY` stay closed also so, as in `regedit`.

## Changes

Only designed: no code before the read-only parts are in `main`.

```rust
/// Every one says what the user saw. If it is not so any more, nothing is done.
CreateKey    { key: KeyPath }
RenameKey    { key: KeyPath, to: KeyName }
DeleteKey    { key: KeyPath, was: BranchSeen }     // how many keys and values, and a fingerprint of them all
SetValue     { key: KeyPath, name: ValueName, from: Option<Value>, to: Value }
RenameValue  { key: KeyPath, name: ValueName, to: ValueName }
DeleteValue  { key: KeyPath, name: ValueName, was: Value }
SetSecurity  { key: KeyPath, from: Descriptor, to: Descriptor, below: bool }
LoadHive, UnloadHive, SaveHive, RestoreHive
ReadKey      { key: KeyPath }                      // with the yes above
```

A change can hold many of these: a `.reg` is one change with all its lines, shown in one preview and undone together.

### Who makes a change

| Where | Who | Permission |
|---|---|---|
| Where the user can write: almost all of `HKEY_CURRENT_USER` | The app | None: every program of the user can do it, as for the [ordinary tasks](security.md#ordinary-tasks) |
| The rest: `HKEY_LOCAL_MACHINE`, other users, `Policies` of the user | The helper | The permission prompt, then **a yes in its window, every time** |

Whether the user can write is asked to Windows by opening the key, not guessed from the path. The app never asks the helper for something that it could do by itself.

### Preview, copy and undo

| Change | Preview | Undo |
|---|---|---|
| New key or value | The full path, and the real one for `HKEY_CLASSES_ROOT` | Deletes it, if nobody changed it or put anything inside |
| Edit a value | Before and after. For a long one, only the part that differs, with some around it | Writes back the previous one |
| Rename | Which keys below move too, how many. That programs which look for the old name will not find it | The previous name |
| Delete a value | Its data | Writes it again |
| Delete a key | How many keys and values; which cannot be read, and so cannot be copied | Makes everything again from the copy, with the permissions. Not the time of the last write |
| Permissions, owner | Who gains and who loses what, in words, and on how many keys below | Writes back the previous ones, key by key |
| Import a `.reg` | Every key and value: new, changed, equal, deleted. What cannot be written | Puts back what was there, removes what was new |
| Load a hive | File and name. That loading can write in the file | Unloads it |
| Unload a hive | That what was running from there can stop working | Loads it again, if the file is there |
| Import a hive over a key | That everything in the key is deleted first | From the copy |

- **No copy, no deletion.** The copy of a key goes in `%LOCALAPPDATA%\RustyWinAdmin\deleted\` if it was of the user. If only administrators could read it, in the folder of `ProgramData` of [M6](events.md#changes): otherwise a
  secret would end in a file that every program can read.
- If a part of a key cannot be read, the app says that the undo would not be complete, and asks for the yes of the changes without an undo ([decision 93](decisions.md)).
- The copy is a file of the app, because a `.reg` loses permissions, classes and links. A `.reg` is written next to it, for who wants to use it without the app.
- The history keeps the path and the name, and the data only up to 4 KB: beyond that, a file next to the copies. For the changes of the helper the history does not hold data that a normal user could not read.
- After each change the app reads the key again and shows what is there, not what was asked.
- A change made halfway (an import stopped by a refusal) says what was written and what was not, and the undo is about the first only.

### Warnings

The app cannot know what every value does, and says so instead of reassuring. It knows some places:

| Place | What the preview says |
|---|---|
| A service, a startup app, the firewall, the logs | What it is, and that its own tab makes the same change with its checks. "Open it there" |
| An [essential or protected](security.md#policy) service | A strong warning: the PC may not start, and then no undo can run |
| `Winlogon`, `Session Manager`, `Lsa`, `BCD00000000`, `Image File Execution Options`, `MSCFile`, the permissions of a whole root | The same, with the reason |
| Values that make a program start | Which program, and if everybody can replace it |

They are warnings and not refusals: `regedit` does not refuse, and the rule is to offer at least what it does. The [policy](security.md#policy) of the services stays as it is for its own commands.

## Security

### The helper and the closed list

[Security](security.md#commands) says that the helper has no "write this registry value". It is the reason why a program that controls the app can do little with it. **A registry editor is exactly that command**: with
it one can register a service that runs anything as Local System. No list of forbidden places would help, because the ways are too many to list. So:

1. **The app is not trusted at all for these commands.** For every change the helper asks for a yes in its own window, which programs without administrator rights cannot press (on a PC with the permission prompt switched
   on). It is asked also when [unlocked](security.md#unlocked), and there is no "do not ask again". The unlock saves the prompt of Windows, not this question.
2. **The question is written by the helper**, from what it received and from what it read by itself: full path, name, kind, before, after. The app cannot add words to it.
3. **What does not fit is still shown.** The present window of the helper cuts nothing but shows pages; for a long value or an import with hundreds of lines it needs a new one, that scrolls, with "No" as the usual answer. Until
   that window exists, the helper refuses what does not fit in 5 pages.
4. **It never opens a file named by the app**, except for the hives. A `.reg` is read by the app, with the rights of the user, and becomes a list of changes. The helper sees only the list.
5. The other commands do not change: who controls the app gets nothing more than today without that yes.

The user decided against asking for everything when it was about [logs](decisions.md) and [firewall](network.md#choices), because a yes asked too often is given without reading. Here there is no harmless half to leave out: this is the
price of having the tool.

### Threats

| Threat | Measure |
|---|---|
| **Reading** | |
| Any program writes in `HKEY_CURRENT_USER` a name or a text made to deceive | Shown as text, in one line. Control and invisible characters, and those that reverse the order, appear as visible signs (`␀`, `‹202E›`), not removed: here who looks must see them |
| A name with a zero character inside, which the usual functions cannot open: a known way to hide | Shown, with the sign and a warning. Like `regedit`, part 1 does not open it |
| Text that Windows would take from a library, or a path in a value | Never resolved, never opened, never run. A path on the network is only text |
| Very long or very many data | A value over 1 MB is read only if asked, by a search or by an export, up to 64 MB; at most 200,000 keys or values for one key, then "there are more". A search stops at 10,000 results |
| Data that lies about its kind or length | The length that Windows gives counts, never a final zero that may not be there |
| A circle of links | A link that leads back to a key above it, or already followed on the same path, is not followed again; at most 512 levels, which is the limit of Windows |
| A key that never answers, on another PC | Its worker waits, the rest goes on, and the tab says so |
| Exported files with secrets | The preview of the export says that every program of the user can read the file |
| What the user looked at | Not in the history nor in the logs. Only the last key, to open there again; it can be turned off |
| **Changes** | |
| A program that controls the app writes with administrator rights | The five rules [above](#the-helper-and-the-closed-list) |
| The key becomes a link between the question and the writing, to lead the helper elsewhere | The helper opens the key without following links, checks its real name, and uses that same open key for reading, for asking and for writing. A link on the way is shown in the question with where it goes |
| The value changes while the question is open | It is read again after the yes, and must be the one of the question |
| `HKEY_CURRENT_USER` in the helper would be of another person, on a standard account | The helper refuses it. It accepts `HKEY_USERS\` with an identifier, and says the name of that user |
| A `.reg` made by others | It is only text. A line that is not understood stops the import before anything is written. A file over 64 MB is refused |
| A false copy, or a history changed by a program | An undo is a change as the others, with the same preview and the same yes |
| A hive prepared by others is loaded | The kernel reads it, with its own checks. Only from a disk of this PC, with a yes that says it. The name under which it is loaded must be new |
| Permissions that let everybody write in a key of the PC | A strong warning, and the names of who gains the right |
| Requests larger than the 64 KB of a [message](security.md#channel) | Sent in pieces, with a total length said first, at most 16 MB. The fingerprint of the whole is checked before the question |

Remaining risks: a yes given without reading; a PC with the permission prompt switched off, where the buttons of the helper can be pressed by any program; a wrong change that keeps Windows from starting, which no undo of the
app can repair. The preview of the known places says the last one.

## Where it goes in the code

| Crate | What |
|---|---|
| `rsvc-core` | A new folder, `registry`: path, kinds of value, words, what is strange, resource lists, find, reading and writing `.reg` and text. Then the plan, the warnings and the undo. The trait `RegistrySource`. No Windows code |
| `rsvc-platform` | `registry.rs`: the calls to Windows. It is where `unsafe` is already allowed. Printing and permissions in files of their own |
| `rsvc-engine` | `registry.rs`: the worker and what is open. Its state is apart from the snapshot of the services, which is copied every 2 s |
| `rsvc-app` | A new folder, `registry`: tree, values, address, find. In `window.rs` only the tab |
| `tools/probe` | `registry.rs`, for `--registry`: the measurements again, in Rust, and the comparison with Windows |

**No new crate, no new library, no new rule on `unsafe`**: `windows` already has `Win32_System_Registry` turned on. `windows-registry`, used for the startup apps, turns names into text in a way that can lose
characters, and does not say what is a link: here the functions of Windows are called directly. The messages between app and helper do not change in the read-only parts.

```rust
/// Used by one worker thread. Tests use an invented one.
pub trait RegistrySource {
    fn key(&mut self, key: &KeyPath) -> Result<KeyInfo, SourceError>;                 // how many, class, last write, link
    fn keys(&mut self, key: &KeyPath) -> Result<Vec<KeyName>, SourceError>;
    fn values(&mut self, key: &KeyPath, most: usize) -> Result<Vec<ValueSeen>, SourceError>; // data up to `most` bytes
    fn value(&mut self, key: &KeyPath, name: &ValueName) -> Result<Value, SourceError>;
    fn security(&mut self, key: &KeyPath) -> Result<Descriptor, SourceError>;
}
```

`KeyName` and `ValueName` hold the 16-bit units of Windows, not a `String`: a name can be something that is not valid text, and has to come back identical.

## Parts

| Part | What | Done when |
|---|---|---|
| 0 (done) | Measurements, this design | The user agreed with the [choices](#choices) |
| 1 (done) | The tab, read-only: tree, address, values, details, copy, links, refused keys | Names, kinds and data are the same as those of Windows on several branches; `Interface` opens while the window stays smooth |
| 2 (written) | The rest of the reading: find, binary view, resource lists, permissions, export and print, favorites, second window, what is remembered | A `.reg` exported here is the same as that of `regedit`, byte by byte; a search finds the same |
| 3 | Changes to keys and values, with copy and undo; favorites; "Show with administrator rights" | The [tests](#tests) of the changes pass |
| 4 | Import of `.reg`, also from the command line | The same, and the same result as `regedit` for the same file |
| 5 | Permissions, owner, auditing | The same |
| 6 | Hives: load, unload, export, import | The same |
| 7 | Another PC | The same, with two virtual machines |

Part 1 was compared with Windows on 12 branches, about 129,000 keys and 197,000 values, through a second reader written apart: 11 are identical. In `Services` the only difference is
`ADOVMPPackage\Final`, whose values can be read but whose keys cannot be listed: the tab shows the values, and says that the rest is denied.

Part 2 is written. Two things are missing before it is done: a look at its last pieces in the real app, and a print with a real printer.
The three defects known in [0.2.0](releases/0.2.0.md) are corrected after it, with tests of the window without a screen; the large fonts were looked at in the real app, where the bytes of a value, cut by the largest one, now scroll sideways too:
the rows are as high as the text needs, a change of font brings the chosen key and value back into view, and "Choosing a printer…" is shown until the printer is chosen.

- **Export**: compared with `reg export` on 11 branches, up to 26 MB: 10 are identical byte by byte. In `Services` the app also writes the values of the key that Windows leaves out because it cannot list it all.
- **Export everything**: 518,873 keys, 356 MB, 162 s in a debug build. The file is as long as those of the two branches exported apart, without the second heading. Not compared with `regedit`.
- **Find**: the same number of results as `reg query /f` in 9 searches on 3 branches.
- **Permissions**: owner, accounts, rights, scope and inheritance are those that .NET gives for 12 keys, as a set: .NET puts them in another order. Two keys are denied to both. Which entries are inherited is asked of
  Windows (`GetSecurityInfo`), which works it out from the key above when the list does not say it, as for `HARDWARE`. Effective access was not compared.
- **Print**: tried only with an invented printer. On the PC where it was written the Print Spooler service is stopped, and the app says so.
- **Not compared yet**: the format of Windows 9x, the text, and texts that already have the line breaks of Windows inside.

What the user sees of it:

| What | How |
|---|---|
| Export, print | Export in the bar, print in `⋯`, both in the menu of a key too; `Ctrl+P` prints. First a preview, then the window of Windows. Progress, Stop and the report are in the status bar. Keys that are closed are counted and listed |
| Permissions | "Permissions", in the bar and in the menu of a key. Nothing can be changed. An entry of a kind that the app does not know is counted, not hidden |
| Second window | "New window": only this tab, at the same key, with its own readers. It closes with the main window |
| What is remembered | `%LOCALAPPDATA%\RustyWinAdmin\registry.json`: the last key, the columns that the user has moved, the width of the tree, the font. Read when the tab is opened; written one second after a change and at the end. Only the main window writes it. If the key is not there any more, the nearest one above |
| From the other tabs | "Show in Registry" in the details of a service, and of a startup app that is in the registry |
| Command line | `rsvc-app.exe --registry-export <file> [key] [--format 5\|4\|text]`, without a window. Without a key: everything. It replaces a file that exists. Ends with 0 done, 2 done but with keys that could not be read, 1 failed: then the file that was there stays as it was |

How Windows writes a text in a `.reg`, seen on about 770 unusual values: always as text, up to the first zero, without an odd byte at the end, and with a line feed alone turned into the line break of Windows.

The first two are the read-only half. The order with respect to the other milestones is a [choice](#choices). M9 is finished only with all of them: at the end each line of the [complete list](#what-regedit-does) is tried next to `regedit`.

## Tests

**On any PC.** The rules are tested on an invented registry in memory, through `RegistrySource`: every line of the tables of what is strange and of the threats, keys that are denied, slow, deleted meanwhile, with 30,000
others inside; when the engine reads and when it does not; `.reg` files written by hand, also broken. The real registry is **only read**: a test compares some branches that every Windows has with the answers of `reg query`.
**No test of this milestone creates a key, not even a temporary one in `HKEY_CURRENT_USER`.**

> Three older groups of tests do it: `replacement.rs`, and in `rsvc-startup` `registry.rs` and `package.rs`, make an invented registry inside a temporary key `HKEY_CURRENT_USER\Software\rsvc-test-…` and delete it. So
> `cargo test --workspace` wrote in the registry of who started it. They [run only on GitHub](#choices).

**In the virtual machine.** To be added to [vm-tests.md](vm-tests.md) with the code:

| Tested | How |
|---|---|
| Reading | The whole registry compared with an export of `regedit`, as an administrator and as a normal user |
| Names with a zero character, links in a circle, 512 levels, a value of 10 MB | Made there with the functions of the kernel |
| Every change and its undo | On keys made for the test, compared with `reg export` before and after. Permissions compared as text |
| Who makes it | A standard account: its changes end in its own part, never in that of the administrator |
| Hostile requests to the helper | Without the yes nothing is written, also when unlocked. A link put on the way during the question; a value changed; `HKEY_CURRENT_USER`; pieces missing or too long |
| `.reg` | The same files imported here and with `regedit` give the same registry |
| Halfway | The app closed, or a refusal, in the middle of an import: the history says what was written |
| Hives, another PC | Loaded, used, unloaded, also while something keeps it open. Two machines |

## To be verified

| Question | Part |
|---|---|
| What does `regedit` do that is not in its menus: letters typed in the tree, keys of the keyboard, dragging, suggestions in the address bar? | 1 |
| How does `regedit` show the names with a zero character, and the three keys of `Perflib`? | 1 |
| Does its search look in numbers and bytes? | 2 |
| Does the print come out well on a real printer, and does its window open in front of the app? | 2 |
| Do the switches `/e`, `/s`, `/m` still behave as known? They are not in its texts. Are there others? | 2 |
| Can the window of Windows for the permissions be used only to choose, leaving the preview and the writing to the app and the helper? | 5 |
| Can an import be all or nothing, with the transactions of the registry? | 4 |
| Does loading a hive always write in its file? | 6 |
| Does another PC need more than its "Remote Registry" service, which is turned off here and usually everywhere? | 7 |

## Choices

Confirmed by the user on 2026-12-27, and in [decisions.md](decisions.md) with these numbers.

| # | About | Choice | Why |
|---|---|---|---|
| 180 | What is offered | The registry editor enters the app, with everything that `regedit` does | Asked by the user. It changes 86 |
| 181 | When the helper asks for a yes | **For every change outside the part of the user, also when unlocked** | With one yes for the whole time, while the app is unlocked every program could take control of the PC. The price is a click more for each change |
| 182 | What only administrators can read | A button, then one yes in the window of the helper until it ends | As in 121 and 137, plus the yes, because there can be secrets |
| 183 | `regedit /s`, import without questions | It is not offered: the command opens the preview. Scripts go on using `regedit` | It would be a door for every program |
| 184 | Favorites | The same as `regedit` | Two lists would never agree |
| 185 | Order | The two read-only parts now; the changes after them, before or after M7 and M8 to be decided then | Reading cannot do damage, and is useful to understand services and startup apps |
| 186 | The old tests that write in `HKEY_CURRENT_USER` | They run only on GitHub, not on the PC of the user | The rule of the user is that nothing is written in the real registry, not even as a test |
