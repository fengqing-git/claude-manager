"""Whom Claude Code runs as in one of its places in this Linux, as it tells conversations apart: a
gateway's token, an API key the person lets it work with, or the program that gives it one, by the
name of where it has it from; else the claude.ai account and organization its config names
(`oauthAccount`), while a sign-in of its own is stored there. Neither while something Claude Code
puts before it is set, for the whole Linux or in the user's settings.

Run as the user: own|second. Prints `{"key": "ANTHROPIC_AUTH_TOKEN"}` (or `ANTHROPIC_API_KEY`, or
`apiKeyHelper`), `{"account": …, "organization": …}`, or `{}` when that cannot be told. No key or
token is ever printed, nor a part of one.
"""

import json
import os
import stat
import sys

MAX_CONFIG = 32 << 20
MAX_CREDENTIALS = 65536
MAX_ID = 64
SECOND = ".claude-desktop"
TOKEN = "ANTHROPIC_AUTH_TOKEN"
KEY = "ANTHROPIC_API_KEY"
HELPER = "apiKeyHelper"
# How much of a key's end Claude Code keeps, with what the person answered about it.
KEY_END = 20
# The names of switches, and what turns one on for Claude Code, in whichever case.
SWITCH = "CLAUDE_CODE_USE_"
ON = ("1", "true", "yes", "on")
# Claude Code works with these instead of a token or a key.
CLOUDS = (
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_VERTEX",
)
PROFILES = ("ANTHROPIC_PROFILE", "ANTHROPIC_FEDERATION_RULE_ID")
# After a key, but still instead of the sign-in it stores.
BEFORE_SIGN_IN = ("CLAUDE_CODE_OAUTH_TOKEN", *PROFILES)


def document_of(path, most, encoding="utf-8"):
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
            found = json.loads(source.read(most + 1).decode(encoding))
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


def settings_of(home, environment):
    """The user's settings, which both places share; None when they are there but unreadable."""
    own = environment.get("CLAUDE_CONFIG_DIR", "")
    folder = own if own.startswith("/") else os.path.join(home, ".claude")
    # The user may keep the file elsewhere, behind a link.
    path = os.path.realpath(os.path.join(folder, "settings.json"))
    # Claude Code takes one that starts with a byte order mark.
    return document_of(path, MAX_CONFIG, "utf-8-sig") if os.path.exists(path) else {}


def is_approved(key, config):
    """What the person answered when Claude Code asked whether to work with `key`; None before."""
    answers = config.get("customApiKeyResponses")
    if isinstance(answers, dict):
        for answer in ("approved", "rejected"):
            ends = answers.get(answer)
            if isinstance(ends, list) and key[-KEY_END:] in ends:
                return answer == "approved"
    return None


def is_set(name, value):
    """Whether Claude Code works with `value` as what `name` is set to."""
    if not isinstance(value, str):
        return False
    value = value.strip()
    return value.lower() in ON if name.startswith(SWITCH) else value != ""


def as_text(value):
    """What Claude Code makes of a value in the `env` of its settings: 1 is as good as "1"."""
    return value if isinstance(value, str) else json.dumps(value)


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


def signed_in(config, credentials):
    if not is_stored(credentials):
        return {}
    account = config.get("oauthAccount")
    if not isinstance(account, dict):
        return {}
    found = {"account": account.get("accountUuid"), "organization": account.get("organizationUuid")}
    if not all(isinstance(value, str) and 0 < len(value) <= MAX_ID for value in found.values()):
        return {}
    return found


def runs_as(place, home, environment):
    settings = settings_of(home, environment)
    if settings is None:
        return {}
    # What the settings set takes the place of what Claude Code is started with.
    overrides = settings.get("env")
    overrides = overrides if isinstance(overrides, dict) else {}
    variables = {**environment, **{name: as_text(value) for name, value in overrides.items()}}

    def has(*names):
        return any(is_set(name, variables.get(name)) for name in names)

    if has(*CLOUDS):
        return {}
    if has(TOKEN):
        return {"key": TOKEN}
    config, credentials = files(place, home, environment)
    config = document_of(config, MAX_CONFIG) or {}
    if has(KEY):
        answer = is_approved(variables[KEY].strip(), config)
        if answer is None:
            return {}
        if answer:
            return {"key": KEY}
    has_helper = is_set(HELPER, settings.get(HELPER))
    if has_helper and not has(*PROFILES):
        return {"key": HELPER}
    if has_helper or has(*BEFORE_SIGN_IN):
        return {}
    return signed_in(config, credentials)


def main():
    home = os.path.expanduser("~")
    try:
        found = runs_as(sys.argv[1], home, os.environ)
    except Exception:
        found = {}
    sys.stdout.write(json.dumps(found) + "\n")


main()
