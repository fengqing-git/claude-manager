"""Lists the Claude Code conversations kept on this Linux's own disk, newest first, for the app's
conversation list while Claude Code uses them (no conversation view mounted): every <id>.jsonl
directly in a folder of the projects folder. Standard input names the transcripts the app
already read, one `<id> <mtime ms> <size>` a line; one that did not change is only named. The
others are read: a bounded head for where and when they started and their first message a
person wrote, a bounded tail for Claude Code's own titles, and both for whether it only ever ran
headless, by the rules of the chat view's history.py. One JSON line each, then
{"done": true, "partial": ...}; one that cannot be read is marked "unread", and the next listing
tries it again. It only reads, and follows no link.
"""

import json
import os
import re
import stat
import sys
import time

SESSION = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
MAX_FOLDERS = 10000
MAX_ENTRIES = 10000
MAX_TRANSCRIPTS = 10000
MAX_KNOWN_INPUT = 2 * 1024 * 1024
BUDGET_S = 8
# What the rows that were read may take of the answer; the app keeps 8 MiB of it.
MAX_READ_OUTPUT = 6 * 1024 * 1024
HEAD_SCAN = 1024 * 1024
TAIL_SCAN = 4 * 1024 * 1024
MAX_PROMPT = 16 * 1024
MAX_CWD = 4096
MAX_TIMESTAMP = 64
MAX_TITLE = 200
MAX_NAME = 255
MAX_ENTRYPOINT = 64
# The record's own key: inside a message, quotes come escaped and never match.
ENTRYPOINT = re.compile(rb'"entrypoint"\s*:\s*"([A-Za-z0-9._-]{1,64})"')

HIDDEN_FLAGS = ("isMeta", "isSidechain", "isCompactSummary", "isVisibleInTranscriptOnly")
HIDDEN_ORIGINS = ("peer", "task-notification")
HIDDEN_TEXT = re.compile(
    r"\s*(?:<(?:command-name|command-message|command-args|local-command-stdout|local-command-stderr"
    r"|local-command-caveat|bash-input|bash-stdout|bash-stderr|task-notification|system-reminder)[\s>]"
    r"|Caveat: The messages below were generated)"
)
STOPPED_TEXT = re.compile(r"\s*\[Request interrupted by user(?: for tool use)?\]\s*")
IMAGE_MARK = re.compile(r"\s*\[Image #\d+\]")
CONTROL = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]")


def config_home():
    return os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.path.expanduser("~"), ".claude")


def parse_record(line):
    try:
        record = json.loads(line)
    # Nesting deeper than the parser goes is no record either.
    except (ValueError, RecursionError):
        return None
    return record if isinstance(record, dict) else None


def text(value):
    """`value` with any lone surrogate (JSON can name one) replaced: the app drops a row it
    cannot read as UTF-8."""
    return value.encode("utf-8", "replace").decode("utf-8")


def person_prompt(record):
    """What a person wrote in this record, or None; images alone are an empty text."""
    if record.get("type") != "user" or any(record.get(flag) for flag in HIDDEN_FLAGS):
        return None
    origin = record.get("origin")
    if isinstance(origin, dict) and origin.get("kind") in HIDDEN_ORIGINS:
        return None
    message = record.get("message")
    content = message.get("content") if isinstance(message, dict) else None
    texts, images = [], 0
    if isinstance(content, str):
        texts.append(content)
    elif isinstance(content, list):
        for block in content:
            kind = block.get("type") if isinstance(block, dict) else None
            if kind == "tool_result":
                return None
            if kind == "image":
                images += 1
            elif kind == "text" and isinstance(block.get("text"), str):
                texts.append(block["text"])
    else:
        return None
    text = "\n".join(texts)
    if HIDDEN_TEXT.match(text) or STOPPED_TEXT.fullmatch(text):
        return None
    text = IMAGE_MARK.sub("", text).strip()
    return text if text or images else None


def read_head(file, entrypoints):
    """Where and when it started and its first message, noting into `entrypoints` how each
    record read ran."""
    cwd = created = prompt = None
    used = 0
    while used < HEAD_SCAN:
        line = file.readline(HEAD_SCAN - used)
        if not line:
            break
        used += len(line)
        record = parse_record(line)
        if record is None:
            continue
        value = record.get("entrypoint")
        if isinstance(value, str):
            entrypoints.add(value[:MAX_ENTRYPOINT])
        value = record.get("cwd")
        if cwd is None and isinstance(value, str) and 0 < len(value) <= MAX_CWD:
            cwd = value
        value = record.get("timestamp")
        if created is None and isinstance(value, str) and 0 < len(value) <= MAX_TIMESTAMP:
            created = value
        if prompt is None:
            prompt = person_prompt(record)
            if prompt is not None:
                prompt = prompt[:MAX_PROMPT]
        if cwd is not None and created is not None and prompt is not None:
            break
    return cwd, created, prompt


