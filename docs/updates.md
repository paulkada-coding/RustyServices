# Updates

**Status:** written, and its [tests](#tests) pass, also in a virtual machine. The first release was 0.1.1, the last is 0.3.0.

**The change of name stops the updates once.** The versions up to 0.2.0, called RustyServices, accept only a release signed with that name, and only
in their folder. So the first version called RustyWinAdmin has to be [installed by hand](distribution.md#from-rustyservices); from then on the updates work as before.

A new version is published only if every test on GitHub has passed. The installed app finds it, downloads it, checks it, and installs
it when the user says so.

## A release

Actions > Release > Run workflow, only from `main`. It is the only way: [release.yml](../.github/workflows/release.yml).

1. **Version.** It is the one in `Cargo.toml`. It has to come after all those published, and to have its notes in `docs/releases`.
2. **Build.** The installer is built **once**, without anything kept from the builds of before.
3. **Tests, on that file:** the checks of the code, "Real changes", "Installer" and "Windows 11 in a virtual machine", complete.
4. **All of them.** `tools/release/check.py` asks GitHub how each test of this run ended. One that failed, was skipped, or is not
   there stops the release, also if somebody changed the workflows.
5. **Signature and publication** of the same file that was tested.

Starting it is the decision to publish: if every test passes, the version comes out without other questions.

| File | What it is |
|---|---|
| `RustyWinAdmin-0.3.0-setup.exe` | The installer |
| `update.json` | Version, size and SHA-256 of the installer |
| `update.json.sig` | The signature of `update.json`: ECDSA, curve P-256, SHA-256 |

Who uploads a release by hand, skipping the workflow, does not have the key: the installed apps refuse it.

### The key

Made once by the owner with `tools/release/prepare.ps1`. The public half is in `crates/rsvc-platform/update-key.txt`, inside the
app. The secret half is on GitHub, in the environment `release`: only a workflow on `main` can read it, and only "Release" does. A
copy is kept by the owner.

- **Lost**, both on GitHub and the copy: the installed apps cannot be updated any more, and have to be installed again by hand.
- **Stolen**: who has it can sign a version that the apps accept, but must also be able to publish it on the page of the project. A new
  key needs a new version, installed by hand or signed with the old key.

## In the app

- It looks for a new version 10 seconds after it opens, then every 24 hours; if it does not work, after an hour. In the settings of the app there are
  the version, "Check for updates now" and "Check for updates automatically", which is on at first.
- A new version is downloaded in `%LOCALAPPDATA%\RustyWinAdmin\update` and checked. Then "Update to 0.2.0" appears in the status bar. No window
  opens by itself.
- After the click Windows asks for the administrator permission. The app stays open until the new one is in its place, then closes and
  opens again.
- GitHub sees the address of the PC on the internet, as for any page. The app says only its name, and keeps no cookies.

| Case | What happens |
|---|---|
| No network, or the server does not answer | Nothing is said, unless the user asked. A version already downloaded can still be installed |
| Interrupted or damaged download | It is thrown away and downloaded again another time. It never runs |
| The same version, or an older one | Nothing is offered |
| The user refuses the permission | Nothing changes, and the button stays |
| A change is being made | The button waits for its end |
| Administrator rights are unlocked | They are locked first |
| Another user has the app open | Nothing is installed, and the app says why |
| The installer fails | The programs of before go back to their place, and the app says why |
| The PC turns off during the installation | Some programs can be of one version and some of the other. If the app does not work, install it again by hand |
| The app was not installed, but built | The two lines of the menu are off |

**"Automatic" stops at the click.** To install without it, something with full rights would always have to be running, and this app has no such
part ([security](security.md#principles)).

## How it is installed

`rsvc-helper` is started through the permission prompt with the name of the pipe and `--update`: this one accepts no change, and the others
accept no update.

1. The app sends `update.json` and its signature. The helper checks the signature, and that the version is newer than its own.
2. It checks that no other `rsvc-app` or `rsvc-helper` of that folder is running.
3. The app sends the installer. The helper keeps it in memory, and compares size and SHA-256.
4. It writes it in a new folder inside that of the app, after checking that only administrators can write there.
5. It moves the three programs aside and puts a copy in their place. Windows does not let a program that is running be replaced, but
   lets it be moved: so the app can stay open.
6. It runs the installer, silent. If it fails, or a program is missing, those of before go back.
7. The app opens the new one, as the user and without administrator rights, and closes when that window is in front: Windows lets a
   window come forward only if the program in front allows it. The helper deletes what was moved aside; its own
   file is deleted by Windows at the next start, or when the app is removed.

The rules are in `rsvc_core::update`, and are applied twice, by the app and by the helper. The search and the download are in
`rsvc_engine::updates`; what needs Windows is in `rsvc-platform`: `seal`, `download` and `update`. The network is used through WinHTTP, so
no library was added.

## Tests

| Where | What |
|---|---|
| `cargo test` | Signatures (also an example published by others), versions, damaged and interrupted files, no network, a file changed while it waits, an app that lies to the helper, an installer that fails half-way, a program that is running while it is replaced |
| `python -m unittest discover tools/release` | What stops a release |
| Workflow "Installer" (`tools/installer/test-update.ps1`) | From one version to the next, from the window, after some releases that must be refused, and an installer that fails |
| Workflow "Windows 11 in a virtual machine" (`tools/vm/windows/hand-update.ps1`) | The same as a user without administrator rights, with the prompt: refused, then accepted |

For the last two the app is built twice with the feature `update-test`: it looks for the releases on the same PC, and trusts a key made for that
run. **The installer that is published is not that one**: the address and the key are the only differences.

Not tested: another user who has the app open, and a PC that turns off half-way.
