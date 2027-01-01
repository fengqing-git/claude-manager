"""The second place Claude Code keeps a sign-in in: `~/.claude-desktop`, for the account Claude
Desktop is signed in with where Claude Code's own place has another one (docs/engines.md).

The folder is private, and everything in it but what belongs to a sign-in is Claude Code's own,
through links: conversations, settings, instructions, agents. What Claude Code keeps per folder in
`.claude.json` and cannot be linked (it names the account too) is carried over for the session's
folder: that it is trusted, its MCP servers. No credential is ever read or copied.

In Claude Code's own `.claude.json` only one thing is ever set: that its first screens are over.

Run as the user with one JSON request as the argument; prints one JSON answer.
"""

import contextlib
import json
import os
import pwd
import re
import secrets
import stat
import subprocess
import sys
import time

NAME = ".claude-desktop"
MARK = ".claude-manager"
# What both places share. Everything else (the sign-in, an organization's settings and limits,
# caches, background sessions, plugins and skills an account syncs) is the sign-in's own.
FOLDERS = (
    "projects", "agents", "agent-memory", "commands", "debug", "file-history", "output-styles",
    "paste-cache", "plans", "rules", "session-env", "sessions", "shell-snapshots", "tasks",
    "themes", "workflows",
)
FILES = ("CLAUDE.md", "settings.json", "keybindings.json", "history.jsonl")
# Kept by an account's own sync inside `skills`.
OWN_SKILLS = ("synced", ".trash")
PREFERENCES = (
    "theme", "editorMode", "lastOnboardingVersion", "bypassPermissionsModeAccepted",
    "hasSeenAutoDefaultNotice", "hasResetAutoModeOptInForDefaultOffer", "autoConnectIde",
    "autoInstallIdeExtension", "claudeInChromeDefaultEnabled", "copyFullResponse", "copyOnSelect",
    "defaultToAgentsView", "diffTool", "externalEditorContext", "leftArrowOpensAgents",
    "permissionExplainerEnabled", "prStatusFooterEnabled", "teammateDefaultModel",
)
PROJECT_LISTS = ("enabledMcpjsonServers", "disabledMcpjsonServers")
PROJECT_FLAGS = ("hasTrustDialogAccepted", "hasClaudeMdExternalIncludesApproved")
# Claude Code sets it once its first screens are over, and takes it back at `/logout`.
FIRST_START = "hasCompletedOnboarding"
BLANK = re.compile(r"[ \t\r\n]*")
MAX_CONFIG = 32 << 20
MAX_STATE = 1 << 20
MAX_SKILLS = 512
MAX_STATUS = 65536
STATUS_SECONDS = 8
SIGN_OUT_SECONDS = 25
RETRIES = 4
LOCK_SECONDS = 2
# Claude Code itself takes no notice of a lock that is older.
STALE_SECONDS = 10


class Refused(Exception):
    pass


def ensure_folder(path, mode=0o700):
    try:
        os.mkdir(path, mode)
    except FileExistsError:
        pass
    info = os.lstat(path)
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid():
        raise Refused("folder")
    return info


def own_place(home, environment):
    own = environment.get("CLAUDE_CONFIG_DIR", "")
    if own.startswith("/"):
        return own, os.path.join(own, ".claude.json")
    return os.path.join(home, ".claude"), os.path.join(home, ".claude.json")


def claim(second):
    """The folder, made private; one that is somebody else's work is left alone."""
    try:
        is_new = not os.listdir(second)
    except FileNotFoundError:
        is_new = True
    info = ensure_folder(second)
    if stat.S_IMODE(info.st_mode) != 0o700:
        os.chmod(second, 0o700)
    mark = os.path.join(second, MARK)
    if is_new:
        os.close(os.open(mark, os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600))
    elif not os.path.lexists(mark):
        raise Refused("taken")


def link(path, target):
    """`path` as a link to `target`; a folder or file that stands there instead is kept aside."""
    try:
        if os.readlink(path) == target:
            return
        os.unlink(path)
    except FileNotFoundError:
        pass
    except OSError:
        if os.path.isdir(path):
            try:
                os.rmdir(path)
            except OSError:
                os.rename(path, "%s.kept-%s" % (path, secrets.token_hex(4)))
        else:
            os.rename(path, "%s.kept-%s" % (path, secrets.token_hex(4)))
    try:
        os.symlink(target, path)
    except FileExistsError:
        # Another session that starts now made it.
        if os.readlink(path) != target:
            raise


def share(own, second):
    ensure_folder(own)
    for name in FOLDERS:
        target = os.path.join(own, name)
        if not os.path.isdir(target):
            os.makedirs(target, mode=0o700, exist_ok=True)
        link(os.path.join(second, name), target)
    for name in FILES:
        link(os.path.join(second, name), os.path.join(own, name))
    share_skills(os.path.join(own, "skills"), os.path.join(second, "skills"))


