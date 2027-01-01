"""Whether another program has the conversation, or wrote in it, such as somebody's own `agy -c` in a
terminal.

Sent after processes.py, ahead of spoken.py, as one program. agy reads a conversation's file only as
it opens it, and writes its own idea of it from then on: what somebody else wrote there meanwhile is
written over by the next message, without a word. While nothing is done agy writes nothing, so what
changed then is somebody else's (docs/agy.md). It is told by what the file holds: agy closes it after
half a minute, which moves the log beside it into it and changes the size and the time of both.

One that is open in a terminal and has said nothing yet changes nothing, and writes over what is said
here once it does. agy locks a file for as long as it runs in a terminal, and never as `agy acp`.
"""

import contextlib
import fcntl
import hashlib
import os
import re
import struct
import time

CONVERSATIONS = os.path.join(os.path.expanduser("~"), ".gemini", "antigravity-cli", "conversations")
PRESENCE = os.path.join(os.path.dirname(CONVERSATIONS), "presence")
CONVERSATION_ID = re.compile(r"[0-9A-Za-z-]{1,80}")
# How long after the last word the file is as agy leaves it.
SETTLE_S = 1
TICK_NS = 50_000_000
# Of SQLite's log.
WAL_HEAD, FRAME_HEAD = 32, 24


class Written:
    """The conversation's file as it is now."""

    def __init__(self, session):
        self.path = path_of(session, CONVERSATIONS, ".db")
        self.stamps, self.held = None, None
        self.look()

    def look(self):
        """Reads it anew where it was touched; what is written as it is read shows the next time."""
        began, stamps = time.time_ns(), None
        try:
            stamps = [self.path and stamp_of(self.path + end) for end in ("", "-wal")]
            if stamps == self.stamps:
                return
            self.held = held_by(self.path) if stamps[0] else None
        except (OSError, ValueError):
            # Like nothing that was or will be read: where nobody can tell, it counts as changed.
            self.held = object()
        # The next write may come in the same tick of the clock.
        is_fresh = any(stamp and stamp[2] > began - TICK_NS for stamp in stamps or ())
        self.stamps = None if is_fresh else stamps

    def is_as_it_was(self):
        before = self.held
        self.look()
        return self.held == before


def path_of(session, folder, end):
    if isinstance(session, str) and CONVERSATION_ID.fullmatch(session):
        return os.path.join(folder, session + end)
    return None


def is_in_terminal(session, is_own):
    """Whether a program that is not one of the keeper's own locked the conversation. Where nobody
    can tell, one did."""
    path = path_of(session, PRESENCE, ".lock")
    if path is None:
        return False
    try:
        with open(path, "rb") as file:
            try:
                fcntl.flock(file, fcntl.LOCK_SH | fcntl.LOCK_NB)
                return False
            except BlockingIOError:
                owners = lockers(os.fstat(file.fileno()).st_ino)
                return not owners or not all(map(is_own, owners))
    except FileNotFoundError:
        return False
    except OSError:
        return True


def lockers(inode):
    """The programs that hold a lock of the whole file, by the system's own list."""
    with open("/proc/locks", encoding="ascii") as file:
        rows = [line.split() for line in file]
    # Those that only wait for one have an arrow.
    return {int(row[4]) for row in rows if row[1] == "FLOCK" and row[5].endswith(f":{inode}")}


def stamp_of(path):
    try:
        info = os.stat(path)
    except FileNotFoundError:
        return None
    return info.st_ino, info.st_size, info.st_mtime_ns


def held_by(path):
    """A digest of all pages, those in the log as they are there: SQLite's own format of both
    (https://sqlite.org/fileformat2.html). Fails where that cannot be told."""
    digest = hashlib.blake2b(digest_size=16)
    with open(path, "rb") as file:
        page_size = int.from_bytes(file.read(18)[16:], "big")
        page_size = 65536 if page_size == 1 else max(page_size, 512)
        count, places = os.fstat(file.fileno()).st_size // page_size, {}
        log = contextlib.nullcontext()
        with contextlib.suppress(FileNotFoundError):
            log = open(f"{path}-wal", "rb")  # noqa: SIM115
        with log as log:
            if log is not None:
                count, places = logged(log, page_size, count)
            for page in range(1, count + 1):
                source, at = (log, places[page]) if page in places else (file, (page - 1) * page_size)
                source.seek(at)
                digest.update(source.read(page_size))
    return digest.digest()


def logged(log, page_size, count):
    """How many pages there are with what is in the log, and where in it each of its own is."""
    places, begun = {}, {}
    salts, at = log.read(WAL_HEAD)[16:24], WAL_HEAD
    while True:
        log.seek(at)
        head = log.read(FRAME_HEAD)
        if len(head) < FRAME_HEAD or head[8:16] != salts:
            # A long write that took part of itself back may leave such frames before good ones.
            if any(head[:8]) and not any(head[8:16]):
                raise ValueError("a frame that says nothing of its log")
            # What is behind is of a log before this one.
            return count, places
        page, committed = struct.unpack(">II", head[:8])
        begun[page] = at + FRAME_HEAD
        if committed:
            count = committed
            places.update(begun)
            begun.clear()
        at += FRAME_HEAD + page_size
