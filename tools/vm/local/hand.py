"""Inside the container: runs the hand.py of the project that is being tested, as it is, but waits for Windows to be quiet before writing
the first command. A copy starts in a few minutes with everything still to be done, and while it is busy the window of Win+R opens
late and loses what is written. Usage: hand.py <folder of the machine> <pictures>"""

import os
import pathlib
import runpy
import sys
import time

sys.path.insert(0, "/source/windows")
from remote import Machine

process = int((pathlib.Path(sys.argv[1]) / "qemu.pid").read_text())
run = Machine.run


def used() -> float:
    """Seconds of processor used by the virtual machine until now."""
    fields = pathlib.Path(f"/proc/{process}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def wait_quiet(machine: Machine, below: float = 0.5, seconds: int = 20, minutes: float = 8):
    """Until it has used less than half a processor for this long."""
    begin = time.monotonic()
    quiet = 0
    while quiet < seconds and time.monotonic() - begin < minutes * 60:
        before = used()
        time.sleep(5)
        quiet = quiet + 5 if (used() - before) / 5 < below else 0
    machine.say(f"{'quiet' if quiet >= seconds else 'STILL BUSY'} after {time.monotonic() - begin:.0f} s")


def run_when_quiet(machine: Machine, command: str):
    if "hand.ps1" in command:
        wait_quiet(machine)
        # The first time that this window opens is the slowest.
        machine.press("meta_l", "r")
        time.sleep(10)
        machine.press("esc")
        time.sleep(2)
    run(machine, command)


Machine.run = run_when_quiet
sys.argv[0] = "/source/windows/hand.py"
runpy.run_path(sys.argv[0], run_name="__main__")
