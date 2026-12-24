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

- The left column combines a kind (all, services, tasks) with filters.
- The details panel can be closed; the list then takes its space.
- Until M3 the action buttons do not exist: they are not shown greyed out.
- `⋯` holds "Open Windows Services", "Open Windows Task Scheduler", settings and about.

## Behavior

- **Rows do not jump.** A refresh updates values in place. If the list is sorted by a value that changes, the
  order is updated only when the user is not pointing at the list.
- **Selection follows the entry**, not its position.
- **Loading** values show a faint placeholder. `—` means "does not apply"; "Access denied" is written out.
- **State is never shown by color alone**: there is always a symbol and a word.
- **Search** matches every word typed, in any order, ignoring case and accents. It covers the name, display
  name, path and description.
- **Hide Windows** is off at first start, so the first view is complete. The status bar says how many entries
  are hidden.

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

The button says what will happen, not "OK". After the change, a message offers **Undo**; the same action stays
available in History.

## Keyboard

| Keys | Action |
|---|---|
| Typing, or `Ctrl+F` | Search |
| `Esc` | Clear the search, then close the details |
| `↑` `↓` | Move in the list |
| `Enter` | Open or close the details |
| `Ctrl+1` / `2` / `3` | All / services / tasks |
| `F5` | Refresh everything |
| `Ctrl+Z` | Undo the last change (with preview) |

No shortcut stops or disables anything without a preview.

## Appearance and language

- Follows the light or dark theme of Windows. Every action works from the keyboard and with a screen reader.
- App text is in English, kept in one module so that translations can be added. Names and descriptions of
  services come from Windows, already in the user's language.
- To check in M0: flicker on OLED monitors with variable refresh rate, caused by irregular frame timing.
