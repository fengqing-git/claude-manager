"""Claude Manager's hook for a team-managed seat: one line per Claude Code hook event.

The line holds only the event's name, the session id, the name of the session's folder,
what kind of tool ran (never its input or output), the time and, in a session Claude Desktop
started, the address it is signed in with. Prompts, replies, tool inputs and outputs, paths and
transcripts are read past and dropped. Whatever happens, the hook prints nothing and exits 0
at once, so Claude Code is never held up or blocked.
"""

import json
import sys
import time

EVENTS = frozenset(
    (
        "SessionStart",
        "SessionEnd",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PermissionRequest",
        "Notification",
        "Stop",
        "StopFailure",
    )
)
TOOL_EVENTS = frozenset(("PreToolUse", "PostToolUse", "PostToolUseFailure"))
KINDS = {
    "Edit": "editing",
    "Write": "editing",
    "MultiEdit": "editing",
    "NotebookEdit": "editing",
    "Bash": "running",
    "BashOutput": "running",
    "KillShell": "running",
    "PowerShell": "running",
    "Monitor": "running",
    "Read": "reading",
    "Glob": "reading",
    "Grep": "reading",
    "LS": "reading",
    "WebFetch": "browsing",
    "WebSearch": "browsing",
    "Task": "delegating",
    "Agent": "delegating",
    "AskUserQuestion": "question",
    "ExitPlanMode": "question",
}
NOTIFICATIONS = {
    "permission_prompt": "permission",
    "idle_prompt": "idle",
    "elicitation_dialog": "question",
    "elicitation_url_dialog": "question",
}
SESSION_CHARACTERS = frozenset(
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.:"
)
FIELDS = ("hook_event_name", "session_id", "tool_name", "notification_type", "cwd")
HEAD_LIMIT = 1 << 20
CHUNK = 1 << 16
MAX_SESSION = 64
MAX_PROJECT = 128
MAX_LINE = 2048
MAX_FILE = 8 << 20
FOLDER = (".local", "state", "claude-manager")
NAME = "monitor-events.jsonl"
LOCK_TRIES = 20


def read_input(stream):
    """The first HEAD_LIMIT bytes, and whether there were more; the rest is drained."""
    head = bytearray()
    is_cut = False
    while True:
        chunk = stream.read(CHUNK)
        if not chunk:
            return bytes(head), is_cut
        room = HEAD_LIMIT - len(head)
        if room > 0:
            head += chunk[:room]
        if len(chunk) > room:
            is_cut = True


def fields_of(head, is_cut):
    """The few top-level fields this hook reads, from the event JSON."""
    if not is_cut:
        try:
            data = json.loads(head.decode("utf-8"))
        except ValueError:
            data = None
        if isinstance(data, dict):
            return {key: data.get(key) for key in FIELDS}
    # Too large to read whole (a big tool result): the fields come before the payload.
    import re

    found = {}
    for key in FIELDS:
        match = re.search(
            b'"' + key.encode() + rb'"\s*:\s*("(?:[^"\\]|\\.){0,4096}")', head
        )
        if match:
            try:
                found[key] = json.loads(match.group(1).decode("utf-8"))
            except ValueError:
                pass
    return found


def kind_of(event, fields):
    if event in TOOL_EVENTS or event == "PermissionRequest":
        tool = fields.get("tool_name")
        if not isinstance(tool, str):
            kind = "other"
        elif tool.startswith("mcp__"):
            kind = "browsing"
        else:
            kind = KINDS.get(tool, "other")
        if event == "PermissionRequest":
            return "question" if kind == "question" else "permission"
        return kind
    if event == "Notification":
        return NOTIFICATIONS.get(fields.get("notification_type"))
    return None


def is_session(value):
    return (
        isinstance(value, str)
        and 0 < len(value) <= MAX_SESSION
        and all(character in SESSION_CHARACTERS for character in value)
    )


def project_of(cwd, home):
    """The last component of the folder, or None for the home folder and the root."""
    if not isinstance(cwd, str) or not cwd.startswith("/"):
        return None
    path = os.path.normpath(cwd)
    if path == "/" or path == os.path.normpath(home):
        return None
    name = "".join(
        character for character in os.path.basename(path) if character.isprintable()
    )
    return name[:MAX_PROJECT] or None


def line_for(fields, home, now_ms, desktop=None):
    """The line to record, or None when the event is not one to report. `desktop` is the account
    the session works with, where that is not simply Claude Code's own."""
    event = fields.get("hook_event_name")
    if event not in EVENTS:
        return None
    session = fields.get("session_id")
    if not is_session(session):
        return None
    kind = kind_of(event, fields)
    if event == "Notification" and kind is None:
        return None
    record = {
        "v": 2,
        "event": event,
        "session": session,
        "project": project_of(fields.get("cwd"), home),
        "kind": kind,
        "at": int(now_ms),
        "desktop": desktop,
    }
    line = json.dumps(record, ensure_ascii=True, separators=(",", ":"))
    if len(line) > MAX_LINE:
        # Whose session it is matters more than the name of its folder.
        line = json.dumps({**record, "project": None}, ensure_ascii=True, separators=(",", ":"))
    return line + "\n"


def lock(descriptor):
    """Waits briefly for the follower, which holds the lock only while it empties the file."""
    import fcntl

    for _ in range(LOCK_TRIES):
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return
        except OSError:
            time.sleep(0.005)


def append(home, line):
    folder = os.path.join(home, *FOLDER)
    os.makedirs(folder, mode=0o700, exist_ok=True)
    flags = os.O_WRONLY | os.O_APPEND | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC
    descriptor = os.open(os.path.join(folder, NAME), flags, 0o600)
    try:
        lock(descriptor)
        data = line.encode("ascii")
        if os.fstat(descriptor).st_size + len(data) <= MAX_FILE:
            os.write(descriptor, data)
    finally:
        os.close(descriptor)


def run(head, is_cut, home, now_ms, desktop=None):
    line = line_for(fields_of(head, is_cut), home, now_ms, desktop)
    if line is not None:
        append(home, line)


def main():
    try:
        head, is_cut = read_input(sys.stdin.buffer)
        import pwd

        home = pwd.getpwuid(os.getuid()).pw_dir
        run(head, is_cut, home, time.time() * 1000, session_account(os.environ, home))
    except BaseException:
        pass


if __name__ == "__main__":
    main()
    os._exit(0)
