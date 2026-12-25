"""Past sessions of the tab's folder, for the chat view's history.

Sent ahead of subagents.py, branch.py, gitrepo.py, worktrees.py and bridge.py as one program. It
only reads the CLI's own session files, reads a bounded amount of each, and answers with plain
text: the app draws it and never runs it. A session kept in one of the repository's worktrees is
found with worktrees.py's `session_folder`.
"""

import base64
import json
import os
import re
import stat
import struct
import threading
import time

SESSION_ID = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
REQUEST_ID = re.compile(r"[0-9a-z-]{1,40}")
MAX_LISTED = 200
MAX_SCANNED = 300
LIST_BUDGET_S = 10
# The record that goes past it, such as a message with pictures, is still read whole, up to MAX_RECORD.
HEAD_SCAN = 1024 * 1024
# Titles are written mid-file too, so the tail read is generous. Past it, the first prompt names it.
TAIL_SCAN = 4 * 1024 * 1024
MAX_SESSION_BYTES = 64 * 1024 * 1024
MAX_RECORD = 16 * 1024 * 1024
MAX_TITLE = 200
MAX_TEXT = 200 * 1024
MAX_THINKING = 64 * 1024
MAX_OUTPUT = 16 * 1024
MAX_INPUT_TEXT = 16 * 1024
MAX_INPUT_ITEMS = 100
MAX_INPUT_DEPTH = 6
MAX_ITEMS = 2000
# Records other than messages looked through between what a person said while Claude was working
# and the message it follows.
MAX_BETWEEN = 256
MAX_ANSWER_CHARS = 24 * 1024 * 1024
CHUNK_CHARS = 512 * 1024
MAX_RUNNING = 2
MAX_IMAGE_CHARS = 16 * 1024 * 1024
MAX_IMAGE_INDEX = 100
SAVED_IMAGE_TYPES = ("image/png", "image/jpeg", "image/gif", "image/webp")
MAX_IMAGE_SIDE = 65535
# How much of an image is looked through for its size, all of it ahead of the pixels.
MAX_IMAGE_PARTS = 100
MAX_EXIF = 64 * 1024
BASE64 = re.compile(r"[A-Za-z0-9+/]+={0,2}")

NOTIFIED_TOOL = re.compile(r"<tool-use-id>([^<]+)</tool-use-id>")
NOTIFIED_TASK = re.compile(r"<task-id>([^<]+)</task-id>")
NOTIFIED_STATUS = re.compile(r"<status>([^<]+)</status>")
NOTIFIED_SUMMARY = re.compile(r"<summary>(.*?)</summary>", re.DOTALL)
NOTIFIED_RESULT = re.compile(r"<result>(.*)</result>", re.DOTALL)
# What Claude Code answers for a call to a server that it waits for no longer.
MOVED_CALL = re.compile(
    r'MCP tool "[^"\n]+" (?:is still running after [\d.]+ ?s\. It )?was moved to the background as task ([\w-]+)'
)

