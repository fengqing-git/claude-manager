"""Has git in Linux trust the file times of the folders shared from Windows (docs/vm.md); run as root.

Git for Windows writes zero for the inode and owner into a repository's index, and a file's
creation as its change, and the share shows Linux others, so git in Linux took every tracked file
for touched and read it whole over the share at each `git status` that may not write the index
back. For repositories under the share root
git compares only each file's size and whole-second modification time instead.

Reads {"root": "/mnt/cm-host/"} as JSON on standard input. Writes the settings file and adds one
`includeIf` for it to /etc/gitconfig, keeping everything else there, each only when missing or
different. Prints {"changed": [...]}. `root` (argv[1]) is empty in production and a scratch folder
in tests.
"""

import json
import os
import re
import secrets
import stat
import subprocess
import sys

SETTINGS = "/etc/cm/shared-folders.gitconfig"
SYSTEM_CONFIG = "/etc/gitconfig"
MAX_INPUT = 64 * 1024
MAX_FILE = 1024 * 1024
SHARE_ROOT = re.compile(r"/(?:[A-Za-z0-9._-]+/)+")
GIT_ENV = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "GIT_CONFIG_NOSYSTEM": "1"}
TEXT = """# Written by Claude Manager for the repositories in folders shared from Windows.
# Git for Windows records other inodes, owners and change times than the share shows: compare only
# each file's size and whole-second modification time, rather than read every file again.
[core]
\tcheckStat = minimal
\ttrustCtime = false
"""


class Refused(Exception):
    pass


def main(argv):
    root = argv[1] if len(argv) > 1 else ""
    request = json.loads(sys.stdin.read(MAX_INPUT))
    share = request.get("root") if isinstance(request, dict) else None
    if not isinstance(share, str) or not SHARE_ROOT.fullmatch(share) or "/../" in share or "/./" in share:
        raise Refused("root")
    os.umask(0o022)
    changed = []
    if write_if_changed(root + SETTINGS, TEXT.encode(), 0o644):
        changed.append(SETTINGS)
    if include(root + SYSTEM_CONFIG, share, root + SETTINGS):
        changed.append(SYSTEM_CONFIG)
    print(json.dumps({"changed": changed}))
    return 0


def include(config, share, settings):
    """Adds `[includeIf "gitdir:<share>"] path = <settings>` to `config` unless it is there.
    Git edits the file itself, so nothing else in it moves. False without git: nothing reads it."""
    try:
        info = os.lstat(config)
    except FileNotFoundError:
        info = None
    if info is not None and not stat.S_ISREG(info.st_mode):
        raise Refused(config)
    key = "includeIf.gitdir:%s.path" % share
    try:
        found = git("--file", config, "--get-all", key)
    except FileNotFoundError:
        return False
    if found.returncode == 0 and settings in found.stdout.splitlines():
        return False
    if found.returncode not in (0, 1):
        raise Refused(config)
    added = git("--file", config, "--add", key, settings)
    if added.returncode != 0:
        raise Refused(config)
    return True


def git(*arguments):
    return subprocess.run(
        ["git", "config", *arguments],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        env=GIT_ENV,
        universal_newlines=True,
        timeout=10,
        check=False,
    )


def write_if_changed(path, data, mode):
    ensure_folder(os.path.dirname(path))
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


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv))
    except (Refused, ValueError, subprocess.TimeoutExpired) as error:
        print("refused: %s" % error, file=sys.stderr)
        sys.exit(2)
