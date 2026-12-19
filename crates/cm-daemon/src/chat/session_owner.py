"""Whom Claude Code runs as in one of its places in this Linux, as it tells conversations apart:
the claude.ai account and organization its config names (`oauthAccount`), while a sign-in of its
own is stored there and nothing set for the whole Linux comes before it.

Run as the user: own|second. Prints `{"account": …, "organization": …}`, or `{}` when that cannot
be told. No token is ever printed.
"""

import json
import os
import stat
import sys

MAX_CONFIG = 32 << 20
MAX_CREDENTIALS = 65536
MAX_ID = 64
SECOND = ".claude-desktop"
# Claude Code works with these instead of the sign-in it stores.
BEFORE = (
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
)


def document_of(path, most):
    """The JSON object a regular file of this user holds; None for anything else."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
    except OSError:
        return None
    with open(descriptor, "rb") as source:
        info = os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_size > most:
            return None
        try:
            found = json.loads(source.read(most + 1).decode("utf-8"))
        except Exception:
            return None
    return found if isinstance(found, dict) else None


def files(place, home, environment):
    """The config and the credentials of `place`."""
    if place == "second":
        folder = os.path.join(home, SECOND)
        return os.path.join(folder, ".claude.json"), os.path.join(folder, ".credentials.json")
    own = environment.get("CLAUDE_CONFIG_DIR", "")
    if own.startswith("/"):
        return os.path.join(own, ".claude.json"), os.path.join(own, ".credentials.json")
    return os.path.join(home, ".claude.json"), os.path.join(home, ".claude", ".credentials.json")


def is_stored(credentials):
    """A sign-in of Claude Code's own that has not ended."""
    login = (document_of(credentials, MAX_CREDENTIALS) or {}).get("claudeAiOauth")
    if not isinstance(login, dict):
        return False
    ended = login.get("loginEnded")
    if ended is True or (isinstance(ended, str) and ended != ""):
        return False
    tokens = (login.get("accessToken"), login.get("refreshToken"))
    return any(isinstance(token, str) and token != "" for token in tokens)


def login(place, home, environment):
    if any(environment.get(name) for name in BEFORE):
        return {}
    config, credentials = files(place, home, environment)
    if not is_stored(credentials):
        return {}
    account = (document_of(config, MAX_CONFIG) or {}).get("oauthAccount")
    if not isinstance(account, dict):
        return {}
    found = {"account": account.get("accountUuid"), "organization": account.get("organizationUuid")}
    if not all(isinstance(value, str) and 0 < len(value) <= MAX_ID for value in found.values()):
        return {}
    return found


def main():
    home = os.path.expanduser("~")
    try:
        found = login(sys.argv[1], home, os.environ)
    except Exception:
        found = {}
    sys.stdout.write(json.dumps(found) + "\n")


main()
