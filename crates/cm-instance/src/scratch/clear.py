"""Clears the temporary files closed conversations left in the account's /tmp.

Claude Code gives every conversation a folder of its own there and never clears it, and /tmp is
memory in this Linux. Given conversations nobody goes on with, this removes their folders, each
only when all of it was left alone for `quiet` seconds, no Claude Code has the conversation
open, and no program uses it: none works in it, has a file of it open or loaded, names it in
its command line or environment, listens at a socket in it or has a part of it mounted. Any
doubt keeps it.

Starts as root, which alone sees what every program uses, and touches files only as the
account's own user, never through a link. Reads {"user", "quiet", "sessions"} on standard input.
Answers one JSON line: the bytes that went (`cleared`) and why the other folders stay (`kept`),
each by conversation; one without a folder is in neither.
"""

import errno
import hashlib
import json
import os
import pwd
import re
import shutil
import signal
import stat
import sys
import time

SESSION = re.compile(rb"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")
FOLDER = re.compile(rb"/s/([0-9]{12})(?![0-9])")
# After the name of a folder on its way out: what is cut short goes the next time.
GOING = ".cleared"
MAX_REGISTRATION_BYTES = 65536
# The caller gives up later than this, so nothing goes once it went on.
SECONDS = 45


class Stays(Exception):
    """Why a folder is not cleared, in one word."""


def name_of(session):
    """Claude Code's own name for the conversation's folder."""
    digest = hashlib.sha256(session.encode()).digest()
    return "%012d" % (int.from_bytes(digest[:8], "big") % 10**12)


def measure(folder, uid, now, quiet):
    """The bytes in `folder`, and the folders in it whose owner may not change them."""
    top = os.lstat(folder)
    if not stat.S_ISDIR(top.st_mode):
        raise Stays("unclear")
    size, locked, left = 0, [], [(folder, top)]
    while left:
        path, found = left.pop()
        if found.st_uid != uid or found.st_dev != top.st_dev:
            raise Stays("unclear")
        # Not when it was last read: looking at it here is that.
        if found.st_ctime > now - quiet:
            raise Stays("recent")
        if found.st_mode & stat.S_IRWXU != stat.S_IRWXU:
            locked.append(path)
        with os.scandir(path) as entries:
            for entry in entries:
                found = entry.stat(follow_symlinks=False)
                if stat.S_ISDIR(found.st_mode):
                    left.append((entry.path, found))
                    continue
                # A copied file may say it was read in a time to come.
                read = found.st_atime if found.st_atime <= now else 0
                if max(found.st_ctime, read) > now - quiet:
                    raise Stays("recent")
                size += found.st_blocks * 512
    return size, locked


def open_sessions(home, proc):
    """The conversations Claude Code registered as open by a program that still runs. Fails when
    it is not clear which one such a program has open."""
    folder = os.path.join(home, ".claude", "sessions")
    found = set()
    try:
        names = os.listdir(folder)
    except FileNotFoundError:
        return found
    for name in names:
        program, kind = os.path.splitext(name)
        if kind != ".json":
            continue
        try:
            descriptor = os.open(os.path.join(folder, name), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            with os.fdopen(descriptor, "rb") as source:
                value = json.loads(source.read(MAX_REGISTRATION_BYTES))
            if os.path.exists(f"{proc}/{int(value['pid'])}"):
                found.add(value["sessionId"])
        except (FileNotFoundError, ValueError, KeyError, TypeError):
            # Being written just now, or another release's.
            if os.path.exists(f"{proc}/{program}"):
                raise
        except OSError as error:
            # A link is no registration of Claude Code's.
            if error.errno != errno.ELOOP:
                raise
    return found


def contents(path):
    with open(path, "rb") as source:
        return source.read()


def link(path):
    return os.readlink(path.encode())


def told(read, path):
    """What `read` gives of `path`; nothing once the program it is about has ended."""
    try:
        return read(path)
    except OSError as error:
        if error.errno in (errno.ENOENT, errno.ESRCH, errno.EINVAL):
            return b""
        raise


def in_use(proc):
    """The names of the folders programs use, and the conversations their command lines name."""
    folders, sessions, spaces = set(), set(), set()

    def heard(text):
        folders.update(name.decode() for name in FOLDER.findall(text))

    heard(contents(f"{proc}/net/unix"))
    for pid in os.listdir(proc):
        if not pid.isdigit() or int(pid) == os.getpid():
            continue
        process = f"{proc}/{pid}"
        for file in ("cmdline", "environ", "maps"):
            text = told(contents, f"{process}/{file}")
            heard(text)
            # A Claude Code that is just starting has not registered its conversation yet.
            if file == "cmdline":
                sessions.update(session.decode() for session in SESSION.findall(text))
        for place in ("cwd", "root", "exe"):
            heard(told(link, f"{process}/{place}"))
        for file in told(os.listdir, f"{process}/fd"):
            heard(told(link, f"{process}/fd/{file}"))
        space = told(link, f"{process}/ns/mnt")
        if space not in spaces:
            mounts = told(contents, f"{process}/mountinfo")
            heard(mounts)
            # Those that ended meanwhile say nothing for the others in the same space.
            if space and mounts:
                spaces.add(space)
    return folders, sessions


def folders_in(base, uid):
    """The names in `base`, unless it is another's or a link leads there."""
    try:
        if os.path.realpath(base) == base and os.lstat(base).st_uid == uid:
            return os.listdir(base)
    except (FileNotFoundError, NotADirectoryError):
        pass
    return []


def run(request, user, tmp="/tmp", proc="/proc", as_root=lambda: None, as_user=lambda: None):
    base = os.path.join(tmp, f"claude-{user.pw_uid}", "s")
    now = time.time()
    names = folders_in(base, user.pw_uid)
    going = [name for name in names if re.fullmatch(r"[0-9]{12}" + re.escape(GOING), name)]
    wanted = {session: name_of(session) for session in sorted(request["sessions"])}
    wanted = {session: name for session, name in wanted.items() if name in names}
    opened = open_sessions(user.pw_dir, proc) if wanted else set()
    cleared, kept, quiet = {}, {}, {}
    for session, name in wanted.items():
        try:
            if session in opened:
                raise Stays("open")
            quiet[session] = measure(os.path.join(base, name), user.pw_uid, now, request["quiet"])
        except Stays as why:
            kept[session] = str(why)
        except OSError:
            kept[session] = "unclear"
    if quiet:
        as_root()
        try:
            folders, sessions = in_use(proc)
        finally:
            as_user()
        # All are out of the way within a moment of that look, before what takes time: whoever
        # comes back to a conversation gets a new folder.
        for session, (size, locked) in quiet.items():
            name = wanted[session]
            if name in folders or session in sessions:
                kept[session] = "used"
                continue
            try:
                for path in locked:
                    os.chmod(path, stat.S_IRWXU)
                os.rename(os.path.join(base, name), os.path.join(base, name + GOING))
            except OSError:
                kept[session] = "unclear"
                continue
            going.append(name + GOING)
            cleared[session] = size
    for name in going:
        shutil.rmtree(os.path.join(base, name), ignore_errors=True)
    return {"cleared": cleared, "kept": kept}


def main():
    signal.alarm(SECONDS)
    os.nice(10)
    request = json.load(sys.stdin)
    user = pwd.getpwnam(request["user"])

    def as_user():
        os.seteuid(user.pw_uid)

    os.setgroups([])
    os.setegid(user.pw_gid)
    as_user()
    answer = run(request, user, as_root=lambda: os.seteuid(0), as_user=as_user)
    print(json.dumps(answer, separators=(",", ":")))


if __name__ == "__main__":
    main()
