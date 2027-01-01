# Security

An app that changes services with administrator rights is an attractive target. The aim is that
installing it does not make the PC easier to attack.

## Principles

1. The app runs as a normal user. Reading never asks for elevation.
2. Only `rsvc-helper` runs elevated: small, no interface, no network, no plugins. An installer runs elevated too, but only one of ours ([updates](#updates)).
3. No permanently running component, and no service or scheduled task of our own.
4. Protections that Windows puts on a service are respected, never worked around.

## Reading

What the app shows was written by others: any program can create a task with the name, author and description it likes.

- These texts are only displayed. "Declared author" is labelled as such.
- A description can point to a library that contains it. It is opened only as data, and never from the network: that would make the
  PC contact a stranger's server, and identify the user to it, just by looking at the list.
- The definition of a task is only read as text: a part that the app does not know makes the task impossible to edit, it is not guessed.
- To say who made an entry the app opens the files it names, only to read them. A file on the network is not opened, for the same
  reason, and neither is one on a drive letter that is another computer. Certificates that are not on the PC are not looked for, and
  revoked ones are not recognized: checking would need the network.
- The events in the logs of Windows can be written by others: every program can write in `Application` and in the history of the tasks. They are
  only shown, shortened and in one line, and no state, filter or permission depends on them ([threats](events.md#security)).
- "Hide Windows" is a convenience, not an antivirus. A program that already has administrator rights can add itself to a folder of
  Windows or change a registered component; the filter only makes sure that a normal program cannot pass for Windows.
- On a PC that belongs to a company domain, turning the identifier of an account into its name can ask the server of the domain.
- "Open Windows Services" starts `mmc.exe` by its full path. The permission prompt that follows is that of Windows.

## The helper

It starts at the first change, through the normal Windows permission prompt (UAC). It exits when the app closes
or after 5 minutes without commands. If the user started it from the status bar, it stays [until they lock](#unlocked) or close the app.
It has no window. Its arguments are the name of the pipe, with or without `--until-locked` or `--update`, or the choice
of [the consoles](#replacing-the-windows-consoles), and nothing else.

### Channel

App and helper talk over a named pipe created by the app.

| Threat | Measure |
|---|---|
| Another program creates the pipe first | Random name (128 bits); creation fails if the pipe already exists |
| Another user or computer connects | Access limited to the current user and administrators; remote clients refused |
| A stranger talks to the helper | The helper checks the server's process ID and that its file is our app, in the same folder |
| A stranger pretends to be the helper | The app checks that the client is the process it started |
| The other end borrows the helper's identity | The helper connects allowing identification only |
| Malformed or huge messages | At most 64 KB, strict parsing, protocol version checked first. At the first message that makes no sense the helper closes |
| The helper is started by someone else, with a name of their choice | Only names in our format are accepted, never a path, another computer or a file |
| Replaced helper file | Installed in `Program Files`, which a normal user cannot write to |

Administrators must be allowed on the pipe because, on a standard account, the prompt is answered with the
credentials of a different user.

### Commands

The helper accepts only the [listed commands](architecture.md#making-a-change), and the request to [read a log](#event-logs). There is no "run this program" and no
"write this registry value". It does not trust the names or the lists it receives: it works out on its own what the change would be on
the PC as it is now, and executes only if the request is identical. Then it reads the result back.

For the same reason some properties of a service cannot be changed from here. A command to run when it fails would be a way to run any
program with full rights: an existing one can be kept or removed, never written.

**The registry is going to be the exception.** The editor of [M9](registry.md), only designed, is by its nature "write this registry value". Its commands will not
count on the app at all: a yes in the window of the helper for each change, also when unlocked ([why, and the threats](registry.md#the-helper-and-the-closed-list)).
Until then what is written above holds without exceptions.

### Unlocked

"Standard" in the status bar gives the permission once, for all the changes until the user locks or closes the app. The app itself still
has no more rights than before: only the helper has them, with the same closed list, the same checks on every request, and the same
questions in its own window for [accounts](#account-of-a-service) and [tasks with full rights](#tasks-with-full-rights).

**What it gives to a hostile program.** One that runs as the same user can control the app: read its memory, use its pipe, press its buttons.
While a helper is running it can ask, without any prompt, for everything that needs no question:

| It can | It still cannot |
|---|---|
| Start, stop and disable services that are neither essential nor protected: also the firewall, Windows Update, or an antivirus that Windows does not protect | Touch the essential ones and those protected by Windows |
| Change what Windows does when such a service fails, also "restart the PC" | Choose a program to run in that case |
| Turn on and off the startup apps of everyone, which start with the rights of who signs in | Add one, or change what it runs |
| Enable, disable, run and stop every task, and delete those that can be made again from here | Create or edit a task with full rights, or delete one that cannot be undone, without a yes in the window of the helper |
| Read every log of Windows, also `Security`, with who signed in and when | Clear a log, turn it off, make it smaller, move it or stop its writing without that yes |
| Run something with full rights **that is already on the PC**. If the program of a service or of a task is in a folder where everybody can write, it can replace that program first, and so get full rights | Give another account to a service without a yes or a password; run a program that nobody had registered |

None of this is new: it was so for the minutes after each change. **What changes is the time**, which can become hours. Moreover, the 5 minutes
never were a limit for such a program, because any request, even a refused one, makes them start again. They are a limit for the case that matters
more: a user who forgets. So:

- Unlocking is always a choice of the user. It is never proposed by a change, never remembered, and off at every start.
- While a helper is running, for a while or until the lock, the app says "Administrator" with another icon and colour. A program that controls
  the app can hide it, but not `rsvc-helper.exe` in the Task Manager.
- Locking really ends the program, and the app waits to see it end.
- No message can make the helper stay: it is decided before the permission prompt, and can be read in its details.

It is a convenience for who makes many changes, not the way to keep the app open all day. Where other people or programs are not trusted, the
usual way, with a prompt when it is needed, is safer.

Its tests in a virtual machine pass ([what they cover](vm-tests.md)).

### Account of a service

Another account can give a service full control of the PC, so a request from the app is not enough. The helper opens its own window,
which programs without administrator rights cannot press (on a PC with the permission prompt switched on), and names the service, its
program and the new account. Without a yes, nothing changes.

| Account | What the helper asks |
|---|---|
| Local System, Local Service, Network Service, the service's own account | A yes; "No" is the usual answer |
| A user | The password, in the window that Windows has for this |
| A user managed by a domain (the name ends with `$`) | A yes: Windows looks after the password |

- The password never reaches the app, the pipe or the history. The helper receives it from Windows, checks it by signing in as a
  service would, gives it to Windows and wipes it from its memory. A wrong one can be corrected twice.
- If another name is written in that window, nothing is changed: the preview was about the first one.
- A user gets the right "Log on as a service" if it is missing, as in the console of Windows. If the change then fails, the right is
  taken back. After an undo it stays: it is not known who else counts on it.
- Refused: services that can share a process, which must all have the same account; essential and protected ones; those whose
  present account could not be written back; and accounts made for another service.

This is tested on an invented PC and, with the real helper, on a virtual machine ([results](vm-tests.md)).

### Event logs

Who takes control of a PC wants to delete what it recorded, and `Security` says things that a normal program should not know. The changes, and why they are made in this way, are in
[Event logs](events.md#changes). Their tests on an invented PC pass; those in a virtual machine do not all pass yet.

| Threat | Measure |
|---|---|
| A program that controls the app clears a log, or stops its writing | A yes in the window of the helper: to clear, turn off, make smaller, move, or stop when it is full |
| It says yes with a false reason | The question is written by the helper, from what it read. It says how many events, since when, and where the copy goes |
| The events are lost all the same | No copy, no clearing. The copy is made by the same call of Windows that clears, and then counted. Only an analytic or debug log that cannot be copied is cleared without, and the question says it |
| The copy is changed or deleted | It is in a folder where only administrators can write. Owner and permissions are checked every time, and links refused |
| The copy lets others read what the log did not | It has the same readers as the log. If its permissions are not understood, only administrators |
| A name that is not of a log: a path, a file, another way of writing it | It has to be, letter by letter, one of those that Windows lists in that moment |
| The file of a log put over another one, in a folder prepared by others, or on another computer | The path is refused, unless the file does not exist, the disk is fixed, and only administrators can write in its folder. The folder of Windows is refused too, except for the usual place of that log |
| Reading: the text of an event attacks the program with full rights | The helper has Windows copy the log to a file, and does not look inside, except for counting. The app reads it, with the rights of the user |
| Reading: a request that names any file | Only the name of a log, or of a file that is in the folder of the cleared logs |

**The copy made to read a log** can be read by administrators and by the user who runs the app, so also by every program of that user. It lasts until the app closes, or until a newer one takes its
place; if the app ended badly, until it starts again, or until the helper finds it a day old. The app says it next to the button.

### Ordinary tasks

The app itself creates, edits and deletes the tasks that run as its user, only while signed in, with normal rights. There is no
permission prompt, because Windows does not ask for one either ([what a normal user can do](windows-apis.md#what-a-normal-user-can-do)).
Any program of the user can do the same without this app, so a prompt would protect nothing, and would make people used to accept it.

What the app does before writing is there against mistakes, not against other programs: a preview, the history, a copy of what is deleted.

### Tasks with full rights

A task that runs with administrator rights, or as Local System, is the easiest way to keep the control of a PC. So this is the part
where a request from the app counts the least: it is treated as if a hostile program had written it.

| Threat | Measure |
|---|---|
| A program that controls the app asks for a task with full rights | The helper asks for a yes in its own window, which programs without administrator rights cannot press (on a PC with the permission prompt switched on). "No" is the usual answer |
| The preview in the app says something else than what is asked | The question is written by the helper, from what it received and from what it read. It shows the program, the arguments, the folder, the account and the starts, in full |
| A text so long that part of the question is outside the screen, which Windows would cut without saying it | A long question becomes several windows ("part 1 of 2"), and each needs a yes |
| The request holds something that the question does not show | The helper accepts only the fields of a task, never a definition, and a field that it does not know is an error |
| Texts that deceive the reader: hidden characters, characters that reverse the order, new lines, spaces of other kinds | Refused, not removed |
| Texts too long to be read in a window | Refused: at most 260 characters for a path, 500 for the arguments, 2,000 for the questions about events |
| The program is replaced after the yes | The program, its start folder and the files named in the arguments must be on a drive of this PC, inside Windows or `Program Files`. Nobody but the administrators may be able to replace them or a folder above them, nor to add a file next to the program, which could load it. Links are followed, and each step is checked |
| `%windir%`, whose value any program of the user can change, or `$(Arg0)`, chosen by who starts the task | Refused in the program, in the arguments and in the folder |
| An event, which any program can write, starts the task or chooses its arguments | The helper reads who can write in the log and says in its question if everybody can: then everybody can start the task, but not choose what it does. It refuses new values of the event for the program ([details](events.md#start-a-task-when-an-event-happens)) |
| A name without a path, found where another program put it first | The complete path is required, without `..` |
| A shell, such as PowerShell, which does whatever its arguments say | Allowed, with a warning in the preview and another in the question. The files that are named must be protected like the program |
| An ordinary task, already prepared by another program, that gets full rights | The account of a task cannot be changed. If `from` is not the present state, nothing is done |
| The task, once made, is changed by a program of the same user | Its permissions let that user only read it. By default Windows would give full control to who creates it |
| The PC changes while the question is open | After the yes everything is checked again. A very short moment remains between that and the writing |
| A deletion used to do damage | Nothing in `\Microsoft\Windows\` can be deleted. One that cannot be undone from here needs a yes in the same window |
| A definition changed in the history file before an undo | The helper refuses every definition. The app puts one back only as an ordinary task, and removes it if it turns out to be something else |
| The permission prompt is answered with another administrator | "The user" is who runs the app, read by the helper from the pipe, not who answered. The window shows the name |

Warnings for the user, in the preview: a shell, Local System, administrator rights, an event that every program can write, a task of another program or in a folder of Microsoft
(that program may stop updating, or make the task again).

The arguments of a task can be read by every program of its user and stay in the history of this app: the form says not to write
passwords there. Tasks with a saved password are never edited: nobody can read it back, so it would be lost.

The tests of all this pass in a virtual machine ([what they cover](vm-tests.md)).

## Updates

How they work is in [Updates](updates.md). The app downloads as a normal user, and the helper never uses the network.

| Threat | Measure |
|---|---|
| A false version on the page of the project, or on the way | The app contains the public half of a key. A description that is not signed with the other half is not even read, and the installer must have the size and the SHA-256 written in it |
| A version published without its tests | The key is used only by the workflow "Release", after every test of the same run has passed |
| Another program changes the file after the check | The helper receives the bytes, checks them in memory, and writes them where only administrators can write. The file in the folder of the user is never run |
| An older version of ours, with a known defect | Only a higher number is accepted, by the app and by the helper. The number is part of what is signed |
| A program that controls the app asks for an update | It can only get a newer version of this app, signed by us, after the permission prompt |
| Files that the installer writes while it works | In the same protected folder, not in the temporary one of the user |
| The new app inherits administrator rights | It is opened by the app of before, not by the helper |

Not covered:

- **Who controls the GitHub account of the owner** can change the code and the workflows, and publish. Two-factor sign-in on that account matters more than anything here.
- **The first installation** trusts GitHub, and Windows says that the publisher is unknown. The certificate is for this.
- **Who blocks the network** can keep an old version in place: the app does not say so by itself, but does when asked.

## Policy

The rules live in `rsvc-core` and are applied twice: by the app, to explain them, and by the helper, to enforce
them.

| Class | Examples | Behavior |
|---|---|---|
| Protected by Windows | Launch-protected services, such as antivirus ones | No change offered; the reason is shown |
| Essential | RPC, DCOM, security accounts, sign-in sessions, power, Plug and Play | Only starting is allowed |
| Sensitive | Firewall, Windows Update, event log, network, audio | Strong warning that names the consequence |
| Other | Everything else | Normal preview |

The class of a service also counts for those it needs: a change that would stop or block an essential or protected service is
refused, and a warning names every sensitive service that is reached.

For tasks the folder decides, because only administrators can write in those of Microsoft:

| Where the task is | Running, enabling, disabling | Creating, editing, deleting |
|---|---|---|
| `\Microsoft\Windows\` and every path written in a strange way, such as with `..` | Normal preview | Refused |
| The rest of `\Microsoft\` | Normal preview | Strong warning |
| Elsewhere | Normal preview | Normal preview, with a warning if it runs a program of somebody else and was not made with this app |

The lists are in `rsvc_core::policy` and their effect is [tested in a virtual machine](vm-tests.md) on some of their services. They are part of the code, not
an editable file: otherwise any program could weaken them.

The history is a file that any program of the user can change. A false record can only make the app propose a preview: the policy
applies to an undo as to any other change, and the user has to confirm it.

## Remaining risks

- **The window for the password** is the usual one of Windows, not on the protected screen of the permission prompt: a program of the
  same user could show an identical one, as for any other password.
- **Malware already running as the same user** could manipulate our app while the helper is active. Microsoft does not
  consider UAC a complete security boundary, and neither do we. The closed list of commands limits the damage, and so does the short life of
  the helper, unless the user [unlocks](#unlocked).
- **Unlocked and forgotten**: there is no longest time. The helper stays also while Windows is locked, or the PC sleeps.
- **A log made larger, or turned on**, needs no yes: it can only take space, up to the size written in the preview. An analytic one can also slow the PC down; the yes is asked if it holds events, because turning it on deletes them.
- **An ordinary task** can be changed by every program of the same user, before and after this app writes it. It has no more rights than
  that program already has, but it starts again after a restart.
- **A task with administrator rights that runs as the user** can be started by every program of that user, at any time, because Windows
  lets who can read such a task start it. It does only what was accepted in the window of the helper. One of Local System cannot be started.
- **A yes given without reading.** The window of the helper says everything, but nobody can make a person read it. This is why it opens
  only when something is written with full rights, or lost.
- **A yes on a PC with the permission prompt switched off**, or in a session where every program has administrator rights: the programs of the
  user can press the buttons of the helper. On such a PC they could also make the task by themselves.
- **Programs in `Program Files` with wrong permissions**: some installers let everybody write in their folder. The helper refuses them,
  and the user has to correct the folder or use the Windows console. What a safe program loads later, such as a file of settings or a
  library elsewhere, is not checked: it is not written in the task.
- **What a shell does** is not understood, only the files named in its arguments are looked at. `powershell -Command` can download and run
  anything.
- **A task with full rights made by another program** keeps its permissions after an edit. If they let its user change it, that stays so:
  tightening them could stop the program that made it.
- **Copy in another folder**: where the user can write, the helper file can be replaced. This is why the
  [installer](distribution.md) accepts only `Program Files` and there is no portable version.
- **Unsigned releases**: SmartScreen and antivirus programs may warn. The first release comes out like this
  ([decision](decisions.md) 163), and its [updates](#updates) are signed with a key of our own.

## Replacing the Windows consoles

`.msc` files are opened by `mmc.exe` through the `MSCFile` association. The replacement changes the command of that association
to `rsvc-launcher`, which opens the app or passes the request on. It passes its
[test](distribution.md#installer) in a virtual machine.

- Opt-in, for the whole PC (`HKLM`). **Never through `HKCU`**: a normal program can write there,
  and malware has used exactly that association to gain administrator rights.
- `rsvc-helper` does it, started through the permission prompt with `--consoles=` and the names of the chosen ones, or
  `none`, and nothing else. Any
  program could ask for the same, but it could only get this choice, after a yes of the user.
- Only the installed copy, in `Program Files`, can turn it on. Windows starts the launcher also for programs with full rights: it
  must not be a file that a normal program can replace.
- It starts only from the command of Windows, with or without quotes around `mmc.exe` (some versions of Windows 11 have them), and going back writes the one without. If there is another command, somebody chose
  it: it is left alone. So there is no saved value that could be lost or changed.
- Services, Task Scheduler and Event Viewer are chosen separately. The choice is in the command itself, before the file, so only an administrator can change it.
- The launcher reacts only to the full path in `System32` of a chosen one, alone or with `/s`. Everything else,
  such as the services of another computer, goes to the real `mmc.exe`, by full path, with the arguments unchanged.
- Who already has administrator rights given by the prompt gets the Windows console: the app never runs elevated.
- If the app is missing, or ends with an error in the first 5 seconds, the launcher opens `mmc.exe`. A bug of ours must not block other
  consoles.
- The copies of the app talk through named events, which carry no data: another program could at most bring the window to the front, or keep
  a new one from opening.
- Uninstalling puts the Windows command back first. If that fails, nothing is removed.
- No system file is modified, and `mmc.exe` is not redirected with "Image File Execution Options", as HyperTask does with
  `taskmgr.exe`: that program is only the Task Manager, while `mmc.exe` opens every console.

Not covered: `eventvwr.exe`, which `Win+R` prefers when one types only `eventvwr`, and which for an administrator starts with full rights; programs that start `mmc.exe services.msc` directly, "Run as administrator" on the file, and Services inside Computer
Management.
