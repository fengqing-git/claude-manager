"""How large a Claude Code conversation's record is in this Linux. With "summary" also the last
line of it that holds a compaction summary, looking back REACH bytes from its end, a line longer
than LONGEST bytes skipped. With "end" the type of the last line in those bytes that is a message
or says which session Claude Code went on in.

Run as the user: SESSION size|summary|end REACH LONGEST. Prints `{"bytes": N}`, then that line,
or `{"type": T}`. Nothing when there is no record of SESSION.
"""

import glob
import json
import mmap
import os
import stat
import sys

# Quotes inside a message's text come escaped and never match.
MARK = b'"isCompactSummary":true'
ENDS = ("user", "assistant", "continued-in")


def largest(session):
    """(bytes, path) of the largest record of `session`: the second place Claude Code keeps a
    sign-in in links the same folders."""
    home = os.path.expanduser("~")
    found = []
    for place in (".claude", ".claude-desktop"):
        projects = os.path.join(glob.escape(os.path.join(home, place)), "projects")
        for path in glob.glob(os.path.join(projects, "*", session + ".jsonl")):
            try:
                info = os.stat(path)
            except OSError:
                continue
            if stat.S_ISREG(info.st_mode):
                found.append((info.st_size, path))
    return max(found, default=None)


def record_of(line):
    try:
        record = json.loads(line)
    except (ValueError, RecursionError):
        return {}
    return record if isinstance(record, dict) else {}


def is_summary(line):
    record = record_of(line)
    return record.get("type") == "user" and record.get("isCompactSummary") is True


def last_summary(path, reach, longest):
    with open(path, "rb") as handle:
        if os.fstat(handle.fileno()).st_size == 0:
            return None
        with mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as record:
            floor = max(0, len(record) - reach)
            end = len(record)
            while True:
                at = record.rfind(MARK, floor, end)
                if at < 0:
                    return None
                end = at + len(MARK) - 1
                low = max(0, at - longest)
                newline = record.rfind(b"\n", low, at)
                if newline < 0 and low > 0:
                    continue
                start = newline + 1
                high = min(len(record), at + longest)
                stop = record.find(b"\n", at, high)
                if stop < 0 and high < len(record):
                    continue
                line = record[start : len(record) if stop < 0 else stop]
                if is_summary(line):
                    return line


def last_type(path, reach):
    with open(path, "rb") as handle:
        handle.seek(max(0, os.fstat(handle.fileno()).st_size - reach))
        for line in reversed(handle.read(reach).split(b"\n")):
            kind = record_of(line).get("type")
            if kind in ENDS:
                return kind
    return None


def main():
    session, what, reach, longest = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
    found = largest(session)
    if found is None:
        return
    size, path = found
    out = sys.stdout.buffer
    out.write(json.dumps({"bytes": size}).encode() + b"\n")
    if what == "summary":
        line = last_summary(path, reach, longest)
        if line is not None:
            out.write(line + b"\n")
    elif what == "end":
        out.write(json.dumps({"type": last_type(path, reach)}).encode() + b"\n")


main()
