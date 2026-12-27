# Decisions

New decisions are added at the bottom. A decision that changes is not rewritten: a new one replaces it and
says so.

| # | Date | Decision | Reason |
|---|---|---|---|
| 1 | 2026-12-23 | Services and scheduled tasks in one app | Both answer "what runs by itself?"; no established Rust app was found that covers both |
| 2 | 2026-12-23 | Separate app first, replacement of the Windows consoles later and optional | A mistake in the replacement could block other consoles too |
| 3 | 2026-12-24 | Read-only milestones before any change | The app is useful early and cannot do damage while it is young |
| 4 | 2026-12-24 | App not elevated, plus an elevated helper started on demand | The large, complex part (the interface) never holds administrator rights |
| 5 | 2026-12-24 | Interface with GPUI through `gpui-kit` | Native and GPU-drawn; provides fast tables, accessibility and headless UI tests. To be confirmed in M0; the fallback is `egui`, already used in OpenSCAD-Rust |
| 6 | 2026-12-24 | Threads and channels, no async runtime, no database | About 500 entries, and Windows calls that block anyway |
| 7 | 2026-12-24 | Periodic reads instead of change notifications for services | A full read costs about 2 ms and cannot miss events |
| 8 | 2026-12-24 | Tasks loaded in stages and never fully re-read on a short timer | A full read takes from 0.4 to 6 s, depending on what the PC is doing |
| 9 | 2026-12-24 | Two separate types for services and tasks, one common row | Their data differ too much for a single type |
| 10 | 2026-12-24 | Windows components recognized by file signature, not by declared author | The author text can be set by anyone |
| 11 | 2026-12-24 | No creation or deletion in the first release | Hard or impossible to undo |
| 12 | 2026-12-24 | Installation in `Program Files` | A helper that gets elevated must not be replaceable by a normal program |
| 13 | 2026-12-24 | Documentation, code and app text in English | Same convention as OpenSCAD-Rust |
| 14 | 2026-12-24 | Rust 1.100, pinned | GPUI 0.3 does not compile with 1.99 |
| 15 | 2026-12-24 | GPUI is not modified to lower its cost when minimized | 0.2-0.4% of CPU does not justify maintaining a copy of the library ([measurements](m0-results.md)) |
| 16 | 2026-12-24 | GPUI confirmed at the end of M0 | Smooth, 37 MB, no flicker seen by the user; replaces the condition in decision 5 |
| 17 | 2026-12-24 | Name: RustyServices | The working title, WinRustServices, looked like a part of [WinRust](https://github.com/HuhDept/WinRust), an unrelated project |
| 18 | 2026-12-24 | License: GPL-3.0-or-later, public repository | Same as OpenSCAD-Rust |
| 19 | 2026-12-24 | Three connections to the Task Scheduler | Reading in parallel takes about half the time ([measurements](windows-apis.md#scheduled-tasks)) |
| 20 | 2026-12-24 | "Automatic" includes services started by triggers and tasks run during maintenance | The question is "what starts by itself?", and the start type alone gives the wrong answer for them |
| 21 | 2026-12-24 | Descriptions stored in libraries are resolved, but never from the network | 118 of 184 are stored this way; a network path would identify the user to a stranger |
| 22 | 2026-12-24 | The Windows consoles are opened through `mmc.exe`, not through their `.msc` file | After the replacement (M4) the file would open this app again |
| 23 | 2026-12-24 | No Memory column until M2 | An empty column would look like a failed read |
| 24 | 2026-12-24 | Memory is the private working set, read with `NtQuerySystemInformation` | The same number as Task Manager, for every process, in 2 ms and without privileges. The field is not documented: a test compares it with the documented call |
| 25 | 2026-12-24 | "Hide Windows" hides only what is certainly part of Windows ([rules](architecture.md#origin)) | Showing a few entries too many is harmless, hiding a stranger is not |
| 26 | 2026-12-24 | Signatures are checked without the network | Reading must not contact anybody; the price is that revoked certificates are not recognized |
| 27 | 2026-12-24 | Sorting has two directions and no "unsorted" state | The third state of the widget made the second click seem broken |
| 28 | 2026-12-24 | M3 is done in three parts: plans and previews, real changes, installer and signature | The first part can be checked without a virtual machine |
| 29 | 2026-12-24 | How an essential service starts cannot be changed at all, not even to manual | It is as dangerous as disabling it, and shows only at the next restart |
| 30 | 2026-12-24 | If an effect is not known there is no plan. Only a service that Windows hides from us becomes a note | A preview that may be wrong is worse than none; but one unreadable service must not block every change |
| 31 | 2026-12-24 | The app does not change how the copies of a service for a user start | Windows makes them again from a template at each sign-in |
| 32 | 2026-12-24 | The helper works out the plan again and executes only an identical request | One check covers policy, current state and names, with the code already tested for the previews |
| 33 | 2026-12-24 | The helper does not report progress | One question and one answer are simpler to make safe; the list already shows "stopping" |
| 34 | 2026-12-24 | The confirm button needs the feature `changes` until the tests in a virtual machine pass | The code can be published without anybody changing a PC with something never tested |
| 35 | 2026-12-24 | `Enter` does not confirm a change | A key pressed by mistake must not stop a service |
| 36 | 2026-12-24 | A service that does not stop makes those already stopped start again | The user asked for the whole change, not for a part of it |
| 37 | 2026-12-24 | The automatic tests of the changes run also on GitHub Actions, started by hand | Its computers are disposable virtual machines with administrator rights. The permission prompt has to be tested by hand |
| 38 | 2026-12-24 | Installer made with Inno Setup | One readable file, Italian included, already on the computers of GitHub. An `.msi` would serve companies, which are not the first users |
| 39 | 2026-12-24 | The installer accepts only `Program Files`, and there is no portable version | The helper must not be replaceable by a normal program |
| 40 | 2026-12-24 | The C library is inside the programs | Nothing else to install, and one library less for the helper to load |
| 41 | 2026-12-24 | Uninstalling keeps the history | It belongs to each user, and says what was changed on the PC |
| 42 | 2026-12-24 | The logo is a gear with a clock face, with a simpler drawing up to 24 px | Services run by themselves, tasks at a set time. Half a gear and half a clock was more original, but not readable at 16 px |
| 43 | 2026-12-24 | In the tree, a service with several dependencies is only under the first that exists | Repeating it would make the numbers wrong and the selection ambiguous; the details list them all |
| 44 | 2026-12-24 | The app has the look of HyperTask and draws its own title bar ([appearance](ui.md#appearance-and-language)) | Asked by the user. HyperTask is made with the same libraries and its MIT license allows taking the colours. The accent is ours and not that of Windows, so that the contrast can be checked by a test |
| 45 | 2026-12-24 | Services and tasks are in two tabs instead of one list | Asked by the user. Each kind can have the columns that make sense for it; during a search the tabs say what is found in each |
| 46 | 2026-12-24 | The properties of a service that can be changed are the start type and what happens if it fails | They are those of the Windows console, without the account, and can be undone. No password and no command line reach the program with administrator rights |
| 47 | 2026-12-24 | The choices of the properties become one change, with its preview | The same checks, history and undo as the others |
| 48 | 2026-12-24 | The account of a service can be changed too. It replaces that part of decision 46 | Asked by the user. It can be undone, but going back to a user needs the password again |
| 49 | 2026-12-24 | The helper asks for the password through the window of Windows, and for a yes when there is no password | The password never passes through the app, the pipe or the history, and a program that controls the app cannot give a service more rights by itself |
| 50 | 2026-12-24 | The account of services that can share a process cannot be changed | They must all have the same one: changing one could stop the others |
| 51 | 2026-12-24 | The actions of an entry are icons, always in the same places, switched off when not possible. They replace the buttons with text, which were there only when possible | Asked by the user. An icon is found by its place, so the place must not change |
| 52 | 2026-12-24 | The right mouse button opens a menu with the same actions, each with its preview | Asked by the user: it is what people who use the Windows console expect. The menu and the details share one list of actions |
| 53 | 2026-12-24 | "Pause" is not among the actions | Few services accept it, and it would be one more command for the program with administrator rights |
| 54 | 2026-12-25 | The replacement of the consoles changes the command that opens `.msc` files, as RustyFiles does for folders, and not the start of the program, as HyperTask does for `taskmgr.exe` | `mmc.exe` opens every console: redirecting it would catch them all |
| 55 | 2026-12-25 | It starts only from the command of Windows, and going back writes that one, instead of saving the previous value | Nothing to lose or to tamper with. Who had another command keeps it |
| 56 | 2026-12-25 | `rsvc-helper` turns it on and off with an argument, outside the changes and their history | It is about the app and not about an entry. The uninstaller can use it too |
| 57 | 2026-12-25 | It can be turned on only from the installed app, and only where changes can be confirmed. Turning it off is always possible | An app that cannot act is not a replacement, and the launcher must not be replaceable by a normal program |
| 58 | 2026-12-25 | One app with two tabs, but a separate switch for each console | Two apps would lose the common search and history. But here tasks cannot be created or edited, so who opens the Task Scheduler for that must be able to keep it |
| 59 | 2026-12-25 | One window for each user: opening the app again brings it to the front, on the tab that was asked for | A second copy costs about 50 MB and reads everything again, and the two would not know of each other's changes |
| 60 | 2026-12-25 | Services and tasks are still read together, even if only one tab is open | Reading only one would save some CPU in the first seconds, but complicate search and counts. To be decided after measuring it |
| 61 | 2026-12-25 | The tests by hand are done by scripts, on Windows 11 in a virtual machine on a computer of GitHub | They took too much time of the user, and the permission prompt can be answered only from outside Windows. It costs nothing and leaves the PC free |
| 62 | 2026-12-25 | The normal version can confirm changes (replaces 34). The feature `changes` stays, on by default | The tests in a virtual machine pass, also with the permission prompt. New commands stay out of `main` until they pass too |
| 66 | 2026-12-25 | Tasks can be created, edited and deleted. It replaces decision 11 for the tasks: services are still neither created nor deleted, and their program is not changed | Asked by the user: who opens the Task Scheduler does it mostly for this. A preview, a copy of what is deleted and an undo answer to the reason of that decision |
| 67 | 2026-12-25 | The app itself writes the ordinary tasks of its user, without administrator rights. The helper writes all the others | Windows lets every program of the user do the same: a permission prompt would protect nothing, and would teach to accept it without reading |
| 68 | 2026-12-25 | An ordinary task runs as the user, only while signed in, with normal rights and without a password. Any other is a task with full rights, also as Local Service | These are the tasks that Windows lets a normal user make, so the line is the one that Windows already draws |
| 69 | 2026-12-25 | The helper receives the fields of a task, never its definition | A definition can hold anything, and nobody could read it in a window before saying yes |
| 70 | 2026-12-25 | Whatever is written with full rights needs a yes in the window of the helper, which shows the program, the arguments, the account and the starts. A deletion needs it only when it cannot be undone from here | A program that controls the app must not get a task with full rights by itself. A question about something that can be put back would only make people used to say yes |
| 71 | 2026-12-25 | With full rights, the program, its start folder and the files named in the arguments must be where only administrators can write: Windows or `Program Files` | Otherwise another program could replace them after the yes ([rules](security.md#tasks-with-full-rights)) |
| 72 | 2026-12-25 | PowerShell and the other shells are allowed with full rights, with a strong warning | Many useful tasks need them, and forbidding them would send people to a console that warns about nothing |
| 73 | 2026-12-25 | An edit writes only what differs. What the app does not know stays as it is, and the preview names it. If it cannot stay, the edit is refused | Other programs use settings that the app does not show: losing one would break them in silence |
| 74 | 2026-12-25 | The account of a task cannot be changed. To have another one, make a new task | An ordinary task that gets full rights would keep whatever another program wrote in it |
| 75 | 2026-12-25 | No task with a saved password, or of another user | Windows does not give the password back, so neither an edit nor an undo could keep it |
| 76 | 2026-12-25 | Before a deletion the app keeps a copy of the definition in a file. Without the copy, nothing is deleted | Some tasks cannot be put back from here, and Windows can import that file |
| 77 | 2026-12-25 | Nothing is created, edited or deleted inside `\Microsoft\Windows\` | Windows depends on those tasks. Enabling, disabling and running them stays possible |
| 78 | 2026-12-25 | New tasks go in the root folder. One that is put back goes where it was | One choice less in the form; a normal user cannot write in most of the other folders |
| 79 | 2026-12-25 | The first version offers the common starts (once, daily, weekly, monthly, at sign-in, at startup) and one program. The rest is left to the Windows console | They cover most of the tasks that people make by hand. Every other kind needs its own form, its own checks and its own undo |
| 80 | 2026-12-25 | A new task runs also on battery, and as soon as possible if its time was missed. Windows proposes the opposite | A task that silently does not run is the most common surprise with the Task Scheduler |
| 81 | 2026-12-25 | The administrator rights can be unlocked from the status bar, until the user locks or closes the app. The app is not restarted: its helper stays | Asked by the user, who preferred it to a restart as administrator, as in HyperTask. Decision 4 stays: only the helper is elevated |
| 82 | 2026-12-25 | How long the helper stays is an argument of its command line, not a message | It is decided before the permission prompt. A program that controls the app cannot make a helper stay that was started for one change |
| 83 | 2026-12-25 | The status bar says "Administrator" whenever a helper is running, also for the 5 minutes after a change, and pressing it always locks | It says how things are. Pressing it to stay unlocked would be the opposite of what the same button does a moment later |
| 84 | 2026-12-25 | The unlock is not remembered and has no longest time | It has to be a choice of each time. A limit would surprise who is working, and would not stop a hostile program, which acts at once ([risks](security.md#unlocked)) |
| 85 | 2026-12-25 | The numbers of the helper are only in the hint, apart from those of the app | It is another program, there only at times: the sum would jump without a reason that can be seen |
| 86 | 2026-12-25 | Another tool of Windows enters this app only if it helps to answer "what starts by itself, what does it do, why did it fail?", and if its changes can be undone. The first is that of the startup apps ([design](startup.md)) | A copy of every console would have no purpose of its own, and could not promise an undo: disks and registry stay out |
| 87 | 2026-12-25 | The programs that start at sign-in are in a third tab, "Startup apps" | It is the name that Windows uses |
| 88 | 2026-12-25 | The entries of every user can be changed too, with the permission prompt. Those of the user are changed by the app, never by the helper | Many programs write there. On a standard account the helper runs as another person, and would change their entries |
| 89 | 2026-12-25 | The startup entries of packaged apps are only shown, with a link to the Settings of Windows | Their state is in a place that is not documented, and no function changes it for another app. To be seen again after the others work |
| 90 | 2026-12-25 | A startup entry can be turned off and on, not added, removed or edited | Turning off has the same effect as removing, and can always be undone |
| 91 | 2026-12-25 | The tasks that run at sign-in are counted in the new tab, not repeated | The same entry in two tabs would confuse selection, numbers and history |
| 92 | 2026-12-25 | A tool of Windows that enters this app offers at least the changes that the Windows one offers. It replaces the second half of 86: a change that cannot be undone is no longer a reason to leave a tool out | Asked by the user: who has to go back to Windows for half of the work has two tools instead of one |
| 93 | 2026-12-25 | A change that cannot be undone says so in the preview, keeps a copy first when one is possible, and needs a yes in the window of the helper | It is what 70 and 76 already do for the deletion of a task. Offering it like any other change would break the promise of the undo |
| 94 | 2026-12-25 | The startup entries of packaged apps can be turned off and on too, once a virtual machine proves that Windows obeys (replaces 89) | Task Manager and Settings do it. The place is not documented, so without the proof the link to Settings stays |
| 95 | 2026-12-25 | Each new tool comes first read-only, then with its changes, and is finished only with both | As for services and tasks (3): reading is useful early and cannot do damage |
| 96 | 2026-12-25 | The tests on Windows 11 can run also on the PC of who develops, in a virtual machine inside Docker. GitHub stays the condition for `main` | Installing Windows again for each attempt takes too long, and after a failure one can look inside. GitHub starts from nothing and its result is public |
| 97 | 2026-12-26 | Before `main` a change has to pass "Real changes" on GitHub and the tests on Windows 11 inside Docker. Those on Windows 11 on GitHub are done before a version is published (replaces the second half of 96) | Chosen by the user. The scripts and the steps are the same, and doing them twice takes one more hour for every change |
| 98 | 2026-12-26 | The startup apps are read when the app starts, on F5 and when the window comes back after more than 60 s, not on a timer | They change rarely, and the packages take the longest. Whoever installs a program with the app open finds it with F5 |
| 99 | 2026-12-26 | "File missing" is said only when the entry has a complete path and Windows answers that the file is not there | A bare name is looked for in several folders, and a file that cannot be read may exist: saying "missing" would push the user to turn off something that works |
| 100 | 2026-12-26 | "Hide Windows" is an icon, the logo of Windows crossed out, and no longer a text | Chosen by the user. The name stays under the pointer and for screen readers |
| 101 | 2026-12-26 | The startup apps of the user are turned on and off without the permission prompt, and the helper cannot touch them | Any program of the user can already do it. With a standard account the helper runs as another person, whose entries are not these |
| 102 | 2026-12-26 | The tests go back to GitHub: before `main` a change has to pass "Real changes" and "Windows 11 in a virtual machine" (replaces 97). The second does its parts on three machines at the same time. Docker stays possible, and is not needed | Asked by the user: the PC can be turned off while they run, and Docker slowed it down and took 25 GB |
| 110 | 2026-12-26 | The details of a service that stopped by itself also say why its program crashed, read from the `Application` log ([rules](events.md#the-reason-of-a-crash)) | Confirmed by the user. The log of the services says when, not why: here the reason is in the other one 10 times out of 11. Every program can write there, so the app says where it comes from and nothing else depends on it |
| 111 | 2026-12-26 | Of what Windows recorded, only the problems are shown, grouped by reason, always with the date since when it is known | They answer "why did it fail?". Without the date, "no problem" would promise more than what is known |
| 112 | 2026-12-26 | The logs are read only for the selected entry, 0.3 s after its selection, and again with F5, after a change, or when the entry itself changes, at most every 10 s. Never on a timer | A read costs tens of milliseconds, and only the details need it |
| 113 | 2026-12-26 | The calls to the logs are in `rsvc-platform`, and `rsvc-events` has no `unsafe` | As for the startup apps: the rule on `unsafe` stays as it is |
| 114 | 2026-12-26 | The known events have words of this app, the others the sentence of Windows | Short, and nothing is left out because the app does not know it |
| 115 | 2026-12-26 | The changes to the logs come later. Until then, if the history of the tasks is off, the details say so and where Windows turns it on | As for every tool: first reading (95) |
| 116 | 2026-12-26 | For a task that failed while the history is off, "Last result" goes above what Windows recorded | Asked by the user: it is the only reason known, and it was below a text that says "not known" |
| 117 | 2026-12-26 | The app offers at least everything that the Event Viewer does, reading included, without exceptions: every log, filters, views, saved logs, subscriptions, other PCs ([design](events.md#what-the-event-viewer-does)) | Asked by the user for every tool. It confirms 92, and rules out the first version of the design of M6, limited to the logs that the app needs |
| 118 | 2026-12-26 | The logs have a tab of their own, "Event logs". The details of a service or a task show only what is about it, with a link to the tab | Confirmed by the user. 430 logs have no place in the details of a service. It is the same choice as for the firewall |
| 119 | 2026-12-26 | Before a log is cleared a copy is always made, even if not asked, in a folder where only administrators can write | Confirmed by the user. It is the only change without an undo, and also the way to hide what was done |
| 120 | 2026-12-26 | About the logs, the helper asks for a yes for whatever loses events or stops recording them, moves the file, or collects from other PCs. Not for turning a log on, nor for a larger size | Confirmed by the user. As for the [firewall](network.md#choices) (136): a yes asked for everything would be given without reading |
| 121 | 2026-12-26 | `Security`, and the other logs that Windows refuses to a normal user, are read after the button "Show with administrator rights" | Confirmed by the user. As for the [firewall](network.md#choices) (137) |
| 122 | 2026-12-26 | In the tab the events have the sentences of Windows, in the details those of the app | Confirmed by the user. There the user looks for the event as Windows wrote it. It is also what is found online |
| 123 | 2026-12-26 | M7 is done after the fifth part of M6; subscriptions and other PCs, the last two parts of M6, after M7 | Confirmed by the user. Subscriptions and other PCs are useful to few people and need two virtual machines. Until then M6 is not called finished |
| 160 | 2026-12-26 | A version is published only by the workflow "Release", which builds the installer once and does every test on that file | Asked by the user: an update must not come out before its tests. Checking old results would leave out a file built again later |
| 161 | 2026-12-26 | The app looks for new versions by itself, downloads and checks them, and installs only after a click and the permission of Windows. It can be turned off | Confirmed by the user. Without the click something with full rights would always have to be running |
| 162 | 2026-12-26 | The new versions are signed with a key of the project, on GitHub, with a copy kept by the owner | Confirmed by the user. It protects the updates also without a certificate, which Windows needs for its own warnings |
| 163 | 2026-12-26 | The first version comes out without a certificate. SignPath is asked after it | Confirmed by the user. SignPath wants a project that is already released |
| 164 | 2026-12-26 | The helper has a second task, installing a signed update, and does only that when it is started for it | Something with administrator rights has to check the file, or another program could change it between the check and the start |
| 165 | 2026-12-27 | No approval on GitHub at the end of the tests: starting "Release" is the decision to publish | Asked by the user, to make a release simpler. A failed or missing test still stops it, and the key is only for `main` |
| 166 | 2026-12-27 | The first version published is 0.1.1, not 0.1.0 | Chosen by the user: 0.1.0 was already installed on a PC from a test build, and with the same number it would not update itself |
| 200 | 2026-12-27 | The tabs are lines of a bar on the left, as in HyperTask, with "History" and "Settings" at the bottom. It replaces the tabs on top of 45; in a narrow window only the icons are left | Asked by the user. The list gains the height of the tabs, and there is room for the next tools |
| 201 | 2026-12-27 | The filters are icons in the toolbar, next to those of the view. Their numbers are in the hint and for screen readers | Asked by the user. The column of the filters made room for the bar of the tabs |
| 202 | 2026-12-27 | The menu "More" is gone: an icon after "Refresh" opens the Windows tool of the open tab, and the rest is in a dialog of settings | Asked by the user. More settings will come, and a menu does not hold them |

## Open questions

| Question | Proposal | Needed by |
|---|---|---|
| **Code signing**: which certificate, and at what cost | SignPath Foundation, free; otherwise Certum ([comparison](distribution.md#signature)). To be asked after the first release (163) | After 0.1.1 |
| **Tasks that only administrators can see**: show them while unlocked? | First count them in a virtual machine and on a real PC. If they are few or only of Windows, just say that some can be missing; otherwise names first, and the rest only for the selected one | After M3 |
