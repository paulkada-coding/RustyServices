"""Inside the container: waits until Windows is installed and turned off, or until the app is installed in a copy.
Usage: begin.py <folder of the machine> <pictures> install|open"""

import os
import pathlib
import sys
import time

sys.path.insert(0, "/source/windows")
from remote import Machine

folder, pictures, what = sys.argv[1:4]
machine = Machine(folder, pictures)
if what == "install":
    # "Press any key to boot from CD". Afterwards nobody listens.
    for _ in range(30):
        machine.press("ret")
        time.sleep(1)
if not machine.serve("ready", 60, picture_every=120):
    sys.exit(1)
if what == "install":
    process = int((pathlib.Path(folder) / "qemu.pid").read_text())
    for _ in range(300):
        try:
            os.kill(process, 0)
        except ProcessLookupError:
            machine.say("Windows is installed and turned off")
            break
        time.sleep(1)
    else:
        machine.say("FAILED  Windows did not turn off")
        sys.exit(1)
sys.exit(1 if machine.failed else 0)
