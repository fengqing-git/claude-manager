"""Claude Code's prompt history for one folder, a page of it, as its up key walks it (`mod.rs`).

Run as the user: folder session end walked depth page most. `session` and `end` may be empty;
`end` is how long the history was when the first page was read. Prints `{"prompts": [...],
"end": n, "walked": n, "more": bool}`, newest first; an empty page when there is no history or it
is not a regular file of this user's. Only that folder's prompts are printed, nothing else of the
file.
"""

import json
import os
import re
import stat
import sys

CHUNK = 1 << 20
# How far back from its end the history is read: prompts older than that are not found.
MAX_SCAN = 64 << 20
# A longer line is not one Claude Code wrote for a prompt.
MAX_LINE = 4 << 20
# What one page prints, in characters, so its JSON stays well under what the daemon takes.
MAX_PAGE_CHARS = 1_000_000
# What is read of a paste Claude Code keeps beside the history: more than a prompt may hold.
PASTE_READ = 1 << 20
MAX_PASTE_FILES = 64
PASTED = re.compile(r"\[Pasted text #(\d{1,9})(?: \+\d{1,9} lines?)?\]")
DIGEST = re.compile(r"[0-9a-f]{1,64}")
SURROGATE = re.compile("[\ud800-\udfff]")


def config_folder(home, environment):
    own = environment.get("CLAUDE_CONFIG_DIR", "")
    return own if own.startswith("/") else os.path.join(home, ".claude")


def open_own(path):
    """A regular file of this user, opened without following a link: (file, size); (None, 0) for
    anything else, a missing file too."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
    except OSError:
        return None, 0
    info = os.fstat(descriptor)
    if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid():
        os.close(descriptor)
        return None, 0
    return os.fdopen(descriptor, "rb"), info.st_size


def lines_back(source, end):
    """The lines before `end`, last first, without their newlines; one longer than MAX_LINE as
    None. Reads at most MAX_SCAN bytes, and stops where the file no longer holds what it did."""
    position, carry, is_long, scanned = end, b"", False, 0
    while position > 0:
        if scanned >= MAX_SCAN:
            return
        size = min(CHUNK, position)
        position -= size
        source.seek(position)
        chunk = source.read(size)
        if len(chunk) != size:
            return
        scanned += size
        pieces = chunk.split(b"\n")
        if len(pieces) == 1:
            if not is_long:
                carry = chunk + carry
                if len(carry) > MAX_LINE:
                    carry, is_long = b"", True
            continue
        line = pieces[-1] + carry
        yield None if is_long or len(line) > MAX_LINE else line
        for piece in reversed(pieces[1:-1]):
            yield piece
        carry, is_long = pieces[0], False
    yield None if is_long else carry


def refuse(constant):
    raise ValueError(constant)


def needle_of(folder):
    """How the folder stands in a line of Claude Code's: as JSON.stringify writes it."""
    return json.dumps(folder, ensure_ascii=False).encode("utf-8")


def entry_of(line, folders, needles):
    """(display, pasted contents, session) of a line the up key walks for one of `folders`; None
    for any other line."""
    if not line or not any(needle in line for needle in needles):
        return None
    try:
        record = json.loads(line.decode("utf-8", "replace"), parse_constant=refuse)
    except ValueError:
        return None
    if not isinstance(record, dict):
        return None
    display, project = record.get("display"), record.get("project")
    if not isinstance(display, str) or not isinstance(project, str) or project not in folders:
        return None
    timestamp = record.get("timestamp")
    if isinstance(timestamp, bool) or not isinstance(timestamp, (int, float)):
        return None
    pasted, session = record.get("pastedContents"), record.get("sessionId")
    if not isinstance(pasted, dict):
        pasted = {}
    return display, pasted, session if isinstance(session, str) else None


def walked_entries(source, end, folders, depth):
    """The newest `depth` entries of `folders`, newest first."""
    needles = [needle_of(folder) for folder in folders]
    found = []
    for line in lines_back(source, end):
        entry = entry_of(line, folders, needles)
        if entry is not None:
            found.append(entry)
            if len(found) >= depth:
                break
    return found


class Pastes:
    """Pasted text Claude Code keeps beside the history, read at most MAX_PASTE_FILES times."""

    def __init__(self, folder):
        self.folder = folder
        self.reads = 0

    def text(self, digest):
        if not isinstance(digest, str) or not DIGEST.fullmatch(digest):
            return None
        if self.reads >= MAX_PASTE_FILES:
            return None
        self.reads += 1
        source, _ = open_own(os.path.join(self.folder, digest + ".txt"))
        if source is None:
            return None
        with source:
            return source.read(PASTE_READ).decode("utf-8", "replace")


def sent_text(display, pasted, pastes):
    """What was sent: each paste's placeholder back as its text, where that is still kept."""

    def text_of(match):
        item = pasted.get(match.group(1))
        if isinstance(item, dict) and item.get("type") == "text":
            content = item.get("content")
            if isinstance(content, str):
                return content
            kept = pastes.text(item.get("contentHash"))
            if kept is not None:
                return kept
        return match.group(0)

    return PASTED.sub(text_of, display)


def page(folder, session, end, walked, depth, count, most, home, environment):
    config = config_folder(home, environment)
    source, length = open_own(os.path.join(config, "history.jsonl"))
    if source is None:
        return {"prompts": [], "end": 0, "walked": 0, "more": False}
    end = length if end is None else min(end, length)
    folders = tuple(dict.fromkeys([folder, os.path.realpath(folder)]))
    with source:
        found = walked_entries(source, end, folders, depth)
    if session:
        own = [entry for entry in found if entry[2] == session]
        found = own + [entry for entry in found if entry[2] != session]
    pastes = Pastes(os.path.join(config, "paste-cache"))
    prompts, chars, at = [], 0, walked
    while at < len(found) and at < walked + count and (not prompts or chars < MAX_PAGE_CHARS):
        display, pasted, _ = found[at]
        text = SURROGATE.sub("\ufffd", sent_text(display, pasted, pastes)[:most])
        at += 1
        if text.strip() == "":
            continue
        prompts.append(text)
        chars += len(text)
    return {"prompts": prompts, "end": end, "walked": at, "more": at < len(found)}


def main():
    folder, session, end, walked, depth, count, most = sys.argv[1:8]
    answer = page(
        folder.rstrip("/") or "/",
        session,
        int(end) if end else None,
        int(walked),
        int(depth),
        int(count),
        int(most),
        os.path.expanduser("~"),
        os.environ,
    )
    sys.stdout.buffer.write(json.dumps(answer, ensure_ascii=False).encode("utf-8") + b"\n")


try:
    main()
except Exception:
    sys.stdout.write("{}\n")
