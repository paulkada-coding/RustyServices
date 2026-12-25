# Security

An app that changes services with administrator rights is an attractive target. The aim is that
installing it does not make the PC easier to attack.

## Principles

1. The app runs as a normal user. Reading never asks for elevation.
2. Only `rsvc-helper` runs elevated: small, no interface, no network, no plugins.
3. No permanently running component, and no service or scheduled task of our own.
4. Protections that Windows puts on a service are respected, never worked around.

## Reading

What the app shows was written by others: any program can create a task with the name, author and description it likes.

- These texts are only displayed. "Declared author" is labelled as such.
- A description can point to a library that contains it. It is opened only as data, and never from the network: that would make the
  PC contact a stranger's server, and identify the user to it, just by looking at the list.
- To say who made an entry the app opens the files it names, only to read them. A file on the network is not opened, for the same
  reason, and neither is one on a drive letter that is another computer. Certificates that are not on the PC are not looked for, and
  revoked ones are not recognized: checking would need the network.
- "Hide Windows" is a convenience, not an antivirus. A program that already has administrator rights can add itself to a folder of
  Windows or change a registered component; the filter only makes sure that a normal program cannot pass for Windows.
- On a PC that belongs to a company domain, turning the identifier of an account into its name can ask the server of the domain.
- "Open Windows Services" starts `mmc.exe` by its full path. The permission prompt that follows is that of Windows.

## The helper

It starts at the first change, through the normal Windows permission prompt (UAC). It exits when the app closes
or after 5 minutes without commands. It has no window, and its only argument is the name of the pipe, or the choice
of [the consoles](#replacing-the-windows-consoles).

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

The helper accepts only the [listed commands](architecture.md#making-a-change). There is no "run this program" and no
"write this registry value". It does not trust the names or the lists it receives: it works out on its own what the change would be on
the PC as it is now, and executes only if the request is identical. Then it reads the result back.

For the same reason some properties of a service cannot be changed from here. A command to run when it fails would be a way to run any
program with full rights: an existing one can be kept or removed, never written.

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

The lists are in `rsvc_core::policy` and their effect is [tested in a virtual machine](vm-tests.md) on some of their services. They are part of the code, not
an editable file: otherwise any program could weaken them.

The history is a file that any program of the user can change. A false record can only make the app propose a preview: the policy
applies to an undo as to any other change, and the user has to confirm it.

## Remaining risks

- **The window for the password** is the usual one of Windows, not on the protected screen of the permission prompt: a program of the
  same user could show an identical one, as for any other password.
- **Malware already running as the same user** could manipulate our app while the helper is active. Microsoft does not
  consider UAC a complete security boundary, and neither do we. The short life of the helper and the closed list
  of commands limit the damage.
- **Copy in another folder**: where the user can write, the helper file can be replaced. This is why the
  [installer](distribution.md) accepts only `Program Files` and there is no portable version.
- **Unsigned releases**: SmartScreen and antivirus programs may warn. Code signing should be in place before M3 is
  distributed, and is a requirement for M4.

## Replacing the Windows consoles

`.msc` files are opened by `mmc.exe` through the `MSCFile` association. The replacement changes the command of that association
to `rsvc-launcher`, which opens the app or passes the request on. It passes its
[test](distribution.md#installer) in a virtual machine.

- Opt-in, for the whole PC (`HKLM`). **Never through `HKCU`**: a normal program can write there,
  and malware has used exactly that association to gain administrator rights.
- `rsvc-helper` does it, started through the permission prompt with `--consoles=services`, `tasks`, `both` or
  `none`, and nothing else. Any
  program could ask for the same, but it could only get this choice, after a yes of the user.
- Only the installed copy, in `Program Files`, can turn it on. Windows starts the launcher also for programs with full rights: it
  must not be a file that a normal program can replace.
- It starts only from the command that every Windows has, and going back writes that one. If there is another command, somebody chose
  it: it is left alone. So there is no saved value that could be lost or changed.
- The two consoles are chosen separately. The choice is in the command itself, before the file, so only an administrator can change it.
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

Not covered: programs that start `mmc.exe services.msc` directly, "Run as administrator" on the file, and Services inside Computer
Management.
