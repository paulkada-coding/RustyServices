"""The tests on Windows 11 in Hyper-V, on another PC of the same network. See docs/vm-tests.md.

    python tools/vm/hyperv/vm.py prepare                    once: installs Windows, without the app
    python tools/vm/hyperv/vm.py builder                    once: a machine that builds, with Rust, the Build Tools and Inno Setup
    python tools/vm/hyperv/vm.py build                      sends the project there and builds what is tested
    python tools/vm/hyperv/vm.py test                       the tests, each group of parts on a copy of that Windows, all together
    python tools/vm/hyperv/vm.py test --parts tasks         only some, on one copy
    python tools/vm/hyperv/vm.py test --kit <folder>        with programs built elsewhere: a folder of build-kit.ps1, with setup.exe
    python tools/vm/hyperv/vm.py remove                     deletes the copies that were left

RSVC_VM_SSH says how to reach the PC as an administrator, such as "ssh me@pc". In the folder C:\\rsvc-vm of the other PC there must be the evaluation version of Windows 11 Enterprise, windows.iso: preparing means accepting its license.
Nothing else is changed there, and the machines of the tests have no network. Only the standard library."""

import argparse
import base64
import io
import os
import pathlib
import runpy
import shlex
import subprocess
import sys
import tarfile
import tempfile
import threading
import time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
FOLDER = r"C:\rsvc-vm"
GROUPS = "reading,services,unlocking,consoles", "tasks,restart,startup", "commands,standard"


def remote_command(script: str) -> list[str]:
    ssh = os.environ.get("RSVC_VM_SSH") or sys.exit('Set RSVC_VM_SSH first, such as "ssh me@pc"')
    # On Windows the quotes stay in the parts: a path with spaces needs them.
    parts = [part.strip('"') for part in shlex.split(ssh, posix=os.name != "nt")]
    script = "$ProgressPreference = 'SilentlyContinue'; [Console]::OutputEncoding = [Text.Encoding]::UTF8; " + script
    return parts + ["powershell -NoProfile -ExecutionPolicy Bypass -EncodedCommand " + base64.b64encode(script.encode("utf-16le")).decode()]


def there(script: str, data: bytes = b"", minutes: int = 10) -> str:
    done = subprocess.run(remote_command(script + "; 'DONE'"), input=data, capture_output=True, timeout=minutes * 60)
    text = done.stdout.decode("utf-8", "replace").strip()
    if not text.endswith("DONE"):
        sys.exit(f"On the other PC: {text}\n{done.stderr.decode('utf-8', 'replace')[-1500:]}")
    return text[:-4].strip()


def machine(do: str, name: str) -> str:
    return there(rf"$ErrorActionPreference = 'Stop'; & '{FOLDER}\machine.ps1' -Do {do} -Name {name}")


def send(kit: pathlib.Path | None):
    memory = io.BytesIO()
    with tarfile.open(fileobj=memory, mode="w:gz", compresslevel=1) as tar:
        for file in ("machine.ps1", "link.ps1", "builder.ps1"):
            tar.add(HERE / file, file)
        for file in [*HERE.parent.glob("*.ps1"), *(HERE.parent / "windows").glob("*.*"), *HERE.glob("*.ps1")]:
            tar.add(file, "source/" + file.relative_to(HERE.parent).as_posix())
        if kit:
            tar.add(kit, "kit")
    there(rf"""$ErrorActionPreference = 'Stop'; New-Item -ItemType Directory -Force '{FOLDER}' | Out-Null; Set-Location '{FOLDER}'
        $from = [Console]::OpenStandardInput(); $to = [IO.File]::Create('{FOLDER}\sent.tgz'); $from.CopyTo($to); $to.Close()
        foreach ($old in 'source'{", 'kit'" if kit else ''}) {{ Remove-Item $old -Recurse -Force -ErrorAction SilentlyContinue }}
        tar.exe -xf sent.tgz; if ($LASTEXITCODE) {{ throw 'tar' }}; Remove-Item sent.tgz""", memory.getvalue())


def connect(name: str):
    sys.path.insert(0, str(HERE))
    from remote_hyperv import Machine

    Machine.command = remote_command(rf"& '{FOLDER}\link.ps1' -Name {name}")
    return Machine


def prepare(pictures: pathlib.Path, goes_on: bool):
    name = "rsvc-install"
    if not goes_on:
        send(None)
        print(machine("Install", name), flush=True)
    with tempfile.TemporaryDirectory() as folder:
        windows = connect(name)(folder, str(pictures))
        # "Press any key to boot from CD". A letter: they wait in a queue, and later "Enter" would press "Cancel".
        for _ in range(0 if goes_on else 8):
            windows.press("x")
            time.sleep(1)
        if not windows.serve("ready", 40, picture_every=120):
            sys.exit(1)
        for _ in range(300):
            if windows.ask("query-status")["status"] == "shutdown":
                break
            time.sleep(1)
        else:
            sys.exit("Windows did not turn off")
        windows.link.close()
    print(machine("Keep", name))


