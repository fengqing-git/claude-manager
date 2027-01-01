"""agy as somebody uses it in a terminal: a screen of its own, words typed into it, and what it shows."""
import fcntl
import os
import pty
import re
import select
import struct
import termios
import time

# What a terminal answers when a program asks what it is.
ANSWERS = ((b"\x1b[6n", b"\x1b[1;1R"), (b"\x1b[c", b"\x1b[?62c"), (b"\x1b]11;?", b"\x1b]11;rgb:0000/0000/0000\x07"))
CONTROL = re.compile(rb"\x1b(\[[0-9;?<>=]*[A-Za-z]|\][^\x07\x1b]*(\x07|\x1b\\)|[()][A-Z0-9]|[=>78])")
ENTER, DOWN, RIGHT, CTRL_C = "\r", "\x1b[B", "\x1b[C", "\x03"


class Terminal:
    def __init__(self, *command, env=None):
        self.seen = b""
        self.pid, self.screen = pty.fork()
        if not self.pid:
            os.environ.update({"TERM": "xterm-256color", **(env or {})})
            os.execvp(command[0], command)
        self.width = 141
        self.draw_anew()

    def draw_anew(self):
        """Another width, by one: all of the screen is drawn again, and not only what is new on it."""
        self.width ^= 1
        fcntl.ioctl(self.screen, termios.TIOCSWINSZ, struct.pack("HHHH", 45, self.width, 0, 0))

    def look(self, seconds=0.1):
        """Reads what comes until then."""
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            if not select.select([self.screen], [], [], left)[0]:
                return
            try:
                new = os.read(self.screen, 65536)
            except OSError:
                return
            self.seen += new
            for asked, answer in ANSWERS:
                if asked in new:
                    os.write(self.screen, answer)

    def shows(self, words, since=0, seconds=20):
        """Whether it shows `words` before that, spaces aside: a screen is not written word by word. An answer
        that comes in two pieces is drawn in two, with other things between them: then it is drawn anew."""
        wanted, end = "".join(words.split()), time.monotonic() + seconds
        anew = end - seconds * 0.7
        while wanted not in "".join(self.text(since).split()):
            if time.monotonic() > end:
                return False
            if time.monotonic() > anew:
                self.draw_anew()
                anew = end
            self.look()
        return True

    def text(self, since=0):
        return CONTROL.sub(b"", self.seen[since:]).decode(errors="replace")

    def press(self, keys):
        """Types them; where in `seen` that was."""
        at = len(self.seen)
        os.write(self.screen, keys.encode())
        self.look(0.5)
        return at

    def close(self):
        """Leaves as a person does, with Ctrl+C twice; whether it went by itself."""
        for _ in range(2):
            try:
                self.press(CTRL_C)
            except OSError:
                break
        end = time.monotonic() + 20
        while time.monotonic() < end:
            if os.waitpid(self.pid, os.WNOHANG)[0]:
                return True
            self.look()
        os.kill(self.pid, 9)
        os.waitpid(self.pid, 0)
        return False


def begin(*words, env=None):
    """agy in a terminal, past what it asks the first time."""
    screen, ready = Terminal("agy", *words, env=env), "? for shortcuts"
    end = time.monotonic() + 20
    while time.monotonic() < end and not screen.shows(ready, seconds=0.2):
        if screen.shows("Choose your color scheme", seconds=0):
            screen.press(ENTER)
            screen.shows("[ ] Yes, I agree")
            for keys in (DOWN, RIGHT):
                screen.press(keys)
            screen.shows(ready, screen.press(ENTER))
            break
    return screen


def type_in(screen, words, answer):
    """Says it, and waits for that answer; whether it came."""
    screen.press(words)
    return screen.shows(answer, screen.press(ENTER))
