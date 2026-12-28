"""The tests by hand of docs/vm-tests.md, without hands: waits for Windows to be installed, starts hand.ps1 inside it, and does what
it asks. Usage: hand.py <folder of start.sh> <pictures> [parts]

The parts, separated by commas, are for doing them on more machines at the same time, or for trying what has just been changed:
services, unlocking, consoles, tasks, restart (the tasks that run by themselves, also with the PC turned off), startup (the startup
apps, also after the PC was turned off), reading (the tabs that only read), commands (the automatic tests), standard (a user without administrator rights)."""

import sys
import time

from remote import Machine

PARTS = "services", "unlocking", "consoles", "tasks", "restart", "startup", "reading", "commands", "standard"
only = [part for part in (sys.argv[3] if len(sys.argv) > 3 else "").split(",") if part]
if unknown := set(only) - set(PARTS):
    sys.exit(f"Unknown parts: {', '.join(sorted(unknown))}. They are: {', '.join(PARTS)}")
machine = Machine(*sys.argv[1:3])


def has(*parts: str) -> bool:
    return not only or any(part in only for part in parts)


def test(user: str) -> bool:
    machine.settle()
    # At the first sign-in Windows opens the Start menu, sometimes late, and it takes the keys.
    for left in reversed(range(4)):
        machine.press("esc")
        time.sleep(2)
        machine.picture(f"desktop-{user}")
        machine.run(rf"powershell -w hidden -ep bypass -f C:\vm-kit\windows\hand.ps1 {user} {','.join(only)}".rstrip())
        if machine.serve(f"begin {user}", 3, is_last=not left):
            return machine.serve(f"end {user}", 65)
        machine.say("the tests did not start")
    return False


def everything() -> bool:
    if not (machine.install(times=3, minutes=25) and test("admin")):
        return False
    # Off for longer than it takes for the last task of hand.ps1 to be missed.
    if has("restart", "startup") and not (machine.rest(300) and machine.serve("signed-in tester", 15, picture_every=120) and test("again")):
        return False
    # The end of the tasks, commands and undo, then another user signs in: see next.ps1.
    if has("tasks", "commands", "standard") and not machine.serve("restarting", 40):
        return False
    return not has("standard") or machine.serve("signed-in plain", 15, picture_every=120) and test("standard")


everything()
result = f"{machine.failed} FAILED" if machine.failed else "everything passed"
machine.say(f"TOTAL{f' of {chr(44).join(only)} only' if only else ''}: {result}")
sys.exit(1 if machine.failed else 0)
