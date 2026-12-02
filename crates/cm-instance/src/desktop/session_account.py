import os

MAX_EMAIL = 254
# Claude Code's second place, for Claude Desktop's account (docs/engines.md).
SECOND_PLACE = ".claude-desktop"
MAX_CONFIG = 8 << 20
# Nobody's: listed nowhere, so a session that cannot be told is never the account's own.
UNKNOWN = "unknown@claude-desktop.invalid"


def is_address(email):
    if not 0 < len(os.fsencode(email)) <= MAX_EMAIL or "@" not in email:
        return False
    return all(character.isprintable() and character != " " for character in email)


def session_desktop(environment):
    """The address the Claude Desktop that started this Claude Code says it is signed in with;
    None in any other session, and where it names none or nothing like one."""
    if environment.get("CLAUDE_CODE_ENTRYPOINT") != "claude-desktop":
        return None
    email = environment.get("CLAUDE_CODE_USER_EMAIL", "")
    return email if is_address(email) else None


def session_place(environment, home):
    """The address of a session that works with the sign-in in Claude Code's second place; None in
    any other session."""
    if environment.get("CLAUDE_CONFIG_DIR", "") != os.path.join(home, SECOND_PLACE):
        return None
    import json
    import stat

    try:
        flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
        path = os.path.join(home, SECOND_PLACE, ".claude.json")
        with open(os.open(path, flags), "rb") as source:
            info = os.fstat(source.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_CONFIG:
                return UNKNOWN
            email = json.loads(source.read())["oauthAccount"]["emailAddress"]
        return email if is_address(email) else UNKNOWN
    except Exception:
        return UNKNOWN


def session_account(environment, home):
    """Whose session it is where it is not simply Claude Code's own; None where it is."""
    return session_desktop(environment) or session_place(environment, home)


