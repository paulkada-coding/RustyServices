"""The machine of windows/remote.py when it is in Hyper-V, on another PC. The rest of the tests does not know the difference: the few
requests that remote.py makes to QEMU are translated here for link.ps1. Only the standard library."""

import base64
import pathlib
import queue
import struct
import subprocess
import sys
import threading
import time
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).parents[1] / "windows"))
import remote

# The numbers of the keys on an old American keyboard. Those with "e0" were added later.
ROWS = {0x02: "1234567890", 0x10: "qwertyuiop", 0x1E: "asdfghjkl", 0x2C: "zxcvbnm"}
KEYS = {letter: [first + at] for first, row in ROWS.items() for at, letter in enumerate(row)} | {
    "esc": [0x01], "minus": [0x0C], "equal": [0x0D], "backspace": [0x0E], "tab": [0x0F], "bracket_left": [0x1A], "bracket_right": [0x1B],
    "ret": [0x1C], "ctrl": [0x1D], "semicolon": [0x27], "apostrophe": [0x28], "grave_accent": [0x29], "shift": [0x2A], "backslash": [0x2B],
    "comma": [0x33], "dot": [0x34], "slash": [0x35], "alt": [0x38], "spc": [0x39], "home": [0xE0, 0x47], "up": [0xE0, 0x48],
    "left": [0xE0, 0x4B], "right": [0xE0, 0x4D], "end": [0xE0, 0x4F], "down": [0xE0, 0x50], "delete": [0xE0, 0x53], "meta_l": [0xE0, 0x5B]
} | {f"f{number}": [0x3A + number] for number in range(1, 11)}


def codes(names: list[str]) -> str:
    """All of them down, in this order, and then up."""
    down = [code for name in names for code in KEYS[name]]
    up = [code if code == 0xE0 else code | 0x80 for name in reversed(names) for code in KEYS[name]]
    return ",".join(" ".join(f"{code:02x}" for code in part) for part in (down, up))


def png(width: int, height: int, pixels: bytes) -> bytes:
    """From two bytes for each point: 5 bits of red, 6 of green, 5 of blue."""
    colors = [bytes((value >> 11 << 3, (value >> 5 & 63) << 2, (value & 31) << 3)) for value in range(65536)]
    points = struct.unpack(f"<{width * height}H", pixels)
    rows = b"".join(b"\0" + b"".join(map(colors.__getitem__, points[at:at + width])) for at in range(0, width * height, width))
    parts = (b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)), (b"IDAT", zlib.compress(rows)), (b"IEND", b"")
    return b"\x89PNG\r\n\x1a\n" + b"".join(struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data)) for kind, data in parts)


class Link:
    """link.ps1 on the other PC."""

    def __init__(self, command: list[str]):
        self.answers, self.heard = queue.Queue(), queue.Queue()
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            line = line.decode("utf-8", "replace").strip()
            if line.startswith("S "):
                self.heard.put(base64.b64decode(line[2:]))
            elif line[:1] in ("=", "!"):
                self.answers.put(line)
            elif line:
                print(f"        {line}", flush=True)
        self.answers.put(None)
        self.heard.put(b"")

    def ask(self, line: str, seconds: float = 60) -> str:
        self.process.stdin.write(line.encode() + b"\n")
        self.process.stdin.flush()
        try:
            answer = self.answers.get(timeout=seconds)
        except queue.Empty:
            raise TimeoutError(f"no answer to '{line.split()[0]}'") from None
        if answer is None:
            raise ConnectionError("the connection with the other PC has ended")
        if answer[0] == "!":
            raise RuntimeError(f"{line.split()[0]}: {answer[2:]}")
        return answer[2:]

    # What remote.py does with the serial port.
    def recv(self, _size: int) -> bytes:
        try:
            return self.heard.get(timeout=0.2)
        except queue.Empty:
            raise TimeoutError from None

    def sendall(self, data: bytes):
        self.ask("write " + base64.b64encode(data).decode())

    def close(self):
        self.process.stdin.close()
        self.process.wait(20)


class Machine(remote.Machine):
    # How to reach link.ps1: set by vm.py.
    command: list[str] = []

    def __init__(self, folder: str, pictures: str):
        self.link = Link(self.command)
        (pathlib.Path(folder) / "password").write_text(self.link.ask("password"))
        super().__init__(folder, pictures)

    def connect(self):
        self.heard, self.serial = b"", self.link

    def screen(self) -> tuple[int, int, bytes]:
        width, height, data = self.link.ask("screen").split()
        # First its length, in 4 bytes.
        return int(width), int(height), zlib.decompress(base64.b64decode(data), -15)[4:]

    def look(self) -> bytes:
        try:
            return self.screen()[2]
        except RuntimeError:
            # While it restarts there is no screen: that is not a screen where nothing moves.
            return str(time.monotonic()).encode()

    def ask(self, command: str, **arguments):
        if command == "send-key":
            self.link.ask("keys " + codes([key["data"] for key in arguments["keys"]]))
        elif command == "screendump":
            try:
                pathlib.Path(arguments["filename"]).write_bytes(png(*self.screen()))
            except RuntimeError as error:
                # While it is off, or turning on.
                self.say(f"no picture: {error}")
        elif command == "query-status":
            return {"status": {"Off": "shutdown", "Running": "running"}.get(state := self.link.ask("state"), state)}
        elif command == "system_reset":
            self.link.ask("start")
        elif command == "quit":
            self.link.ask("off")
        # "set-action" and "cont": Hyper-V leaves the machine off by itself, and "start" is enough.

    def install(self, times: int, minutes: float) -> bool:
        """Windows is already there: only the app is installed, by setup.ps1."""
        return self.serve("ready", minutes, picture_every=180)

    def wait_quiet(self, seconds: int = 20, minutes: float = 8):
        """A copy starts in a few minutes with everything still to be done, and the window of Win+R loses what is written."""
        begin, quiet = time.monotonic(), 0
        while quiet < seconds and time.monotonic() - begin < minutes * 60:
            time.sleep(5)
            # In hundredths of the whole PC.
            quiet = quiet + 5 if int(self.link.ask("busy")) <= 2 else 0
        self.say(f"{'quiet' if quiet >= seconds else 'STILL BUSY'} after {time.monotonic() - begin:.0f} s")

    def run(self, command: str):
        if "hand.ps1" in command:
            self.wait_quiet()
            # The first time that this window opens is the slowest.
            self.press("meta_l", "r")
            time.sleep(5)
            self.press("esc")
            time.sleep(1)
        super().run(command)


remote.Machine = Machine
