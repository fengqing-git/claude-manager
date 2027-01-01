"""The programs a conversation started, to the last one.

Sent after trust.py, ahead of keeper.py, as one program. agy ends the commands it runs as it ends,
but not one that made itself a session of its own, and none when it is killed. While the keeper
lives, everything agy started comes to it once its parent is gone (a subreaper), so nothing gets
away. When the keeper itself was killed, what is left is known by a variable all of it was started
with.
"""

import contextlib
import ctypes
import os
import signal
import time

MARK = "CM_AGY_CHAT"
PR_SET_CHILD_SUBREAPER = 36
# What a command has to end by itself once it is told.
TERM_WAIT_S = 1
KILL_WAIT_S = 3
LOOK_S = 0.05
MAX_ENVIRONMENT = 4 * 1024 * 1024


def adopt_all():
    """Whatever is left without its parent below this process is this one's child from then on."""
    ctypes.CDLL(None, use_errno=True).prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0)


def every_process():
    return [int(name) for name in os.listdir("/proc") if name.isdigit()]


def stat_of(pid):
    """(its state, its parent, when it started); None once it is gone."""
    try:
        with open(f"/proc/{pid}/stat", "rb") as file:
            # Its name is in brackets, and may hold anything.
            fields = file.read().rpartition(b")")[2].split()
        return fields[0], int(fields[1]), int(fields[19])
    except (OSError, IndexError, ValueError):
        return None


def descendants(above, spared=()):
    """Those that still run below the process `above`, each with when it started; not the `spared`
    and what is below them."""
    known = {pid: found for pid in every_process() if (found := stat_of(pid)) is not None}
    below, ring = {}, {above}
    while ring:
        ring = {pid for pid, (_, parent, _) in known.items() if parent in ring and pid not in below}
        ring.difference_update(spared)
        below.update((pid, known[pid][2]) for pid in ring)
    return {(pid, start) for pid, start in below.items() if known[pid][0] != b"Z"}


def marked(chat):
    """Those that were started for the conversation `chat`, whoever is their parent now."""
    wanted, found = f"{MARK}={chat}".encode(), set()
    for pid in every_process():
        with contextlib.suppress(OSError):
            with open(f"/proc/{pid}/environ", "rb") as file:
                is_ours = wanted in file.read(MAX_ENVIRONMENT).split(b"\0")
            known = stat_of(pid) if is_ours and pid != os.getpid() else None
            if known is not None and known[0] != b"Z":
                found.add((pid, known[2]))
    return found


def tell(process, number):
    """Not to one that got the number of a process that is gone."""
    pid, start = process
    known = stat_of(pid)
    if known is not None and known[2] == start:
        with contextlib.suppress(OSError):
            os.kill(pid, number)


def runs(process):
    """Not one that is dead, though nobody took it yet."""
    known = stat_of(process[0])
    return known is not None and known[2] == process[1] and known[0] != b"Z"


def end_all(find):
    """Ends whatever `find` finds, and what comes up meanwhile. Whether nothing is left."""
    for number, limit in ((signal.SIGTERM, TERM_WAIT_S), (signal.SIGKILL, KILL_WAIT_S)):
        told, until = set(), time.monotonic() + limit
        while left := find():
            for process in left - told:
                tell(process, number)
            told |= left
            if time.monotonic() >= until:
                break
            time.sleep(LOOK_S)
        if not left:
            return True
    return False


def reap_adopted(is_own):
    """Takes the dead that nobody else waits for, for as long as there are children. Those `is_own`
    knows are left to whoever started them, as is one that died only now: it may be one of them."""
    while True:
        try:
            os.waitid(os.P_ALL, 0, os.WEXITED | os.WNOWAIT)
        except ChildProcessError:
            return
        dead = dead_children()
        time.sleep(TERM_WAIT_S)
        for pid in dead & dead_children():
            if not is_own(pid):
                with contextlib.suppress(ChildProcessError):
                    os.waitid(os.P_PID, pid, os.WEXITED | os.WNOHANG)


def dead_children():
    own = os.getpid()
    stats = ((pid, stat_of(pid)) for pid in every_process())
    return {pid for pid, found in stats if found is not None and found[0] == b"Z" and found[1] == own}
