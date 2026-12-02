MAX_CLAUDE_JSON = 32 << 20
SECOND = ".claude-desktop"
RECORD = (".local", "state", "claude-manager", "desktop-account.json")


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


def named(config):
    account = (document_of(config, MAX_CLAUDE_JSON) or {}).get("oauthAccount")
    email = account.get("emailAddress") if isinstance(account, dict) else None
    return email if isinstance(email, str) and 0 < len(email) <= MAX_EMAIL else None


def has_ended(credentials):
    login = (document_of(credentials, MAX_CREDENTIALS) or {}).get("claudeAiOauth")
    if not isinstance(login, dict):
        return False
    ended = login.get("loginEnded")
    if ended is True or (isinstance(ended, str) and ended != ""):
        return True
    access = login.get("accessToken")
    return login.get("refreshToken") == "" and not (isinstance(access, str) and access != "")


def place(login, config, credentials):
    found = {"login": login or "none", "ended": login == "stored" and has_ended(credentials)}
    email = named(config)
    return found if email is None else {**found, "email": email}


def sign_ins(home, environment):
    """What Claude Code signs in with in its own place and in the one kept for Claude Desktop's
    account, and the account Claude Desktop recorded: addresses, and yes or no."""
    own = environment.get("CLAUDE_CONFIG_DIR", "")
    if not own.startswith("/"):
        own = None
    config = os.path.join(own or home, ".claude.json")
    credentials = os.path.join(own or os.path.join(home, ".claude"), ".credentials.json")
    desktop = desktop_email(os.path.join(home, *RECORD))
    if os.path.exists(config) or os.path.exists(credentials) or desktop is not None:
        login = cli_login(credentials, os.path.join(home, ".local", "bin", "claude"))
    else:
        login = None
    found = {"cli": place(login, config, credentials)}
    second = os.path.join(home, SECOND)
    stored = os.path.join(second, ".credentials.json")
    if os.path.lexists(stored):
        has_login = isinstance(
            (document_of(stored, MAX_CREDENTIALS) or {}).get("claudeAiOauth"), dict
        )
        login = "stored" if has_login else None
        found["second"] = place(login, os.path.join(second, ".claude.json"), stored)
    return found if desktop is None else {**found, "desktop": desktop}


