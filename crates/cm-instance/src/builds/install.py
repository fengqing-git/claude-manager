"""Puts Claude Manager's build guard in place (docs/host-builds.md); run as root.

Reads {"user", "place", "host", "files"} as JSON on standard input, where files maps each
helper's name to its text. Writes only what differs, as root-owned files in root-owned
folders, then reloads the user's service manager when the command slice changed. Prints
{"changed": [...]}. `root` (argv[1]) is empty in production and a scratch folder in tests.

Nothing goes into Claude Code's managed settings: with any there, its own security plugin seats
itself above the chat's plugin and the chat gets no questions or permission requests
(docs/organizations.md). Each session the daemon starts brings the guard's hooks and prefix in
its own settings. The drop-in an earlier version wrote is taken away, and nothing else there.
"""

import json
import os
import pwd
import secrets
import stat
import subprocess
import sys

LIBEXEC = "/usr/local/libexec/cm"
FILES = {
    "guard": (LIBEXEC + "/build-guard", 0o755),
    "shell": (LIBEXEC + "/claude-shell", 0o755),
    "table": (LIBEXEC + "/heavy-commands.json", 0o644),
}
#: Where versions from 2026-11-19 on put the guard's hooks, as managed settings.
FORMER_SETTINGS = "/etc/claude-code/managed-settings.d/40-claude-manager-builds.json"
SLICE = "/etc/systemd/user/cm-commands.slice"
STATE = "/etc/cm/builds.json"
MAX_INPUT = 4 * 1024 * 1024
MAX_FILE = 1024 * 1024
#: Share of Linux's memory and CPUs that Claude's commands may use together.
SHARE = 75


class Refused(Exception):
    pass


def main(argv):
    root = argv[1] if len(argv) > 1 else ""
    request = json.loads(sys.stdin.read(MAX_INPUT))
    user = request.get("user")
    place = request.get("place")
    host = request.get("host")
    files = request.get("files")
    if place not in ("host", "linux") or host not in ("macos", "windows"):
        raise Refused("place")
    if not isinstance(files, dict) or set(files) != set(FILES):
        raise Refused("files")
    wanted = {}
    for name, (path, mode) in FILES.items():
        text = files[name]
        if not isinstance(text, str) or len(text) > MAX_FILE:
            raise Refused(name)
        wanted[path] = (text.encode(), mode)
    wanted[SLICE] = (slice_unit(os.cpu_count() or 1).encode(), 0o644)
    wanted[STATE] = (json.dumps({"place": place, "host": host}).encode() + b"\n", 0o644)
    changed = []
    for path, (data, mode) in wanted.items():
        if write_if_changed(root + path, data, mode):
            changed.append(path)
    if remove_file(root + FORMER_SETTINGS):
        changed.append(FORMER_SETTINGS)
    if SLICE in changed and not root and isinstance(user, str):
        reload_user_manager(user)
    print(json.dumps({"changed": changed}))
    return 0


def remove_file(path):
    """Takes away the file or link at `path`, never what a link points to; whether there was one.
    A folder there is no settings file, and not ours: it stays."""
    try:
        info = os.lstat(path)
    except (FileNotFoundError, NotADirectoryError):
        return False
    if stat.S_ISDIR(info.st_mode):
        return False
    os.unlink(path)
    return True


def slice_unit(cpus):
    return (
        "[Unit]\n"
        "Description=Commands Claude runs (Claude Manager)\n"
        "\n"
        "[Slice]\n"
        "MemoryHigh=%d%%\n"
        "MemoryMax=%d%%\n"
        "CPUQuota=%d%%\n"
        "CPUWeight=50\n" % (SHARE - 5, SHARE, max(cpus * SHARE, 50))
    )


def write_if_changed(path, data, mode):
    folder = os.path.dirname(path)
    ensure_folder(folder)
    try:
        info = os.lstat(path)
        if stat.S_ISREG(info.st_mode) and (info.st_uid, info.st_gid) == owner() and stat.S_IMODE(info.st_mode) == mode:
            with open(path, "rb") as file:
                if file.read(MAX_FILE + 1) == data:
                    return False
    except FileNotFoundError:
        pass
    write_root_file(path, data, mode)
    return True


def owner():
    return (os.geteuid(), os.getegid())


def ensure_folder(path):
    parent = os.path.dirname(path)
    if parent and parent != path and not os.path.isdir(parent):
        ensure_folder(parent)
    try:
        info = os.lstat(path)
    except FileNotFoundError:
        os.mkdir(path, 0o755)
        info = os.lstat(path)
    if stat.S_ISLNK(info.st_mode) or not stat.S_ISDIR(info.st_mode):
        raise Refused("folder " + path)
    if (info.st_uid, info.st_gid) != owner():
        os.lchown(path, *owner())
    if stat.S_IMODE(info.st_mode) & 0o022:
        os.chmod(path, 0o755)


def write_root_file(path, data, mode):
    folder, name = os.path.split(path)
    temporary = os.path.join(folder, ".%s.%s.tmp" % (name, secrets.token_hex(8)))
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC
    descriptor = os.open(temporary, flags, 0o600)
    try:
        view = memoryview(data)
        while view:
            view = view[os.write(descriptor, view) :]
        os.fchmod(descriptor, mode)
        os.fsync(descriptor)
    finally:
        os.close(descriptor)
    try:
        os.rename(temporary, path)
    except OSError:
        os.unlink(temporary)
        raise


def reload_user_manager(user):
    """A running user manager reads the changed slice; one that starts later reads it anyway."""
    try:
        uid = pwd.getpwnam(user).pw_uid
    except KeyError:
        return
    runtime = "/run/user/%d" % uid
    if not os.path.exists(runtime + "/systemd/private"):
        return
    subprocess.run(
        ["runuser", "-u", user, "--", "env", "XDG_RUNTIME_DIR=" + runtime, "systemctl", "--user", "daemon-reload"],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        timeout=20,
        check=False,
    )


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv))
    except (Refused, ValueError) as error:
        print("refused: %s" % error, file=sys.stderr)
        sys.exit(2)
