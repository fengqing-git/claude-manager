# A new session from part of an old one, for going back to a message (rewind) or taking the
# conversation elsewhere from it (fork). Sent with history.py, worktrees.py and bridge.py as one program.
#
# The CLI has no way to do this in an interactive session (its `--resume-session-at` only works
# with `--print`), so this leans on the session file's own shape, as CLI 2.1.318 writes it: one
# JSON record per line, the conversation chained by `parentUuid`, and a `last-prompt` record whose
# `leafUuid` names where a resume picks the conversation up. A copy is cut after the row the new
# session should continue from, and that row is named as the head. The old file is only read.

import json
import os
import shutil
import stat
import uuid

COPY_MODES = ("before", "all")
MAX_LINKED_BACKUPS = 10000


def copied_line(line, old, new):
    """The line with its session id swapped, byte for byte otherwise, as the CLI wrote it."""
    return line.replace(b'"sessionId":"' + old.encode() + b'"', b'"sessionId":"' + new.encode() + b'"')


def find_prompt(folder, key, at):
    """The person's prompt `at`: its text as they wrote it and images, and the row it follows."""
    with open_session(folder, key) as file:
        if os.fstat(file.fileno()).st_size > MAX_SESSION_BYTES:
            raise ValueError("session too long to copy")
        for record in read_records(file):
            if record is None or record.get("uuid") != at:
                continue
            found = person_prompt(record)
            if not found:
                raise ValueError("not something a person wrote")
            parent = record.get("parentUuid")
            text = without_paste_marks(found[0])
            return text, found[1], parent if isinstance(parent, str) and parent else None
    raise ValueError("no such message")


def write_copy(folder, key, until, new_id):
    """Copies rows up to and including `until` (all of them when None) into a new session file."""
    path = os.path.join(folder, f"{new_id}.jsonl")
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    reached = until is None
    last_prompt = ""
    try:
        with open_session(folder, key) as source, os.fdopen(descriptor, "wb") as sink:
            while True:
                line = source.readline(MAX_RECORD)
                # A line the CLI is still writing has no end yet; it is not part of the copy.
                if not line or not line.endswith(b"\n"):
                    break
                record = parse_record(line)
                if record is None:
                    continue
                if until is not None and record.get("type") == "last-prompt":
                    continue
                sink.write(copied_line(line, key, new_id))
                found = person_prompt(record)
                if found:
                    last_prompt = one_line(without_paste_marks(found[0]), MAX_TITLE)
                if until is not None and record.get("uuid") == until:
                    reached = True
                    break
            if not reached:
                raise ValueError("the message is not in the file")
            if until is not None:
                head = {"type": "last-prompt", "lastPrompt": last_prompt, "leafUuid": until, "sessionId": new_id}
                sink.write((json.dumps(head, ensure_ascii=False, separators=(",", ":")) + "\n").encode())
    except BaseException:
        os.unlink(path)
        raise
    return path


def link_backups(old, new):
    """The CLI keeps file checkpoints per session; the copy shares them so its /rewind still works."""
    root = os.path.join(config_home(), "file-history")
    source = os.path.join(root, old)
    if not os.path.isdir(source) or os.path.islink(source):
        return
    target = os.path.join(root, new)
    os.makedirs(target, mode=0o700, exist_ok=False)
    for count, name in enumerate(sorted(os.listdir(source))):
        if count >= MAX_LINKED_BACKUPS:
            break
        origin = os.path.join(source, name)
        if not stat.S_ISREG(os.lstat(origin).st_mode):
            continue
        try:
            os.link(origin, os.path.join(target, name))
        except OSError:
            shutil.copyfile(origin, os.path.join(target, name), follow_symlinks=False)


def copy_session(folder, key, at, mode):
    """A new session: everything before the prompt `at` ("before"), or the whole of it ("all").

    Answers the new id, or None when nothing comes before the prompt, and the prompt itself.
    """
    if not SESSION_ID.fullmatch(key) or mode not in COPY_MODES:
        raise ValueError("bad copy request")
    text, images, until = "", 0, None
    if mode == "before":
        if not isinstance(at, str) or not SESSION_ID.fullmatch(at):
            raise ValueError("bad message id")
        text, images, until = find_prompt(folder, key, at)
        if until is None:
            return None, text, images
    new_id = str(uuid.uuid4())
    write_copy(folder, key, until, new_id)
    try:
        link_backups(key, new_id)
    except OSError:
        # The conversation is what matters; without these only the terminal's /rewind of files suffers.
        pass
    return new_id, text, images


def answer_copy(emit, request, command):
    key = str(command.get("id", ""))
    # A worktree's session is copied where it is, so resuming the copy returns to the worktree.
    new_id, text, images = copy_session(session_folder(key), key, command.get("at"), command.get("mode"))
    emit({"type": "session_copied", "requestId": request, "id": new_id, "prompt": clean(text, MAX_TEXT), "images": images})
