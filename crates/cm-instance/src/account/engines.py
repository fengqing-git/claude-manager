import re
import shutil

MAX_CLAUDE_JSON = 32 << 20
MAX_ORGANIZATION_NAME = 200
# Set by Claude Code once its first screens are over, taken back at `/logout`.
FIRST_START = "hasCompletedOnboarding"
SECOND = ".claude-desktop"
RECORD = (".local", "state", "claude-manager", "desktop-account.json")
# Left where Claude Desktop works with an API instead of an account (`desktop/account_hook.py`).
API_RECORD = (".local", "state", "claude-manager", "desktop-api.json")
# Its installer's stamp (`desktop/mod.rs`): without it nobody ever opened Claude Desktop here.
INSTALLED = "/var/lib/cm/desktop/state"
# What a shell reads as it starts in a terminal, by the shell: conversations are started without.
SHELL_FILES = (
    (None, (".profile", ".bash_profile", ".bashrc")),
    ("zsh", (".zshenv", ".zshrc")),
)
MAX_SHELL_FILE = 1 << 20
# A word as a shell reads it, with its quotes, or what stands between two commands.
SHELL_WORD = re.compile(
    r"""((?:\$\((?:[^()]|\([^()]*\))*\)|"(?:[^"\\]|\\.)*(?:"|$)|'[^']*(?:'|$)|`[^`]*(?:`|$)"""
    r"""|\\.|[^\s;&|()<>"'`\\])+)|([;&|()]+)"""
)
SHELL_QUOTES = re.compile(r"""'([^']*)'?|"((?:[^"\\]|\\.)*)"?|\\(.)""")
VARIABLE = re.compile(r"\w+\+?=")
# Words before a command that are not its name, and those around commands that may never run.
SHELL_LEADS = ("!", "then", "else", "elif", "do", "time", "function", "builtin", "command", "exec")
SHELL_OPENS = ("{", "if", "case", "for", "while", "until", "select")
SHELL_CLOSES = ("}", "fi", "esac", "done")
# What sets variables, also with quotes around the whole of it; None is no command at all.
SETS_VARIABLES = (None, "export", "declare", "typeset", "readonly", "local")
RUNS_TEXT = ("alias", "eval", "trap", "sh", "bash", "zsh", "dash", "ksh")
ONLY_SAYS = ("echo", "printf", "print")


def own_sign_in(claude, own, config, credentials, environment):
    """`cli_login`, and `without_account` of what Claude Code works with; last whether that is said
    without its answer, which would have mattered."""
    if has_stored_login(credentials):
        is_over = has_ended(credentials)
        return "stored", *before_stored_login(claude, own, config, environment, is_over)
    return without_stored_login(claude, own, config, environment)


def names_in_shell_files(home, has_shell=shutil.which):
    """Which of `SIGN_IN_NAMES` the files give a value that a shell reads as it starts. They are
    not run, and what a name is set to is not kept."""
    found = set()
    for shell, names in SHELL_FILES:
        if shell is not None and has_shell(shell) is None:
            continue
        for name in names:
            depth = 0
            for line in shell_lines(os.path.join(home, name)):
                depth = read_shell_line(line, found, depth)
    return found


def read_shell_line(line, found, depth):
    """Adds to `found` what `line` sets, and takes back what it surely unsets: not `depth` deep in
    functions, conditions and the like. Returns how deep it ends."""
    command, is_certain = None, True
    for word, between in SHELL_WORD.findall(line):
        if between:
            command, is_certain = None, between not in ("&&", "||")
            continue
        if word.startswith("#"):
            break
        text = SHELL_QUOTES.sub(lambda quoted: "".join(filter(None, quoted.groups())), word)
        name, _, value = text.partition("=")
        if word == "{" or (command is None and word in SHELL_OPENS):
            command, depth = None, depth + 1
        elif command is None and word in SHELL_CLOSES:
            depth = max(0, depth - 1)
        elif command is None and VARIABLE.match(word) is None:
            command = None if word in SHELL_LEADS else os.path.basename(text)
        elif command == "unset":
            if is_certain and depth == 0:
                found.discard(text)
        elif command in RUNS_TEXT:
            read_shell_line(value if command == "alias" else text, found, depth + 1)
        elif name in SIGN_IN_NAMES and sets_variable(command, word, name):
            is_given = gives(name, value)
            if is_given:
                found.add(name)
            elif is_given is False and command in SETS_VARIABLES and is_certain and depth == 0:
                found.discard(name)
    return depth


def sets_variable(command, word, name):
    if command in SETS_VARIABLES or command == "env":
        return "=" in word
    return word.startswith(name + "=") and command not in ONLY_SAYS


def gives(name, value):
    """Whether a shell that sets `name` to `value` gives Claude Code something to work with; None
    where that is only what `name` has already."""
    own = re.fullmatch(r"\$(?:%s|\{%s(?::?[-=](.*)|[^\w}].*)?\})" % (name, name), value)
    if own is not None:
        return True if own.group(1) and gives(name, own.group(1)) else None
    return "$" in value or "`" in value or is_set(name, value.strip("\"'"))


def shell_lines(path):
    try:
        with open(os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC), "rb") as source:
            info = os.fstat(source.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_SHELL_FILE:
                return []
            return source.read(MAX_SHELL_FILE).decode("utf-8", "replace").splitlines()
    except OSError:
        return []


def terminal_kind(home):
    """`without_account` of what a `claude` typed in a terminal alone works with; None for nothing."""
    names = names_in_shell_files(home)
    if names - {LONG_LIVED_TOKEN}:
        return "api"
    return "token" if names else None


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


def is_before_first_start(config):
    """Whether Claude Code would open with its first screens; not told of a file nobody can read."""
    if not os.path.lexists(config):
        return True
    document = document_of(config, MAX_CLAUDE_JSON)
    return document is not None and document.get(FIRST_START) is not True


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
    yes or no. `unanswered` where Claude Code did not say what it works with, and that matters."""
    own = environment.get("CLAUDE_CONFIG_DIR", "")
    if not own.startswith("/"):
        own = None
    config = os.path.join(own or home, ".claude.json")
    folder = own or os.path.join(home, ".claude")
    credentials = os.path.join(folder, ".credentials.json")
    desktop = desktop_email(os.path.join(home, *RECORD))
    is_unanswered = False
    if (
        os.path.exists(config)
        or os.path.exists(credentials)
        or desktop is not None
        or sign_in_settings(folder, environment)
    ):
        claude = os.path.join(home, ".local", "bin", "claude")
        login, kind, key, is_unanswered = own_sign_in(
            claude, folder, config, credentials, environment
        )
    else:
        login, kind, key = None, None, None
    found = {"cli": place(login, config, credentials)}
    if key is not None:
        found["cli"]["key"] = key
    if kind is not None:
        found["cli"]["kind"] = kind
    elif (terminal := terminal_kind(home)) is not None:
        found["terminal"] = terminal
    if is_unanswered:
        found["unanswered"] = True
    if login is not None and is_before_first_start(config):
        found["firstStart"] = True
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


