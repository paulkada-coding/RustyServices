"""Uses a virtual machine from the outside, as somebody in front of it would: its keyboard and its screen. This reaches also the
permission prompt of Windows, which no program inside can press. Only the standard library."""

import json
import os
import pathlib
import signal
import socket
import subprocess
import time

PLAIN = {" ": "spc", "-": "minus", "=": "equal", "[": "bracket_left", "]": "bracket_right", ";": "semicolon", "'": "apostrophe",
         "`": "grave_accent", "\\": "backslash", ",": "comma", ".": "dot", "/": "slash"}
SHIFTED = dict(zip('!@#$%^&*()', "1234567890")) | {
    "_": "minus", "+": "equal", "{": "bracket_left", "}": "bracket_right", ":": "semicolon", '"': "apostrophe",
    "~": "grave_accent", "|": "backslash", "<": "comma", ">": "dot", "?": "slash"}

# Seconds without a word after which the screen is looked at. Some steps wait for more than 5 minutes.
SILENCE = 600
# While Windows is being installed: how many pictures in a row can be the same. Something nearly always moves on those screens.
STILL = 3


class Machine:
    def __init__(self, folder: str, pictures: str):
        self.folder = pathlib.Path(folder)
        self.pictures = pathlib.Path(pictures).resolve()
        self.pictures.mkdir(parents=True, exist_ok=True)
        self.password = (self.folder / "password").read_text().strip()
        self.failed = 0
        self.count = 0
        self.begin = time.monotonic()
        self.is_late = False
        self.connect()

    def connect(self):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(60)
        self.socket.connect(str(self.folder / "qmp.sock"))
        self.stream = self.socket.makefile("rw", encoding="utf-8")
        json.loads(self.stream.readline())
        self.ask("qmp_capabilities")
        self.heard = b""
        self.serial = socket.socket(socket.AF_UNIX)
        self.serial.connect(str(self.folder / "com1.sock"))
        self.serial.settimeout(0.2)

    def say(self, text: str):
        minutes, seconds = divmod(int(time.monotonic() - self.begin), 60)
        print(f"{minutes:3}:{seconds:02} {text}".replace(self.password, "***"), flush=True)

    def ask(self, command: str, **arguments):
        self.stream.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
        self.stream.flush()
        while True:
            answer = json.loads(self.stream.readline())
            if "error" in answer:
                raise RuntimeError(f"{command}: {answer['error']}")
            if "return" in answer:
                return answer["return"]

    def press(self, *keys: str):
        """All together, such as press("meta_l", "r")."""
        self.ask("send-key", keys=[{"type": "qcode", "data": key} for key in keys], **{"hold-time": 60})
        time.sleep(0.12)

    def write(self, text: str):
        """On an American keyboard."""
        for letter in text:
            if letter in SHIFTED:
                self.press("shift", SHIFTED[letter])
            elif letter.isupper():
                self.press("shift", letter.lower())
            else:
                self.press(PLAIN.get(letter, letter))

    def run(self, command: str):
        """In the window of Win+R."""
        self.press("meta_l", "r")
        time.sleep(3)
        self.write(command)
        self.press("ret")

    def picture(self, name: str):
        self.count += 1
        self.ask("screendump", filename=str(self.pictures / f"{self.count:02}-{name}.png"), format="png")

    def look(self) -> bytes:
        file = self.folder / "screen.ppm"
        self.ask("screendump", filename=str(file))
        return file.read_bytes()

    def begin_again(self):
        """With an empty disk. It has no effect on the count of the failures."""
        try:
            self.say(f"beginning again: the machine was '{self.ask('query-status')['status']}'")
            self.ask("quit")
        except OSError as error:
            # It does not even answer to QEMU. After this no more can be read from it.
            self.say(f"beginning again: the machine does not answer ({error})")
            os.kill(int((self.folder / "qemu.pid").read_text()), signal.SIGKILL)
        self.socket.close()
        self.serial.close()
        time.sleep(5)
        subprocess.run(["bash", str(pathlib.Path(__file__).with_name("machine.sh")), str(self.folder)], check=True)
        self.connect()

    def install(self, times: int, minutes: float) -> bool:
        """Sometimes the machine stops for ever while Windows is being installed, before anything of ours has started."""
        for left in reversed(range(times)):
            try:
                # "Press any key to boot from CD". Afterwards nobody listens.
                for _ in range(30):
                    self.press("ret")
                    time.sleep(1)
                if self.serve("ready", minutes, picture_every=180):
                    # From now on, when Windows turns itself off the machine waits to be turned on again: see "rest".
                    self.ask("set-action", shutdown="pause")
                    return True
                if not self.is_late or not left:
                    return False
                self.failed -= 1
            except TimeoutError:
                if not left:
                    raise
            self.begin_again()
        return False

    def rest(self, seconds: int) -> bool:
        """Waits until Windows has turned itself off, and turns the machine on again after a while. Its clock goes on."""
        for _ in range(180):
            if self.ask("query-status")["status"] == "shutdown":
                break
            time.sleep(1)
        else:
            self.failed += 1
            self.say("FAILED  the machine did not turn off")
            self.picture("still-on")
            return False
        self.say(f"off for {seconds} s")
        time.sleep(seconds)
        self.ask("system_reset")
        self.ask("cont")
        return True

    def settle(self):
        """The first minute after signing in is slow."""
        time.sleep(60)

    def listen(self) -> str:
        """The next line that a program inside has written to the serial port, or nothing."""
        while b"\n" not in self.heard:
            try:
                heard = self.serial.recv(65536)
            except (BlockingIOError, TimeoutError):
                return ""
            if not heard:
                raise RuntimeError("the machine has closed")
            self.heard += heard
        line, self.heard = self.heard.split(b"\n", 1)
        return line.decode(errors="replace").strip()

    def obey(self, line: str):
        """What host.ps1 can ask. The password is never printed."""
        what, _, rest = line.partition(" ")
        if what == "log":
            self.failed += rest.startswith("FAILED")
            self.say(rest)
        elif what == "picture":
            self.picture(rest)
        elif what == "keys":
            self.press(*rest.split())
        elif what == "write":
            self.write(rest)
        elif what == "password":
            self.write(self.password)
        elif what == "run":
            self.run(rest)
        else:
            self.say(line)

    def serve(self, until: str, minutes: float, picture_every: int = 0, is_last: bool = True) -> bool:
        """Does what the programs inside ask, until one of them says these words. If they are not said it is a failure, unless this is
        not the last attempt."""
        end = time.monotonic() + minutes * 60
        next_picture = time.monotonic() + picture_every
        next_look, screen, still = time.monotonic() + SILENCE, None, 1
        while time.monotonic() < end:
            line = self.listen()
            if line:
                next_look, screen = time.monotonic() + SILENCE, None
            elif not picture_every and time.monotonic() >= next_look:
                before, screen = screen, self.look()
                if screen == before:
                    end = 0
                    self.say("the machine is frozen: not even the clock on its screen moves")
                next_look = time.monotonic() + 150
            if "RSVC " in line:
                line = line.split("RSVC ", 1)[1]
                self.obey(line)
                self.serial.sendall(b"ok\n")
                if line == until:
                    return True
                if line == "not-ready":
                    return False
            elif not line:
                time.sleep(0.2)
            if picture_every and time.monotonic() >= next_picture:
                self.picture("waiting")
                next_picture += picture_every
                before, screen = screen, self.look()
                still = still + 1 if screen == before else 1
                if still == STILL:
                    end = 0
                    self.say(f"nothing has moved on the screen for {(STILL - 1) * picture_every // 60} minutes")
        self.picture("too-late")
        if not is_last:
            return False
        self.is_late = True
        self.failed += 1
        self.say(f"FAILED  nobody said '{until}'" + (f" in {minutes} minutes" if end else ""))
        return False