HIDDEN_FLAGS = ("isMeta", "isSidechain", "isCompactSummary", "isVisibleInTranscriptOnly")
HIDDEN_ORIGINS = ("peer", "task-notification")
HIDDEN_TEXT = re.compile(
    r"\s*(?:<(?:command-name|command-message|command-args|local-command-stdout|local-command-stderr"
    r"|local-command-caveat|bash-input|bash-stdout|bash-stderr|task-notification|system-reminder)[\s>]"
    r"|Caveat: The messages below were generated)"
)
STOPPED_TEXT = re.compile(r"\s*\[Request interrupted by user(?: for tool use)?\]\s*")
# What Claude Code writes down for a slash command.
COMMAND_TEXT = re.compile(r"\s*<(?:command-name|command-message|command-args)>")
SHELL_TEXT = re.compile(r"\s*<bash-input>")
SYNTHETIC_MODEL = "<synthetic>"
IMAGE_MARK = re.compile(r"\s*\[Image #\d+\]")
CONTROL = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]")
# What JSON is made of, besides plain values.
JSON_MARK = re.compile(rb'["\\{}\[\],]')
TITLE_KINDS = (("custom-title", "customTitle"), ("ai-title", "aiTitle"), ("summary", "summary"))
# The same rules as the app's promptTitle.ts: a first message's wrappers never name a session.
WRAPPERS = (
    "system-reminder|command-name|command-message|command-args|command-contents|local-command-stdout"
    "|local-command-stderr|local-command-caveat|bash-input|bash-stdout|bash-stderr|task-notification"
    "|user-prompt-submit-hook|cm-attachment-note"
)
# A line listing a file attached to a chat message, as the app's attachmentNote.ts reads it.
SENT_FILE = re.compile(r"- /\S*/\.cache/cm/attachments/[0-9a-f]{32}/([^/\s]+)")
# Only the start of a first message is looked at for its title; every scan below is linear in
# it, and bounded besides, so no message can hold up the bridge.
MAX_TITLE_SCAN = 16 * 1024
WRAPPER_OPEN = re.compile(rf"<({WRAPPERS})\b[^>]{{0,500}}>", re.IGNORECASE)
WRAPPER_CLOSE = {
    name: re.compile(rf"</{name}\s*>", re.IGNORECASE) for name in WRAPPERS.split("|")
}
# The marks Claude Code writes around what was pasted into its box, each on a line of its own; the
# same words typed or pasted by a person it escapes. The daemon has the same rule (cm-chat,
# translate/paste.rs).
PASTE_OPENING = re.compile(r'<pasted_content id="([0-9a-f]{4})">\n')
# Opening marks without an end, looked at in one text: each is a search to the text's end.
MAX_UNENDED_PASTES = 16
PASTE_BLOCK = re.compile(
    r"<pasted_content\b[^>]{0,500}>([\s\S]*?)(?:</pasted_content\b[^>]{0,500}>|\Z)", re.IGNORECASE
)
MARKERS = re.compile(r"\[(?:Image|Pasted text) #\d+[^\]\n]{0,200}\]", re.IGNORECASE)
LEADING_BLOCK = re.compile(r"\s*<([A-Za-z][\w:.-]{0,100})\b[^<>]{0,500}>[\s\S]*?</\1\s*>")
LEADING_TAG = re.compile(r"\s*(?:</?[A-Za-z][\w:.-]{0,100}(?:\s[^<>]{0,500})?/?>|<\?[^>]{0,500}\?>|<!--[\s\S]*?-->)")
TAG = re.compile(r"</?[A-Za-z][\w:.-]{0,100}(?:\s[^<>]{0,500})?/?>")
SLASH_COMMAND = re.compile(r"\s*/[\w:.-]+(?:\s|$)")
MAX_ENTRYPOINT = 64
# The record's own key: inside a message, quotes come escaped and never match.
ENTRYPOINT = re.compile(rb'"entrypoint"\s*:\s*"([A-Za-z0-9._-]{1,64})"')

history_slots = threading.BoundedSemaphore(MAX_RUNNING)


def config_home():
    return os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.path.expanduser("~"), ".claude")


def project_folder(cwd):
    """Where the CLI keeps this folder's sessions. Very long paths, which it hashes, are not found."""
    return os.path.join(config_home(), "projects", re.sub(r"[^a-zA-Z0-9]", "-", cwd))


def open_session(folder, key):
    if not SESSION_ID.fullmatch(key):
        raise ValueError("bad session id")
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
    descriptor = os.open(os.path.join(folder, f"{key}.jsonl"), flags)
    if not stat.S_ISREG(os.fstat(descriptor).st_mode):
        os.close(descriptor)
        raise ValueError("not a session file")
    return os.fdopen(descriptor, "rb")


def parse_record(line):
    try:
        record = json.loads(line)
    except ValueError:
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


def clean(text, limit):
    return CONTROL.sub("", text)[:limit]


def one_line(text, limit):
    return " ".join(clean(text, limit * 4).split())[:limit]


def is_from_elsewhere(record):
    """Whether another conversation or a background task sent this for Claude to answer."""
    origin = record.get("origin")
    return isinstance(origin, dict) and origin.get("kind") in HIDDEN_ORIGINS


def is_flagged(said):
    """Whether Claude Code marks it as its own note, a sidechain or a summary."""
    return any(said.get(flag) for flag in HIDDEN_FLAGS)


def is_persons(said):
    """Whether Claude Code says a person wrote it, themselves or through the app."""
    origin = said.get("origin")
    if not isinstance(origin, dict):
        return False
    return origin.get("kind") == "human" or (origin.get("kind") == "plugin" and origin.get("asUser") is True)


def sent(record):
    """(text, images) of a user record that Claude Code does not mark as its own and that brings
    no tool result, else None."""
    if record.get("type") != "user" or is_flagged(record) or is_from_elsewhere(record):
        return None
    message = record.get("message")
    return written(message.get("content") if isinstance(message, dict) else None)


def written(content):
    """(text, images) of a message's content, or None when it brings a tool result."""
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
    """(text, images) when a person wrote this record, else None."""
    return persons_words(sent(record))


def persons_words(said):
    """`said` (text, images) without image markers, or None when no person wrote it."""
    text, images = said or ("", 0)
    if HIDDEN_TEXT.match(text) or STOPPED_TEXT.fullmatch(text):
        return None
    text = IMAGE_MARK.sub("", text).strip()
    return (text, images) if text or images else None


