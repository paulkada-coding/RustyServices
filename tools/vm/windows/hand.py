"""The tests by hand of docs/vm-tests.md, without hands: waits for Windows to be installed, starts hand.ps1 inside it, and does what
it asks. Usage: hand.py <folder of start.sh> <pictures>"""

import sys
import time

from remote import Machine

machine = Machine(*sys.argv[1:3])


def test(user: str):
    time.sleep(60)  # the first minute after signing in is slow
    machine.press("esc")
    machine.picture(f"desktop-{user}")
    machine.run(rf"powershell -w hidden -ep bypass -f C:\vm-kit\windows\hand.ps1 {user}")
    return machine.serve(f"end {user}", 50)


# "Press any key to boot from CD". Afterwards nobody listens.
for _ in range(30):
    machine.press("ret")
    time.sleep(1)
if (machine.serve("ready", 60, picture_every=180) and test("admin")
        # Off for longer than it takes for the last task of hand.ps1 to be missed.
        and machine.rest(300) and machine.serve("signed-in tester", 15, picture_every=120) and test("again")):
    # Commands and undo, then another user signs in: see next.ps1.
    if machine.serve("restarting", 40) and machine.serve("signed-in plain", 15, picture_every=120):
        test("standard")
machine.say(f"TOTAL: {machine.failed} FAILED" if machine.failed else "TOTAL: everything passed")
sys.exit(1 if machine.failed else 0)