def share_skills(own, second):
    """Each skill of the user's by a link of its own: the ones an account syncs stay apart."""
    if os.path.islink(second):
        os.unlink(second)
    ensure_folder(second)
    try:
        names = [name for name in os.listdir(own) if name not in OWN_SKILLS][:MAX_SKILLS]
    except (FileNotFoundError, NotADirectoryError):
        names = []
    for name in names:
        path = os.path.join(second, name)
        if os.path.islink(path) or not os.path.lexists(path):
            link(path, os.path.join(own, name))
    for name in os.listdir(second):
        path = os.path.join(second, name)
        if name not in names and os.path.islink(path) and os.path.dirname(os.readlink(path)) == own:
            os.unlink(path)


def read(path, most):
    """The JSON object in a regular file of the user's and how the file stood."""
    document, _, seen = read_text(path, most)
    return document, seen


def read_text(path, most):
    """The JSON object in a regular file of the user's, its text and how the file stood."""
    try:
        descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
    except FileNotFoundError:
        return {}, "{}\n", None
    with open(descriptor, "rb") as source:
        info = os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_size > most:
            raise Refused("config")
        try:
            text = source.read(most + 1).decode("utf-8")
            document = json.loads(text)
        except ValueError:
            raise Refused("config")
    if not isinstance(document, dict):
        raise Refused("config")
    return document, text, (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns)


def stands(path, seen):
    try:
        info = os.lstat(path)
    except FileNotFoundError:
        return seen is None
    return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns) == seen


def write(path, document, seen):
    return write_text(path, json.dumps(document, ensure_ascii=False, indent=2), seen)


def write_text(path, text, seen):
    """Replaces the file unless somebody changed it since it was read; whether it did."""
    temporary = "%s.cm-%s.tmp" % (path, secrets.token_hex(8))
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
    descriptor = os.open(temporary, flags, 0o600)
    try:
        with open(descriptor, "wb") as output:
            output.write(text.encode("utf-8"))
            output.flush()
            os.fsync(descriptor)
        if not stands(path, seen):
            return False
        os.rename(temporary, path)
        return True
    finally:
        try:
            os.unlink(temporary)
        except FileNotFoundError:
            pass


def ancestors(cwd):
    found = []
    path = os.path.normpath(cwd)
    while path.startswith("/"):
        found.append(path)
        if path == "/":
            break
        path = os.path.dirname(path)
    return found


def servers(value):
    return dict(value) if isinstance(value, dict) else {}


def carry_servers(own, second, given):
    """`own` into `second`; the ones given before that `own` no longer has go."""
    merged = servers(second)
    for name in given:
        if name not in own:
            merged.pop(name, None)
    merged.update(own)
    return merged


def carried(own, second, cwd, state):
    """`second` with what it takes over from `own` for a session in `cwd`."""
    document = dict(second)
    # It is past its first start: the sign-in happens before one.
    document[FIRST_START] = True
    for name in PREFERENCES:
        if name not in document and name in own:
            document[name] = own[name]
    known = servers(own.get("mcpServers"))
    given = state.setdefault("mcpServers", [])
    document["mcpServers"] = carry_servers(known, document.get("mcpServers"), given)
    state["mcpServers"] = sorted(known)
    projects = servers(document.get("projects"))
    of_own = servers(own.get("projects"))
    given_projects = servers(state.get("projects"))
    for path in ancestors(cwd):
        source = of_own.get(path)
        if not isinstance(source, dict):
            continue
        project = servers(projects.get(path))
        for name in PROJECT_FLAGS:
            if source.get(name) is True:
                project[name] = True
        for name in PROJECT_LISTS:
            if isinstance(source.get(name), list):
                project[name] = source[name]
        known = servers(source.get("mcpServers"))
        before = given_projects.get(path)
        if known or before:
            project["mcpServers"] = carry_servers(
                known, project.get("mcpServers"), before if isinstance(before, list) else []
            )
            given_projects[path] = sorted(known)
        projects[path] = project
    document["projects"] = projects
    state["projects"] = given_projects
    return document


def carry(own_config, second, cwd):
    own, _ = read(own_config, MAX_CONFIG)
    config = os.path.join(second, ".claude.json")
    for _ in range(RETRIES):
        document, seen = read(config, MAX_CONFIG)
        path = os.path.join(second, MARK)
        try:
            state, state_seen = read(path, MAX_STATE)
        except Refused:
            state, state_seen = {}, None
        after = carried(own, document, cwd, state)
        if after != document and not write(config, after, seen):
            continue
        # Best effort: what it says is only which servers were given before.
        if state_seen is None or not write(path, state, state_seen):
            with open(path, "w", encoding="utf-8") as output:
                json.dump(state, output)
        return


