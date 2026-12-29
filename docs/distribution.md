# Distribution

**Status:** the installer passes its [test](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51608269990) on Windows Server 2025 (2026-12-24, 7.6 MB). It has
not been tried by hand with its pages; silently it installs on Windows 11 too. The first release was 0.1.1 and the last is 0.2.0, both without a certificate.
How a version is published, and how the app updates itself, is in [Updates](updates.md).

## Installer

Made with [Inno Setup](https://jrsoftware.org/isinfo.php): `tools/installer`.

- **Only in `Program Files`**, for all the users of the PC. Another folder is refused, on the command line too: where a normal program
  can write, it could replace the helper that runs with administrator rights. For the same reason there is no portable version.
- Three programs (`rsvc-app.exe`, `rsvc-helper.exe` and `rsvc-launcher.exe`), the license, and the licenses of the libraries that are inside them. Nothing
  starts by itself: no service, no task, no startup entry.
- The programs hold the C library they need (`.cargo/config.toml`), so a new Windows needs nothing else.
- A new version installs over the old one, closing the app if it is open. The app can also [do it by itself](updates.md).
- Uninstalling first gives the [consoles](security.md#replacing-the-windows-consoles) back to Windows, if the app was in their place.
- Uninstalling removes everything except what belongs to each user in `%LOCALAPPDATA%\RustyWinAdmin`: the history of the changes, needed to know what was changed, and
  the columns chosen for the events.

To build it, on a PC with Inno Setup 6:

```
powershell -ExecutionPolicy Bypass -File tools\installer\build.ps1
```

On GitHub, Actions > Installer > Run workflow builds it, and on that disposable virtual machine installs it, checks that a normal
user cannot replace its files, installs it again over itself with the app open, and removes it. On another machine it [updates it](updates.md#tests) to a later version. It also puts the app in place of the
Windows consoles, opens every console, breaks the app on purpose, and checks that at the end everything is as before. All of it
[passed](https://github.com/paulkada-coding/RustyWinAdmin/actions/runs/51776109123) on 2026-12-25, on Windows Server 2025, where there is no permission prompt.

### From RustyServices

Up to 0.2.0 the app was called RustyServices ([decision 229](decisions.md)). Who installs RustyWinAdmin over it gets this:

- The `AppId` is the same, so among the installed apps there is one entry. The folder is another, `Program Files\RustyWinAdmin`: the installer closes the
  old app, then removes its programs and its shortcut.
- If the old app was in place of the Windows consoles, the new one takes the same place. If the consoles cannot be put back first, the old programs stay.
- At its first start the app moves what the user keeps from `%LOCALAPPDATA%\RustyServices` to `%LOCALAPPDATA%\RustyWinAdmin`. If it cannot, it uses it where it is and
  tries again at the next start. If both folders exist, the new one counts and the old one is not touched.

The workflow "Installer" tests it from the published 0.2.0.

## Signature

Without a signature Windows shows "unknown publisher" when the helper asks for permission, and SmartScreen warns about the download.
No signature removes the SmartScreen warnings at once: trust grows with the downloads, for the more expensive "EV" ones too
([Microsoft](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options)).

Options for a single developer in the European Union, checked on 2026-12-24:

| Option | Cost | Publisher shown | Notes |
|---|---|---|---|
| [SignPath Foundation](https://signpath.org/terms) | Free | SignPath Foundation | For open source. The project has to be already released and to have some reputation. Built on GitHub, each release approved by hand |
| [Certum Open Source](https://shop.certum.eu/open-source-code-signing-on-simplysign.html) | About 49 euros plus VAT; whether each year is to be verified | To be verified | Their check of the identity comes first |
| Certificate from another authority | 150-300 dollars a year | The holder | |
| Azure Artifact Signing | About 10 dollars a month | The holder | Not available to single developers in the European Union |

Decided: the first release comes out without, then SignPath is asked, after the first release with the new name. If they refuse, Certum. The programs already have the product name
and version that SignPath requires.
