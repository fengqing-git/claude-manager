MAX_CLAUDE_JSON = 32 << 20
MAX_ORGANIZATION_NAME = 200
SECOND = ".claude-desktop"
RECORD = (".local", "state", "claude-manager", "desktop-account.json")
# Left where Claude Desktop works with an API instead of an account (`desktop/account_hook.py`).
API_RECORD = (".local", "state", "claude-manager", "desktop-api.json")
# Its installer's stamp (`desktop/mod.rs`): without it nobody ever opened Claude Desktop here.
INSTALLED = "/var/lib/cm/desktop/state"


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


def account_of(config):
    account = (document_of(config, MAX_CLAUDE_JSON) or {}).get("oauthAccount")
    return account if isinstance(account, dict) else {}


def named(account):
    email = account.get("emailAddress")
    return email if isinstance(email, str) and 0 < len(email) <= MAX_EMAIL else None


def organization_of(account):
    """The organization Claude Code recorded beside the address: its id, and its name if short."""
    found = account.get("organizationUuid")
    if not isinstance(found, str) or len(found) != 36:
        return None
    name = account.get("organizationName")
    if isinstance(name, str) and 0 < len(name) <= MAX_ORGANIZATION_NAME:
        return {"id": found, "name": name}
    return {"id": found}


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
    account = account_of(config)
    email = named(account)
    if email is None:
        return found
    organization = organization_of(account)
    found["email"] = email
    return found if organization is None else {**found, "organization": organization}


def sign_ins(home, environment, installed=INSTALLED):
    """What Claude Code signs in with in its own place and in the one kept for Claude Desktop's
    account, and the account Claude Desktop recorded, or what else is known of it: addresses, and
    yes or no."""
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
    if desktop is not None:
        return {**found, "desktop": desktop}
    found["desktopUsesApi"] = document_of(os.path.join(home, *API_RECORD), MAX_RECORD) is not None
    found["hasDesktop"] = os.path.lexists(installed)
    return found


