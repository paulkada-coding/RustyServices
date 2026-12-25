"""Does it work at all? Installs Windows, then refuses and accepts a permission prompt. Usage: try.py <folder of start.sh> <pictures>"""

import sys
import time

from remote import Machine

machine = Machine(*sys.argv[1:3])
failed = 0


def check(what: str, passed: bool):
    global failed
    failed += not passed
    machine.say(f"{'ok     ' if passed else 'FAILED '} {what}")


# "Press any key to boot from CD". Afterwards nobody listens.
for _ in range(30):
    machine.press("ret")
    time.sleep(1)
machine.picture("start")

ready = machine.wait_for("RSVC-READY", 75 * 60, picture_every=120)
check("Windows is installed and shows the desktop", ready)
if not ready:
    machine.picture("end")
    print(machine.told())
    sys.exit(1)
print(machine.told().strip())
time.sleep(60)  # the first minute after signing in is slow
machine.press("esc")
machine.picture("desktop")

RAISED = """powershell -w hidden -c "Start-Process cmd '/c net session >nul && echo RSVC-RAISED>COM1' -Verb RunAs" """.strip()
machine.run(RAISED)
time.sleep(20)
machine.picture("prompt-to-refuse")
machine.press("alt", "n")
check("refusing the permission prompt runs nothing", not machine.wait_for("RSVC-RAISED", 15))
machine.picture("refused")

machine.run(RAISED)
time.sleep(12)
machine.picture("prompt-to-accept")
machine.press("alt", "y")
check("accepting it gives administrator rights", machine.wait_for("RSVC-RAISED", 30))
machine.picture("accepted")

machine.run("services.msc")
time.sleep(20)
machine.picture("services")
sys.exit(1 if failed else 0)
