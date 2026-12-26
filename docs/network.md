# Who uses the network

Design of milestone [M7](roadmap.md#m7-who-uses-the-network). **Nothing is written yet**: the code starts after
the fifth [part](events.md#parts) of M6. The user has confirmed the [choices](#choices). It offers at least everything that the two Windows tools do, as [asked by the
user](#choices). When a part is done, what it says moves to the document it belongs to, and here only a link remains.

## Why

The app says that a service is running, not that it is waiting for connections from outside. Windows shows the ports in Resource Monitor, by
process, and the rules of the firewall in a console of their own: 532 on the reference PC, without saying which of them matter now.

The details of a service will say it: **on which ports it waits, whether from the network or only from this PC, and which rules of the
firewall are about it**. A new [tab](#the-tab) has all the rest of the two Windows tools: every rule, port and connection, the settings of
the firewall and the traffic.

## What is read

| What | From where |
|---|---|
| TCP ports on which a program waits, UDP ports that are open, over IPv4 and IPv6, with the process | `GetExtendedTcpTable`, `GetExtendedUdpTable` |
| The service that opened a port | `GetOwnerModuleFromTcpEntry` and the three like it |
| The rules of the firewall of this PC, and those of a company | [The registry](#where-the-rules-are-read) |
| Firewall on or off, what it does without a rule, kind of the network in use | `INetFwPolicy2` |

Also the open connections, the traffic and the rules of IPsec are read, only while [their page](#the-tab) is open.

### Whose port is it

The first line that applies decides.

| Case | Answer | Reference PC, 71 lines |
|---|---|---|
| Windows names a service, and that service is now in that process | It is of that service | 45 |
| Windows does not name it, and the process holds only one service | It is of that service | 4 |
| Windows does not name it, and the process holds several | **Of the process.** Each of its services shows the port, with "Windows does not say which of these opened it" | 2 (`lsass.exe`, three services) |
| Process 4, `System` | Of Windows itself, and of no service | 8 |
| A process without services | Of no service | 12 |

- Windows can also answer with the name of a program. It counts only if a service with that name is in that process.
- The documentation says that a normal user can receive an empty name for the programs in the folder of Windows. It did not happen here, but
  an empty name counts as no name.
- Between two reads a process can end, and its number can go to another one. The port is given to a service only if it was opened after that
  process started, and if the service has the same process number before and after the read. Otherwise it is read again.
- `System` is the difficult case: file sharing answers on port 445 from inside the kernel, on behalf of `LanmanServer`. Windows does not say
  so, and the app does not guess. In the tab they are under "Windows".
- A port opened by a program that the service started is not of the service.

### Ports that are not waiting

A UDP port has no "waiting" state: it is open also when a program only sends. Windows says whether the program chose the number
(`SpecificPortBind`) or received any free one. Of the 52 UDP lines here, 25 are of the second kind. They are counted in one line, "and 5
temporary ports", and do not count for the filter.

### Where the rules are read

| Way | Time | What is missing |
|---|---|---|
| `INetFwPolicy2`, the documented objects | 54-263 ms, half of the times under 104 | The identifier of a rule, and **the package it is limited to**: 88 rules seem open to every program, and are not |
| WMI, used by PowerShell | 1.1-5.9 s for the names alone. Program, service and ports are other questions | Nothing |
| The registry, `...\SharedAccess\Parameters\FirewallPolicy\FirewallRules` | 37-362 ms, half of the times under 51 | Nothing |

The app uses the registry. Microsoft [documents this
text](https://learn.microsoft.com/openspecs/windows_protocols/ms-gpfas/2efe0b76-7b4a-41ff-9050-1023f8196d16) for the rules of a company,
which are in another key, and not for those of the PC; and the document lacks at least `PFN`, the package. So:

- A field that the app does not know makes the rule "holds something that this app does not know": it is shown, the field is left as it is
  by an edit, and the rule is never used to say that a port is let in.
- The number of rules is compared with that of `INetFwPolicy2`. If they differ, the app says that the rules could not be read with
  certainty.
- Names such as `@FirewallAPI.dll,-28502` (449 of 532) are resolved as the descriptions of the tasks, never from the network. 71 stay as
  they are also with the functions of Windows: then the app shows the text as it is.

### Whose rule is it

| The rule names | It is about |
|---|---|
| A service | That service: 165 rules, 63 of them on, for 32 names, 3 of which do not exist on this PC |
| A program that is that of a service, not `svchost.exe` | That service: 15 rules, 4 programs. If more services use the program (`lsass.exe`, 6), all of them, and it says so |
| Another program, or `System` | No service: it is in the tab |
| A package | No service: 88 rules, in the tab |
| Nothing: it is for every program | No service: it is in the tab. 3 rules here, all limited to an address or to a network card. If one of them lets in or blocks a port of a service, the line of that port names it |

The details of a service list only the rules about that service. All the others are only in the [tab](#the-tab).

Together, 38 services have at least one rule, on or off.

## What can be said for certain

| Question | Answer |
|---|---|
| Does the port accept only from this PC? | **Yes, for certain**, if its address is `127.x.x.x` or `::1`. Another program can pass on what arrives from outside, as `netsh interface portproxy` does: so "directly only from this PC" |
| Does it accept from the network? | It **listens** on the network, on every address or on one. Not that it can be reached: a router, the service itself or another program can refuse |
| Is there a rule that lets it in? | Yes, if every field of the rule is known and matches: direction, program, service, protocol, port, network in use, address |
| Does the firewall let it through? | **Not for certain.** Other programs, and Windows itself, add filters that a normal user cannot read (see [measurements](#measurements)) |

So the app never says "reachable", "open" or "safe". It says what it has read:

| Words | When |
|---|---|
| "A rule lets it in on this network" | An active rule matches. If it is limited: "only from the local network", "only from some addresses" |
| "A rule lets it in only on one address, or one network card, of this PC" | The rule has that limit, and the port is on every address |
| "A rule lets it in on private networks, not on this one" | It matches only for another kind of network |
| "No rule lets it in" | None matches, and Windows blocks what has no rule |
| "A rule blocks it" | An active rule that blocks matches: it [wins](https://learn.microsoft.com/windows/security/operating-system-security/network-security/windows-firewall/rules) over those that allow |
| "The firewall of Windows is off on this network" | |
| "Not known", with the reason | A rule with an unknown field could matter; a port written as a word (`RPC`, `IPTLSIn`) and no other rule matches; two networks of different kinds in use and the port is on every address; rules not readable; the firewall of another company is registered in Windows |

On the reference PC, of the 44 lines that listen on the network with a chosen port: **20 have a rule for the network in use** (6 of them
only from some addresses), **5 only for another kind of network, 19 none**. This leaves out the 3 rules without a program, which are valid
only on one address or one network card of this PC. A first count that ignored that limit said "let in" for all 44: this is why an unread
field must never count as a yes.

## What the details say

```text
│ NETWORK                                │
│ Waits for connections on 3 ports       │
│                                        │
│ TCP 5040   from the network            │
│   A rule lets it in on this network    │
│ UDP 5050   from the network            │
│   A rule lets it in on private         │
│   networks, not on this one            │
│ UDP 1900   only from this PC           │
│ and 5 temporary ports                  │
│                                        │
│ Firewall rules: 4, 2 of them on        │
│ [Show them]  [New rule…]               │
```

- It is under "What it needs". A stopped service has only its rules. One without ports and without rules has one line: "No ports, no rules".
- IPv4 and IPv6 are one line if they say the same.
- "Show them" opens the [tab](#the-tab) on the rules of this service.

| Case | What it says |
|---|---|
| The process is shared and the service is not known | The port, and "Opened by the process it shares with *names*: Windows does not say by which" |
| Ports not readable | The same words as any other failed read, with the number. Never "no ports" |
| Rules not readable, ports read | The ports, and "Firewall: not known" |
| Rules of a company, which can make those of the PC useless | "Set by the administrator of a company", and the local ones are "ignored" if the policy says so |

**The filter.** "Network" in the left column of the services: those that surely have a chosen port, or an active rule about them. On this PC
9 services have such a port for certain, and a tenth only a temporary one. The three of `lsass.exe` are "not known", and the status bar
counts them, as for the other filters.

## The tab

The Windows console works on every rule, also on those of programs, of packages and of nobody. Those have no place in the details of a
service, so there is a fifth tab, **Network and firewall** (`Ctrl+5`), after that of the [logs](events.md#the-tab), which is made first, with everything. Its left column has pages instead of filters:

| Page | What it lists | Needs the permission |
|---|---|---|
| Ports | Every port that is waiting: program, service, address, number, protocol, what the firewall says | No |
| Connections | Every open TCP connection: program, service, the two addresses and ports, state. With the permission also lost packets and delay | Only for the last two |
| Traffic | Programs that use the network, with whom they talk, bytes sent and received each second, graphs | Yes |
| Incoming rules, outgoing rules | Every rule of the PC and of a company | No |
| Connection security | The IPsec rules | Yes: refused here to a normal user |
| Active now | The rules that apply now and the IPsec associations | Only for the associations |
| Firewall | The three kinds of network with all their settings, and the settings of IPsec | No to read |

- Search works on every page. The rules can also be filtered by kind of network, by on or off, by group, and by service. The columns are
  those of the Windows console, and can be chosen.
- A page that needs the permission says so and has a button, "Show with administrator rights", which
  [unlocks](ui.md#the-right-side-of-the-status-bar) as the status bar does. The app never asks by itself.
- Choosing a program in "Traffic" filters the ports and the connections too, as in Resource Monitor.
- "Hide Windows" does not act on the rules: one about a program of Windows can have been written by anybody.
- "Open Windows Defender Firewall" (`wf.msc` through `mmc.exe`, by full path) and "Open Resource Monitor" are in the `⋯` menu, as for the
  other tools.

## Measurements

Reference PC, 2026-12-26, as a normal user and without the permission prompt, with PowerShell scripts that call the same functions of
Windows. Nothing was changed, no port was opened and no other computer was contacted. `rsvc-probe --network`, to repeat them in Rust, comes
with the first part.

| What | Result |
|---|---|
| One table of ports, of four | 0.1-0.4 ms; 2.3 ms the very first |
| Lines | 71 in one read: 19 TCP and 52 UDP. 65 in a later one |
| **Name of the service, for all of them** | **9-28 ms**, usually 0.1-0.4 ms each, sometimes one of 5-15 ms |
| Refused, "access denied" | 16 lines of 71: `lsass`, `wininit`, `services`, `dasHost` and a service with a program of its own |
| Wrong name | Never: in the 43 lines of an `svchost.exe` with one service, the name was that service |
| Processes with several services | 5, of which 2 have ports. For `RpcSs` and `RpcEptMapper` Windows says `RpcSs`; for `lsass.exe` it says nothing |
| Compared with `netstat -ano`, three times | The same 55 ports each time |
| How often the ports change | 25 reads in 50 s: 5 changes, 3 without the temporary ports |
| All the TCP connections, with the ports that wait | 62 lines, 0.1-0.2 ms for each of the two tables |
| Rules | 532: 293 for incoming connections, of which 145 on. None blocks |
| Kind of rule | 165 for a service, 276 for a program, 88 for a package, 3 for everything |
| Names used by more than one rule | **129 names for 318 rules**, up to 16 with the same one. In 24 cases some are on and some off |
| Other lists of rules | 162 written by Windows to limit 55 of its services, 3 of the same kind that can be changed, 394 for packages. The Windows console does not show them |
| State of the firewall for the three kinds of network | 29-149 ms |
| All the settings of one kind of network, and those of IPsec, through WMI | About 40 ms each |

What a normal user can do:

| | Read | Change |
|---|---|---|
| Ports, connections and processes | Yes | - |
| The service that opened a port | Of `svchost.exe` yes. Not of the programs that the user cannot open | - |
| Rules, state and settings of the firewall | Yes | No: only administrators, as the permissions of the registry say |
| IPsec rules and associations, through WMI | **No**: "access denied" | No |
| Lost packets and delay of a connection | Only after an administrator [turned their count on](https://learn.microsoft.com/windows/win32/api/iphlpapi/nf-iphlpapi-setpertcpconnectionestats) | No |
| Filters of the Windows Filtering Platform, on which the firewall of Windows is built | **No.** `netsh wfp show filters`: "access denied" | No |

**Could not be measured:**

- `netstat -abno`, asked by the roadmap: it needs administrator rights. To be done in the virtual machine.
- The traffic of each program, the IPsec rules and their associations: the same.
- The rules of a company: this PC has none. Where they are and how they are combined comes from the documentation.
- The filters read with the functions of Windows: `FwpmEngineOpen0` failed with error 50, and it is not known whether the script or Windows
  is the cause. The refusal above is of `netsh`.
- Whether a port can really be reached: no other computer was used.
- A firewall of another company: none is registered here.
- The times right after the PC starts, and those in Rust.

Target: under 5 ms for the tables every 2 s, under 200 ms from the selection to the rules, and nothing on the UI thread.

## When it is read

| What | When |
|---|---|
| Ports | With the list of the services, every 2 s: it is needed by the filter, and costs less than that list. The name is asked only for a line that was not there before |
| Connections | Every 2 s, only while their page is open |
| Traffic, lost packets, delay | Only while their page is open and the helper is running. When the page closes, the count is turned off |
| Rules and settings of the firewall | At start, after everything else; on F5; when the window comes back after more than 60 s; after a change made by the app; on selection, if they are older than 10 s |
| IPsec | When its page opens, and with F5 |

- **The rules are never on a timer.** The page says when they were read.
- A worker of its own: a firewall that does not answer stops neither the services nor the tasks.
- When the window is minimized nothing is read, as for the rest.

## What the Windows tools do

The complete list. **Everything is offered**: the user asked for at least what Windows does, without exceptions. "Part" says [when](#parts).

| Windows Defender Firewall with Advanced Security | Here | Part |
|---|---|---|
| **Reading** | | |
| Incoming and outgoing rules, with columns to choose, order, filters by network, state and group | The two pages of the rules | 2 |
| All the properties of a rule: program, package, service, protocol, ports, ICMP, addresses, networks, kinds of interface, users, computers, "only if secure", "goes before the blocks", edge traversal | In words, and with the value | 2 |
| State and settings of the domain, private and public network | Page "Firewall" | 2 |
| Connection security rules | Their page | 5 |
| Monitoring: active rules, active connection security rules, main and quick mode associations | Page "Active now" | 2, 5 |
| Exports a list as text | Every page: a text file or the clipboard | 2 |
| Help, "Diagnose / Repair" | They open those of Windows | 2 |
| **Rules** | | |
| Turns a rule on and off, also several together or a whole group | Yes | 3 |
| New rule for a program, for a port, predefined, custom | The same four starting points, then one form. For a service, already filled in from its details | 4 |
| Edits every property | Yes, all those above | 4 |
| Deletes, cuts, copies and pastes a rule | Delete, and "Duplicate" | 4 |
| **Settings of each kind of network** | | |
| Turns the firewall on and off | Yes | 3 |
| What happens to incoming connections (block, block all, let in) and to outgoing ones | Yes | 3 |
| Which network cards are protected | Yes | 3 |
| Notifications, answers to multicast | Yes | 3 |
| Log: file, largest size, what is blocked, what is let in | Yes, and opens the file | 3 |
| Rules of the PC together with those of a company | Shown. Also in Windows only the policy of the company can change it | 2 |
| **Connection security (IPsec)** | | |
| New rule: isolation, exemption, server to server, tunnel, custom; edits, deletes, turns on and off | Yes | 5 |
| Usual methods for keys, protection of the data and authentication; exemption of ICMP; who can use a tunnel | Yes | 5 |
| **The whole policy** | | |
| Exports it to a file, imports it, goes back to the initial one | Yes, always with a copy first | 6 |

| Resource Monitor, "Network" | Here | Part |
|---|---|---|
| Listening ports: process, address, port, protocol, state of the firewall | Page "Ports", with the service too | 1 |
| TCP connections: addresses, ports, lost packets, delay | Page "Connections" | 1, 7 |
| Programs that use the network, and with whom, bytes sent and received | Page "Traffic" | 7 |
| Graphs | Page "Traffic" | 7 |
| Filters by the chosen processes | Yes | 7 |
| Ends a process, or it and those that it started; suspends it; resumes it | Yes | 7 |
| Analyzes what a process is waiting for | Yes | 7 |
| Searches online for a process | Opens the browser of the user with the name of the program, only when pressed | 7 |

Two limits are those of the Windows tools too, not ours: the rules of a company can only be seen, and `wf.msc` as Windows opens it is about
this PC. Another PC, or the policy of a company, needs a console that an administrator builds by hand in `mmc.exe`, or another tool: whether
`wf.msc` alone can really not do it is [to be verified](#to-be-verified).

## Changes

Only designed: no code before the reading parts are in `main`.

```rust
SetRulesEnabled { rules: Vec<RuleSeen>, to: bool }          // `RuleSeen`: identifier, and a fingerprint of the text that the user saw
CreateRule      { id: RuleId, draft: RuleDraft }            // of the firewall or of IPsec
EditRule        { rule: RuleSeen, from: RuleDraft, to: RuleDraft }
DeleteRule      { rule: RuleSeen }
SetNetwork      { network: Network, from: NetworkSettings, to: NetworkSettings } // Domain, Private or Public
SetIpsec        { from: IpsecSettings, to: IpsecSettings }
ExportPolicy, ImportPolicy { file: PathBuf, fingerprint: Hash }, ResetPolicy
EndProcess      { process: ProcessSeen, children: Vec<ProcessSeen> }, SuspendProcess, ResumeProcess // `ProcessSeen`: number and start time
```

- All are done by the helper, because Windows lets only administrators do them. Only the processes of the user are ended by the app.
- **A rule is found by its identifier, never by its name.** The documented `INetFwRules::Remove` takes a name, and here 318 rules share
  theirs with others: it could delete another one. So the changes go through the WMI classes used by PowerShell (`MSFT_NetFirewallRule`,
  `MSFT_NetConSecRule`, `MSFT_NetFirewallProfile`), which have the identifier. They are slow, about a second, and that is acceptable for a
  change. The registry is only read: writing there would go around the firewall service.
- `RuleDraft` has every property of the table above. Creating fails if the identifier exists.
- If a fingerprint is not the present one nothing is done, as for the other changes. An edit writes only what differs and is read back: if
  anything else changed, the previous rule is put back. So also a rule with a field that the app does not know can be edited: that field
  stays, and the preview names it, as for the [tasks](security.md#tasks-with-full-rights).

| Change | Preview | Permission | Undo |
|---|---|---|---|
| Turn on or create a rule that lets in | Which ports, from whom, on which networks, and which programs answer now | Prompt, and a yes in the window of the helper | Turns it off, or deletes it if nobody changed it |
| Turn off a rule that lets in | That who connects from outside will not be able to any more | Prompt | Turns it on, with the yes |
| Turn off or delete a rule that blocks | What it was stopping | Prompt and yes | The previous state |
| Create or turn on a rule that blocks | What will stop working. Strong warning for Windows Update, antivirus and the network services | Prompt and yes | Deletes it, or turns it off |
| Turn a group on or off | Every rule in it, with the ones of other programs | As the most severe of its rules | Each one as it was |
| Edit | Each difference | Prompt; and yes, unless it only narrows a rule that lets in | Writes back the previous values |
| Delete | Whether it can be made again the same | Prompt; and yes if it blocks or cannot be made again | Makes the same rule again, with the same identifier |
| Turn the firewall off, let in everything that has no rule, leave a card unprotected | For which kind of network, and if it is the one in use | Prompt and yes, always | The previous setting |
| Turn it on, "block all", block outgoing connections | Which services with ports will not be reached, or which programs will not go out | Prompt; and yes for the outgoing ones | The previous setting, with the yes |
| Notifications, multicast, log | What changes | Prompt; and yes to turn the log off | The previous setting |
| IPsec rules and settings | With whom connections will need it, and that a mistake can cut the PC off from its network | Prompt and yes | The previous rule or setting. Not the key: see below |
| Export | None: nothing changes | Prompt | - |
| Import, go back to the initial policy | How many rules there are now, that all of them can be lost, where the copy is | Prompt and yes, always | Imports the copy. What other programs changed in between is lost: the preview names it |
| End a process | Which services and windows it holds, and that what is not saved is lost | None for those of the user, except the usual yes in the preview. Prompt and yes for the others | **None.** A service can be started again |
| Suspend, resume | What will stop answering | The same | The other one |

**Copies.** Before a deletion the app writes the text of the rule in `%LOCALAPPDATA%\RustyServices\deleted\`, as for the tasks. Before an
import or a reset the helper exports the whole policy in a folder of `ProgramData` where only administrators can write, the same that
[M6](events.md#changes) proposes for the logs. Without the copy, nothing is done.

**Files chosen by the user.** The helper never writes where the user says: it exports in its own folder, and the app copies the file from
there with the rights of the user. For an import it copies the file into its folder first, checks that the fingerprint is the one that the
user saw, and uses the copy. The documented way to import and export is `netsh advfirewall`: the helper starts it by full path, with a fixed
command and a file name of its own. It is the only program that it starts.

**The shared key of IPsec** is a password: the window of the helper asks for it, and it never reaches the app, the pipe or the history, as
for the [account of a service](security.md#account-of-a-service). Windows keeps it readable by administrators: the form says so, as the
console does.

**Reading with the permission.** Until now the helper only makes changes. Here it has to read too: the IPsec rules and associations, the
traffic, the lost packets. These are three more requests, without arguments, that change nothing except turning those counts on and off.
Principle 1 of [security](security.md#principles), "reading never asks for elevation", has to say "except what Windows shows only to
administrators, and only when the user asks".

## Security

The danger of the reading parts is a **false reassurance**; that of the others is a program that controls the app and **opens the PC**.

| Threat | Measure |
|---|---|
| **Reading** | |
| A port given to the wrong service | Only the [five cases](#whose-port-is-it); in doubt it is of the process |
| "No rule lets it in" read as "nobody can enter" | The words say only what was read. Never "safe" or "closed", and no green colour |
| A rule with a deceiving name: "Windows Update", hidden characters, reversed text | Shown as text, with the program it is really about under it. Hidden characters become `?`, texts are cut at 300 characters |
| The name or the program of a rule points to a file on the network | Never opened, as for the [descriptions of the tasks](security.md#reading) |
| Rules too long or too many | At most 64 KB for one and 20,000 in all; beyond, "not known" |
| With whom the user talks | It stays on the screen: not in the history nor in the logs. Names of other computers are not looked for: it would tell the network what the user is looking at |
| A normal program uses the helper to see the traffic and the IPsec rules, which Windows hides from it | Possible only while the helper is running, for who controls the app. The answers never contain keys |
| **Changes** | |
| A hostile program opens the PC while the helper is running, also [unlocked](security.md#unlocked) | Whatever lets more in needs a yes in the window of the helper, which programs without administrator rights cannot press |
| The same program stops the updates or the antivirus from talking to the network, or ends or suspends their processes | Every new block, and every process that is not of the user, needs a yes. Essential and protected processes are refused, with the [policy](security.md#policy) of the services that they hold |
| It turns the firewall off for a kind of network that is not in use, hoping that nobody looks | The question names the kind of network and each setting that changes |
| It asks for a rule and the window says something else | The question is written by the helper from what it received and read. It accepts only the fields of the drafts, never a text to be written as it is |
| An edit that seems to narrow and widens instead | The helper compares the fields by itself: only fewer ports, addresses, networks, users or computers, or a more precise program count as narrower. In doubt, a yes |
| A rule for a program that everybody can replace, for every program, or for `svchost.exe` without a service | Allowed, because Windows does, with a strong warning in the preview and in the question |
| `%windir%` or another variable changed by a program | The question shows the text and the path that it means for the firewall service, not for the user |
| A policy file prepared by others | Nobody can say what it holds before importing it, and the question says so. After it, the app lists every rule that is new, changed or gone, and offers the undo |
| The file is changed after the yes, or is a link | The helper uses its own copy, checked against the fingerprint, and follows no link |
| The path of the log used to overwrite a file | Only a file `.log` that does not exist or is already that log, on a drive of this PC, in a folder where only administrators can write |
| A process number used again by another process | The start time must be the same |
| A copy or a history file changed before an undo | An undo is a change like any other, with the same yes. The copies of the whole policy are where only administrators can write |
| The PC changes while the question is open | After the yes everything is checked again |

Remaining risks: a program with administrator rights can change the firewall without this app, and the filters of others are not seen. A
program that controls the app can turn off a rule that lets in, and so make a service unreachable: it is a nuisance, the history shows it,
and it can be undone.

**About a rule already written.** [Security](security.md#unlocked) says that while a helper is running a program can stop and disable the
firewall. On this PC the permissions of `mpssvc` and `BFE` give administrators neither the stop nor the change of their settings, so Windows
should refuse; but they let them change those permissions. To be tried in the virtual machine: if it is not so, stopping or disabling
`mpssvc` and `BFE` must need the same yes as turning the firewall off, otherwise that yes would be useless.

## Where it goes in the code

| Crate | What |
|---|---|
| `rsvc-core` | A new folder, `network`: ports, connections, rules, drafts, settings; whose port and whose rule it is, whether a rule lets a port in, the cases of the words. Then plans, policy and undo. The traits `PortSource` and `FirewallSource`. No Windows code |
| `rsvc-network` (new) | From the text of a rule to `Rule`, reading the registry with `windows-registry`. `unsafe` denied |
| `rsvc-platform` | New files: `ports.rs` (`iphlpapi.dll`), `firewall.rs` (state, and WMI), `traffic.rs` (events of the network), and the processes in `process.rs` |
| `rsvc-engine` | The ports with the worker of the services, the rest with a worker of its own, and their parts of the snapshot |
| `rsvc-helper` | The commands and their questions, and the three requests that read |
| `rsvc-app` | The fifth tab, its pages and forms, the block in the details, the filter, the two Windows tools in `console.rs` |
| `tools/probe` | A new file, `network.rs`, for `--network` |

**No new rule on `unsafe`, and no new library**: `windows` only needs more parts of it (`Win32_NetworkManagement_IpHelper`,
`Win32_NetworkManagement_WindowsFirewall`, `Win32_System_Wmi`, `Win32_System_Diagnostics_Etw`).

```rust
pub trait PortSource {
    /// `known`: the lines of before, whose service is not asked again.
    fn ports(&mut self, known: &[Port]) -> Result<Vec<Port>, SourceError>;
    fn connections(&mut self) -> Result<Vec<Connection>, SourceError>;
}

pub trait FirewallSource {
    fn state(&mut self) -> Result<FirewallState, SourceError>; // each kind of network with its settings, and which are in use
    fn rules(&mut self) -> Result<Rules, SourceError>;         // with those that could not be understood
}
```

## Parts

The milestone is finished only with all of them. Each can be tried by itself.

| Part | What | Done when |
|---|---|---|
| 0 (done) | Measurements, this design | The user agrees with the [choices](#choices): done |
| 1 | The tab with ports and connections; the ports in the details of a service; the filter | In the virtual machine the ports are the same as those of `netstat -abno`, and none is given to a wrong service |
| 2 | Rules, settings and active rules, read-only | On invented data every rule of this page has a test; in the virtual machine the rules are those of `Get-NetFirewallRule` |
| 3 | Turn rules and groups on and off; all the settings of each kind of network | The [tests](#tests) of the changes pass |
| 4 | Create, edit, duplicate, delete rules | The same |
| 5 | Connection security: reading and changes | The same, with two machines |
| 6 | Export, import, initial policy | The same |
| 7 | Traffic, lost packets, delay, processes | The same numbers as Resource Monitor, within what changes from one second to the next |

At the end, every line of [the two tables](#what-the-windows-tools-do) is tried next to the Windows tool: if one is missing, the milestone
is not finished.

## Tests

**On any PC, with invented data**: the five cases of the ports; a process that ends and whose number is used again; a name of a program
equal to that of a service; the whole table of the words, with every field of a rule present, missing and unknown; a rule limited to one
address or one card; the package; blocks that win over allows; rules of a company with and without those of the PC; narrower and wider
edits; every property in the form, from the rule and back; hidden characters and texts too long. The real ports and rules are only read, to
compare them with `netstat -ano` and with the number given by Windows.

**In the virtual machine**, reading. To be added to [vm-tests.md](vm-tests.md) with the code.

| Tested | How |
|---|---|
| Ports | A test service that waits on TCP and UDP, IPv4 and IPv6, on `127.0.0.1`, on every address and on one: compared with `netstat -abno`, started as administrator |
| Shared process | Two test services in one process, each with a port: the right one, or "Windows does not say which" |
| Another program | A program started by the service opens a port: it is not of the service |
| Account without administrator rights | The same answers, or "not known": never different ones |
| Rules and settings | All, compared one by one with `Get-NetFirewallRule`, its filters and `Get-NetFirewallProfile` |
| Does the rule matter? | From a second machine, or from the host, connect to the port of the test service: with a rule, without, blocked, on another kind of network, with the firewall off. The words must never say more than what happens |
| Rules of a company | Written in the policy of the machine, also with "ignore the local ones" |
| Another filter | A test program adds a filter of the Windows Filtering Platform that blocks the port: the app still says only that a rule lets it in |
| Not readable | The permissions of the key changed: "access denied", not "no rules" |
| Traffic | A program that sends a known number of bytes: the page and Resource Monitor say the same. After the page closes nothing is left counting |

**In the virtual machine**, changes. The computers of GitHub are driven through the network, so the tests leave the existing rules alone and
check first that their connection does not depend on what they change. Import, reset and "block all" are tried only on Windows 11 inside a
virtual machine, which is driven from outside.

| Tested | How |
|---|---|
| Every line of the table of the changes, and its undo | `Get-NetFirewallRule`, its filters and the text in the registry, before and after: the same, identifier included |
| Every property of a rule | Each alone and all together, set from the app and then read in PowerShell; and the other way round |
| Same name | Three rules with one name: only the chosen one changes |
| Rules of others | With a field that the app does not know: turned on and off, edited; that field stays the same |
| Settings | Each one for each kind of network, as `Get-NetFirewallProfile` says |
| IPsec | Each kind of rule between two machines: they talk with it, and not with a wrong key. The key is not in the app, in the history or in the messages |
| Import, reset | A policy with rules added, changed and gone; the list of the differences is right; the undo gives back the same policy |
| Processes | A test program with a child: ended alone, then with it; suspended and resumed; one of Local System; a number used again; an essential one, refused |
| The question | It is there each time the table says so, and says all that changes. Answering no changes nothing |
| Requests that the app would not make | Another fingerprint, missing identifier, a rule of a company, a wider edit declared as narrower, a path for the export, a log over another file, a link in place of the policy: refused |
| The firewall service | Whether an administrator can stop or disable `mpssvc` and `BFE` |

## To be verified

| Question | Part |
|---|---|
| Does Windows name the service for a normal user also on Windows Server, on ARM and in a real shared process? | 1 |
| Can a TCP port be open while Windows does not list it as waiting? | 1 |
| How are the rules of a company written on a real PC, by group policy and by Intune? Can a normal user read both? | 2 |
| Which fields of the text are missing in the document of Microsoft, besides `PFN`? | 2 |
| Does `wf.msc`, as Windows opens it, offer anything that is not in the table above, such as another PC? | 2 |
| Does a change through WMI leave every other field as it is, also those that Windows does not document? | 3 |
| Does WMI make a rule again with the identifier that it had? | 4 |
| Can a rule that Windows brought with it be deleted and made again the same? At least 27 have fields that the usual functions do not show | 4 |
| Can the IPsec rules be read from the registry without the permission, as the others? Can a key be written back by an undo? | 5 |
| Does an import replace the whole policy or add to it? The documentation does not say | 6 |
| What does it cost to follow the traffic, and are lost packets and delay the same as those of Resource Monitor? | 7 |

## Choices

Confirmed by the user on 2026-12-26. They go in [decisions.md](decisions.md) with these numbers when the code starts.

| # | About | Choice | Why |
|---|---|---|---|
| 130 | What is offered | **At least everything that the two Windows tools do, reading included, without exceptions** | Asked by the user. It confirms 92, and rules out the first version of this design, which left out the rules of programs, IPsec, the settings and the whole policy |
| 131 | Where | A tab of its own, "Network and firewall", with a page for each thing, and the ports and rules of a service also in its details | 532 rules and the settings have no place in the details of a service. Four pages of seven are about the firewall, so "Network" alone would hide it; "Firewall" alone would hide ports, connections and traffic |
| 132 | Words about the firewall | "A rule lets it in" and "No rule lets it in", never "reachable" or "safe" | A normal user cannot see all the filters: a certain answer would sometimes be false |
| 133 | Ports of a shared process | Shown in all its services, saying that Windows does not say which | Hiding them would be worse; giving them to one would be a guess |
| 134 | Ports of Windows itself, such as 445 for file sharing | In the tab, under "Windows". In the details of no service | Windows does not say whose they are, although people know it |
| 135 | Rules read from the registry | Yes, with the checks of [this page](#where-the-rules-are-read) | The documented way hides that 88 rules are for one package only |
| 136 | When the helper asks for a yes | Whatever lets more in, blocks something new, touches a process that is not of the user or cannot be undone. Not what only closes | A yes asked for everything would be given without reading |
| 137 | What Windows shows only to administrators | A button, "Show with administrator rights". The helper reads it | The Windows tools ask for the same rights as soon as they open |
| 138 | Undo of a deletion | The same rule again, if it can be made the same. Otherwise the preview says that there is no undo, and a copy stays | As for the [tasks](security.md#tasks-with-full-rights) |
| 139 | Order | The seven [parts](#parts), from the ports to the traffic | Each is useful alone; those that can cut the PC off from the network come after the undo has been proved |
