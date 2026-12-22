"""Says what Claude Desktop made of a conversation handed to it (claude://resume).

`mark` prints where each of Claude Desktop's logs ends now. `wait <id> <mark> <seconds>` reads
what they gained since until it says how it went with conversation <id>, and prints that as one
JSON line; nothing when the time is up. Claude Desktop keeps its folder in ~/.config/Claude, or
in ~/.config/Claude-3p when no Claude account is signed in to it. Only its own words about
taking up a conversation are looked for, and nothing else of a log is ever printed.
"""

import glob
import json
import os
import re
import stat
import sys
import time

LOGS = "~/.config/Claude*/logs/main.log"
MAX_LOGS = 8
MAX_READ = 4 * 1024 * 1024
PAUSE_S = 0.25
SESSION = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
# One line, or several when the object is long.
FAILED = re.compile(r"Failed to import CLI session (\{[^{}]{0,800}\})")
WORD = r"\b%s: '(\w{1,40})'"


def logs():
    return sorted(glob.glob(os.path.expanduser(LOGS)))[:MAX_LOGS]


def mark():
    ends = {}
    for path in logs():
        try:
            state = os.stat(path)
        except OSError:
            continue
        ends[path] = [state.st_ino, state.st_size]
    return ends


def gained(path, end):
    """What the log holds after `end`; all of it when it is a new one."""
    try:
        # Opening a pipe would wait for whoever writes to it.
        with open(os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC), "rb") as log:
            state = os.fstat(log.fileno())
            if not stat.S_ISREG(state.st_mode):
                return ""
            is_same = end is not None and end[0] == state.st_ino and end[1] <= state.st_size
            start = end[1] if is_same else 0
            log.seek(max(start, state.st_size - MAX_READ))
            return log.read(MAX_READ).decode("utf-8", "replace")
    except OSError:
        return ""


def word(name, text):
    found = re.search(WORD % name, text)
    return found.group(1) if found else None


def said(text, session):
    """How it went with the conversation, as far as `text` says."""
    if re.search(f"Imported CLI session {session} as ", text) or re.search(
        f"CLI session {session} already (?:imported as|belongs to) ", text
    ):
        return {"outcome": "opened"}
    for found in FAILED.finditer(text):
        if session in found.group(1):
            return {
                "outcome": "failed",
                "category": word("category", found.group(1)),
                "error": word("error", found.group(1)),
            }
    # These name no conversation; only the one handed over was asked for since the mark.
    if "[claude://resume] the take-over was declined" in text:
        return {"outcome": "declined"}
    if "Resume deep link: session manager load failed" in text:
        return {"outcome": "failed"}
    if "claudeURLHandler: dropping deep link (" in text:
        return {"outcome": "failed"}
    return None


def wait(session, ends, seconds):
    until = time.monotonic() + seconds
    while True:
        for path in logs():
            answer = said(gained(path, ends.get(path)), session)
            if answer:
                return answer
        if time.monotonic() >= until:
            return None
        time.sleep(PAUSE_S)


def main(arguments):
    if arguments == ["mark"]:
        print(json.dumps(mark(), separators=(",", ":")))
        return
    if len(arguments) != 4 or arguments[0] != "wait" or not SESSION.fullmatch(arguments[1]):
        sys.exit("usage")
    answer = wait(arguments[1], json.loads(arguments[2]), float(arguments[3]))
    if answer:
        print(json.dumps(answer, separators=(",", ":")))


if __name__ == "__main__":
    main(sys.argv[1:])
