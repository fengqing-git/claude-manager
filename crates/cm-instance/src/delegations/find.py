"""Finds which Claude Code conversation handed out each of the tasks asked about: the session
whose transcript holds the `mcp__team__delegate` call whose answer names the task (in Claude
Desktop's Code tab, which has the tools from Claude Manager's plugin,
`mcp__plugin_cm-desktop_team__delegate`). Standard
input is `<since ms>` on the first line, then one task id a line. Main transcripts are
`<project>/<id>.jsonl`; a subagent's are `<project>/<id>/subagents/*.jsonl`, and belong to the
session `<id>`. Only transcripts changed at or after `since` are read, newest first, within a
time budget. A conversation forked from another copies its earlier lines, so when several
sessions hold the same answer the one whose transcript starts earliest is taken, and the task
is marked ambiguous, and one handed out through the plugin's name is marked desktop. One JSON
line per task found, then {"done": true, "partial": ...}. It only
reads, and follows no link.
"""

import json
import os
import re
import stat
import sys
import time

SESSION = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
JOB = re.compile(r"t[a-z0-9]{4}")
TIMESTAMP = re.compile(rb'"timestamp"\s*:\s*"([^"\\]{1,64})"')
DELEGATE = "mcp__team__delegate"
DESKTOP_DELEGATE = "mcp__plugin_cm-desktop_team__delegate"
DELEGATES = (DELEGATE, DESKTOP_DELEGATE)
MAX_JOBS = 64
MAX_INPUT = 4096
MAX_FOLDERS = 10000
MAX_ENTRIES = 10000
MAX_FILES = 10000
MAX_LINE = 4 * 1024 * 1024
MAX_SCAN = 64 * 1024
MAX_STARTS = 16
BUDGET_S = 8


def config_home():
    return os.environ.get("CLAUDE_CONFIG_DIR") or os.path.join(os.path.expanduser("~"), ".claude")


def asked():
    lines = sys.stdin.read(MAX_INPUT).splitlines()
    try:
        since = int(lines[0])
    except (IndexError, ValueError):
        since = 0
    jobs = []
    for line in lines[1:]:
        job = line.strip()
        if JOB.fullmatch(job) and job not in jobs:
            jobs.append(job)
    return since, jobs[:MAX_JOBS]


def entries(folder):
    with os.scandir(folder) as found:
        return [entry for _, entry in zip(range(MAX_ENTRIES), found)]


def changed_since(entry, since):
    """The file's mtime in ms when it is a plain file changed at or after `since`, else None."""
    try:
        if not entry.is_file(follow_symlinks=False):
            return None
        mtime = int(entry.stat(follow_symlinks=False).st_mtime * 1000)
    except OSError:
        return None
    return mtime if mtime >= since else None


def transcripts(root, since):
    """(mtime, path, session) of each transcript changed since `since`, newest first; whether
    some were left out."""
    try:
        folders = entries(root)
    except FileNotFoundError:
        return [], False
    found, is_partial = [], False
    for folder in folders[:MAX_FOLDERS]:
        try:
            if not folder.is_dir(follow_symlinks=False):
                continue
            files = entries(folder.path)
        except OSError:
            is_partial = True
            continue
        for entry in files:
            name = entry.name
            if name.endswith(".jsonl") and SESSION.fullmatch(name[:-6]):
                mtime = changed_since(entry, since)
                if mtime is not None:
                    found.append((mtime, entry.path, name[:-6].lower()))
                continue
            if not SESSION.fullmatch(name):
                continue
            try:
                if not entry.is_dir(follow_symlinks=False):
                    continue
                subagents = os.path.join(entry.path, "subagents")
                if os.path.islink(subagents) or not os.path.isdir(subagents):
                    continue
                agents = entries(subagents)
            except OSError:
                is_partial = True
                continue
            for agent in agents:
                if agent.name.endswith(".jsonl"):
                    mtime = changed_since(agent, since)
                    if mtime is not None:
                        found.append((mtime, agent.path, name.lower()))
    found.sort(reverse=True)
    if len(found) > MAX_FILES:
        is_partial = True
    return found[:MAX_FILES], is_partial


def parse_record(line):
    try:
        record = json.loads(line)
    except (ValueError, RecursionError):
        return None
    return record if isinstance(record, dict) else None


def blocks(record):
    message = record.get("message")
    content = message.get("content") if isinstance(message, dict) else None
    return [block for block in content if isinstance(block, dict)] if isinstance(content, list) else []


def matching_brace(text, start):
    depth, in_string, index = 0, False, start
    while index < len(text):
        character = text[index]
        if in_string:
            if character == "\\":
                index += 1
            elif character == '"':
                in_string = False
        elif character == '"':
            in_string = True
        elif character == "{":
            depth += 1
        elif character == "}":
            depth -= 1
            if depth == 0:
                return index
        index += 1
    return -1