def pastes(text):
    """(start, end, words) of each paste in `text`, its marks included."""
    found, at, unended = [], 0, 0
    while unended < MAX_UNENDED_PASTES:
        opening = PASTE_OPENING.search(text, at)
        if not opening:
            break
        at = opening.end()
        if opening.start() and text[opening.start() - 1] != "\n":
            continue
        closing = f'\n</pasted_content id="{opening.group(1)}">'
        ended = text.find(closing, at)
        end = ended + len(closing)
        if ended >= 0 and text[end : end + 1] in ("", "\n"):
            found.append((opening.start(), end, text[at:ended]))
            at = end
        else:
            unended += 1
    return found


def without_paste_marks(text):
    """A person's message without those marks, and every character they hold. What was typed before a
    paste ends where its words do, with one blank line behind it: by that the page and the phone
    tell where the next of several messages in a row begins. A paste that only says again, word for
    word, all that stands before it is told once: a message that Claude Code's box was slow to take
    was pasted beside it."""
    message, text = text, text.strip()
    kept, at = [], 0
    for start, end, words in pastes(text):
        typed = text[at:start].rstrip()
        kept += typed, "\n\n" if at or typed else "", words
        at = end
    if not kept:
        return message
    before = "".join(kept[:-1]).strip()
    if at == len(text) and before and before == kept[-1].strip():
        return before
    whole = "".join([*kept, text[at:]])
    return whole if whole.strip() else message


def put_in_content(record):
    """The content of what a person said while Claude was working, when Claude Code says it was them:
    it puts that in among the work, in a record of a kind of its own. No conversation opens with
    one, so `person_prompt` leaves it out."""
    put_in = record.get("attachment") if record.get("type") == "attachment" else None
    if not isinstance(put_in, dict) or is_flagged(record) or is_flagged(put_in) or not is_persons(put_in):
        return None
    if put_in.get("type") != "queued_command" or put_in.get("commandMode") != "prompt":
        return None
    return put_in.get("prompt")


def without_wrappers(text):
    """`text` with each wrapper block, from its tag to its closing tag, as a line break. A
    wrapper never closed stays as it is, and is not looked for again."""
    kept, at, unclosed = [], 0, set()
    for found in WRAPPER_OPEN.finditer(text):
        name = found.group(1).lower()
        if found.start() < at or name in unclosed:
            continue
        closing = WRAPPER_CLOSE[name].search(text, found.end())
        if closing is None:
            unclosed.add(name)
            continue
        kept.append(text[at : found.start()])
        kept.append("\n")
        at = closing.end()
    kept.append(text[at:])
    return "".join(kept)


def without_trailing_tags(line):
    """`line` without the tags it ends with, read from the end once."""
    end = len(line)
    while True:
        while end and line[end - 1].isspace():
            end -= 1
        if not end or line[end - 1] != ">":
            return line[:end]
        start = line.rfind("<", 0, end)
        if start < 0 or not TAG.fullmatch(line, start, end):
            return line[:end]
        end = start


def first_line(text, is_typed, file_names):
    """The first line of `text` with words in it, once wrappers, tags and markers are gone. What
    the person typed also loses a tag-shaped block it opens with; pasted text only its tags. A
    line listing an attached file is not words: the file's name goes into `file_names`."""
    rest = MARKERS.sub(" ", without_wrappers(text))
    at = 0
    found = LEADING_BLOCK.match(rest) if is_typed else None
    while found:
        at = found.end()
        found = LEADING_BLOCK.match(rest, at)
    for line in rest[at:].split("\n"):
        start = 0
        tag = LEADING_TAG.match(line)
        while tag and tag.end() > start:
            start = tag.end()
            tag = LEADING_TAG.match(line, start)
        line = without_trailing_tags(line[start:])
        if SLASH_COMMAND.match(line):
            continue
        words = " ".join(CONTROL.sub("", line).split())
        attached = SENT_FILE.fullmatch(words)
        if attached:
            file_names.append(attached.group(1)[:MAX_TITLE])
        elif any(character.isalnum() for character in words):
            return words[:MAX_TITLE]
    return None


PLUGIN_HEAD = "[Message from plugin \u201c"
PLUGIN_WORDS = re.compile(r"\n<<<plugin ([0-9a-f]+)>>>\n([\s\S]*?)(?:\n<<<end \1>>>|\Z)")


def prompt_title(text):
    """The person's typed words around a paste, else the first line of what was pasted, else
    the name of the first file attached. A conversation a plugin opened goes by what the plugin
    said (the daemon's plugins/said.rs), never by the marks around it."""
    if text.startswith(PLUGIN_HEAD):
        found = PLUGIN_WORDS.search(text[:MAX_TITLE_SCAN])
        return prompt_title(found.group(2)) if found else None
    pasted, file_names = [], []

    def keep(found):
        pasted.append(found.group(1))
        return "\n"

    text = text[:MAX_TITLE_SCAN].replace("\r\n", "\n").replace("\r", "\n")
    typed = PASTE_BLOCK.sub(keep, text)
    for part, is_typed in [(typed, True), *((paste, False) for paste in pasted)]:
        line = first_line(part, is_typed, file_names)
        if line:
            return line
    return file_names[0] if file_names else None


