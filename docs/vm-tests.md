# Tests in the virtual machine

Changes are tested only here, never on a real PC. A new command is turned on in the normal version of the app
only when it passes here.

**Status:** everything on this page passes: the automatic tests on Windows Server 2025, on Windows 11 for ARM, where the programs run
emulated, and on Windows 11 for ordinary (x64) PCs; the tests by hand, done [without hands](#without-hands), on the last one,
twice.

| Date | Where | Result |
|---|---|---|
| 2026-12-24 | GitHub Actions, Windows Server 2025 | [Automatic tests](https://github.com/paulkada-coding/RustyServices/actions/runs/51596584817): 105 checks, all passed |
| 2026-12-24 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyServices/actions/runs/51611183176): 105 checks, and 10 steps from the window, all passed on both |
| 2026-12-24 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyServices/actions/runs/51628655409), with what happens if a service fails: 200 checks and 12 steps from the window, all passed on both |
| 2026-12-24 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyServices/actions/runs/51634336566), with the account of a service: 273 checks passed on both. From the window, everything passed until a wrong password for the account; the rest failed |
| 2026-12-25 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyServices/actions/runs/51770912658), with the menu of the right button: 273 checks and 19 steps from the window, all passed on both |
| 2026-12-25 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyServices/actions/runs/51780554899), with the second request for a password in front of the app: everything passed on both |
| 2026-12-25 | GitHub Actions, Windows 11 Enterprise (x64) in a virtual machine | [Tests by hand without hands](https://github.com/paulkada-coding/RustyServices/actions/runs/51780555041): all ten, the consoles from `Win+R` and Start, and the automatic tests of the commands. Everything passed |
| 2026-12-25 | The same, with the normal installer and the changes turned on | [The same tests](https://github.com/paulkada-coding/RustyServices/actions/runs/51809755720): everything passed |
| 2026-12-25 | Windows 11 Enterprise (x64) in Docker, [on a PC](#on-this-pc-with-docker) | The same tests, with the programs built there: 297 checks, the same as in the run above, all passed |

The pictures of the run 51770912658 show a problem that no step noticed: after a wrong password, the second request opened behind the app, and
the test brought it to the front by itself. The app now lets it come forward, and the test checks it.

The failure of the run before that was in the test: it looked for the second request for the password in a way that finds that
window only while it opens. The steps after it failed because the app was still waiting for an answer.

In two runs the app opened but its list was "not read" in 4 minutes. This too was in the test: a program that looks inside a window just
born finds nothing, and Windows remembers that answer for that program only. Another one saw the whole list. The test now waits a
little, and starts the app again if the window looks empty.

## Preparation

1. A virtual machine with Windows 11, for example with VirtualBox. Take a **snapshot** before the tests, to go back to it.
2. On the PC, build the folder `target\vm-kit`:
   ```
   powershell -ExecutionPolicy Bypass -File tools\vm\build-kit.ps1
   ```
   It holds the app, the helper, and the tests. Copy it to `C:\vm-kit` in the virtual
   machine.

## Automatic tests

They need no virtual machine of your own: the computers of GitHub Actions are virtual machines, used once and thrown away. On the
page of the repository: Actions > Real changes > Run workflow. It uses Windows Server 2025 and Windows 11 for ARM.

To run them in a virtual machine of your own instead, in PowerShell started as administrator:

```
powershell -ExecutionPolicy Bypass -File C:\vm-kit\run.ps1
powershell -ExecutionPolicy Bypass -File C:\vm-kit\window.ps1
```

`run.ps1` talks directly to the helper. `window.ps1` uses the app as a user would: it selects entries, opens previews, presses
buttons, and compares the result with what Windows says.

It takes a few minutes. It adds four services and a task made for the tests (`rsvc-test-...`), a user with a random password
(`rsvctestann`) and the folder `C:\ProgramData\rsvc-test`, and removes them at the end. Script
and tests refuse to run if the firmware does not say that this is a virtual machine.

| Tested | How |
|---|---|
| Every command and its undo | State, start type, account and what happens if it fails are compared with those of before, also between every pair of choices |
| Dependents | They stop with the service, and start again with the undo |
| A service that fails to start, one that takes 75 s to stop | An error with its code; "still stopping", which is not an error |
| Requests that the app would not make | Essential, protected or missing service, dependent not mentioned, wrong starting point, two entries together |
| Another account | Between every pair of those without a password, starting the service with each; answering no; a user that does not exist |
| Messages that make no sense | Too long, not JSON, unknown command, another version: the helper closes without an answer |
| Wrong ways to start the helper | Without a name, with a path instead of a name, with a pipe made by another program |
| From the window | Start, disable, properties and their undo, for services and a task; the menu of the right button; a preview without confirming; the history |
| A user as the account, from the window | Password not given, wrong, then right; each request comes in front of the app; the service really runs as that user; the password is not in the history |
| Closing the app while a service is stopping | The app closes at once, the helper completes the change and ends, and the next start says that the result is not known |

## Tests by hand

These need the permission prompt, so they are done with the app started normally, **not** as administrator. First add the test
services and task with `run.ps1 -Prepare`; at the end remove them with `run.ps1 -Remove`.

| # | Do | Expected |
|---|---|---|
| 1 | Start "RSVC test: needs base" and accept the prompt | "Done". The base service runs too |
| 2 | Stop "RSVC test: base" | No second prompt. Both stop |
| 3 | Press Undo, then confirm | Both run again, and the history says "Undone" |
| 4 | Close the app, open it, make a change and **refuse** the prompt | "Nothing was changed", and it is so |
| 5 | Start "RSVC test: slow to stop", stop it, and close the app at once. Open it after two minutes | The service is stopped. The history says that the result is not known |
| 6 | Set "RSVC test: base" to disabled, and end `rsvc-app.exe` from Task Manager while the prompt is open. Refuse it, open the app | The history says that nothing was changed |
| 7 | Leave the app open for 6 minutes after a change | `rsvc-helper.exe` is no longer in Task Manager. The next change asks for permission again |
| 8 | Repeat 1 from a standard account, answering the prompt with the password of the administrator | "Done" |
| 9 | Stop a sensitive service, such as Windows Update, and undo it | Strong warning, then as before |
| 10 | Change the account of "RSVC test: base" to Local Service, then to a user, and undo both | The question and the request for the password come in front of the app |

### Without hands

Actions > Windows 11 in a virtual machine > Run workflow does all of them in about 40 minutes, and also: opening in place of the Windows
consoles from `Win+R` and from the Start menu, and the automatic tests of the commands. The scripts are in `tools/vm/windows`:

- `start.sh` downloads the evaluation version of Windows 11 Enterprise from Microsoft on a Linux computer of GitHub, and installs it in a
  virtual machine without network. Who starts the workflow accepts its license. Nothing of Windows is kept: the repository is public.
- `hand.ps1`, inside, uses the installed app as a normal program. It cannot press the buttons of the permission prompt, so it asks
  `hand.py`, outside, which has the keyboard of the machine.
- Each step leaves a picture of the whole screen.

Windows says that its license is expired, because without network it cannot be activated. It might then turn itself off after an hour: one
sitting has to be shorter.

### On this PC, with Docker

The same tests, with the same scripts, without waiting for GitHub: Docker Desktop starts a Linux container, and in it a virtual
machine with Windows 11. A Windows container is not enough: it has no desktop and no permission prompt, and Windows Home cannot run it. Nothing
is installed in the Windows of the PC, and the virtual machine has no network.

```
powershell -ExecutionPolicy Bypass -File tools\vm\local\vm.ps1 -Do Prepare
powershell -ExecutionPolicy Bypass -File tools\vm\local\vm.ps1
```

The first is needed once. It downloads 8 GB from Microsoft and installs Windows; who starts it accepts the license of the evaluation version.
The second builds the project and does the tests on a new copy of that Windows, so each time starts from the same point.

| Option | Effect |
|---|---|
| `-Source <folder>` | Tests another folder of the project, such as a worktree |
| `-Kit <folder>` | Does not build: takes the programs from the artifact `vm-kit` of a run on GitHub, or from another folder with `setup.exe`. The test scripts are always those of the project |
| `-Keep` | After the tests the machine stays on, to look inside |
| `-Do Open` | Only installs the app, to try something by hand |
| `-Do Stop`, `-Do Remove` | Turns the machine off; deletes Windows from the PC |

- The first time took 32 minutes to install Windows; then all the tests of `main` take about 36, after the build. A copy that has just started
  is busy for some minutes, and `Win+R` loses what is written: `local/hand.py` waits until it is quiet, and then runs the `hand.py` of the project.
- The disk of the installed Windows is only read. Each run writes on a file of its own, deleted at the end.
- The screen is at <http://127.0.0.1:6080/vnc.html>, only from this PC. Do not press anything there during the tests.
- It needs a processor with virtualization, about 4.5 GB of memory (`-Memory` changes the 4 of the machine), and 40 GB on the disk. With less than 3 GB
  free it does not start.
- To build the installer it needs [Inno Setup 6](https://jrsoftware.org/isinfo.php); with `-Kit` it does not.
- When the evaluation version expires, `-Do Remove` and then `-Do Prepare` download a new one.

It is for trying while writing. Before a command reaches `main` the workflows on GitHub have to pass all the same: they start from nothing, their
result is public, and they also use Windows Server 2025 and Windows 11 for ARM.
