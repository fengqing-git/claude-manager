"""Finds, ends or removes Claude Code conversations as the account's own Linux user.

`open` prints the conversations live Claude Code processes registered in ~/.claude/sessions,
one JSON line each, marked `cmDesktop` when Claude Desktop's Code tab runs that Claude Code,
and fails when that folder cannot be read. `stop <id>` ends the Claude Code processes that
registered the conversation, `release <id>` all of them but Claude Desktop's own. They go by one
test of whether a registration's process is still the Claude Code that wrote it. `remove <id>`
deletes what belongs to that conversation alone: its folder in each project of
~/.claude/projects, its checkpoints (file-history), its environment (session-env), tasks, todos
and debug log, and only then its records, so a failure leaves the conversation listed and
deleting it again finishes. What the conversation view keeps for this computer to remove is
counted as kept, not failed: the view refuses with EPERM on a Mac, and on a Windows computer's
share sshfs reports its refusal as EACCES. Nothing is followed through a link and nothing but
entries named after the session id is touched. The answer to `stop`, `release` and `remove` is
one JSON line; a failure names the first kind of entry that could not go and its error, never a
path.
"""

import errno
import json
import os
import re
import shutil
import signal
import stat
import struct
import sys
import time

SESSION = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
MAX_ENTRIES = 10000
MAX_REGISTRATIONS = 1000
MAX_REGISTRATION_BYTES = 65536
STOP_WAIT_S = 5
KILL_WAIT_S = 2
# Folders and files of ~/.claude named after the session, as Claude Code keeps them.
OWN_FOLDERS = ("file-history", "session-env", "tasks")
PROC = "/proc"
UTMP = "/run/utmp"
MOUNTINFO = "/proc/self/mountinfo"
MAX_MOUNTINFO_BYTES = 1 << 20
# How a Windows computer's shares are mounted: SFTP refuses with "permission denied", which
# sshfs turns into EACCES.
SSHFS_SHARE = [b"fuse.sshfs", b"cm:/"]
# glibc's utmp record on 64-bit Linux: the type first, the seconds of `ut_tv` at 340.
UTMP_RECORD = 384
UTMP_SECONDS = 340
UTMP_BOOT_TIME = 2
# How far a process may seem to start after its registration and still be the one that wrote
# it: the boot record and the process's start are a few seconds apart at worst.
START_SLACK_S = 60
# Claude Desktop's processes, and where it keeps the Claude Code its Code tab runs, the second
# while no Claude account is signed in to it.
DESKTOP_APP = b"claude-desktop"
DESKTOP_CLAUDES = (b"/.config/Claude/claude-code/", b"/.config/Claude-3p/claude-code/")
MAX_ANCESTORS = 32


class Unreadable(Exception):
    """The registrations could not all be read, so nothing can be said about them."""


def answer(**fields):
    sys.stdout.write(json.dumps(fields, separators=(",", ":")) + "\n")


def claude_home():
    return os.path.join(os.path.expanduser("~"), ".claude")


def listed(folder):
    try:
        with os.scandir(folder) as entries:
            return [entry.name for _, entry in zip(range(MAX_ENTRIES), entries)]
    except OSError:
        return []