def is_headless(entrypoints):
    """`claude -p` and the Agent SDK write an `entrypoint` of `sdk-…`, a person's Claude Code
    another one; none written says nothing."""
    return bool(entrypoints) and all(value.startswith("sdk-") for value in entrypoints)


def last_title(data, kind, field):
    mark = f'"{kind}"'.encode()
    end = len(data)
    for _ in range(8):
        at = data.rfind(mark, 0, end)
        if at < 0:
            break
        start = data.rfind(b"\n", 0, at) + 1
        stop = data.find(b"\n", at)
        record = parse_record(data[start:] if stop < 0 else data[start:stop])
        value = record.get(field) if record and record.get("type") == kind else None
        if isinstance(value, str) and value.strip():
            return " ".join(CONTROL.sub("", value)[: MAX_TITLE * 4].split())[:MAX_TITLE]
        end = start
    return None


def summarize(path):
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(descriptor, "rb") as file:
        info = os.fstat(file.fileno())
        if not stat.S_ISREG(info.st_mode):
            raise ValueError("not a transcript")
        entrypoints = set()
        cwd, created, prompt = read_head(file, entrypoints)
        file.seek(max(0, info.st_size - TAIL_SCAN))
        data = file.read(TAIL_SCAN)
    # One taken up at a terminal later says so near its end.
    entrypoints.update(value.decode("ascii") for value in ENTRYPOINT.findall(data))
    found = {
        "cwd": cwd,
        "createdAt": created,
        "prompt": prompt,
        "customTitle": last_title(data, "custom-title", "customTitle"),
        "aiTitle": last_title(data, "ai-title", "aiTitle"),
        "summary": last_title(data, "summary", "summary"),
    }
    row = {name: text(value) for name, value in found.items() if value is not None}
    if is_headless(entrypoints):
        row["headless"] = True
    return row


def known_transcripts():
    known = {}
    for line in sys.stdin.read(MAX_KNOWN_INPUT).splitlines()[:MAX_TRANSCRIPTS]:
        parts = line.split()
        if len(parts) == 3 and SESSION.fullmatch(parts[0]):
            known[parts[0].lower()] = (parts[1], parts[2])
    return known


def entries(folder):
    with os.scandir(folder) as found:
        return [entry for _, entry in zip(range(MAX_ENTRIES), found)]


def transcripts(root):
    """(mtime, size, project, path, id) of each transcript, newest first; whether some were left
    out. A missing projects folder has none; one that cannot be read fails."""
    try:
        folders = entries(root)
    except FileNotFoundError:
        return [], False
    newest, is_partial = {}, False
    for folder in folders:
        try:
            if len(folder.name) > MAX_NAME or not folder.is_dir(follow_symlinks=False):
                continue
            files = entries(folder.path)
        except OSError:
            is_partial = True
            continue
        for entry in files:
            name = entry.name
            if not (name.endswith(".jsonl") and SESSION.fullmatch(name[:-6])):
                continue
            try:
                if not entry.is_file(follow_symlinks=False):
                    continue
                info = entry.stat(follow_symlinks=False)
            except OSError:
                continue
            key = name[:-6].lower()
            found = (int(info.st_mtime * 1000), info.st_size, folder.name, entry.path, key)
            if key not in newest or newest[key] < found:
                newest[key] = found
    listed = sorted(newest.values(), reverse=True)
    if len(listed) > MAX_TRANSCRIPTS:
        is_partial = True
    return listed[:MAX_TRANSCRIPTS], is_partial


def emit(row):
    line = json.dumps(row, separators=(",", ":")) + "\n"
    sys.stdout.write(line)
    return len(line)


def main():
    known = known_transcripts()
    listed, is_partial = transcripts(os.path.join(config_home(), "projects"))
    deadline = time.monotonic() + BUDGET_S
    used = 0
    for mtime, size, project, path, key in listed:
        if known.get(key) == (str(mtime), str(size)):
            emit({"session": key})
            continue
        row = {"session": key, "project": text(project), "mtime": mtime, "size": size}
        if time.monotonic() > deadline or used > MAX_READ_OUTPUT:
            row["unread"] = True
            is_partial = True
        else:
            # One transcript that cannot be read is left unread, so the next listing tries it
            # again, and the others are still listed.
            try:
                row.update(summarize(path))
            except (OSError, ValueError, RecursionError, MemoryError):
                row["unread"] = True
        used += emit(row)
    emit({"done": True, "partial": is_partial})


if __name__ == "__main__":
    main()