@contextlib.contextmanager
def locked(config):
    """Claude Code's own lock on its `.claude.json`: a folder beside it."""
    lock = config + ".lock"
    until = time.monotonic() + LOCK_SECONDS
    is_mine = False
    while not is_mine:
        try:
            os.mkdir(lock)
            is_mine = True
        except FileExistsError:
            try:
                if time.time() - os.lstat(lock).st_mtime > STALE_SECONDS:
                    break
            except FileNotFoundError:
                continue
            if time.monotonic() > until:
                raise Refused("busy")
            time.sleep(0.02)
    try:
        yield
    finally:
        if is_mine:
            os.rmdir(lock)


def past_first_start(text):
    """The JSON object `text` with the first screens over, and otherwise as it is to the letter."""
    value = json.JSONDecoder().raw_decode
    start = at = text.index("{") + 1
    while text[at := BLANK.match(text, at).end()] != "}":
        if text[at] == ",":
            at += 1
            continue
        name, at = value(text, at)
        at = BLANK.match(text, text.index(":", at) + 1).end()
        _, end = value(text, at)
        if name == FIRST_START:
            return text[:at] + "true" + text[end:]
        at = end
    rest = "\n" if at == BLANK.match(text, start).end() else ","
    return '%s\n  "%s": true%s%s' % (text[:start], FIRST_START, rest, text[start:])


def finish_first_start(config):
    """Claude Code opens with its first screens (its colours, what to mind) where nobody ever went
    through them in a terminal, or somebody signed out since, whatever it signs in with. None of
    them asks what a person has to decide; the questions that come after them stay."""
    try:
        with locked(config):
            for _ in range(RETRIES):
                document, text, seen = read_text(config, MAX_CONFIG)
                if document.get(FIRST_START) is True:
                    return
                after = past_first_start(text)
                if json.loads(after) != {**document, FIRST_START: True}:
                    raise Refused("config")
                if write_text(config, after, seen):
                    return
    except OSError:
        raise Refused("config")
    raise Refused("busy")


def auth(claude, environment, command, seconds):
    quiet = {"DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
    try:
        done = subprocess.run(
            [claude, "auth", *command],
            env={**os.environ, **environment, **quiet},
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            timeout=seconds,
        )
    except (OSError, subprocess.TimeoutExpired):
        raise Refused("claude")
    return done.stdout[:MAX_STATUS].decode("utf-8", "replace")


def status(claude, environment):
    """What `claude auth status` says Claude Code signs in with there."""
    try:
        found = json.loads(auth(claude, environment, ["status", "--json"], STATUS_SECONDS))
    except ValueError:
        raise Refused("claude")
    if not isinstance(found, dict):
        raise Refused("claude")
    email = found.get("email")
    is_account = found.get("authMethod") == "claude.ai"
    return {
        "isSignedIn": found.get("loggedIn") is True and is_account,
        "email": email if isinstance(email, str) else None,
        "hasKey": found.get("loggedIn") is True and not is_account,
    }


def main():
    request = json.loads(sys.argv[1])
    home = pwd.getpwuid(os.getuid()).pw_dir
    claude = os.path.join(home, ".local", "bin", "claude")
    if request["action"] == "finishFirstStart":
        finish_first_start(own_place(home, os.environ)[1])
        return {"env": {}}
    is_sign_out = request["action"] == "signOut"
    environment = {}
    if request["place"] == "second":
        own, own_config = own_place(home, os.environ)
        second = os.path.join(home, NAME)
        os.umask(0o077)
        if not is_sign_out:
            if os.path.islink(own):
                raise Refused("own_link")
            claim(second)
            share(own, second)
            if request.get("cwd"):
                carry(own_config, second, request["cwd"])
        elif not os.path.lexists(os.path.join(second, MARK)):
            return {"env": {}, "status": {"isSignedIn": False, "email": None, "hasKey": False}}
        environment = {
            "CLAUDE_CONFIG_DIR": second,
            "CLAUDE_CODE_PLUGIN_CACHE_DIR": os.path.join(own, "plugins"),
        }
    if is_sign_out:
        auth(claude, environment, ["logout"], SIGN_OUT_SECONDS)
    answer = {"env": environment}
    if is_sign_out or request.get("check"):
        answer["status"] = status(claude, environment)
    return answer


if __name__ == "__main__":
    try:
        answer = main()
    except Refused as refused:
        answer = {"refused": str(refused)}
    sys.stdout.write(json.dumps(answer) + "\n")
