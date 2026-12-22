"""Says when the account Claude Desktop may be signed in with changes, while it is open: the
hook's records (`account_hook.py`), and the account Claude Code names in `.claude.json`, where it
copies Claude Desktop's when nobody signed in there (the only sign where an organization's
settings keep the hook from running).

Prints a `C` at first and after every change, nothing of what the files hold, and a `K` every
few seconds so a closed channel is noticed.
"""

import json
import os
import sys
import time

POLL_SECONDS = 1
KEEPALIVE_SECONDS = 10
RUN_SECONDS = 50 * 60
MAX_CLAUDE_JSON = 32 << 20
FOLDER = (".local", "state", "claude-manager")
RECORDS = ("desktop-account.json", "desktop-api.json")


def stamp(path):
    try:
        info = os.lstat(path)
    except OSError:
        return None
    return (info.st_ino, info.st_mtime_ns, info.st_size)


def named(path, before):
    """Who `.claude.json` names, None for nobody; `before` while it cannot be read."""
    try:
        with open(path, encoding="utf-8") as source:
            text = source.read(MAX_CLAUDE_JSON + 1)
        account = json.loads(text).get("oauthAccount")
        return account.get("emailAddress") if isinstance(account, dict) else None
    except FileNotFoundError:
        return None
    except Exception:
        return before


class Watch:
    def __init__(self, records, claude_json):
        self.records = records
        self.claude_json = claude_json
        self.seen = None

    def look(self):
        """Whether anything changed since the last look."""
        before, file = self.seen, stamp(self.claude_json)
        name = before[2] if before else None
        if before is None or before[1] != file:
            name = named(self.claude_json, name)
        self.seen = ([stamp(record) for record in self.records], file, name)
        return before is None or (before[0], before[2]) != (self.seen[0], name)


def run(watch, output, seconds):
    deadline = time.monotonic() + seconds
    said = 0.0
    while time.monotonic() < deadline:
        mark = "C\n" if watch.look() else None
        if mark is None and time.monotonic() - said >= KEEPALIVE_SECONDS:
            mark = "K\n"
        if mark is not None:
            output.write(mark)
            output.flush()
            said = time.monotonic()
        time.sleep(POLL_SECONDS)


def main():
    import pwd

    home = pwd.getpwuid(os.getuid()).pw_dir
    config = os.environ.get("CLAUDE_CONFIG_DIR", "")
    folder = config if config.startswith("/") else home
    records = [os.path.join(home, *FOLDER, name) for name in RECORDS]
    watch = Watch(records, os.path.join(folder, ".claude.json"))
    try:
        run(watch, sys.stdout, RUN_SECONDS)
    except BrokenPipeError:
        os._exit(0)


if __name__ == "__main__":
    main()