def first_object(text):
    """The first JSON object in a tool's text, which may carry words around it."""
    text = text[:MAX_SCAN]
    start = text.find("{")
    for _ in range(MAX_STARTS):
        if start < 0:
            return None
        end = matching_brace(text, start)
        begin, start = start, text.find("{", start + 1)
        if end < 0:
            continue
        try:
            value = json.loads(text[begin : end + 1])
        except (ValueError, RecursionError):
            continue
        if isinstance(value, dict):
            return value
    return None


def answer_text(block):
    content = block.get("content")
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(
            part["text"]
            for part in content
            if isinstance(part, dict) and part.get("type") == "text" and isinstance(part.get("text"), str)
        )
    return ""


def answered_job(block):
    """The task a delegate call's answer names, if any."""
    answer = first_object(answer_text(block))
    if answer is not None and isinstance(answer.get("text"), str) and "job" not in answer and "error" not in answer:
        answer = first_object(answer["text"]) or answer
    job = answer.get("job") if answer is not None else None
    return job if isinstance(job, str) else None


def lines(file):
    """Each line of the file, but none longer than MAX_LINE: a longer one is skipped whole."""
    while True:
        line = file.readline(MAX_LINE + 1)
        if not line:
            return
        if len(line) > MAX_LINE and not line.endswith(b"\n"):
            while True:
                rest = file.readline(MAX_LINE)
                if not rest or rest.endswith(b"\n"):
                    break
            continue
        yield line


def scan(path, jobs, deadline):
    """The asked tasks this transcript handed out (each with whether Claude Desktop's Code tab
    handed it out), its earliest timestamp, and whether it was read to its end."""
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    # tool_use id -> whether the call was Claude Desktop's; job -> the same, for the answer
    found, delegates, earliest = {}, {}, None
    markers = [job.encode() for job in jobs]
    with os.fdopen(descriptor, "rb") as file:
        if not stat.S_ISREG(os.fstat(file.fileno()).st_mode):
            raise ValueError("not a transcript")
        for line in lines(file):
            if time.monotonic() > deadline:
                return found, earliest, False
            stamp = TIMESTAMP.search(line)
            if stamp is not None:
                value = stamp.group(1).decode("utf-8", "replace")
                if earliest is None or value < earliest:
                    earliest = value
            is_call = b'"tool_use"' in line and any(name.encode() in line for name in DELEGATES)
            is_answer = bool(delegates) and b"tool_result" in line and any(marker in line for marker in markers)
            if not (is_call or is_answer):
                continue
            record = parse_record(line)
            if record is None:
                continue
            for block in blocks(record):
                kind = block.get("type")
                if kind == "tool_use" and block.get("name") in DELEGATES and isinstance(block.get("id"), str):
                    delegates[block["id"]] = block["name"] == DESKTOP_DELEGATE
                elif kind == "tool_result" and block.get("tool_use_id") in delegates:
                    job = answered_job(block)
                    if job in jobs:
                        found[job] = found.get(job, False) or delegates[block["tool_use_id"]]
    return found, earliest, True


def main():
    since, jobs = asked()
    listed, is_partial = transcripts(os.path.join(config_home(), "projects"), since) if jobs else ([], False)
    deadline = time.monotonic() + BUDGET_S
    # job -> session -> the earliest timestamp of that session's transcripts holding the answer
    candidates = {}
    # (job, session) -> whether Claude Desktop's Code tab handed it out there
    desktop = {}
    for _, path, session in listed:
        if time.monotonic() > deadline:
            is_partial = True
            break
        try:
            found, earliest, is_whole = scan(path, jobs, deadline)
        except (OSError, ValueError, RecursionError, MemoryError):
            continue
        is_partial = is_partial or not is_whole
        for job, is_desktop in found.items():
            desktop[(job, session)] = desktop.get((job, session), False) or is_desktop
            sessions = candidates.setdefault(job, {})
            known = sessions.get(session, "")
            if session not in sessions or (earliest is not None and (not known or earliest < known)):
                sessions[session] = earliest or ""
    for job in jobs:
        sessions = candidates.get(job)
        if not sessions:
            continue
        # A transcript without any timestamp goes last.
        session = min(sessions, key=lambda key: (sessions[key] == "", sessions[key], key))
        line = {"job": job, "session": session, "ambiguous": len(sessions) > 1}
        if desktop.get((job, session)):
            line["desktop"] = True
        sys.stdout.write(json.dumps(line, separators=(",", ":")) + "\n")
    sys.stdout.write(json.dumps({"done": True, "partial": is_partial}, separators=(",", ":")) + "\n")


main()
