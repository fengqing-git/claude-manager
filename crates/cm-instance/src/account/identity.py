import json
import os
import stat
import subprocess

MAX_EMAIL = 254
MAX_RECORD = 4096
MAX_CREDENTIALS = 65536
MAX_STATUS = 65536
STATUS_SECONDS = 4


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


def cli_login(credentials, claude):
    """What Claude Code itself signs in with: "stored" for a sign-in of its own (one that ended
    too), "configured" for anything else `claude auth status` counts (a long-lived token, an API
    key), or what cannot be told; None for nothing."""
    try:
        with open(credentials, encoding="utf-8") as source:
            text = source.read(MAX_CREDENTIALS + 1)
        document = json.loads(text) if len(text) <= MAX_CREDENTIALS else None
        if not isinstance(document, dict) or isinstance(document.get("claudeAiOauth"), dict):
            return "stored"
    except FileNotFoundError:
        pass
    except Exception:
        return "stored"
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
        status = json.loads(done.stdout[:MAX_STATUS].decode("utf-8"))
        is_signed_in = status.get("loggedIn") is not False
    except FileNotFoundError:
        return None
    except Exception:
        is_signed_in = True
    return "configured" if is_signed_in else None