def registrations():
    """(pid, registration) for each of Claude Code's registrations; raises Unreadable when the
    folder or one of them cannot be read."""
    folder = os.path.join(claude_home(), "sessions")
    try:
        with os.scandir(folder) as entries:
            names = sorted(entry.name for _, entry in zip(range(MAX_ENTRIES + 1), entries))
    except FileNotFoundError:
        return []
    except OSError as error:
        raise Unreadable(f"the sessions folder: {error.strerror}") from error
    names = [name for name in names if name.endswith(".json")]
    if len(names) > MAX_REGISTRATIONS:
        raise Unreadable("too many registrations")
    found = []
    for name in names:
        try:
            descriptor = os.open(os.path.join(folder, name), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            with os.fdopen(descriptor, "rb") as source:
                value = json.loads(source.read(MAX_REGISTRATION_BYTES))
            pid = int(value["pid"])
        except FileNotFoundError:
            continue
        except OSError as error:
            # A link is no registration of Claude Code's.
            if error.errno == errno.ELOOP:
                continue
            raise Unreadable(f"a registration: {error.strerror}") from error
        except (ValueError, KeyError, TypeError, AttributeError):
            continue
        found.append((pid, value))
    return found


def is_claude(pid):
    """Whether `pid` runs Claude Code."""
    try:
        with open(f"{PROC}/{pid}/cmdline", "rb") as source:
            command = source.read(4096)
    except OSError:
        return False
    return b"claude" in command


def boot_time():
    """When this boot began by the clock as it was then (utmp's boot record), or None. The
    kernel's own figure moves with every later clock step, such as the one after the Mac
    sleeps, so it cannot be compared with times written down before the step."""
    try:
        with open(UTMP, "rb") as source:
            data = source.read(UTMP_RECORD * 512)
    except OSError:
        return None
    for start in range(0, len(data) - UTMP_RECORD + 1, UTMP_RECORD):
        if struct.unpack_from("=h", data, start)[0] == UTMP_BOOT_TIME:
            return struct.unpack_from("=i", data, start + UTMP_SECONDS)[0]
    return None


def started_since_boot(pid):
    """How many seconds into this boot `pid` started, or None."""
    try:
        with open(f"{PROC}/{pid}/stat", "rb") as source:
            line = source.read(4096)
        # `starttime` is the 22nd field, the 20th after the command's closing parenthesis.
        return int(line[line.rfind(b")") + 2 :].split()[19]) / os.sysconf("SC_CLK_TCK")
    except (OSError, ValueError, IndexError):
        return None


def is_live(pid, registration, boot):
    """Whether `pid` is still the Claude Code that wrote `registration`: it runs Claude Code and
    did not start after the registration was written, as a number taken again after the
    account restarted did. Unsure is live: deleting waits rather than goes ahead."""
    if pid <= 1 or not is_claude(pid):
        return False
    started_at = registration.get("startedAt")
    if boot is None or type(started_at) not in (int, float):
        return True
    since_boot = started_since_boot(pid)
    if since_boot is None:
        return True
    # The clock only moves forward, so the registration was written at most this far into the
    # boot; a process that started later is another one.
    return since_boot <= started_at / 1000 - boot + START_SLACK_S


def live(session=None):
    boot = boot_time()
    return [
        (pid, value)
        for pid, value in registrations()
        if (session is None or value.get("sessionId") == session) and is_live(pid, value, boot)
    ]


def command_of(pid):
    try:
        with open(f"{PROC}/{pid}/cmdline", "rb") as source:
            return source.read(4096)
    except OSError:
        return b""


def parent_of(pid):
    try:
        with open(f"{PROC}/{pid}/stat", "rb") as source:
            line = source.read(4096)
        # `ppid` is the 4th field, the 2nd after the command's closing parenthesis.
        return int(line[line.rfind(b")") + 2 :].split()[1])
    except (OSError, ValueError, IndexError):
        return None


def is_desktop_app(pid):
    """Whether `pid` is one of Claude Desktop's own (Electron) processes."""
    program = command_of(pid).split(b"\0", 1)[0]
    if os.path.basename(program) == DESKTOP_APP:
        return True
    try:
        with open(f"{PROC}/{pid}/comm", "rb") as source:
            return source.read(64).strip() == DESKTOP_APP
    except OSError:
        return False


def from_desktop(pid, registration):
    """Whether Claude Desktop's Code tab runs this Claude Code: it says so, it is the copy
    Claude Desktop downloads for itself, or Claude Desktop started it."""
    entrypoint = registration.get("entrypoint")
    if isinstance(entrypoint, str) and "desktop" in entrypoint:
        return True
    program = command_of(pid).split(b"\0", 1)[0]
    if any(folder in program for folder in DESKTOP_CLAUDES):
        return True
    current, seen = pid, set()
    for _ in range(MAX_ANCESTORS):
        current = parent_of(current)
        if current is None or current <= 1 or current in seen:
            return False
        seen.add(current)
        if is_desktop_app(current):
            return True
    return False


def show_open():
    for pid, value in live():
        shown = {key: value.get(key) for key in ("pid", "sessionId", "status")}
        if from_desktop(pid, value):
            shown["cmDesktop"] = True
        sys.stdout.write(json.dumps(shown) + "\n")


def wait_gone(pids, seconds):
    deadline = time.monotonic() + seconds
    left = [pid for pid in pids if is_claude(pid)]
    while left and time.monotonic() < deadline:
        time.sleep(0.1)
        left = [pid for pid in left if is_claude(pid)]
    return left


def signal_all(pids, number):
    for pid in pids:
        try:
            os.kill(pid, number)
        except OSError:
            pass


def stop(session, spares_desktop):
    pids = [pid for pid, value in live(session) if not (spares_desktop and from_desktop(pid, value))]
    signal_all(pids, signal.SIGTERM)
    left = wait_gone(pids, STOP_WAIT_S)
    signal_all(left, signal.SIGKILL)
    left = wait_gone(left, KILL_WAIT_S)
    answer(stopped=len(pids) - len(left), left=len(left))


def remove_entry(path):
    """1 when something was removed, 0 when nothing was there; raises on any other failure."""
    try:
        info = os.lstat(path)
    except FileNotFoundError:
        return 0
    if stat.S_ISDIR(info.st_mode):
        shutil.rmtree(path)
    else:
        os.unlink(path)
    return 1


def sshfs_shares():
    """The devices (`major:minor`) a Windows computer's shares are mounted from."""
    try:
        with open(MOUNTINFO, "rb") as source:
            lines = source.read(MAX_MOUNTINFO_BYTES).splitlines()
    except OSError:
        return set()
    devices = set()
    for line in lines:
        fields = line.split(b" ")
        # The filesystem and where it comes from follow the "-" that ends the optional fields.
        if b"-" in fields[6:]:
            after = fields.index(b"-", 6) + 1
            if fields[after : after + 2] == SSHFS_SHARE:
                devices.add(fields[2])
    return devices


def is_kept(error, folder):
    """Whether the conversation view refused to let Linux delete an entry in `folder`, leaving
    it for this computer to remove. EACCES counts only on a Windows computer's share: on
    Linux's own disk it is a failure."""
    if error.errno == errno.EPERM:
        return True
    if error.errno != errno.EACCES:
        return False
    try:
        device = os.lstat(folder).st_dev
    except OSError:
        return False
    return f"{os.major(device)}:{os.minor(device)}".encode() in sshfs_shares()


def remove(session):
    home = claude_home()
    # (kind, path): the kind of entry names a failure in the answer.
    folders, records = [], []
    projects = os.path.join(home, "projects")
    for name in listed(projects):
        project = os.path.join(projects, name)
        if os.path.isdir(project) and not os.path.islink(project):
            folders.append(("projects", os.path.join(project, session)))
            records.append(os.path.join(project, f"{session}.jsonl"))
    for folder in OWN_FOLDERS:
        folders.append((folder, os.path.join(home, folder, session)))
    folders.append(("debug", os.path.join(home, "debug", f"{session}.txt")))
    todos = os.path.join(home, "todos")
    for name in listed(todos):
        if name.startswith(f"{session}-") and name.endswith(".json"):
            folders.append(("todos", os.path.join(todos, name)))
    removed = failed = kept = 0
    first = None
    for kind, path in folders:
        try:
            removed += remove_entry(path)
        except FileNotFoundError:
            pass
        except OSError as error:
            # The view refuses to delete any record in this computer's conversation library,
            # subagents' too; the folder is removed from there along with the main record.
            if kind == "projects" and is_kept(error, os.path.dirname(path)):
                kept += 1
            else:
                failed += 1
                first = first or (kind, error)
    # The records go last, and only once everything else went.
    for path in records if failed == 0 else []:
        try:
            removed += remove_entry(path)
        except FileNotFoundError:
            pass
        except OSError as error:
            # A record in this computer's conversation library is removed from there; the view
            # never lets Linux delete one.
            if is_kept(error, os.path.dirname(path)):
                kept += 1
            else:
                failed += 1
                first = first or ("records", error)
    fields = {"removed": removed, "failed": failed, "kept": kept}
    if first:
        fields["failed_step"] = first[0]
        fields["failed_error"] = errno.errorcode.get(first[1].errno, "unknown")
    answer(**fields)


def main(arguments):
    if arguments == ["open"]:
        try:
            show_open()
        except Unreadable as error:
            sys.stderr.write(f"cannot tell which conversations are open: {error}\n")
            sys.exit(1)
        return
    actions = ("stop", "release", "remove")
    if len(arguments) != 2 or arguments[0] not in actions or not SESSION.fullmatch(arguments[1]):
        answer(error="usage")
        return
    if arguments[0] != "remove":
        try:
            stop(arguments[1], spares_desktop=arguments[0] == "release")
        except Unreadable as error:
            sys.stderr.write(f"cannot tell which processes hold the conversation: {error}\n")
            sys.exit(1)
    else:
        remove(arguments[1])


if __name__ == "__main__":
    main(sys.argv[1:])