def tagged(text, tag):
    """What the first `<tag>` in `text` holds, up to the end when nothing closes it, or None."""
    _, opened, rest = text.partition(f"<{tag}>")
    return rest.partition(f"</{tag}>")[0] if opened else None


def command_title(text):
    """The title of a command by the text Claude Code keeps of it: the command as it was typed,
    with what a message's title would be of the words after it. None for any other text."""
    if SHELL_TEXT.match(text):
        typed = tagged(text, "bash-input").strip()
        return one_line("! " + typed.split("\n")[0], MAX_TITLE) if typed else None
    name = (tagged(text, "command-name") or "").strip().lstrip("/")
    if not name or not COMMAND_TEXT.match(text):
        return None
    typed = tagged(text, "command-args") or ""
    line = typed.strip().split("\n")[0]
    # Another command is no title of a message, but it is part of `/loop /review`.
    words = prompt_title(typed) or (line if line.startswith("/") else "")
    return one_line(f"/{name} {words}", MAX_TITLE)


def read_opening(file, entrypoints):
    """The first message a person wrote and, with none, the title of the command Claude answered
    first or, while it answered none, of the last one, with whether it did. Notes into
    `entrypoints` how each record read ran."""
    command, is_answered, used = None, False, 0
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
        found = person_prompt(record)
        if found:
            return found[0], None, False
        if is_answered:
            continue
        given = command_title((sent(record) or ("", 0))[0])
        if given:
            command = given
        elif is_from_elsewhere(record):
            # What Claude says next answers this, and no command before it.
            command = None
        elif command:
            is_answered = is_reply(record)
        # Whatever it is, it counts as a message: leaving the session out would lose it.
        if is_too_long and not is_answered:
            return "", None, False
    return None, command, is_answered


def is_headless(entrypoints):
    """Only ever run without a person at a terminal: `claude -p` or the Agent SDK write an
    `entrypoint` of `sdk-…`, anything interactive another one. None written says nothing."""
    return bool(entrypoints) and all(value.startswith("sdk-") for value in entrypoints)


def last_title(data, kinds=TITLE_KINDS):
    for kind, field in kinds:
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
                return one_line(value, MAX_TITLE)
            end = start
    return None


def summarize(folder, key):
    """A session's row, or None when nobody wrote in it, gave a command Claude answered, or gave
    it a name."""
    entrypoints = set()
    with open_session(folder, key) as file:
        info = os.fstat(file.fileno())
        prompt, command, is_answered = read_opening(file, entrypoints)
        head_end = file.tell()
        tail_start = max(0, info.st_size - TAIL_SCAN)
        file.seek(tail_start)
        tail = file.read(TAIL_SCAN)
    # The reply may come after the head, as to a command with large pictures.
    if command and not is_answered and not has_reply(tail, head_end - tail_start):
        command = None
    given = last_title(tail, TITLE_KINDS[:1])
    if prompt is None and command is None and given is None:
        return None
    # A session taken up at a terminal later says so near its end.
    entrypoints.update(found.decode("ascii", "replace") for found in ENTRYPOINT.findall(tail))
    shown = (command or "") if prompt is None else one_line(without_paste_marks(prompt), MAX_TITLE)
    row = {
        "id": key,
        "title": given or last_title(tail, TITLE_KINDS[1:]) or prompt_title(prompt or "") or shown,
        "prompt": shown,
        # As a fraction the time would now and then be rounded up.
        "updatedAt": info.st_mtime_ns // 1_000_000,
    }
    if is_headless(entrypoints):
        row["headless"] = True
    return row


def session_title(folder, key):
    """The title Claude Code keeps in the session's file, and whether a person gave it."""
    with open_session(folder, key) as file:
        size = os.fstat(file.fileno()).st_size
        file.seek(max(0, size - TAIL_SCAN))
        data = file.read(TAIL_SCAN)
    custom = last_title(data, TITLE_KINDS[:1])
    if custom:
        return custom, True
    return last_title(data, TITLE_KINDS[1:]), False


