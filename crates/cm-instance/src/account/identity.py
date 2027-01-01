import json
import os
import stat
import subprocess

MAX_EMAIL = 254
MAX_RECORD = 4096
MAX_CREDENTIALS = 65536
MAX_STATUS = 65536
STATUS_SECONDS = 4
# What `auth_status` says where Claude Code gave no answer: it took too long, or ended without one.
UNANSWERED = {}
MAX_SETTINGS = 32 << 20
MAX_MANAGED = 64
# An organization keeps settings for the whole Linux here: a file, and a folder of more of them.
MANAGED = "/etc/claude-code/managed-settings.json"
MANAGED_MORE = "/etc/claude-code/managed-settings.d"
HELPER = "apiKeyHelper"
API_KEY = "ANTHROPIC_API_KEY"
# How much of the end of a key Claude Code keeps, with what the person answered about it.
KEY_END = 20
GATEWAY_TOKEN = "ANTHROPIC_AUTH_TOKEN"
LONG_LIVED_TOKEN = "CLAUDE_CODE_OAUTH_TOKEN"
# The names of switches, and what turns one on for Claude Code, in whichever case.
SWITCH = "CLAUDE_CODE_USE_"
ON = ("1", "true", "yes", "on")
# What sets something for Claude Code to work with instead of an account.
SIGN_IN_NAMES = (
    GATEWAY_TOKEN,
    API_KEY,
    LONG_LIVED_TOKEN,
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_PROFILE",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_VERTEX",
)


def desktop_email(path):
    """The address Claude Desktop was last signed in with, as its Code tab recorded it; None
    without a record of this user that holds one."""
    try:
        flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC
        descriptor = os.open(path, flags)
        try:
            info = os.fstat(descriptor)
            if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid():
                return None
            data = os.read(descriptor, MAX_RECORD + 1)
        finally:
            os.close(descriptor)
        record = json.loads(data.decode("utf-8")) if len(data) <= MAX_RECORD else None
        email = record["email"]
        return email if 0 < len(email.encode("utf-8")) <= MAX_EMAIL else None
    except Exception:
        return None


def has_stored_login(credentials):
    """Whether Claude Code holds a sign-in of its own (one that ended too), or one that cannot be
    read."""
    try:
        with open(credentials, encoding="utf-8") as source:
            text = source.read(MAX_CREDENTIALS + 1)
        document = json.loads(text) if len(text) <= MAX_CREDENTIALS else None
        return not isinstance(document, dict) or isinstance(document.get("claudeAiOauth"), dict)
    except FileNotFoundError:
        return False
    except Exception:
        return True


def auth_status(claude):
    """The answer of `claude auth status`, which has no key in it; None without Claude Code,
    `UNANSWERED` without an answer, and an empty one when it cannot be told from that."""
    quiet = {"DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
    try:
        done = subprocess.run(
            [claude, "auth", "status", "--json"],
            env={**os.environ, **quiet},
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            timeout=STATUS_SECONDS,
        )
        if not done.stdout.strip():
            return UNANSWERED
        status = json.loads(done.stdout[:MAX_STATUS].decode("utf-8"))
        return status if isinstance(status, dict) else {}
    except FileNotFoundError:
        return None
    except ValueError:
        return {}
    except Exception:
        return UNANSWERED


def counts_login(status):
    return status is not None and status.get("loggedIn") is not False


def cli_login(credentials, claude, config, environment):
    """What Claude Code itself signs in with: "stored" for a sign-in of its own (one that ended
    too), "configured" for anything else it works with (a long-lived token, an API key), or what
    cannot be told; None for nothing."""
    return answered_cli_login(credentials, claude, config, environment)[0]


def answered_cli_login(credentials, claude, config, environment):
    """`cli_login`, and whether that is said without the answer of Claude Code."""
    if has_stored_login(credentials):
        return "stored", False
    own = os.path.dirname(credentials)
    login, _, _, is_unanswered = without_stored_login(claude, own, config, environment)
    return login, is_unanswered


def is_set(name, value):
    """Whether Claude Code works with `value` as what `name` is set to."""
    if not isinstance(value, str):
        return False
    value = value.strip()
    return value.lower() in ON if name.startswith(SWITCH) else value != ""


def as_text(value):
    """What Claude Code makes of a value in the `env` of its settings: 1 is as good as "1"."""
    return value if isinstance(value, str) else json.dumps(value)


def object_of(path):
    """The JSON object of a file, which may be a link and start with a byte order mark; an empty
    one without it."""
    try:
        with open(os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC), "rb") as source:
            if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):
                return {}
            data = source.read(MAX_SETTINGS + 1)
        found = json.loads(data.decode("utf-8-sig")) if len(data) <= MAX_SETTINGS else None
    except Exception:
        return {}
    return found if isinstance(found, dict) else {}


