# User interface

## Main window

```text
┌───────────────────────────────────────────────────────────────────────────────────┐
│  RustyWinAdmin                                                        ─   □   ✕   │
├──────────────────┬────────────────────────────────────────────────────────────────┤
│▍Services        │ [ Search ...      ] [▤|☰|⊢] [▶|⚡|⚠|⊘]        [⊞] [↻] [↗]     │
│ Scheduled tasks  ├──────────────────────────────────────────────┬─────────────────┤
│ Startup apps     │ Name              State    Starts     Memory │ Example Updater │
│                  │ ● Example Updater Running  Automatic   48 MB │ Service, running│
│                  │ ○ Example Sync    Stopped  Manual         —  │ [▷] [□] [↻]     │
│                  │ ✕ Example Report  Failed   Manual         —  │                 │
│                  │ ● Shared host A   Running  Automatic  12 MB* │ Starts: auto    │
│ History          │                                              │ Used by: 2      │
│ Settings         │                                              │ Needs: 1        │
├──────────────────┴──────────────────────────────────────────────┴─────────────────┤
│ 289 entries · 1 could not be read · updated 2 s ago   CPU 0.1% · 48 MB  ⛨ Standard│
└───────────────────────────────────────────────────────────────────────────────────┘
  * shared with 3 other services
```

This is the complete design.

- **Each kind of entry has its tab**, a line of the bar on the left, with its icon and name, without numbers. The line of the open tab has a small
  accent bar. "History" and "Settings" are at the bottom of the bar. In a window narrower than 900 px the bar has only the icons, 52 px
  instead of 192, and the names appear under the pointer. A screen reader always says them, as tabs, with the number of their entries. Services have the columns Memory and CPU, tasks have Last run and Next run, startup apps have For
  (you or everyone) and Made by. Each tab keeps its own selection, order and width of the columns until the app closes; search, filter and
  view are the same for all.
