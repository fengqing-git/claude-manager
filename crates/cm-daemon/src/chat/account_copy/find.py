"""The copy Claude Code goes on in when the person takes up, under another account, a conversation
that one started (`mod.rs`).

Run as the user: original session rendezvous. `session` is the one asked about; empty, it is the
one registered by the Claude Code whose settings name `rendezvous`. Prints `{"session": id,
"title": text or null}`, the title being what Claude Code called it, where that session is a copy of
`original` made for another account; else `{}`. A branch the person makes comes from the original
too, but belongs to the account the original does.
"""

import glob
import json
import os
import re
import stat
import sys

SESSION = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
# Half of a character, as a title cut to its length may end with: no JSON for the daemon.
HALF = re.compile(r"[\ud800-\udfff]")
PROC = "/proc"
MAX_REGISTRATIONS = 1000
MAX_REGISTRATION = 1 << 16
MAX_COMMAND = 1 << 20
CHUNK = 1 << 20
# How far back from a record's end its title is looked for.
TITLE_REACH = 1 << 20
# A longer line says neither whose a record is nor its title.
MAX_LINE = 1 << 16
# A first message may hold a picture.
MAX_FIRST_LINE = 32 << 20
MAX_LINES_BEFORE = 1000


def config_folder(environment):
    own = environment.get("CLAUDE_CONFIG_DIR", "")
    return own if own.startswith("/") else os.path.join(os.path.expanduser("~"), ".claude")


CONFIG = config_folder(os.environ)


def record_of(line):
    try:
        record = json.loads(line)
    except (ValueError, RecursionError):
        return {}
    return record if isinstance(record, dict) else {}


def runs_with(pid, setting):
    try:
        with open(os.path.join(PROC, pid, "cmdline"), "rb") as source:
            return setting in source.read(MAX_COMMAND)
    except OSError:
        return False


def registered(rendezvous):
    """The sessions of the Claude Codes started with `rendezvous`."""
    folder = os.path.join(CONFIG, "sessions")
    setting = json.dumps(rendezvous, ensure_ascii=False).encode()
    try:
        names = sorted(os.listdir(folder))[:MAX_REGISTRATIONS]
    except OSError:
        return []
    found = []
    for name in names:
        pid, kind = os.path.splitext(name)
        if kind != ".json" or not pid.isdecimal() or not runs_with(pid, setting):
            continue
        try:
            with open(os.path.join(folder, name), "rb") as source:
                session = record_of(source.read(MAX_REGISTRATION)).get("sessionId")
        except OSError:
            continue
        if isinstance(session, str):
            found.append(session.lower())
    return found


def record_path(session):
    """The largest record of `session`."""
    projects = os.path.join(glob.escape(CONFIG), "projects")
    found = []
    for path in glob.glob(os.path.join(projects, "*", session + ".jsonl")):
        try:
            info = os.lstat(path)
        except OSError:
            continue
        if stat.S_ISREG(info.st_mode):
            found.append((info.st_size, path))
    return max(found)[1] if found else None


def lines_back(source, start, end):
    """The lines between the two, the last first, of a long one only a part."""
    carry = b""
    while end > start:
        size = min(CHUNK, end - start)
        end -= size
        source.seek(end)
        pieces = (source.read(size) + carry).split(b"\n")
        carry = pieces[0][: MAX_LINE + 1]
        yield from reversed(pieces[1:])
    yield carry


def of_kind(path, kind, reach=None):
    """What the lines of `path` that are of `kind` say, the last first."""
    mark = json.dumps(kind).encode()
    with open(path, "rb") as source:
        size = os.fstat(source.fileno()).st_size
        start = 0 if reach is None else max(0, size - reach)
        for line in lines_back(source, start, size):
            if len(line) <= MAX_LINE and mark in line:
                record = record_of(line)
                if record.get("type") == kind:
                    yield record


def owner_of(path):
    """Whose the record is, as Claude Code notes it; None where it does not."""
    record = next(of_kind(path, "session-owner"), {})
    account = record.get("accountUuid")
    return (account, record.get("organizationUuid")) if isinstance(account, str) else None


def made_title(path):
    """What Claude Code called a copy: its first title, before any the person gives it."""
    title = None
    for record in of_kind(path, "custom-title", TITLE_REACH):
        title = record.get("customTitle")
    return HALF.sub("\ufffd", title) if isinstance(title, str) else None


def copied_from(path):
    """The session the first message in a record came from; None for one of its own."""
    with open(path, "rb") as source:
        for _ in range(MAX_LINES_BEFORE):
            line = source.readline(MAX_FIRST_LINE)
            if not line:
                break
            record = record_of(line)
            if "uuid" in record:
                origin = record.get("forkedFrom")
                origin = origin.get("sessionId") if isinstance(origin, dict) else None
                return origin.lower() if isinstance(origin, str) else None
    return None


def copy_of(original, session):
    """The record of `session`, where it is a copy of `original` for another account."""
    if session == original or not SESSION.fullmatch(session):
        return None
    before, path = record_path(original), record_path(session)
    if before is None or path is None or copied_from(path) != original:
        return None
    left, taken = owner_of(before), owner_of(path)
    return path if None not in (left, taken) and left != taken else None


def main():
    original, session, rendezvous = sys.argv[1:4]
    answer = {}
    for candidate in [session] if session else registered(rendezvous):
        path = copy_of(original, candidate)
        if path is not None:
            answer = {"session": candidate, "title": made_title(path)}
            break
    print(json.dumps(answer))


main()
