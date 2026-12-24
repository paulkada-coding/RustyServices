# User interface

## Main window

```text
┌───────────────────────────────────────────────────────────────────────────────────┐
│  [ Search services and tasks...            ]      [Hide Windows]   [↻]   [⋯]      │
├──────────────┬────────────────────────────────────────────────┬───────────────────┤
│ All      473 │ Name              State     Starts     Memory  │ Example Updater   │
│ Services 289 │ ● Example Updater Running   Automatic   48 MB  │ Service, running  │
│ Tasks    184 │ ○ Example Sync    Stopped   Manual       —     │                   │
│              │ ◷ Nightly backup  Ready     02:00 daily  —     │ Starts: automatic │
│ Running      │ ✕ Report task     Failed    Mon 09:00    —     │ Used by: 2        │
│ Automatic    │ ● Shared host A   Running   Automatic  12 MB*  │ Needs: 1          │
│ Failed       │                                                │ File, account...  │
│ Disabled     │                                                │                   │
│              │                                                │ [Stop] [Restart]  │
│ History      │                                                │ [Start type ▾]    │
├──────────────┴────────────────────────────────────────────────┴───────────────────┤
│ 473 entries · 1 could not be read · updated 2 s ago                               │
└───────────────────────────────────────────────────────────────────────────────────┘
  * shared with 3 other services
```

This is the complete design. The buttons open a preview, but in the normal version nothing can be confirmed until the
[tests in a virtual machine](vm-tests.md) pass. Settings are not there yet.
A Kind column says whether a row is a service or a task, and a CPU column follows the memory.

- The left column combines a kind (all, services, tasks) with one filter at a time. Choosing the active filter again removes it.
  The numbers of the filters refer to the chosen kind.
- **Automatic** means "starts by itself": it includes manual services that Windows starts when something happens, and tasks
  with an enabled trigger or run during maintenance.
- **Failed** is a stopped service that ended with an error, or a task whose last run did. The filter also finds those that are
  running again or disabled.
- The details panel can be closed; the list then takes its space. Its texts can be selected and copied.
- Until M3 the action buttons do not exist: they are not shown greyed out.
- **Details** list what an entry needs and what needs it, with the state of each, every trigger in words, what a task does, what
  Windows does if a service fails, who made it and the file that says so.
- **Memory and CPU** are those of the process. If it hosts several services the number has a star, and the details name the others.
  CPU is a percentage of the whole PC, like in Task Manager.
- **Clicking a column** sorts by it; again, reverses the order. Numbers start from the largest.
- `⋯` holds "Open Windows Services", "Open Windows Task Scheduler", settings and about.

## Behavior

- **Rows do not jump.** A refresh updates values in place. If the list is sorted by a value that changes, the
  order is updated only when the user is not pointing at the list. The same goes for a row that no longer matches the filter.
- **Selection follows the entry**, not its position.
- **Loading** values show a faint placeholder. `—` means "does not apply"; "Access denied" is written out.
- **State is never shown by color alone**: there is always a symbol and a word.
- **Search** matches every word typed, in any order, ignoring case and accents. It covers the name, display
  name, path and description.
- **Hide Windows** is off at first start, so the first view is complete. The status bar says how many entries
  are hidden, and the button stays colored. It hides only what is
  [certainly part of Windows](architecture.md#origin): programs of Microsoft that are not part of it, and what could not be checked,
  stay in the list. The numbers of the left column do not include what is hidden.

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

Only the changes that are possible get a button. Under the buttons the app says why others are not, for example because Windows does
not work without the service. The preview follows the PC: if the service stops by itself in the meantime, it says so.

The button says what will happen, not "OK", and is the only way to confirm: `Enter` by itself does nothing. After the change, a line
under the list says how it went and offers **Undo**; the same action stays available in History. An undo has its own preview.

**History** lists the last 100 changes from the newest, with the result of each. "Undo" is there only when there is something to put
back.

## Keyboard

| Keys | Action |
|---|---|
| Typing, or `Ctrl+F` | Search |
| `Enter` or `↓` in the search | Move to the list |
| `Esc` | Clear the search, then close the details |
| `↑` `↓` | Move in the list |
| `Enter` | Open or close the details |
| `Ctrl+1` / `2` / `3` | All / services / tasks |
| `F5` | Refresh everything |
| `Ctrl+Z` | Undo the last change (with preview). In the search it undoes the typing |

No shortcut stops or disables anything without a preview.

## Appearance and language

- Follows the light or dark theme of Windows, also when it changes while the app is open. Every action works from the keyboard and
  with a screen reader.
- The look follows [HyperTask](https://github.com/gelenmedya/hypertask), a task manager made with the same libraries: neutral surfaces,
  translucent lines, flat buttons, a quiet selection with a small accent bar, every other row faintly shaded. Some of its colours are
  used here ([notice](third-party.md)). Surfaces are opaque: no glass, no blur.
- The accent is the blue of the logo, `#4F8CFF` in the dark theme and `#2F6FE8` in the light one. Violet is only for small touches.
  All the colours are in `look.rs`; the rest of the app takes them from the theme.
- **Normal text has a contrast of at least 4.5:1** on every surface, in both themes. A test checks it.
- **The title bar is drawn by the app**, in one surface with the toolbar. It stays above the dialogs, so the window can be moved and
  closed while one is open.
- In a preview the warnings are the most evident thing. The confirm button has the accent as border and tint, but is not filled: easy
  to find, without inviting to press it. The same style says that "Hide Windows" is on.
- One scale for all the parts: text of 14 px, 12 px for captions and status bar, 16 px for titles; corners of 6 px, 8 px for dialogs.
- App text is in English, kept in one module so that translations can be added. Names and descriptions of
  services come from Windows, already in the user's language.