- "[Event logs](events.md)" is a line of the bar too, without a number. It takes the whole room next to the bar, without the search and the filters of the lists. Its own bar looks like the toolbar: the five levels, filter, find, columns, group, properties, and at the end pause, refresh and the Event Viewer. More than one level can be chosen; none means all. They are part of the filter of the log. Each level has the same icon on its button and in the list. The list of the logs can be made wider or narrower, or narrowed to a column with one icon for each log of Windows and one for those of applications and services, until the app closes. The analytic and debug logs are turned on by the button next to the search of a log. The search in the events is always there, on the same line as the buttons, as wide as those of the lists. It [leaves in the list](events.md#the-tab) what has the text; Esc stops it, then empties the box, then leaves it. The details of an event are under the list: a first line with the actions, which stay where they are from one event to the next, the level, the source, the number and the time; then on the left the message and what this event has of its own, on the right the standard fields, one to a line; in a narrow window one part is under the other. The values are one to a line too. While the next event is being read, that of the one before stays, so that nothing flashes. Their height can be changed. When events arrive the refresh button turns yellow, with their number. The logs that a view could not read are a yellow button too, which opens a dialog. Above the list of the logs are the buttons for the views and the saved logs: new view, import, new folder, open log file, and those for the chosen item (edit, copy, export, delete), off when it cannot do them. The dialogs that can be longer than the window have a bar that stays in sight. The tree of the registry has lines as high as those of the logs, and its search is like the others: a box always in the bar, which searches as one types, the two arrows, and icons that stay down for what to look at (keys, values, data, whole text only, from the start). There is no button to find. The details of an event open with three fifths of the height of the window, those of a value of the registry with about a third. Every dialog and side panel is closed by the same quiet button. The history of changes can be narrowed to services, tasks, startup apps or event logs, and to today, 7 or 30 days. The details of an event are in boxes, as those of a service; a sentence that is on its way is a pulsing line.
- "[Registry](registry.md#the-tab)" is the last line of the tabs in the bar, without a number. It too takes the whole room next to the bar. The first line has the search and the commands, the second back, forward and the address.
- The search box of each list says what that tab shows ("Search services", "Search scheduled tasks", "Search startup apps"); the words stay the same from one tab to the other. It is 320 px wide in every tab, the events too.
- While the app does not yet know who made each entry, the groups, and the list without those of Windows, show pulsing lines instead of entries that would then move. If the check does not go on, or a list fails, what there is is shown.
- Buttons and menu items do not end with "…".
- During a search, if the open tab has no match, the list says how many are in another one. A screen reader also says, for each tab, how
  many match.
- **Startup apps** can be turned on and off. The status bar of their tab also says how many scheduled tasks start at sign-in: they are in the
  other tab, and are not repeated here. The icon at the end of the toolbar opens Startup apps in Windows Settings. Their
  filters are Automatic (on), Disabled (off) and File missing. [Their design](startup.md#the-tab) says the rest.
- The filters are icons next to those of the view: one at a time, those of the open tab. Choosing the active one again removes it. The name
  of each and how many entries it has appear under the pointer, and a screen reader says them. With a filter on, the status bar says how many
  are shown.
- **Automatic** means "starts by itself": it includes manual services that Windows starts when something happens, and tasks
  with an enabled trigger or run during maintenance.
- **Failed** is a stopped service that ended with an error, or a task whose last run did. The filter also finds those that are
  running again or disabled.
- The details panel can be closed; the list then takes its space. It opens with a quarter of the width of the window, from 400 px. Dragging its left edge makes it wider or narrower, until the app closes; the share stays when the window changes. The column of the names gives up its room, down to 200 px, so that the details do not cover the other columns, until the user changes the width of one. It slides in and out, as the details of an event and the list of the logs do, unless Windows is asked to show no animations. Its texts can be selected and copied.
- **"New task"** is in the toolbar of the tasks. For a service there is nothing like it.
- **The actions of an entry** are icons at the top of the details: start, stop and restart for a service; run, stop,
  enable or disable, delete and edit for a task; turn on or off, and open the folder of the file, for a startup app. Each stays in its place, and is switched off while it is not possible. Then come the start type, with
  its present value, and the properties. The name of each appears under the pointer, and a screen reader says it.
- **The details are in boxes**, one for each subject, with the name of a thing on the left and its value on the right; a long value goes
  under its name. At the top are the name, the state as a symbol and a word, the actions and the description.
  [Recorded by Windows](events.md#what-the-details-say) is always in sight at the bottom, and the rest scrolls.
- **Details** list what an entry needs and what needs it, with the state of each, every trigger in words, what a task does, what
  Windows does if a service fails, who made it and the file that says so.
- **"Recorded by Windows"**, at the bottom of the details of services and tasks, says what went wrong, how many times, since when, and why.
  "Not known" and "no problem" are two different answers ([all the cases](events.md#what-the-details-say)). The magnifier next to its title shows those events in the tab "Event logs", and is off if there are none.
- **Several tasks at once** (tab of the tasks only): `Ctrl`+click adds or removes one, `Shift`+click or `Shift` with the arrows takes a
  range, `Ctrl+A` takes all, `Esc` clears. In place of the details are the number of tasks selected, "Run", "Stop", "Enable", "Disable" and
  "Delete", each with the number of tasks for which it is possible now, and their names. A button opens one confirmation that lists every
  task with its warnings; `Enter` does not confirm. The tasks are changed one after the other, each with its own line in History and its
  own undo, and it stops at the first that does not go through. A change of one task (keys, menu of the right button) still acts on one.
- **Memory and CPU** are those of the process. If it hosts several services the number has a star, and the details name the others.
  CPU is a percentage of the whole PC, like in Task Manager.
- **Clicking a column** sorts by it; again, reverses the order. Numbers start from the largest.
- **The Windows tool** of the open tab is opened by the last icon of the toolbar, after "Refresh": Services, Task Scheduler or Startup apps
  in Settings.
- **"Settings"** opens a dialog with one box for each subject, so that later ones have their place. "Windows tools" has the switches "Open in
  place of" Windows Services, Windows Task Scheduler and Windows Event Viewer: they show how things are, ask for permission, and when one cannot
  be used it says why under its name. While they are on, `services.msc` opens the app on the services, `taskschd.msc` on the tasks and `eventvwr.msc` on the logs; the
  icon of the toolbar still opens those of Windows. "Updates" has "Check for updates automatically", the version of the app and "Check for
  updates now", with the answer under the version.
- **There is one window.** Opening the app again brings it to the front, on the tab that was asked for. If it does not answer within 5
  seconds, a new one opens.

## The right side of the status bar

A long message on the left is cut before it can cover this side.

**What the app itself uses**: CPU, as a percentage of the whole PC, and memory, the same number as in the Task Manager. They are read together with
those of the services, every 2 s. What is not known is written as such, never as zero. The hint says it in words, and a screen reader reads that. If
the program with administrator rights is running, the hint also has its numbers, apart: they are never added to those of the app.

**Administrator rights.** The button says how things are now, not what was asked:

| It says | It means | Pressing it |
|---|---|---|
| **Standard** | Windows asks for permission when a change needs it | Asks for it now, once for all the changes that follow |
| **Asking…** | The permission prompt is open | Nothing, until the answer |
| **Administrator**, with a tick in the shield | Changes need no other permission from Windows. The hint says until when: until the user locks or closes the app or, if it was a change that asked, after 5 minutes without changes | Locks: the program with administrator rights ends |

- Pressed during a change, it locks when that ends. Meanwhile it still says "Administrator", and the hint says why.
- While a change is being made with "Standard", the button is off: that change may already have opened the prompt.
- To keep the rights after a change that asked for them, lock and unlock.
- If that program ends by itself, the status bar says so. `F5` removes the message.
- The preview says whether Windows will ask for permission. The questions about [accounts and tasks with full rights](security.md#unlocked) are
  always there.
- In a version that only shows previews the button is off.
- Nothing is remembered: each time the app starts with "Standard".

**A new version.** When one is downloaded and checked, "Update to 0.2.0" appears before these two, with the accent. It opens nothing by itself.
After the click a dialog covers the window until the app closes and opens again, or says why nothing was installed. The version of the app,
"Check for updates now", whose answer is also in the status bar, and "Check for updates automatically" are in the settings
([updates](updates.md)).

## Menu of the right mouse button

On an entry it selects it and shows what can be done with it: the same actions as in the details, the start types with the present one
marked, copy its name, open the Windows console, properties. What is not possible now is switched off. The actions that change
something open their preview. On a heading or a folder it closes or opens it. `Shift+F10` opens the same menu for the selected line.

There is no "Pause": few services accept it, and this app does not have that command.

## Three views

Three icons next to the search choose how the list is laid out. The choice is not kept when the app closes.

- **Groups**, the first one: what is [certainly part of Windows](architecture.md#origin) is in a section of its own, at the end, and
  everything else in the one above, also what is not known. Each says how many entries it has. An empty section is not shown.
- **List**: no groups. This is the list of the drawing above.
- **Tree**: tasks in the folders of their path, services under the service they depend on. Each service appears only once, under the
  first of its dependencies that exists. It is at the top if there is none, or if its configuration could not be read. When services
  depend on each other in a circle, one of them is put at the top. Startup apps are under the place where they are written.

In all of them:

- The chosen order applies inside each section, folder and parent. Folders come before tasks, by name.
- Headings and folders open and close with a click anywhere on them, a service with others under it with a click on its arrow.
  All are open at first. What is closed stays closed after a refresh and when the view changes.
- During a search everything is open, so a match is never hidden. What was closed is closed again when the search ends.
- In the tree, if the search or a filter leaves out a service but not those under it, they go under the nearest one still shown
  above it. So every entry in the list is one that was asked for.
- Headings and folders are not entries. They can be selected, to use them from the keyboard, but have no details and no actions, and the
  status bar does not count them. It does count the entries of what is closed.

## Behavior

- **Rows do not jump.** A refresh updates values in place. If the list is sorted by a value that changes, the
  order is updated only when the user is not pointing at the list. The same goes for a row that no longer matches the filter,
  and for one that now belongs in another section or under another service. One exception: just after the start, when the app has
  learned which entries are part of Windows, it puts them in their sections at once.
- **Selection follows the entry**, not its position.
- **The window opens at once.** While the names of a list, the list of the logs or the events of a log are on their way, pulsing lines
  take their place, and a screen reader says "Reading…". A list that failed does not pulse: it says why.
- **Loading** values show a faint placeholder. `—` means "does not apply"; "Access denied" is written out.
- **State is never shown by color alone**: there is always a symbol and a word.
- **Search** matches every word typed, in any order, ignoring case and accents. It covers the name, display
  name, path and description.
- **Services in English** is a button of the services only, for a Windows in another language: names and descriptions become the English ones, everywhere
  in the window, and the choice is remembered. The search always finds both names. It is off when there is nothing else to show. A text that its maker wrote
  only once stays as it is, except for the copies that Windows makes for each user: they take the name of the service they are a copy of. The status bar says how many services should have an English text that is not on this PC. What Windows records keeps its own language.
- **Hide Windows** is the button with four squares, the last one replaced by a cross: its name appears under the pointer, and a screen reader says it. It is
  off at first start, so the first view is complete. The status bar says how many entries
  are hidden, and the button stays colored. It hides only what is
  [certainly part of Windows](architecture.md#origin): programs of Microsoft that are not part of it, and what could not be checked,
  stay in the list. The numbers of the filters do not include what is hidden.

## Properties of a service

"Properties" in the details, or `Alt+Enter`, opens what can be chosen about a service, in two pages. What was chosen in one is kept while the other is open.

**General**

- **Start type.**
- **The account it runs as**: Local System, Local Service, Network Service, its own account made by Windows, or a user, whose name is
  written here. After the preview is confirmed, a separate window asks for a yes, or Windows asks for the password
  ([why](security.md#account-of-a-service)). If the account cannot be changed, the reason is under it.
- **Command**: what it runs. It is only shown.

**If it fails**

- **What Windows does**: the first time, the second and after that. Nothing, restart it or restart the PC, and after how
  long; when to count again from one; whether it counts also when the service stops by itself and reports an error.

"Continue" opens the preview of all the choices together. Closing the preview goes back to the choices. If the service already runs a
command when it fails, that can be kept or removed, but the command itself is only shown ([why](security.md#commands)). While the name
of the user is not complete, "Continue" is off.

## New task and edit

"New task" (`Ctrl+N` in the tab of the tasks) and "Edit" (the details, or `Alt+Enter`) open the same form. It has four pages, and what
was chosen in one is kept while another is open. A click outside does not close it, because all that was written would be lost.

| Page | What it has |
|---|---|
| **General** | Name (only for a new task), description, who it runs as. The account is chosen once: for an existing task it is only shown, with the reason |
| **Starts** | The list of the starts, each with a check that switches it off. "Add a start" proposes every day at the next hour. Under the list, the one that is open: when, from, repeat, delay, end |
| **Program** | One program, its arguments, the folder where it starts |
| **Options** | Run if the time was missed, start on battery, go on when unplugged, longest time, what to do if it is already running |

- **Who it runs as**: you; you, with administrator rights; Local System; Local Service; Network Service. A line says what each means.
  For all except the first, other lines say that the program must be in a protected folder and that a separate window will ask for a yes.
- **The kinds of start that an account cannot have** are in the menu, switched off, with the reason under it.
- **"On an event"** is one of the kinds of start. "Which events" is either "Those of one kind", with log, source and number, or "Chosen by a question in XML". An empty source or number means any.
  While a name is written, up to four names of this PC that have those letters appear as buttons under the box; if there is no log with that name a line says so,
  and the change would be refused. From one way to the other the form keeps what it can: a question of others stays whole.
  [What it does](events.md#start-a-task-when-an-event-happens).
- **"Do something when it happens again"**, under each problem [recorded by Windows](events.md#what-the-details-say), opens this form with that start already chosen: the first page says it. The rest is empty.
- A task without starts is allowed: it runs only when asked.
- What is missing or wrong is said at the bottom, with the page where it is, and "Continue" stays off. What is only still to be written
  is not shown as an error.
- Dates are written as `2026-12-31`, times as `09:00`. A start with a time zone or with seconds keeps them.
- "Continue" opens the preview. Closing the preview goes back to the form, with everything in its place. For an edit without
  differences "Continue" is off.
- After the change the new task is selected.

**Tasks that cannot be edited.** The icon stays in its place, switched off, and under the actions there is the reason: a task of Windows, a
saved password, another user, several actions, an action that is not a program, a kind of start or a part that the app does not know.
"Open Windows Task Scheduler" is there for them.

The preview of an edit lists each difference ("Arguments: from … to …"), and by name the settings that the form does not show and that stay as
they are. That of a deletion says what the task will not do any more, when it started, and whether it can be undone from here: if not, it is a
warning with the reason. For an ordinary task the last line says that usually Windows does not ask for a permission.

## Preview of a change

```text
┌ Stop "Example Updater"? ─────────────────────────────┐
│ These will stop too, because they depend on it:      │
│   • Example Sync                                     │
│                                                      │
│ It starts automatically, so it will be back after    │
│ a restart.     [ ] Also set it to manual             │
│                                                      │
│                          [Cancel]   [Stop 2 services]│
└──────────────────────────────────────────────────────┘
```

Only the changes that are possible can be chosen. Under the actions the app says why others are not, for example because Windows does
not work without the service. The preview follows the PC: if the service stops by itself in the meantime, it says so.

The button says what will happen, not "OK", and is the only way to confirm: `Enter` by itself does nothing. After the change, a line
under the list says how it went and offers **Undo**; the same action stays available in History. An undo has its own preview.

**History** lists the last 100 changes from the newest, with the result of each. "Undo" is there only when there is something to put
back. A log that was cleared has "Open the copy" instead.

**The logs of Windows** use the same preview. Turning on or off and clearing are in the menu of the right button on a log; "Turn on" is also where the app says that a log is off. The properties
of a log hold the settings: "Continue" is on only when something differs and can be done, and what is wrong is said next to it. Confirming closes both windows; closing the preview goes back to
the form. A log that Windows refuses has the button "Show with administrator rights" in the place of its events, with what it involves written under it
([more](events.md#reading-what-only-administrators-can-read)).

## Keyboard

| Keys | Action |
|---|---|
| Typing, or `Ctrl+F` | Search |
| `Enter` or `↓` in the search | Move to the list |
| `Esc` | Clear the search, then close the details |
| `↑` `↓` | Move in the list |
| `Shift+↑` `Shift+↓`, `Ctrl+A` | In the list: select more than one line |
| `←` `→` | Close or open a heading, a folder or a service with others under it. Otherwise move to what holds it, or to the first inside |
| `Enter` | Open or close the details. On a heading or a folder, close or open it |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` / `Ctrl+4` / `Ctrl+5` | Services / scheduled tasks / startup apps / event logs / [registry](registry.md#the-tab). `Ctrl+Tab` goes to the next |
| `Ctrl+L`, `Alt+D` | In the registry: writes in the address. `Alt+Left` and `Alt+Right` go back and forward |
| `Ctrl+P` | In the registry: prints the selected key and what is inside |
| `Alt+Enter` | Properties of the service, or edit the task |
| `Ctrl+N` | New task, in the tab of the tasks |
| `Shift+F10` | Menu of the selected line |
| `F5` | Refresh everything |
| `Ctrl+F`, `F3` in Event logs | There `Ctrl+F` searches the events, or the logs if none is open; `F3` and `Shift+F3` go to the next and to the previous match, and `Alt+Enter` shows the properties of the log |
| `Ctrl+Z` | Undo the last change (with preview). In the search it undoes the typing |

No shortcut stops or disables anything without a preview. `Del` does nothing: a task is deleted only from its icon or its menu, and then
from the preview.

## Appearance and language

- Follows the light or dark theme of Windows, also when it changes while the app is open. Every action works from the keyboard and
  with a screen reader.
- The look follows [HyperTask](https://github.com/gelenmedya/hypertask), a task manager made with the same libraries: neutral surfaces,
  translucent lines, flat buttons, a quiet selection with a small accent bar, every other row faintly shaded. Some of its colours are
  used here ([notice](third-party.md)). Surfaces are opaque: no glass, no blur.
- The icons are thin lines in the colour of the text, from [Lucide](https://lucide.dev), as in HyperTask. Only that of "Hide Windows" is
  [drawn here](../assets/README.md), because Lucide has no logo of Windows. They are all in `icons.rs`: the
  same thing has the same icon everywhere. The properties are laid out like those of
  [RustyFiles](https://github.com/gelenmedya/rustyfiles): lines with the name on the left and the choice on the right, in boxes.
- The accent is blue, `#4F8CFF` in the dark theme and `#2F6FE8` in the light one. Violet is only for small touches.
  All the colours are in `look.rs`; the rest of the app takes them from the theme.
- **Normal text has a contrast of at least 4.5:1** on every surface, in both themes. A test checks it.
- **The title bar is drawn by the app**, in one surface with the toolbar. It stays above the dialogs, so the window can be moved and
  closed while one is open.
- **Dialogs** open below the title bar, and what does not fit in the window scrolls inside them.
- In a preview the warnings are the most evident thing. The confirm button has the accent as border and tint, but is not filled: easy
  to find, without inviting to press it. The same style says that "Hide Windows" is on.
- One scale for all the parts: text of 14 px, 12 px for captions and status bar, 16 px for titles; corners of 6 px, 8 px for dialogs.
- App text is in English, kept in one module so that translations can be added. Names and descriptions of
  services come from Windows, already in the user's language.