def builder(do: str, more: str = "", minutes: int = 90):
    """What it says is shown while it works."""
    script = rf"$ErrorActionPreference = 'Stop'; & '{FOLDER}\builder.ps1' -Do {do} {more}; 'DONE'"
    process = subprocess.Popen(remote_command(script), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    timer = threading.Timer(minutes * 60, process.kill)
    timer.start()
    last = ""
    for line in process.stdout:
        # What PowerShell says of its own progress is not for a person.
        if (line := line.decode("utf-8", "replace").rstrip()) and not line.startswith(("#< CLIXML", "<Objs ")):
            last = line
            if line != "DONE":
                print(line, flush=True)
    timer.cancel()
    if last != "DONE":
        sys.exit(f"{do}: it did not end well")


def build(project: pathlib.Path, quick: bool):
    """The files of git, as they are now in that folder, also those not committed yet."""
    names = subprocess.run(["git", "ls-files", "-z", "-co", "--exclude-standard"], cwd=project, capture_output=True, check=True).stdout
    memory = io.BytesIO()
    with tarfile.open(fileobj=memory, mode="w:gz", compresslevel=1) as tar:
        for name in sorted(set(names.decode().split("\0")) - {""}):
            # One that was deleted and not committed is still in the list.
            if (project / name).is_file():
                tar.add(project / name, name)
    send(None)
    there(rf"$from = [Console]::OpenStandardInput(); $to = [IO.File]::Create('{FOLDER}\project.tgz'); $from.CopyTo($to); $to.Close()", memory.getvalue())
    try:
        builder("Build", "-Quick" if quick else "")
    finally:
        builder("Off", minutes=5)


def test(kit: pathlib.Path | None, groups: list[str], pictures: pathlib.Path, keep: bool) -> int:
    if kit and not (kit / "setup.exe").exists():
        sys.exit(f"There is no setup.exe in {kit}")
    send(kit)
    if not kit:
        print(there(rf"if (-not (Test-Path '{FOLDER}\kit\setup.exe')) {{ throw 'Nothing is built yet: vm.py build' }}; 'With what was built at ' + (Get-Item '{FOLDER}\kit\setup.exe').LastWriteTime"))
    failed = []

    def one(at: int, parts: str):
        out = pictures / str(at)
        out.mkdir(parents=True)
        name = f"rsvc-test-{at}"
        command = [sys.executable, "-u", __file__, "one", "--name", name, "--parts", parts, "--pictures", str(out)] + ["--keep"] * keep
        with open(out / "log.txt", "w", encoding="utf-8") as log:
            process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
            for line in process.stdout:
                log.write(line)
                log.flush()
                print(f"{parts}| {line}", end="", flush=True)
        if process.wait():
            failed.append(parts)

    threads = [threading.Thread(target=one, args=pair) for pair in enumerate(groups)]
    for thread in threads:
        thread.start()
        # Not all the copies at the same moment, when they are busiest.
        time.sleep(20 if thread is not threads[-1] else 0)
    for thread in threads:
        thread.join()
    print(f"ALL THE MACHINES: {'FAILED ' + ' and '.join(failed) if failed else 'everything passed'}   {pictures}")
    return 1 if failed else 0


def one(name: str, parts: str, pictures: pathlib.Path, keep: bool):
    machine("Copy", name)
    try:
        with tempfile.TemporaryDirectory() as folder:
            connect(name)
            sys.argv = [str(HERE.parent / "windows" / "hand.py"), folder, str(pictures), parts]
            runpy.run_path(sys.argv[0], run_name="__main__")
    finally:
        if not keep:
            machine("Remove", name)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("do", choices=("prepare", "builder", "build", "test", "remove", "one"))
    options.add_argument("--kit", type=pathlib.Path)
    options.add_argument("--project", type=pathlib.Path, default=ROOT, help="build: another folder, such as a worktree")
    options.add_argument("--quick", action="store_true", help="build: without the two versions that test an update")
    options.add_argument("--parts", default="", help="see ../windows/hand.py")
    options.add_argument("--pictures", type=pathlib.Path)
    options.add_argument("--keep", action="store_true", help="the machines stay on after the tests")
    options.add_argument("--goes-on", action="store_true", help="prepare: the installation has already started, and only this program ended")
    options.add_argument("--name", help=argparse.SUPPRESS)
    given = options.parse_args()
    out = given.pictures or ROOT / "target" / "vm-pictures" / time.strftime("%Y-%m-%d-%H%M%S")
    if given.do == "prepare":
        prepare(out, given.goes_on)
    elif given.do == "builder":
        send(None)
        for step in ("Create", "Tools", "Off"):
            builder(step)
    elif given.do == "build":
        build(given.project.resolve(), given.quick)
    elif given.do == "one":
        one(given.name, given.parts, out, given.keep)
    elif given.do == "remove":
        send(None)
        for at in range(len(GROUPS)):
            machine("Remove", f"rsvc-test-{at}")
    else:
        sys.exit(test(given.kit and given.kit.resolve(), [given.parts] if given.parts else list(GROUPS), out, given.keep))