def list_sessions(folder, clock=time.monotonic):
    """The newest sessions first, and whether more exist than were looked at."""
    found = []
    try:
        with os.scandir(folder) as entries:
            for entry in entries:
                name = entry.name
                if name.endswith(".jsonl") and SESSION_ID.fullmatch(name[:-6]):
                    if entry.is_file(follow_symlinks=False):
                        found.append((entry.stat(follow_symlinks=False).st_mtime, name[:-6]))
    except FileNotFoundError:
        return [], False
    found.sort(reverse=True)
    deadline = clock() + LIST_BUDGET_S
    sessions = []
    is_partial = len(found) > MAX_SCANNED
    for _, key in found[:MAX_SCANNED]:
        if len(sessions) >= MAX_LISTED or clock() > deadline:
            is_partial = True
            break
        try:
            summary = summarize(folder, key)
        except (OSError, ValueError):
            continue
        if summary:
            sessions.append(summary)
    return sessions, is_partial


def read_records(file):
    """Each record, newest window only when the file is huge; True in the end means some were skipped."""
    size = os.fstat(file.fileno()).st_size
    skipped = False
    if size > MAX_SESSION_BYTES:
        file.seek(size - MAX_SESSION_BYTES)
        file.readline(MAX_RECORD)
        skipped = True
    while True:
        line = file.readline(MAX_RECORD)
        if not line:
            break
        if len(line) == MAX_RECORD and not line.endswith(b"\n"):
            skipped = True
            while line and not line.endswith(b"\n"):
                line = file.readline(MAX_RECORD)
            continue
        record = parse_record(line)
        if record:
            yield record
    if skipped:
        yield None


def tool_output(block):
    content = block.get("content")
    if isinstance(content, str):
        return clean(content, MAX_OUTPUT)
    if not isinstance(content, list):
        return ""
    parts = [part.get("text") for part in content if isinstance(part, dict)]
    return clean("\n".join(part for part in parts if isinstance(part, str)), MAX_OUTPUT)


def trim_input(value, depth=0):
    if isinstance(value, str):
        return value[:MAX_INPUT_TEXT]
    if depth >= MAX_INPUT_DEPTH:
        return None
    if isinstance(value, list):
        return [trim_input(item, depth + 1) for item in value[:MAX_INPUT_ITEMS]]
    if isinstance(value, dict):
        kept = list(value.items())[:MAX_INPUT_ITEMS]
        return {str(key)[:100]: trim_input(item, depth + 1) for key, item in kept}
    return value


def is_made_up(record):
    """A reply Claude Code wrote itself, not a model: an API error, or the placeholder it adds on
    taking up a session whose last word was the person's."""
    message = record.get("message")
    model = message.get("model") if isinstance(message, dict) else None
    return bool(record.get("isApiErrorMessage")) or model == SYNTHETIC_MODEL


def assistant_items(record):
    if is_made_up(record):
        return []
    message = record.get("message")
    content = message.get("content") if isinstance(message, dict) else None
    items = []
    for block in content if isinstance(content, list) else []:
        kind = block.get("type") if isinstance(block, dict) else None
        if kind == "text" and isinstance(block.get("text"), str) and block["text"].strip():
            items.append({"k": "text", "text": clean(block["text"], MAX_TEXT)})
        elif kind == "thinking" and isinstance(block.get("thinking"), str) and block["thinking"].strip():
            items.append({"k": "thinking", "text": clean(block["thinking"], MAX_THINKING)})
        elif kind == "tool_use" and isinstance(block.get("name"), str):
            items.append(
                {
                    "k": "tool",
                    "id": str(block.get("id", ""))[:100],
                    "name": block["name"][:100],
                    "input": trim_input(block.get("input")),
                }
            )
    return items


def is_reply(record):
    """Whether Claude itself, not a subagent, said something or used a tool here."""
    if record.get("type") != "assistant" or record.get("isSidechain"):
        return False
    return any(item["k"] != "thinking" for item in assistant_items(record))


def has_reply(data, seen):
    """Whether Claude answered in `data`, a run of records, after the one its byte `seen` is in."""
    start = data.rfind(b"\n", 0, max(0, seen)) + 1
    lines = (line for line in data[start:].split(b"\n") if b'"assistant"' in line)
    return any(is_reply(parse_record(line) or {}) for line in lines)


def lies_on_side(exif):
    """Whether Exif data has its image drawn turned a quarter, as a phone's photo often is. Fails
    on data that does not make it plain."""
    order = {b"II*\0": "<", b"MM\0*": ">"}[exif[:4]]
    (start,) = struct.unpack_from(order + "I", exif, 4)
    (count,) = struct.unpack_from(order + "H", exif, start)
    for entry in range(start + 2, start + 2 + 12 * count, 12):
        tag, kind, amount, value = struct.unpack_from(order + "HHIH", exif, entry)
        if tag == 0x0112:
            if (kind, amount) != (3, 1) or not 1 <= value <= 8:
                raise ValueError("no orientation")
            return value > 4
    return False


