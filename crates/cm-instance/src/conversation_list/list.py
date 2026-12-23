"""Lists the Claude Code conversations kept on this Linux's own disk, newest first, for the app's
conversation list while Claude Code uses them (no conversation view mounted): every <id>.jsonl
directly in a folder of the projects folder. Standard input names the transcripts the app
already read, one `<id> <mtime ms> <size>` a line; one that did not change is only named. The
others are read: a bounded head for where and when they started and their first message a
person wrote or, with none, the command of theirs Claude answered first (its reply may be in the
tail), a bounded tail for Claude Code's own titles, and both for whether it only ever ran
headless, by the rules of the chat view's history.py. The record that goes past the head, such as
a message with pictures, is read whole up to a bound. One JSON line each, then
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
MAX_RECORD = 16 * 1024 * 1024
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
# What Claude Code writes down for a slash command, and for shell input.
COMMAND_TEXT = re.compile(r"\s*<(?:command-name|command-message|command-args|bash-input)>")
SYNTHETIC_MODEL = "<synthetic>"
IMAGE_MARK = re.compile(r"\s*\[Image #\d+\]")
CONTROL = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]")
# What JSON is made of, besides plain values.
JSON_MARK = re.compile(rb'["\\{}\[\],]')


def config_home():
    return os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.path.expanduser("~"), ".claude")


def parse_record(line):
    try:
        record = json.loads(line)
    # Nesting deeper than the parser goes is no record either.
    except (ValueError, RecursionError):
        return None
    return record if isinstance(record, dict) else None


def begun_record(line):
    """What the start of a record too long to be read whole says: its fields and items that are
    there whole. None when it says nothing."""
    closing, end, is_text, escaped = [], 0, False, -1
    for found in JSON_MARK.finditer(line):
        at, mark = found.start(), found.group()
        if at == escaped:
            continue
        if is_text:
            if mark == b"\\":
                escaped = at + 1
            is_text = mark != b'"'
        elif mark == b'"':
            is_text = True
        elif mark == b",":
            end = at
        elif mark in b"{[":
            closing.append(b"}" if mark == b"{" else b"]")
            end = at + 1
        elif mark in b"}]":
            del closing[-1:]
            end = at + 1
    return parse_record(line[:end] + b"".join(reversed(closing)))


def text(value):
    """`value` with any lone surrogate (JSON can name one) replaced: the app drops a row it
    cannot read as UTF-8."""
    return value.encode("utf-8", "replace").decode("utf-8")


def is_from_elsewhere(record):
    """Whether another conversation or a background task sent this for Claude to answer."""
    origin = record.get("origin")
    return isinstance(origin, dict) and origin.get("kind") in HIDDEN_ORIGINS


def sent(record):
    """(text, images) of a user record that Claude Code does not mark as its own and that brings
    no tool result, or None."""
    if record.get("type") != "user" or any(record.get(flag) for flag in HIDDEN_FLAGS):
        return None
    if is_from_elsewhere(record):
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
    return "\n".join(texts), images


def person_prompt(record):
    """What a person wrote in this record, or None; images alone are an empty text."""
    text, images = sent(record) or ("", 0)
    if HIDDEN_TEXT.match(text) or STOPPED_TEXT.fullmatch(text):
        return None
    text = IMAGE_MARK.sub("", text).strip()
    return text if text or images else None


def given_command(record):
    """What Claude Code wrote down for a command a person gave in this record, or None."""
    text, _ = sent(record) or ("", 0)
    return text if COMMAND_TEXT.match(text) else None


def is_reply(record):
    """Whether Claude itself said something or used a tool here: not a subagent, and not an error
    or the placeholder Claude Code writes in its name."""
    if record.get("type") != "assistant" or record.get("isSidechain") or record.get("isApiErrorMessage"):
        return False
    message = record.get("message")
    if not isinstance(message, dict) or message.get("model") == SYNTHETIC_MODEL:
        return False
    content = message.get("content")
    for block in content if isinstance(content, list) else []:
        kind = block.get("type") if isinstance(block, dict) else None
        if kind == "text" and isinstance(block.get("text"), str) and block["text"].strip():
            return True
        if kind == "tool_use" and isinstance(block.get("name"), str):
            return True
    return False


def has_reply(data, seen):
    """Whether Claude answered in `data`, a run of records, after the one its byte `seen` is in."""
    start = data.rfind(b"\n", 0, max(0, seen)) + 1
    lines = (line for line in data[start:].split(b"\n") if b'"assistant"' in line)
    return any(is_reply(parse_record(line) or {}) for line in lines)


def cwd_of(record):
    value = record.get("cwd")
    return value if isinstance(value, str) and 0 < len(value) <= MAX_CWD else None


def first_cwd(data):
    """The working directory of the first record in `data`, a run of records, that names one."""
    lines = (line for line in data.split(b"\n") if b'"cwd"' in line)
    return next(filter(None, (cwd_of(parse_record(line) or {}) for line in lines)), None)


def read_head(file, entrypoints):
    """Where and when it started, its first message, and the command Claude answered first or,
    while it answered none, the last one, with whether it did. Notes into `entrypoints` how each
    record read ran."""
    cwd = created = prompt = command = None
    is_answered = False
    used = 0
    while used < HEAD_SCAN:
        line = file.readline(MAX_RECORD)
        if not line:
            break
        used += len(line)
        is_too_long = len(line) == MAX_RECORD and not line.endswith(b"\n")
        record = (begun_record(line[:HEAD_SCAN]) if is_too_long else parse_record(line)) or {}
        value = record.get("entrypoint")
        if isinstance(value, str):
            entrypoints.add(value[:MAX_ENTRYPOINT])
        if cwd is None:
            cwd = cwd_of(record)
        value = record.get("timestamp")
        if created is None and isinstance(value, str) and 0 < len(value) <= MAX_TIMESTAMP:
            created = value
        if prompt is None:
            prompt = person_prompt(record)
            if prompt is not None:
                prompt = prompt[:MAX_PROMPT]
            elif not is_answered:
                given = given_command(record)
                if given is not None:
                    command = given[:MAX_PROMPT]
                elif is_from_elsewhere(record):
                    # What Claude says next answers this, and no command before it.
                    command = None
                elif command is not None:
                    is_answered = is_reply(record)
                # Whatever it is, it counts as a message: leaving the conversation out would
                # lose it.
                if is_too_long and not is_answered:
                    prompt = ""
        if cwd is not None and created is not None and prompt is not None:
            break
    return cwd, created, prompt, command, is_answered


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
        cwd, created, prompt, command, is_answered = read_head(file, entrypoints)
        head_end = file.tell()
        tail_start = max(0, info.st_size - TAIL_SCAN)
        file.seek(tail_start)
        data = file.read(TAIL_SCAN)
    # The reply may come after the head, as to a command with large pictures.
    if command and not is_answered:
        is_answered = has_reply(data, head_end - tail_start)
    if prompt is not None or not is_answered:
        command = None
    if cwd is None and head_end >= HEAD_SCAN:
        cwd = first_cwd(data)
    # One taken up at a terminal later says so near its end.
    entrypoints.update(value.decode("ascii") for value in ENTRYPOINT.findall(data))
    found = {
        "cwd": cwd,
        "createdAt": created,
        "prompt": prompt,
        "command": command,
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
