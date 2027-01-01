"""The person's API key, kept out of what goes to the app.

Sent after wire.py, ahead of trust.py, as one program. agy hands its environment to every command it
runs, so a model that says `env` has the key in what it was told. Every line of agy's goes through
here before anybody else sees it. One that is told in pieces, a few letters at a time, is not found.
"""

import contextlib
import json
import os
import re
import time

KEY_FILE = "/var/lib/cm/agy/key"
HIDDEN = "•••"
# Anything shorter is no key, and would be found in every other word.
SHORTEST_KEY = 8
# A key may be saved while a conversation goes on.
KEY_LOOK_S = 5
# One that was replaced or taken away since stands in what agy tells of the past. Nobody has it any
# more to look for, so it is known by the variable's name before it, or as one of Google's. What
# could begin another command stays: the person is shown the commands they are to allow here.
SIGNS = (b"GEMINI_API_KEY", b"AIza", b"AQ.")
EARLIER = (
    r"""(GEMINI_API_KEY(?:=\\*["']?|\\*["']?\s*:\s*\\*["']?))(?:[0-9A-Za-z._~+/=!:@%,#^*?-]|\$(?![({]))+"""
    r"""|(?<![0-9A-Za-z_+/-])(?:AIza|AQ\.)[0-9A-Za-z_-]{30,}(?![0-9A-Za-z_+/=-])"""
)
EARLIER_WORDS, EARLIER = re.compile(EARLIER), re.compile(EARLIER.encode())
BESIDE = r"\g<1>" + HIDDEN
# What agy and the app know a thing by goes through as it is.
KNOWN_BY = {"id", "sessionId", "messageId", "toolCallId", "jsonrpc", "method", "sessionUpdate", "type", "status"}


def written_forms(key):
    """How a line of JSON may have it: agy writes a few characters as Go does."""
    plain = json.dumps(key, ensure_ascii=False)[1:-1]
    escaped = plain.replace("&", "\\u0026").replace("<", "\\u003c").replace(">", "\\u003e")
    return {form.encode() for form in (key, plain, escaped, json.dumps(key)[1:-1])}


class Masks:
    def __init__(self, path=KEY_FILE, clock=time.monotonic):
        self.path, self.clock = path, clock
        self.keys, self.forms, self.seen, self.looked_at = [], set(), None, None

    def look(self):
        """Takes the key that is kept now beside those there were: the program may still have one."""
        now = self.clock()
        if self.looked_at is not None and now - self.looked_at < KEY_LOOK_S:
            return
        self.looked_at = now
        with contextlib.suppress(OSError, ValueError):
            info = os.stat(self.path)
            seen = (info.st_ino, info.st_mtime_ns, info.st_size)
            if seen == self.seen:
                return
            with open(self.path, encoding="utf-8") as file:
                keys = [line[len("key=") :].strip() for line in file if line.startswith("key=")]
            self.seen = seen
            for key in keys:
                if len(key) >= SHORTEST_KEY:
                    # The longest first: one may begin with another.
                    self.keys = sorted({*self.keys, key}, key=len, reverse=True)
                    self.forms |= written_forms(key)

    def hide(self, line):
        """`line` without the key. The person's own words stay as they are: agy tells them again
        when a conversation is opened, and the app knows them by that."""
        self.look()
        found = [form for form in self.forms if form in line]
        if not found and not any(sign in line for sign in SIGNS):
            return line
        message = parsed(line)
        if message is not None and is_persons(message):
            return line
        if message is not None:
            with contextlib.suppress(RecursionError):
                hidden = self.hidden(message)
                return line if hidden == message else json.dumps(hidden).encode()
        for form in sorted(found, key=len, reverse=True):
            line = line.replace(form, HIDDEN.encode())
        return EARLIER.sub(BESIDE.encode(), line)

    def hidden(self, value, name=None):
        """Only words are changed: neither a number nor what a thing is called or known by."""
        if isinstance(value, dict):
            return {name: self.hidden(one, name) for name, one in value.items()}
        if isinstance(value, list):
            return [self.hidden(one, name) for one in value]
        if not isinstance(value, str) or name in KNOWN_BY:
            return value
        for key in self.keys:
            value = value.replace(key, HIDDEN)
        return EARLIER_WORDS.sub(BESIDE, value)


def is_persons(message):
    params = message.get("params")
    update = params.get("update") if isinstance(params, dict) else None
    return isinstance(update, dict) and update.get("sessionUpdate") == "user_message_chunk"