def png_size(read):
    is_turned, at = False, 8
    for _ in range(MAX_IMAGE_PARTS):
        length, kind = struct.unpack(">I4s", read(at, 8))
        if kind == b"IDAT":
            size = struct.unpack(">II", read(16, 8))
            return size[::-1] if is_turned else size
        if kind == b"eXIf":
            is_turned = lies_on_side(read(at + 8, min(length, MAX_EXIF)))
        at += 12 + length
    return None


def jpeg_size(read):
    size, is_turned, at = None, None, 2
    for _ in range(MAX_IMAGE_PARTS):
        mark, kind, length = struct.unpack(">BBH", read(at, 4))
        if mark != 0xFF:
            return None
        if kind == 0xDA:
            # It was written height first.
            return size and (size if is_turned else size[::-1])
        if kind == 0xFF:
            at += 1
            continue
        if kind == 0xE1 and is_turned is None and read(at + 4, 4) == b"Exif":
            is_turned = lies_on_side(read(at + 8, length - 6).removeprefix(b"\0\0"))
        elif 0xC0 <= kind <= 0xCF and kind not in (0xC4, 0xC8, 0xCC):
            size = struct.unpack(">HH", read(at + 5, 4))
        at += 2 + length
    return None


def gif_size(read):
    width, height, flags = struct.unpack("<HHB", read(6, 5))
    is_extension, at = False, 13 + (6 << (flags & 7) if flags & 0x80 else 0)
    for _ in range(MAX_IMAGE_PARTS):
        (mark,) = read(at, 1)
        if is_extension:
            is_extension, at = mark > 0, at + 1 + mark
        elif mark == 0x21:
            is_extension, at = True, at + 2
        elif mark == 0x2C and struct.unpack("<HHHH", read(at + 1, 8)) == (0, 0, width, height):
            return width, height
        else:
            # Browsers do not agree on one whose first frame is not as large as it says it is.
            return None
    return None


def webp_size(read):
    start = read(0, 30)
    if start[12:16] == b"VP8 " and start[23:26] == b"\x9d\x01\x2a":
        width, height = struct.unpack("<HH", start[26:30])
        return width & 0x3FFF, height & 0x3FFF
    if start[12:16] == b"VP8L" and start[20] == 0x2F:
        (sides,) = struct.unpack("<I", start[21:25])
        return (sides & 0x3FFF) + 1, (sides >> 14 & 0x3FFF) + 1
    # Browsers do not agree on turning one by its Exif.
    if start[12:16] == b"VP8X" and not start[20] & 0x08 and len(start) == 30:
        return tuple(int.from_bytes(side, "little") + 1 for side in (start[24:27], start[27:30]))
    return None


