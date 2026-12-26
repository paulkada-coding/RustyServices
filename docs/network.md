# Who uses the network

Design of milestone [M7](roadmap.md#m7-who-uses-the-network). **Nothing is written yet**: the code starts after M6 is finished, and the first part,
read-only, waits for the yes of the user on the [choices](#choices); the changes to the firewall are only designed. When a part is done, what it
says moves to the document it belongs to, and here only a link remains.

## Why

The app says that a service is running, not that it is waiting for connections from outside. Windows shows the ports in Resource Monitor, by process,
and
the rules of the firewall in a console of their own: 532 on the reference PC, without saying which of them matter now.

The details of a service will say it: **on which ports it waits, whether from the network or only from this PC, and which rules of the firewall are
about it**.

## What is read

| What | From where |
|---|---|
| TCP ports on which a program waits, UDP ports that are open, over IPv4 and IPv6, with the process | `GetExtendedTcpTable`, `GetExtendedUdpTable` |
| The service that opened a port | `GetOwnerModuleFromTcpEntry` and the three like it |
| The rules of the firewall of this PC, and those of a company | [The registry](#where-the-rules-are-read) |
| Firewall on or off, what it does without a rule, kind of the network in use | `INetFwPolicy2` |

Connections already open are not read: they change all the time, and say with whom somebody is talking, not who is waiting.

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
- The documentation says that a normal user can receive an empty name for the programs in the folder of Windows. It did not happen here, but an empty
  name
  counts as no name.
- Between two reads a process can end, and its number can go to another one. The port is given to a service only if it was opened after that process
  started, and if the service has the same process number before and after the read. Otherwise it is read again.
- `System` is the difficult case: file sharing answers on port 445 from inside the kernel, on behalf of `LanmanServer`. Windows does not say so, and the
  app does not guess. The details of the filter say how many ports are of Windows itself.
- A port opened by a program that the service started is not of the service.

### Ports that are not waiting

A UDP port has no "waiting" state: it is open also when a program only sends. Windows says whether the program chose the number (`SpecificPortBind`) or
received any free one. Of the 52 UDP lines here, 25 are of the second kind. They are counted in one line, "and 5 temporary ports", and do not count
for the
filter.

### Where the rules are read

| Way | Time | What is missing |
|---|---|---|
| `INetFwPolicy2`, the documented objects | 54-263 ms, half of the times under 104 | The identifier of a rule, and **the package it is limited to**: 88 rules seem open to every program, and are not |
| WMI, used by PowerShell | 1.1-5.9 s for the names alone. Program, service and ports are other questions | Nothing |
| The registry, `...\SharedAccess\Parameters\FirewallPolicy\FirewallRules` | 37-362 ms, half of the times under 51 | Nothing |

Proposal: the registry. Microsoft [documents this text](https://learn.microsoft.com/openspecs/windows_protocols/ms-gpfas/2efe0b76-7b4a-41ff-9050-1023f8196d16) for
the rules of a company, which are in another key, and not for those of the PC; and the document lacks at least `PFN`, the package. So:

- A field that the app does not know makes the rule "holds something that this app does not know": it is shown, never edited, and never used to say
  that a port is let in.
- The number of rules is compared with that of `INetFwPolicy2`. If they differ, the app says that the rules could not be read with certainty.
- Names such as `@FirewallAPI.dll,-28502` (449 of 532) are resolved as the descriptions of the tasks, never from the network. 71 stay as they are
  also with the functions of Windows: then the app shows the text as it is.

### Whose rule is it

| The rule names | It is about |
|---|---|
| A service | That service: 165 rules, 63 of them on, for 32 names, 3 of which do not exist on this PC |
| A program that is that of a service, not `svchost.exe` | That service: 15 rules, 4 programs. If more services use the program (`lsass.exe`, 6), all of them, and it says so |
| Another program, or `System` | No service |
| A package | No service: 88 rules |
| Nothing | Everything, and so also this service. 3 rules here, all limited to an address or to a network card |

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

On the reference PC, of the 44 lines that listen on the network with a chosen port: **20 have a rule for the network in use** (6 of them only from some
addresses), **5 only for another kind of network, 19 none**. This leaves out the 3 rules without a program, which are valid only on one address or one
network card of this PC. A first count that ignored that limit said "let in" for all 44: this is why an unread field must never count as a yes.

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
│ [Show them]                            │
```

- It is under "What it needs". A stopped service has only its rules. One without ports and without rules has one line: "No ports, no rules".
- IPv4 and IPv6 are one line if they say the same.
- "Show them" lists the rules: name, on or off, in or out, let in or block, protocol, ports, networks, from whom, and whether a company wrote it.
- "Open Windows Defender Firewall" is at the bottom: `wf.msc` through `mmc.exe`, by full path.

| Case | What it says |
|---|---|
| The process is shared and the service is not known | The port, and "Opened by the process it shares with *names*: Windows does not say by which" |
| Ports not readable | The same words as any other failed read, with the number. Never "no ports" |
| Rules not readable, ports read | The ports, and "Firewall: not known" |
| Rules of a company, which can make those of the PC useless | "Set by the administrator of a company", and the local ones are "ignored" if the policy says so |

**The filter.** "Network" in the left column of the services: those that surely have a chosen port, or an active rule about them. On this PC 9
services have such a
port for certain, and a tenth only a temporary one. The three of `lsass.exe` are "not known", and the status bar counts them, as for the other
filters. Tasks and startup apps do not have it.

## Measurements

Reference PC, 2026-12-26, as a normal user and without the permission prompt, with PowerShell scripts that call the same functions of Windows. Nothing
was changed, no port
was opened and no other computer was contacted. `rsvc-probe --network`, to repeat them in Rust, comes with the first part.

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
| Rules | 532: 293 for incoming connections, of which 145 on. None blocks |
| Kind of rule | 165 for a service, 276 for a program, 88 for a package, 3 for everything |
| Names used by more than one rule | **129 names for 318 rules**, up to 16 with the same one. In 24 cases some are on and some off |
| Other lists of rules | 162 written by Windows to limit 55 of its services, 3 of the same kind that can be changed, 394 for packages. Not shown in the console, readable |
| State of the firewall for the three kinds of network | 29-149 ms |

What a normal user can do:

| | Read | Change |
|---|---|---|
| Ports and processes | Yes | - |
| The service that opened a port | Of `svchost.exe` yes. Not of the programs that the user cannot open | - |
| Rules and state of the firewall | Yes | No: only administrators, as the permissions of the registry say |
| Filters of the Windows Filtering Platform, on which the firewall of Windows is built | **No.** `netsh wfp show filters`: "access denied" | No |

**Could not be measured:**

- `netstat -abno`, asked by the roadmap: it needs administrator rights. To be done in the virtual machine.
- The rules of a company: this PC has none. Where they are and how they are combined comes from the documentation.
- The filters read with the functions of Windows: `FwpmEngineOpen0` failed with error 50, and it is not known whether the script or Windows is the
  cause. The refusal above is of
  `netsh`.
- Whether a port can really be reached: no other computer was used.
- A firewall of another company: none is registered here.
- The times right after the PC starts, and those in Rust.

Target: under 5 ms for the tables every 2 s, under 200 ms from the selection to the rules, and nothing on the UI thread.

## When it is read

| What | When |
|---|---|
| Ports | With the list of the services, every 2 s: it is needed by the filter, and costs less than that list. The name is asked only for a line that was not there before |
| Rules and state of the firewall | At start, after everything else; on F5; when the window comes back after more than 60 s; after a change made by the app; on selection, if they are older than 10 s |
| Kind of the network in use | With the state of the firewall |

- **The rules are never on a timer.** The details say when they were read.
- A worker of its own: a firewall that does not answer stops neither the services nor the tasks.
- When the window is minimized nothing is read, as for the rest.

## What the Windows tools do

The complete list for "Windows Defender Firewall with Advanced Security", then for the "Network" page of Resource Monitor.

| The Windows tool | Here | Why |
|---|---|---|
| **Reading** | | |
| Lists incoming and outgoing rules, with columns, filters by network, state and group | Only those about the selected service, incoming and outgoing | The app starts from a service. The others are one click away ([to be confirmed](#choices)) |
| All the properties of a rule: programs and services, protocols and ports, addresses, networks, interfaces, users, computers, edge traversal | Yes, in words. What is not known is named | |
| State of the three kinds of network | Yes, in the details of the firewall service (`mpssvc`) and next to the ports | |
| Monitoring: rules that apply now | In part: "on this network" is said for each port | Windows takes over 1 s to say it |
| Connection security rules and their associations (IPsec) | No. A rule that needs them says so | They are for networks of companies, and say nothing about a service |
| Connects to another PC, or to a policy | No | Other computers are [out of scope](requirements.md#out-of-scope-for-the-first-release) |
| Exports the list as text | No | |
| **Changes** | | |
| Turns a rule on and off | Second part | |
| Turns a whole group on and off | Second part, as one change for each rule, at most those of the selected service | A group can hold rules of others |
| Creates a rule: program, port, predefined or custom | Second part, for the selected service. Predefined ones are turned on, not created | |
| Edits a rule | Second part: what the form knows | |
| Deletes a rule | Second part, with a copy | |
| Turns the firewall on and off for each kind of network | Second part | |
| What happens without a rule, "block all", which network cards, notifications, unicast answers | Only shown | They change the PC and not a service. [To be confirmed](#choices), because decision 92 would ask for them |
| Log of what is blocked: where, how large | Only whether it is on | It was off here; it belongs with the logs of [M6](events.md) |
| Imports a policy, goes back to the initial one | No | They replace every rule at once, also those of other programs: the undo could not be shown before |
| Exports the policy | Second part: the copy before a deletion | |
| **Resource Monitor** | | |
| Listening ports with process, address, protocol, "firewall status" | Yes, with the service. Not its "allowed, not restricted", for the reason [above](#what-can-be-said-for-certain) | |
| Connections open now, addresses, traffic, delay, lost packets | No | They say who is talking, not what starts and waits; and they need administrator rights |
| Ends or suspends a process | No | A service is stopped as a service |

## Changes, for the second part

Only designed: no code before the first part is in `main`.

```rust
SetRuleEnabled { id: RuleId, rule: Arc<str>, from: bool, to: bool } // `rule`: the whole text that the user saw
CreateRule     { id: RuleId, draft: RuleDraft }
EditRule       { id: RuleId, rule: Arc<str>, to: RuleDraft }
DeleteRule     { id: RuleId, rule: Arc<str> }
SetFirewall    { network: Network, from: bool, to: bool }           // Domain, Private or Public
```

- All are done by the helper: Windows lets only administrators do them.
- **A rule is found by its identifier, never by its name.** The documented `INetFwRules::Remove` takes a name, and here 318 rules share theirs with
  others: it could
  delete another one. So the changes go through WMI (`MSFT_NetFirewallRule`), which has the identifier and is what PowerShell uses. It is slow, about
  a second, and that is
  acceptable for a change. The registry is only read: writing there would go around the firewall service.
- `RuleDraft` has: name, description, in or out, let in or block, service or program, protocol, local and remote ports, addresses, kinds of network. A
  new rule is always for the
  selected service, with its program too.
- Creating fails if the identifier exists.
- If `rule` is not the present text nothing is done, as for the other changes. An edit writes only what differs and is read back: if anything else
  changed, the previous rule is put back.

| Change | Preview | Permission | Undo |
|---|---|---|---|
| Turn on a rule that lets in | Which ports, from whom, on which networks, and which services answer now | Prompt, and a yes in the window of the helper | Turns it off |
| Turn off a rule that lets in | That who connects from outside will not be able to any more | Prompt | Turns it on, with the yes |
| Turn off or delete a rule that blocks | What it was stopping | Prompt and yes | The previous state |
| Create or turn on a rule that blocks | What will stop working. Strong warning for Windows Update, antivirus and the network services | Prompt and yes | Deletes it, or turns it off |
| Create a rule that lets in | As when turning on | Prompt and yes | Deletes it, if nobody changed it |
| Edit | Each difference | Prompt; and yes, unless it only narrows a rule that lets in | Writes back the previous values |
| Delete | Whether it can be made again | Prompt; and yes if it blocks or cannot be made again | Makes the same rule again, with the same identifier |
| Turn the firewall off | For which kind of network, and if it is the one in use | Prompt and yes, always | Turns it on |
| Turn it on | Which services with ports have no rule, and will not be reached | Prompt | Turns it off, with the yes |

**What is not changed**

- Rules of a company, and the rules of this PC if the policy says that they are ignored: only shown.
- Rules with a field that the app does not know, or that the form does not have (users, computers, IPsec, package, network card, edge traversal):
  turned on and off, not
  edited. They are deleted only with a copy, and the preview says that there is no undo.
- The 162 rules with which Windows limits its own services, and those of the packages: not in the console either.

**The copy.** Before a deletion the app writes the text of the rule, as the registry has it, in `%LOCALAPPDATA%\RustyServices\deleted\`, as for the
tasks. Without the copy nothing
is deleted. The helper does not read that file: to put a rule back it accepts only a `RuleDraft`.

## Security

Reading needs no rights and no helper. The danger of the first part is a **false reassurance**; that of the second is a program that controls the app
and **opens the PC**.

| Threat | Measure |
|---|---|
| **Reading** | |
| A port given to the wrong service | Only the [five cases](#whose-port-is-it); in doubt it is of the process |
| "No rule lets it in" read as "nobody can enter" | The words say only what was read. Never "safe" or "closed", and no green colour |
| A rule with a deceiving name: "Windows Update", hidden characters, reversed text | Shown as text, with the program it is really about under it. Hidden characters become `?`, texts are cut at 300 characters |
| The name of a rule points to a library on the network | The same rule as for the [descriptions of the tasks](security.md#reading) |
| Rules too long or too many | At most 64 KB for one and 20,000 in all; beyond, "not known" |
| Addresses and ports of the PC | They stay on the screen: not in the logs of the app. The history has only what a change needs |
| **Changes** | |
| A hostile program opens the PC while the helper is running, also [unlocked](security.md#unlocked) | Whatever lets more in needs a yes in the window of the helper, which programs without administrator rights cannot press |
| The same program stops the updates or the antivirus from talking to the network | Every new rule that blocks needs a yes too |
| It turns the firewall off for a kind of network that is not in use, hoping that nobody looks | A yes for each kind, with its name. One request, one kind |
| It asks for a rule and the window says something else | The question is written by the helper from what it received and read: service, program, ports, addresses, networks. It accepts only the fields of `RuleDraft`, never a text to be written as it is |
| An edit that seems to narrow and widens instead | The helper compares the fields by itself: only fewer ports, fewer addresses, fewer networks or a more precise program count as narrower. In doubt, a yes |
| A rule for a program that everybody can replace | Strong warning in the preview and in the question. Not refused: many programs of the user are there, and Windows allows it |
| `%windir%` changed by a program | The helper writes the full path, and refuses variables, network paths and `..` |
| A rule for every program, or for `svchost.exe` without a service | Refused |
| A copy or a history file changed before an undo | An undo is a change like any other, with the same yes |
| The PC changes while the question is open | After the yes everything is checked again |

Remaining risks: a program with administrator rights can change the firewall without this app, and the filters of others are not seen. A program that
controls the app can
turn off a rule that lets in, and so make a service unreachable: it is a nuisance, the history shows it, and it can be undone.

**About a rule already written.** [Security](security.md#unlocked) says that while a helper is running a program can stop and disable the firewall. On
this PC the
permissions of `mpssvc` and `BFE` give administrators neither the stop nor the change of their settings, so Windows should refuse; but they let them
change those permissions. To be tried in the virtual machine: if it is not
so, stopping or disabling `mpssvc` and `BFE` must need the same yes as turning the firewall off, otherwise that yes would be useless.

## Where it goes in the code

| Crate | What |
|---|---|
| `rsvc-core` | A new file, `network.rs`: `Port`, `Rule`, `RuleDraft`, whose port and whose rule it is, whether a rule lets a port in, the words' cases. In the second part, plans, policy and undo. The traits `PortSource` and `FirewallSource`. No Windows code |
| `rsvc-network` (new) | From the text of a rule to `Rule`, reading the registry with `windows-registry`. `unsafe` denied |
| `rsvc-platform` | New files, `ports.rs` (the calls to `iphlpapi.dll`) and `firewall.rs` (state of the firewall; in the second part, WMI) |
| `rsvc-engine` | The ports with the worker of the services, the rules with a worker of their own, and their parts of the snapshot |
| `rsvc-helper` | Second part: the five commands and their questions |
| `rsvc-app` | A new file, `network.rs`: the words and the drawing. The filter. "Open Windows Defender Firewall" in `console.rs` |
| `tools/probe` | A new file, `network.rs`, for `--network` |

**No new rule on `unsafe`, and no new library**: `windows` only needs more parts of it (`Win32_NetworkManagement_IpHelper`,
`Win32_NetworkManagement_WindowsFirewall`, and
`Win32_System_Wmi` for the changes).

```rust
pub trait PortSource {
    /// `known`: the lines of before, whose service is not asked again.
    fn ports(&mut self, known: &[Port]) -> Result<Vec<Port>, SourceError>;
}

pub trait FirewallSource {
    fn state(&mut self) -> Result<FirewallState, SourceError>; // each kind of network, and which are in use
    fn rules(&mut self) -> Result<Rules, SourceError>;         // with those that could not be understood
}
```

## Parts

| Part | What | Done when |
|---|---|---|
| 0 (done) | Measurements, this design | The user agrees with the [choices](#choices) |
| 1 | Ports, with their service, in the details; the filter | In the virtual machine the ports are the same as those of `netstat -abno`, and none is given to a wrong service |
| 2 | Rules and state of the firewall, read-only | On invented data every rule of this page has a test; in the virtual machine the rules are those of `Get-NetFirewallRule` |
| 3 | Turn a rule on and off; the firewall for each kind of network | The [tests](#tests) of the changes pass |
| 4 | Create, edit, delete | The same |

## Tests

**On any PC, with invented data**: the five cases of the ports; a process that ends and whose number is used again; a name of a program equal to that
of a service; the
whole table of the words, with every field of a rule present, missing and unknown; a rule limited to one address or one card; the package; blocks that
win over allows; rules of a company
with and without those of the PC; narrower and wider edits; hidden characters and texts too long. The real ports and rules are only read, to compare
them
with `netstat -ano` and with the number given by Windows.

**In the virtual machine**, read-only parts. To be added to [vm-tests.md](vm-tests.md) with the code.

| Tested | How |
|---|---|
| Ports | A test service that waits on TCP and UDP, IPv4 and IPv6, on `127.0.0.1`, on every address and on one: compared with `netstat -abno`, started as administrator |
| Shared process | Two test services in one process, each with a port: the right one, or "Windows does not say which" |
| Another program | A program started by the service opens a port: it is not of the service |
| Account without administrator rights | The same answers, or "not known": never different ones |
| Rules | All, compared one by one with `Get-NetFirewallRule` and its filters: identifier, state, service, program, ports, networks, package |
| Does the rule matter? | From a second machine, or from the host, connect to the port of the test service: with a rule, without, blocked, on another kind of network, with the firewall off. The words must never say more than what happens |
| Rules of a company | Written in the policy of the machine, also with "ignore the local ones" |
| Another filter | A test program adds a filter of the Windows Filtering Platform that blocks the port: the app still says only that a rule lets it in |
| Not readable | The permissions of the key changed: "access denied", not "no rules" |

**In the virtual machine**, changes. The computers of GitHub are driven through the network, so the tests leave the existing rules alone and check
first that its connection
does not depend on what they change.

| Tested | How |
|---|---|
| Every line of the table of the changes, and its undo | `Get-NetFirewallRule`, its filters and the text in the registry, before and after: the same, identifier included |
| Same name | Three rules with one name: only the chosen one changes |
| Rules of others | With users, IPsec, a package, a card, an unknown field: turned on and off, everything else the same; edits refused |
| The question | It is there each time something opens, blocks or turns off, and says service, program, ports, networks. Answering no changes nothing |
| Requests that the app would not make | Another text, missing identifier, every program, variables, `svchost.exe` alone, a rule of a company, two kinds of network together, a wider edit declared as narrower: refused |
| Firewall off and on | For each kind of network, as `Get-NetFirewallProfile` says |
| The firewall service | Whether an administrator can stop or disable `mpssvc` and `BFE` |

## To be verified

| Question | Part |
|---|---|
| Does Windows name the service for a normal user also on Windows Server, on ARM and in a real shared process? | 1 |
| Can a TCP port be open while Windows does not list it as waiting? | 1 |
| How are the rules of a company written on a real PC, by group policy and by Intune? Can a normal user read both? | 2 |
| Which fields of the text are missing in the document of Microsoft, besides `PFN`? | 2 |
| Does turning a rule on and off through WMI leave every other field as it is, also those that Windows does not document? | 3 |
| Does WMI make a rule again with the identifier that it had? | 4 |
| Can a rule that Windows brought with it be deleted and made again the same? At least 27 have fields that the usual functions do not show | 4 |

## Choices

**Proposed, to be confirmed by the user.** When confirmed they go in [decisions.md](decisions.md), with these numbers.

| # | About | Proposal | Why |
|---|---|---|---|
| 130 | Which rules | Only those about a service, in its details. For the others, the button that opens the console of Windows | A list of 532 rules would be a fourth tab about something else. It is narrower than decision 92, so the user has to accept it |
| 131 | Words about the firewall | "A rule lets it in" and "No rule lets it in", never "reachable" or "safe" | A normal user cannot see all the filters: a certain answer would sometimes be false |
| 132 | Ports of a shared process | Shown in all its services, saying that Windows does not say which | Hiding them would be worse; giving them to one would be a guess |
| 133 | Ports of Windows itself, such as 445 for file sharing | Of no service. Only counted | Windows does not say whose they are, although people know it |
| 134 | Filter | One, "Network": a port that is surely of the service, or an active rule | Two filters for the same question would confuse |
| 135 | Rules read from the registry | Yes, with the checks of [this page](#where-the-rules-are-read) | The documented way hides that 88 rules are for one package only |
| 136 | Turning the firewall off | In the details of the service "Windows Defender Firewall", one switch for each kind of network, always with a yes in the window of the helper | It belongs to that service, and must not be close to the hand |
| 137 | When the helper asks for a yes | Whatever lets more in, blocks something new or cannot be undone. Not what only closes | A yes asked for everything would be given without reading |
| 138 | Other settings of the firewall (what happens without a rule, notifications, log) | Only shown | They are not about a service. This too is narrower than decision 92 |
| 139 | Undo of a deletion | The same rule again, if the form can say all of it. Otherwise the preview says that there is no undo, and a copy stays | As for the [tasks](security.md#tasks-with-full-rights) |
