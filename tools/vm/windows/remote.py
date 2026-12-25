"""Uses a virtual machine from the outside, as somebody in front of it would: its keyboard and its screen. This reaches also the
permission prompt of Windows, which no program inside can press. Only the standard library."""

import json
import pathlib
import socket
import time

PLAIN = {" ": "spc", "-": "minus", "=": "equal", "[": "bracket_left", "]": "bracket_right", ";": "semicolon", "'": "apostrophe",
         "`": "grave_accent", "\\": "backslash", ",": "comma", ".": "dot", "/": "slash"}
SHIFTED = dict(zip('!@#$%^&*()', "1234567890")) | {
    "_": "minus", "+": "equal", "{": "bracket_left", "}": "bracket_right", ":": "semicolon", '"': "apostrophe",
    "~": "grave_accent", "|": "backslash", "<": "comma", ">": "dot", "?": "slash"}


class Machine:
    def __init__(self, folder: str, pictures: str):
        self.folder = pathlib.Path(folder)
        self.pictures = pathlib.Path(pictures).resolve()
        self.pictures.mkdir(parents=True, exist_ok=True)
        self.count = 0
        self.begin = time.monotonic()
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(60)
        self.socket.connect(str(self.folder / "qmp.sock"))
        self.stream = self.socket.makefile("rw", encoding="utf-8")
        json.loads(self.stream.readline())
        self.ask("qmp_capabilities")

    def say(self, text: str):
        minutes, seconds = divmod(int(time.monotonic() - self.begin), 60)
        print(f"{minutes:3}:{seconds:02} {text}", flush=True)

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

    def told(self) -> str:
        """What programs inside have written to the serial port."""
        return (self.folder / "serial.log").read_text(errors="replace")

    def wait_for(self, text: str, seconds: int, picture_every: int = 0) -> bool:
        end = time.monotonic() + seconds
        next_picture = time.monotonic() + picture_every
        while time.monotonic() < end:
            if text in self.told():
                return True
            if picture_every and time.monotonic() >= next_picture:
                self.picture("waiting")
                self.say(f"waiting, {self.ask('query-status')['status']}")
                next_picture += picture_every
            time.sleep(1)
        return False