def image_size(data):
    """(width, height) an image is drawn at, by the few places of its base64 `data` that say so,
    the only ones decoded. None when they do not: a wrong size would be worse than none."""

    def read(start, length):
        part = base64.b64decode(data[start // 3 * 4 : (start + length + 2) // 3 * 4], validate=True)
        return part[start % 3 :][:length]

    size = None
    try:
        start = read(0, 16)
        if start == b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR":
            size = png_size(read)
        elif start[:3] == b"\xff\xd8\xff":
            size = jpeg_size(read)
        elif start[:6] in (b"GIF87a", b"GIF89a"):
            size = gif_size(read)
        elif start[:4] == b"RIFF" and start[8:12] == b"WEBP":
            size = webp_size(read)
    except (ValueError, KeyError, IndexError, struct.error):
        return None
    return size if size and all(0 < side <= MAX_IMAGE_SIDE for side in size) else None


def image_sizes(content):
    """The size of each image of a message, in the order `read_image` counts them; None for one
    that does not say."""
    sizes = []
    for block in content if isinstance(content, list) else []:
        if isinstance(block, dict) and block.get("type") == "image" and len(sizes) < MAX_IMAGE_INDEX:
            source = block.get("source")
            data = source.get("data") if isinstance(source, dict) else None
            sizes.append(image_size(data) if isinstance(data, str) else None)
    return sizes


def user_items(record):
    if not record.get("isSidechain") and not record.get("isMeta"):
        message = record.get("message")
        content = message.get("content") if isinstance(message, dict) else None
        if isinstance(content, list) and any(
            isinstance(block, dict)
            and block.get("type") == "text"
            and STOPPED_TEXT.fullmatch(str(block.get("text")))
            for block in content
        ):
            return [{"k": "stopped"}]
        if isinstance(content, str) and STOPPED_TEXT.fullmatch(content):
            return [{"k": "stopped"}]
    found = person_prompt(record)
    return [message_item(record, found, record["message"]["content"])] if found else []


def put_in_items(record):
    content = put_in_content(record)
    found = persons_words(written(content))
    return [message_item(record, found, content)] if found else []


def message_item(record, found, content):
    item = {"k": "user", "text": clean(without_paste_marks(found[0]), MAX_TEXT), "images": found[1]}
    if isinstance(record.get("uuid"), str):
        item["ref"] = record["uuid"]
    sizes = image_sizes(content)
    if any(sizes):
        # They let the view keep an image's room until its bytes are there.
        item["sizes"] = sizes
    return item


def handed_back(record):
    """A subagent's own report when it handed one back; the call's text then only points to it."""
    result = record.get("toolUseResult")
    if not isinstance(result, dict) or "handback" not in result:
        return None
    report = result.get("handbackReport")
    text = report.get("text") if isinstance(report, dict) else None
    return clean(text, MAX_OUTPUT) if isinstance(text, str) else ""


def told_of_task(record):
    """What Claude Code itself told Claude of a background task: in a message of its own when Claude
    had nothing to do, else put in among what Claude was working on."""
    kind = record.get("type")
    if kind == "user":
        told, words, field = record, record.get("message"), "content"
    elif kind == "attachment":
        told = words = record.get("attachment")
        field = "prompt"
    else:
        return None
    origin = told.get("origin") if isinstance(told, dict) else None
    if not isinstance(origin, dict) or origin.get("kind") != "task-notification":
        return None
    return words.get(field) if isinstance(words, dict) else None


def task_notification(record):
    """(the call that started it, or its task where the word names no call, what it says) when this
    record is a background task's last word."""
    content = told_of_task(record)
    if isinstance(content, list):
        content = "\n".join(
            block["text"]
            for block in content
            if isinstance(block, dict) and block.get("type") == "text" and isinstance(block.get("text"), str)
        )
    if not isinstance(content, str):
        return None
    head = content.split("<result>", 1)[0]
    named = NOTIFIED_TOOL.search(head) or NOTIFIED_TASK.search(head)
    status = NOTIFIED_STATUS.search(head)
    if not named or not status:
        return None
    summary = NOTIFIED_SUMMARY.search(head)
    result = NOTIFIED_RESULT.search(content)
    return named.group(1)[:100], {
        "status": status.group(1)[:40],
        "summary": clean(summary.group(1), MAX_TITLE * 10) if summary else "",
        "result": clean(result.group(1), MAX_OUTPUT) if result else None,
    }


def follows(parents, uuid, leaf):
    """Whether the conversation went on from its last message `leaf` to the record `uuid`, with no
    other message in between."""
    for _ in range(MAX_BETWEEN):
        if not isinstance(uuid, str):
            return False
        if uuid == leaf:
            return True
        uuid = parents.get(uuid)
    return False


def active_branch(parents, leaf):
    """The records on the conversation's current line: a rewind leaves others behind in the file."""
    branch = set()
    key = leaf
    while isinstance(key, str) and key not in branch:
        branch.add(key)
        key = parents.get(key)
    return branch


def read_session(folder, key):
    """The session as the view's items, oldest first, and whether any were left out."""
    parents, results, ended, agents, rows = {}, {}, {}, {}, []
    leaf = None
    is_partial = False
    with open_session(folder, key) as file:
        for record in read_records(file):
            if record is None:
                is_partial = True
                continue
            if record.get("isSidechain"):
                continue
            uuid = record.get("uuid")
            if isinstance(uuid, str):
                parents[uuid] = record.get("parentUuid") or record.get("logicalParentUuid")
            kind = record.get("type")
            notified = task_notification(record)
            if notified:
                ended[notified[0]] = notified[1]
            if kind == "user":
                message = record.get("message")
                content = message.get("content") if isinstance(message, dict) else None
                for block in content if isinstance(content, list) else []:
                    if isinstance(block, dict) and block.get("type") == "tool_result":
                        call = str(block.get("tool_use_id"))[:100]
                        report = handed_back(record)
                        results[call] = (
                            block.get("is_error") is True,
                            tool_output(block) if report is None else report,
                        )
                        agent = started_agent(record)
                        if agent:
                            agents[call] = agent
                items = user_items(record)
                message_id = None
            elif kind == "assistant":
                items = assistant_items(record)
                message = record.get("message")
                message_id = message.get("id") if isinstance(message, dict) else None
            else:
                items = put_in_items(record)
                message_id = None
                if not items:
                    continue
            if isinstance(uuid, str) and (kind != "attachment" or follows(parents, uuid, leaf)):
                leaf = uuid
            if items:
                rows.append((uuid, message_id, items))
    branch = active_branch(parents, leaf)
    # One reply's blocks can sit side by side in the file, so its id keeps all of them together.
    replies = {row[1] for row in rows if row[0] in branch and row[1]}
    items = [
        item
        for uuid, message_id, row in rows
        if leaf is None or uuid in branch or (message_id and message_id in replies)
        for item in row
    ]
    for item in items:
        if item["k"] == "tool":
            result = results.get(item["id"])
            if result:
                item["isError"], item["output"] = result
            else:
                item["isOpen"] = True
            word = ended.get(item["id"])
            moved = MOVED_CALL.match(item.get("output", ""))
            if not word and moved:
                word = ended.get(moved.group(1))
            if word:
                item["ended"] = {"status": word["status"], "summary": word["summary"]}
                if word["result"] is not None:
                    item["output"] = word["result"]
    add_agent_runs(folder, key, items, agents)
    return items, is_partial


def newest_within_limits(items):
    """What fits, counted from the end: the latest of a long conversation matters most."""
    kept, used = [], 0
    for item in reversed(items):
        cost = len(json.dumps(item, ensure_ascii=False))
        if len(kept) >= MAX_ITEMS or used + cost > MAX_ANSWER_CHARS:
            break
        kept.append((item, cost))
        used += cost
    kept.reverse()
    return kept, len(kept) < len(items)


def send_session(emit, request, items, is_partial):
    kept, was_cut = newest_within_limits(items)
    chunk, used, chunks = [], 0, 0
    for item, cost in kept:
        if chunk and used + cost > CHUNK_CHARS:
            emit({"type": "history_chunk", "requestId": request, "items": chunk})
            chunks += 1
            chunk, used = [], 0
        chunk.append(item)
        used += cost
    if chunk:
        emit({"type": "history_chunk", "requestId": request, "items": chunk})
        chunks += 1
    emit({"type": "history_end", "requestId": request, "chunks": chunks, "isPartial": is_partial or was_cut})


def read_image(folder, key, ref, index):
    """One image of one saved message: its kind and base64 data, checked before they go anywhere."""
    if not SESSION_ID.fullmatch(str(ref)) or not isinstance(index, int) or not 0 <= index < MAX_IMAGE_INDEX:
        raise ValueError("bad image request")
    mark = ref.encode()
    with open_session(folder, key) as file:
        while True:
            line = file.readline(MAX_RECORD)
            if not line:
                raise ValueError("no such image")
            if mark not in line:
                continue
            record = parse_record(line)
            if record and record.get("uuid") == ref and record.get("type") in ("user", "attachment"):
                break
    message = record.get("message")
    content = message.get("content") if isinstance(message, dict) else put_in_content(record)
    images = [block for block in content if isinstance(block, dict) and block.get("type") == "image"]
    source = images[index].get("source")
    kind = source.get("media_type")
    data = source.get("data")
    if source.get("type") != "base64" or kind not in SAVED_IMAGE_TYPES or not isinstance(data, str):
        raise ValueError("not an image this app shows")
    if not data or len(data) > MAX_IMAGE_CHARS or not BASE64.fullmatch(data):
        raise ValueError("unusable image data")
    return kind, data


def send_image(emit, request, kind, data):
    chunks = 0
    for start in range(0, len(data), CHUNK_CHARS):
        emit({"type": "history_image_chunk", "requestId": request, "data": data[start : start + CHUNK_CHARS]})
        chunks += 1
    emit({"type": "history_image_end", "requestId": request, "chunks": chunks, "mediaType": kind})


def answer_history(emit, command):
    request = command["requestId"]
    try:
        key = str(command.get("id", ""))
        if command["type"] == "list_sessions":
            sessions, is_partial = list_sessions(project_folder(os.getcwd()))
            emit({"type": "history_list", "requestId": request, "sessions": sessions, "isPartial": is_partial})
        elif command["type"] == "copy_session":
            answer_copy(emit, request, command)
        elif command["type"] == "read_title":
            title, is_custom = session_title(session_folder(key), key)
            emit({"type": "session_title", "requestId": request, "id": key, "title": title, "isCustom": is_custom})
        elif command["type"] == "read_image":
            kind, data = read_image(session_folder(key), key, command.get("ref"), command.get("index"))
            send_image(emit, request, kind, data)
        else:
            items, is_partial = read_session(session_folder(key), key)
            send_session(emit, request, items, is_partial)
    except (OSError, ValueError, TypeError, KeyError, IndexError, AttributeError, RecursionError, MemoryError):
        # Says nothing of paths or contents: the app shows its own words.
        emit({"type": "history_failed", "requestId": request})
    finally:
        history_slots.release()


def start_history(emit, command):
    """Answers on its own thread, so a long read never holds up a person's answer to a question."""
    request = command.get("requestId")
    if not isinstance(request, str) or not REQUEST_ID.fullmatch(request):
        return
    if not history_slots.acquire(blocking=False):
        emit({"type": "history_failed", "requestId": request})
        return
    threading.Thread(target=answer_history, args=(emit, command), daemon=True).start()
