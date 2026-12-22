"""A piece of a Claude Code conversation's record in this Linux, for this computer to read.

Run as the user: SESSION FROM LENGTH. FROM is a place in the record; a negative one counts back
from its end. Prints one JSON line, then the piece: the file's `device` and `inode`, its `bytes`
and when it was `modified` (nanoseconds), and the piece's `from` and `length`. Without a record
of SESSION the line is `{"bytes": null}`.
"""

import glob
import json
import os
import stat
import sys


def places():
    """Where Claude Code may keep its records: the second place it keeps a sign-in in links the
    same folders, and the person may have named one of their own."""
    home = os.path.expanduser("~")
    own = os.environ.get("CLAUDE_CONFIG_DIR", "")
    named = [own] if os.path.isabs(own) else []
    return [os.path.join(home, ".claude"), os.path.join(home, ".claude-desktop"), *named]


def largest(session):
    """The largest record of `session`."""
    found = []
    for place in places():
        projects = os.path.join(glob.escape(place), "projects")
        for path in glob.glob(os.path.join(projects, "*", session + ".jsonl")):
            try:
                info = os.lstat(path)
            except OSError:
                continue
            if stat.S_ISREG(info.st_mode):
                found.append((info.st_size, path))
    return max(found)[1] if found else None


def answer(piece=b"", **head):
    out = sys.stdout.buffer
    out.write(json.dumps(head).encode() + b"\n")
    out.write(piece)


def main():
    session, start, length = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    path = largest(session)
    if path is None:
        answer(bytes=None)
        return
    descriptor = os.open(path, os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(descriptor, "rb") as record:
        info = os.fstat(descriptor)
        size = info.st_size
        start = min(start if start >= 0 else max(0, size + start), size)
        record.seek(start)
        piece = record.read(min(length, size - start))
    answer(
        piece,
        device=info.st_dev,
        inode=info.st_ino,
        bytes=size,
        modified=info.st_mtime_ns,
        **{"from": start, "length": len(piece)},
    )


main()
