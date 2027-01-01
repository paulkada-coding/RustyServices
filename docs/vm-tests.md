# Tests in the virtual machine

Changes are tested only here, never on a real PC. A new command is published only when it passes here.

**Status:** everything on this page passes, apart from what is [left out](#left-out): the automatic tests on Windows Server 2025, on
Windows 11 for ARM, where the programs run emulated, and on Windows 11 for ordinary (x64) PCs; the tests by hand, done
[without hands](#without-hands), on the last one. The last round, on 2027-01-01, is that
of the commit `1146531`, after the release 0.3.0; "Installer" last passed with that release.

Before a change reaches `main` it has to pass the light checks: format, clippy and `cargo test`, the same as the workflow "CI". These tests are for a release:
before it, everything in `main` has to pass "Real changes" and "Installer" on GitHub, and all the tests on Windows 11 in
[Hyper-V](#on-another-pc-with-hyper-v) ([decision](decisions.md) 240). The workflow "Windows 11 in a virtual machine" does the same tests when that PC is off.
So `main` can hold code not yet tried here: the status above says which.

| Date | Where | Result |
|---|---|---|
| 2026-12-24 | GitHub Actions, Windows Server 2025 | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51596584817): 105 checks, all passed |
| 2026-12-24 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51611183176): 105 checks, and 10 steps from the window, all passed on both |
| 2026-12-24 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51628655409), with what happens if a service fails: 200 checks and 12 steps from the window, all passed on both |
| 2026-12-24 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51634336566), with the account of a service: 273 checks passed on both. From the window, everything passed until a wrong password for the account; the rest failed |
| 2026-12-25 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51770912658), with the menu of the right button: 273 checks and 19 steps from the window, all passed on both |
| 2026-12-25 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51780554899), with the second request for a password in front of the app: everything passed on both |
| 2026-12-25 | GitHub Actions, Windows 11 Enterprise (x64) in a virtual machine | [Tests by hand without hands](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51780555041): all ten, the consoles from `Win+R` and Start, and the automatic tests of the commands. Everything passed |
| 2026-12-25 | The same, with the normal installer and the changes turned on | [The same tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51809755720): everything passed |
| 2026-12-25 | Windows 11 Enterprise (x64) in Docker, [on a PC](#on-this-pc-with-docker) | The same tests, with the programs built there: 297 checks, the same as in the run above, all passed |
| 2026-12-26 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51919110658), with tasks and unlocking: 6772 checks, all passed on both |
| 2026-12-26 | Windows 11 Enterprise (x64) in Docker | All the tests of this page, with the steps from 11 on, unlocking and a PC turned off and on: 55 steps by hand and 3353 automatic checks, all passed |
| 2026-12-26 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51966291560), with the startup apps: 4164 checks, all passed on both |
| 2026-12-26 | GitHub Actions, Windows 11 Enterprise (x64) in three virtual machines | [All the tests of this page](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51967348389), with the startup apps after a sign-in: 75 steps by hand and 4129 automatic checks, all passed. One machine stopped answering while Windows was being installed, and was started again |
| 2026-12-26 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51966490043), with what Windows recorded about failures: 4231 checks, all passed on both |
| 2026-12-26 | GitHub Actions, Windows 11 Enterprise (x64) in three virtual machines | [All the tests of this page](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51969356332), with the same: 75 steps by hand and 4192 automatic checks, all passed. One machine froze before the app was opened, and was started again |
| 2026-12-28 | Windows 11 Enterprise (x64) in Hyper-V, [on another PC](#on-another-pc-with-hyper-v) | All the tests of this page, with the programs of the release 0.1.1: 79 steps by hand and 4192 automatic checks, the same as on GitHub, all passed in 28 minutes |
| 2026-12-28 | Hyper-V on another PC, Windows 11 Enterprise (x64) in three virtual machines | All the tests of this page, on the version 0.2.0 with the new look. The event logs and the registry are only opened and read (42 to 44): 85 steps and 4192 automatic checks, passed. Before, they found that a screen reader did not see the title of most dialogs |
| 2026-12-29 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52515436608), with the name RustyWinAdmin: all passed on both |
| 2026-12-29 | GitHub Actions, Windows 11 Enterprise (x64) in a virtual machine | [Only the part `reading`](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52515745305), with the steps 45 and 46: all passed. The installation of Windows stopped once, and was started again |
| 2026-12-29 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52541965778), with the tab "Event logs" for the first time: **not passed** on both. All those of before passed. Two defects of the app and four of the tests were found ([which](events.md#tests)) |
| 2026-12-29 | GitHub Actions, Windows 11 Enterprise (x64) in three virtual machines | [All the tests of this page](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52541971363), on the same code: **not passed**. The steps by hand passed, with those of the event logs without administrator rights. The automatic tests of the tab failed for causes already seen in the run above, and no new one |
| 2026-12-29 | GitHub Actions, Windows 11 Enterprise (x64) in a virtual machine | [All the parts](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52527253944), with the name RustyWinAdmin: all passed |
| 2026-12-29 | GitHub Actions, Windows 11 Enterprise (x64) in a virtual machine | [Only the part `reading`](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52541339416), with the list sorted by memory (44 and 46): all passed |
| 2026-12-30 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52765042210), with the corrections of the tab "Event logs": the comparison with Windows passed on both. From the window, **not passed**: the three steps on the log of 20 MB, for mistakes of the tests, and on ARM most of what came after a request for a password that did not come in front |
| 2026-12-30 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52774897662), with those steps corrected: all passed on both. The request for the password came in front, with nothing changed about it |
| 2026-12-30 | GitHub Actions, Windows 11 Enterprise (x64) in three virtual machines | [All the tests of this page](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52765053056), on the same app: all passed, except for five steps of the part `reading`. The test looked for a value of the registry that the details, higher than before, now cover |
| 2026-12-30 | GitHub Actions, Windows 11 Enterprise (x64) in a virtual machine | [Only the part `reading`](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52784042749), with that corrected: all passed |
| 2026-12-30 | GitHub Actions, all the machines above | [The release 0.3.0](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/52822274772): "Real changes", "Installer" and all the tests of this page, on the installer that was then published: all passed at the first try |
| 2027-01-01 | GitHub Actions, Windows Server 2025 and Windows 11 Enterprise for ARM | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53135275550), with the changes to the event logs and the tasks that start with an event for the first time: **not passed**, with the same 9 checks on both. They come from two defects of the app and one mistake of the tests ([which](events.md#tests)). From the window everything passed |
| 2027-01-01 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53154086584), with the first corrections: **not passed**. The changes to the event logs all passed. The start on the failure of a service did not, because the cause was another one ([which](events.md#spaces)). From the window everything passed on Windows Server 2025; on ARM Windows opened its page "Choose privacy settings for your device" over the whole screen, and what came after failed. The workflow now turns that page off |
| 2027-01-01 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53160016284), with the cause corrected and the page of Windows turned off: all passed on both, also from the window |
| 2027-01-01 | The same two | [Automatic tests](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53181190554), with the size that a log takes said before making it smaller: 5916 checks, all passed on both |
| 2027-01-01 | GitHub Actions, Windows 11 Enterprise (x64) in three virtual machines | [All the tests of this page](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53181280638), on the same code, with the changes to the event logs and the tasks that start with an event for the first time there: 96 steps by hand and 5861 automatic checks, all passed. The installation of Windows stopped on one machine, before any test, and was started again |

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

It takes about ten minutes, also because two helpers have to stay idle for more than five.
It adds four services and some tasks made for the tests (`rsvc-test-...`, and the folder `\rsvc-test\`), two users
with a random password (`rsvctestann`, `rsvctestbob`) and the folders `C:\ProgramData\rsvc-test` and `rsvc-test` in that of the user, and
removes them at the end, also after a failure. All the tasks have dates of 2035, so none starts by itself. Script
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
| New tasks | Every kind of start with every account, disabled too: Windows, asked through its own objects, says the same as the form; then undo. Local System, Local Service and Network Service also run it |
| Edited tasks | Each field alone and all together, with every account, and the undo: the definition is then the same text, with the same permissions. A disabled task stays disabled |
| Tasks of other programs | With an author, a version, a priority, a network, an idle PC, a restart after a failure and permissions of their own: all this stays the same after every edit. One with a start that the app does not offer cannot be edited |
| Deleted tasks | Put back as they were, enabled or not, also in a folder. One that the app cannot make again: the preview says so, and there is no undo |
| Requests that the app would not make, about tasks | A whole definition, a name that exists or a strange one, a task of Windows, full rights with a program, a folder or a script that the user can replace, also through a link; variables, hidden characters, new lines, long texts; another starting point; an ordinary task that gets full rights. Nothing changes and nobody is asked |
| The question of the helper | It has the name, the program, all the arguments, the folder, the account and the start; a shell has a stronger one; answering no changes nothing |
| A user without administrator rights | Creates, edits and deletes their own tasks without the helper. Windows refuses the others whatever the app asks, and refuses to edit, disable or delete a task with full rights made by the helper for that user, and to touch its file. The user can start it only if it runs as them |
| Tasks from the window | New task, edit, delete and their undo; the copy of what was deleted; with full rights, answering no and then yes |
| Unlocking and locking | The same helper makes several changes; the rules and the questions about accounts are still there; locking ends its process, and the next change starts another one. One started by a change cannot be told to stay. If somebody closes it, it is known at once. Also with the messages that make no sense |
| How long the helper stays | After 5 minutes and a half without requests, the one started by a change has ended by itself, and the unlocked one still answers |
| Unlocking and locking from the window | What the button says, compared with the processes that are running; locking while a service is stopping waits for the end of the change; what the app uses is read by a screen reader |
| Startup apps | In every place, from each form that Windows could have written: off, on and undo, with the same bytes as Windows, and without touching the others. What is not known and what a policy decides is not changed. Those of the user without the helper, those of everyone through it. A user without administrator rights changes only their own |
| Requests that the app would not make, about startup apps | A place of the user, a packaged app, a missing entry, another key, another command or starting point, two together |
| What Windows recorded | Services that end with an error, with one of their own, crash, never answer, have no file, need one that does not start, have a wrong password or an account without the right, or are started again by Windows; one ended while a program with the same name crashes elsewhere, or just before and just after the crash of a service with the same program. Tasks with a small and a large code, no file, over their limit, already running, stopped, and one that ends well. The app says what Windows wrote, at the same time, and the same to a user without administrator rights. With the history of the tasks off, turned off afterwards, not readable and cleared, it says so (`events.ps1`) |
| The tab "Event logs" | On several logs, one just written: the same events, fields and columns as `Get-WinEvent`. Every kind of filter, also about a service and a task with real runs, against the same choice made by Windows. A log of 20 MB read whole, ordered, searched and filtered. Views written by the app given to Windows, and one in the format of the Event Viewer read by the app. Logs saved as `.evtx`, XML, text and CSV compared, and one exported with `wevtutil` opened by the app. Files cut in half, empty or not logs: an error or the readable events, never a crash (`logs.ps1`) |
| Changes to the event logs | On a log made for the test: on and off, sizes, what happens when it is full, its file, clearing with its copy, and each undo. Names, paths and settings that the app would not ask for are refused. `Security` is read from a copy. |
| Tasks that start with an event | Made, started by a real event, edited and undone, with questions written by others and requests that the app would not make; what Windows answers to a normal user. |
| The tab "Event logs" from the window | The window answers while a log of 20 MB is read, ordered and searched; the Event Viewer opens a log and a view saved by the app |
| Closing the app while a service is stopping | With the helper unlocked. The app closes at once, the helper completes the change and ends, and the next start says that the result is not known |

### Several tasks together

Part of `window.ps1`, so of the workflow "Real changes". They [pass](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53181190554) on both machines. In their [first run](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/53009323638),
on 2026-12-31, two mistakes of the test made some fail: on ARM the window was not in front, and `Ctrl` pressed on the keyboard did not
reach it; on both, the undo from the history pressed the button of the line under the list. The steps make their own tasks in `\rsvc-test\`
(`rsvc-test-bulk-...`, most as Local System, two as the user), and choose them with a click while `Ctrl` or `Shift` is marked as held in the
keyboard that the script shares with the window: no key is pressed, so the app need not be in front. After each step, what Windows says of all of them, chosen or not, has to be what is expected.

| Step | Expected |
|---|---|
| Choose three tasks with `Ctrl` | The app says "3 tasks selected" |
| Open the question of Run, Enable, Disable and Delete, press `Enter`, then close | "Stop" cannot be pressed, as nothing runs. No line in the history and nothing changes |
| Disable three, one already disabled | The question says that one is left as it is. The other two are disabled, each with its line in the history |
| Undo the two, one at a time, from the history | They are enabled again |
| Enable three, one already enabled, then undo | Two are enabled, then disabled as before |
| Run three, one disabled | Two run. The disabled one does not, and a run cannot be undone |
| Stop three, one not running | The two that run stop. A stop cannot be undone |
| Delete three, two of them of the user | All three are gone, with a copy of each and a line each |
| Undo the deletions | Those of the user have the same definition as before. The one of Local System is made again after the question, with the same account and program |
| Run four: one disabled and, chosen with `Shift`, three of which the second cannot be run by hand | The first runs, the second fails, the third is not run: the app stops at the first that does not go through ([decision](decisions.md) 205) and says how many were made. The line under the list names the one that failed |
| At the end | The two tasks that were never chosen have the same definition and the same last run |

Not tried: a change stopped by answering no to the question of the helper or to the permission prompt (the app stops there too, which only
the tests of the code check), and several tasks chosen with `Shift` and the arrows.

## Tests by hand

These need the permission prompt, so they are done with the app started normally, **not** as administrator. First add the test
services, tasks and startup apps with `run.ps1 -Prepare`; at the end remove them with `run.ps1 -Remove`.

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
| 11 | Create a task that runs as you, edit it, delete it and undo each time | "Done", with no prompt and no other window |
| 12 | Create a task as Local System with `C:\Windows\System32\PING.EXE` | One prompt, then the question in front of the app. "No" is the usual answer: `Enter` alone creates nothing |
| 13 | The same, with arguments of about 490 characters | All of them can be read, in one window or in more, also with the text of Windows at 150% |
| 14 | Repeat 12 from a standard account with "You, with administrator rights", answering the prompt with the password of an administrator | The question and the Task Scheduler of Windows name the user of the app, not the administrator |
| 15 | Create a task that runs as you a few minutes later, and one at your sign-in. Wait, then sign out and in | Both ran. Last run and result are right |
| 16 | Create a task as Local System at the startup of the PC, with a delay of 1 minute. Restart | It ran, also before signing in |
| 17 | On a laptop, or by changing the battery of the virtual machine: a new task on battery, then the same without that option | The first runs, the second does not |
| 18 | Create a task for a time when the virtual machine is off | It runs soon after the start |
| 19 | Try to press "Yes" in the question with a program without administrator rights | It does not work |
| 20 | Delete "other-system" (folder `rsvc-test`), then import the copy from `%LOCALAPPDATA%\RustyWinAdmin\deleted` in the Task Scheduler of Windows | The preview warns that there is no undo. The imported task has the same settings |
| 21 | Delete a task of yours, close the app, open it and undo, once with `Ctrl+Z` and once from the history | The task is back |
| 22 | Edit "other-mine" (folder `rsvc-test`), and look at it in the Task Scheduler of Windows before and after (View > Show Hidden Tasks) | Only what was changed is different |
| 23 | Fill in the form with the keyboard only, then with Narrator | Every box and choice has its name, and what is wrong is read |
| 24 | Press "Standard" and accept the prompt. Make two changes, waiting 6 minutes before the second | "Administrator". No other prompt |
| 25 | Press "Administrator" | "Standard", and `rsvc-helper.exe` is no longer in Task Manager. The next change asks for permission |
| 26 | Press "Standard" and **refuse** the prompt | "Asking…", then "Standard" again, without a message |
| 27 | Make a change with "Standard" and accept the prompt. Look at the button, then wait 6 minutes | "Administrator", with the hint about the 5 minutes, then "Standard" by itself |
| 28 | Unlock, then end `rsvc-helper.exe` from Task Manager | "Standard" at once, with a message |
| 29 | Unlock, start "RSVC test: slow to stop", stop it, and lock at once | "Administrator" until the change ends, then "Standard" |
| 30 | Unlock, change the account of "RSVC test: base" to Local Service, and answer "No" in the question | The question is there also while unlocked. Nothing changes |
| 31 | Repeat 24 and 25 from a standard account, answering the prompt with the password of an administrator. While unlocked create a task with "You, with administrator rights" | The same. The question and the Task Scheduler of Windows name the user of the app, not the administrator |
| 32 | Unlock and close the app | `rsvc-helper.exe` ends too |
| 33 | In "Startup apps", turn off "rsvc-test-myrun-goes" and "rsvc-test-myfolder-goes", undo, turn them off again. Turn on the two "comes" | "Done", with no prompt |
| 34 | Turn off "rsvc-test-pcrun-goes" and **refuse** the prompt | "Nothing was changed", and it is so |
| 35 | As 33 for "pcrun", "pc32" and "pcfolder" | One prompt for all |
| 36 | Look at the same entries in Task Manager and in Settings | The same states |
| 37 | Turn the PC off and on, and sign in. Look in `C:\ProgramData\rsvc-test\signed-in` | A file for each "comes" and "stays" of this sign-in, none for "goes" and "silent". Also for "form0", "form4" and "form6", not for "form1", "form5" and "form7" |
| 38 | Sign in as another user | Of those of everyone, a file for each "stays" and none for "silent" |
| 39 | From a standard account, turn off an entry of its own and one of everyone, and undo | A prompt, with the password of the administrator, only for the second |
| 40 | As 33 for "rsvc-test-package-goes", then as 37 | It does not start, and "rsvc-test-package-stays" does |
| 41 | "Open the folder of the file" for "rsvc-test-pcrun-stays" | The folder opens with the file selected |
| 42 | In "Event logs" choose "System", then an event | The logs, the events and the details are read |
| 43 | In "Registry" write the address of `HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion` | Its values are listed, with "CurrentVersion" |
| 44 | Open every other tab and the settings, and go back to "Services". There choose "List", sort by memory and select the first one | Each has its content, and the app did not close on the way. The services that use the most memory come first |
| 45 | In "Services" select "Print Spooler", press "Stop", and close the preview without confirming | The preview says what would happen. The service still runs |
| 46 | With the app open, change Windows to the dark theme, look at the list of 44, the preview of 45, "Event logs" and "Registry", and change it back | The app changes at once, and everything can be read |
| 47 | Save part of `System` with the app, and open in it the same part exported with `wevtutil epl` | The same events, with no prompt |
| 48 | Save a view of `System` and open it | The same events that Windows gives for its question, with no prompt |

### Without hands

Actions > Windows 11 in a virtual machine > Run workflow does them, and also: opening in place of the Windows
consoles from `Win+R` and from the Start menu, and the automatic tests of the commands. The scripts are in `tools/vm/windows`.

They are divided in parts: `services`, `unlocking`, `consoles`, `tasks`, `restart` (the tasks that run by themselves, also with the PC turned
off), `startup` (the startup apps, also after the PC was turned off), `reading` (42 to 48), `commands` (the automatic tests) and `standard` (a user without administrator rights). The workflow does them on three machines at the same
time, each with its Windows. While writing, the box "only" takes the names of the parts to be tried, separated by commas: it is not enough for a release.


- `start.sh` downloads the evaluation version of Windows 11 Enterprise from Microsoft on a Linux computer of GitHub, and installs it in a
  virtual machine without network. A download that stops goes on from there, and an installation that hangs begins again, after 6 minutes
  without anything moving on the screen. The fingerprint of the downloaded file is written at the end of the run. Who starts the
  workflow accepts its license. Nothing of Windows is kept: the repository is public.
- `hand.ps1`, inside, uses the installed app as a normal program. It cannot press the buttons of the permission prompt, so it asks
  `hand.py`, outside, which has the keyboard of the machine.
- Each step leaves a picture of the whole screen.

Unlocking (24 to 32) is in `hand-unlock.ps1`. It does not repeat the wait of more than 5 minutes of 24, which the automatic
tests do, nor the task of 31, which is the same as 14. The end of the 5 minutes (27) is checked together with 7.

An update from one version to the next is in `hand-update.ps1`, at the end of `standard` ([updates](updates.md#tests)).

The tabs that only read, and a preview that is not confirmed (42 to 46), are in `hand-reading.ps1`. The pictures of the [README](../README.md) are made here, on a Windows without anything personal. Whether they look right is for a person, in the pictures.

The saved logs and the views (47 and 48) are in `hand-logs.ps1`, which `hand-reading.ps1` runs: they use the probe, not the window.

The startup apps (33 to 41) are in `hand-startup.ps1`: what is changed before the PC is turned off is looked at after the next sign-in. For 36 it
only takes two pictures, `startup-in-task-manager` and `startup-in-settings`, that a person has to compare. The entries are made by
`run.ps1 -Prepare` (`startup.ps1`), with two packages of ours without a signature, for which it turns on the mode for developers of Windows.

Windows says that its license is expired, because without network it cannot be activated. It might then turn itself off after some
time. It has not happened yet: the longest time it stayed on in one go is about 40 minutes.

For the tasks that run by themselves (15, 16 and 18) the machine is turned off for 5 minutes, then on again. A task whose time was missed starts some
minutes after the start, not at once.

### Left out

- Batteries (17): the virtual machine has none.
- Hearing Narrator (23): the test checks that each box and choice has its name, not what is read aloud.
- The text of Windows at 150% (13).
- The console of Windows for the import (20): the copy is imported with `Register-ScheduledTask`, which reads the same file.

### On another PC, with Hyper-V

The same tests, with the same scripts, on a PC of the same network with Windows Pro and Hyper-V turned on. The programs are built there too,
in a virtual machine of their own.

```
$env:RSVC_VM_SSH = 'ssh me@pc'
python tools\vm\hyperv\vm.py prepare
python tools\vm\hyperv\vm.py builder
python tools\vm\hyperv\vm.py build
python tools\vm\hyperv\vm.py test
```

- `RSVC_VM_SSH` is the command that reaches that PC as an administrator, without questions. The address of a real PC stays out of the repository.
- `prepare` is needed once. It wants the evaluation version of Windows in `C:\rsvc-vm\windows.iso`, installs it in about 8 minutes, and
  keeps its disk, which is then only read. Who starts it accepts the license.
- `builder` is needed once, after `prepare`. It copies that Windows into a machine with the network, and installs in it Rust, the Build Tools of
  Visual Studio and Inno Setup, from the sites of who makes them. Who starts it accepts their licenses.
- `build` sends the files of the project as they are now, also those not committed yet, and turns that machine off at the end. The first time it takes 8
  minutes, then less than 4; with `--quick`, without the two versions that test an update, less than 2. `--project` takes another folder.
  What it makes is only for the tests: a release is built by GitHub.
- `test` uses what was built last, or the programs of `--kit <folder>`, such as the artifact `vm-kit` of a run on GitHub. It makes three copies of that Windows, one for each group of parts, and deletes them at the end. `--parts` takes only some,
  `--keep` leaves the machines on. Each copy has 4 processors and 6 GB of memory, and no network.
- `link.ps1` runs there and has the keyboard, the screen and the serial port of a machine; `remote_hyperv.py` gives them to the scripts of `windows`,
  which do not know the difference. While it runs that PC does not go to sleep. No setting is changed.
- On that PC the tests touch only the folder `C:\rsvc-vm` and the virtual machines whose name begins with `rsvc-`.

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

- The first time took 32 minutes to install Windows; then all the tests take about 80, after the build. More than half of it is waiting. A copy that has just started
  is busy for some minutes, and `Win+R` loses what is written: `local/hand.py` waits until it is quiet, and then runs the `hand.py` of the project.
- The disk of the installed Windows is only read. Each run writes on a file of its own, deleted at the end.
- The screen is at <http://127.0.0.1:6080/vnc.html>, only from this PC. Do not press anything there during the tests.
- It needs a processor with virtualization, about 4.5 GB of memory (`-Memory` changes the 4 of the machine), and 40 GB on the disk. With less than 3 GB
  free it does not start.
- To build the installer it needs [Inno Setup 6](https://jrsoftware.org/isinfo.php); with `-Kit` it does not.
- When the evaluation version expires, `-Do Remove` and then `-Do Prepare` download a new one.

It does not replace the workflows on GitHub, which start from nothing and whose result is public: "Real changes" also uses Windows Server 2025 and
Windows 11 for ARM. What has to pass before a release is in decision 240.