def sign_in_settings(own, environment):
    """What every Claude Code of this user is given to work with instead of an account, by name:
    in the environment, in the settings in the folder `own`, and by an organization, each before
    the one ahead of it. The values are not to leave this process."""
    try:
        more = sorted(name for name in os.listdir(MANAGED_MORE) if name.endswith(".json"))
    except OSError:
        more = []
    managed = [MANAGED, *(os.path.join(MANAGED_MORE, name) for name in more[:MAX_MANAGED])]
    found = {name: environment.get(name) for name in SIGN_IN_NAMES}
    for path in (os.path.join(own, "settings.json"), *managed):
        settings = object_of(path)
        values = settings.get("env")
        if isinstance(values, dict):
            found.update({name: as_text(values[name]) for name in SIGN_IN_NAMES if name in values})
        if HELPER in settings:
            found[HELPER] = settings[HELPER]
    # A blank key is one that `auth status` counts all the same.
    return {
        name: value
        for name, value in found.items()
        if is_set(name, value) or (name == API_KEY and isinstance(value, str) and value != "")
    }


def answer_about(key, config):
    """What the person answered when Claude Code asked whether to work with `key`: "approved" or
    "refused", and "unasked" before; "blank" for one that it neither asks about nor works with,
    and None where no key is seen."""
    if key is None:
        return None
    key = key.strip()
    if key == "":
        return "blank"
    answers = object_of(config).get("customApiKeyResponses")
    for word, answer in (("approved", "approved"), ("rejected", "refused")):
        ends = answers.get(word) if isinstance(answers, dict) else None
        if isinstance(ends, list) and key[-KEY_END:] in ends:
            return answer
    return "unasked"


def without_account(status, settings, config):
    """What Claude Code works with instead of an account, by its own answer: "api" where it opens
    with "API Usage Billing" or the name of a cloud, "token" for the long-lived one of a
    subscription, "unsure" where it cannot be told; None for an account, or nothing. Beside it
    "unasked" where that is a key it asks about first, and "refused" where the person said no to
    the one that is set."""
    if not counts_login(status) or status.get("authMethod") == "claude.ai":
        return None, None
    method = status.get("authMethod")
    if method == "api_key":
        answer = answer_about(settings.get(API_KEY), config)
        if answer in ("blank", "refused"):
            # It counts these too, and works with what comes after them.
            return after_key(settings), "refused" if answer == "refused" else None
        return "api", "unasked" if answer == "unasked" else None
    if method in ("api_key_helper", "third_party"):
        return "api", None
    if method == "oauth_token":
        # The same word for two things.
        if GATEWAY_TOKEN in settings:
            return "api", None
        if LONG_LIVED_TOKEN in settings:
            return "token", None
    return "unsure", None


def after_key(settings):
    """What Claude Code works with where it does not with the key that is set."""
    others = settings.keys() - {API_KEY}
    if others - {HELPER, LONG_LIVED_TOKEN}:
        return "unsure"
    if HELPER in others:
        return "api"
    return "token" if others else None


def without_stored_login(claude, own, config, environment):
    """What Claude Code signs in with where it holds no sign-in of its own: "configured" or None,
    and `without_account`; last whether that is said without its answer."""
    status = auth_status(claude)
    kind, answer = without_account(status, sign_in_settings(own, environment), config)
    is_account = counts_login(status) and status.get("authMethod") == "claude.ai"
    login = "configured" if kind is not None or is_account else None
    return login, kind, answer, status is UNANSWERED


def before_stored_login(claude, own, config, environment, has_ended=True):
    """`without_account` of what comes before the sign-in Claude Code holds, which may have ended;
    None where nothing surely does. Last whether something may, and Claude Code did not answer."""
    settings = sign_in_settings(own, environment)
    status = auth_status(claude) if settings else None
    if status is UNANSWERED:
        answer = answer_about(settings.get(API_KEY), config)
        is_key_used = answer == "approved" or (answer == "unasked" and has_ended)
        if is_key_used or after_key(settings) is not None:
            return None, None, True
        return None, "refused" if answer == "refused" else None, False
    if not status:
        return None, None, False
    kind, answer = without_account(status, settings, config)
    if answer == "unasked" and not has_ended:
        # Claude Code asks first whether to work with the key, or with the sign-in.
        return None, None, False
    is_unseen = status.get("authMethod") == "api_key" and API_KEY not in settings
    return None if kind == "unsure" or is_unseen else kind, answer, False
