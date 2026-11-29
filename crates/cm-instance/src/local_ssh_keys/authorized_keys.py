"""Sets which Claude Manager keys may sign in as the account's own Linux user.

Those keys are the lines of ~/.ssh/authorized_keys that are nothing but an Ed25519 key with
the comment cm-local-access. Only such lines are added or removed; every other line keeps its
bytes and its place. Never follows a symbolic link, never replaces anything but a regular
file, and swaps a complete new file in with rename(2). If the new file then lacks a line that
was not ours, the old one is put back: Claude Manager's own key is in this file too. The
answer is one JSON line.
"""

import base64
import errno
import fcntl
import json
import os
import pwd
import re
import secrets
import stat
import sys

MAX_BYTES = 256 * 1024
MAX_KEYS = 16
HEADER_LIMIT = 4096
FOLDER = ".ssh"
NAME = "authorized_keys"
KEY_TYPE = b"ssh-ed25519"
MARKER = b"cm-local-access"
# How every Ed25519 public key starts: its type, then the length of the 32-byte key.
BLOB_START = b"\0\0\0\x0bssh-ed25519\0\0\0\x20"
# 51 bytes of key data are 68 characters without padding.
ENCODED = re.compile(r"[A-Za-z0-9+/]{68}")


class Refused(Exception):
    def __init__(self, reason):
        super().__init__(reason)
        self.reason = reason


def report(output, state, **fields):
    line = json.dumps(dict(state=state, **fields), separators=(",", ":"))
    output.write(line.encode("utf-8") + b"\n")


def wanted_lines(source):
    """The lines the request asks for, one per key."""
    header = source.readline(HEADER_LIMIT)
    if not header.endswith(b"\n") or source.read(1):
        raise ValueError("invalid header")
    request = json.loads(header)
    if not isinstance(request, dict) or set(request) != {"keys"}:
        raise ValueError("invalid request")
    keys = request["keys"]
    if type(keys) is not list or len(keys) > MAX_KEYS:
        raise ValueError("invalid keys")
    for key in keys:
        if type(key) is not str or not ENCODED.fullmatch(key):
            raise ValueError("invalid key")
        if not base64.b64decode(key, validate=True).startswith(BLOB_START):
            raise ValueError("invalid key")
    if len(set(keys)) != len(keys):
        raise ValueError("repeated key")
    return [KEY_TYPE + b" " + key.encode("ascii") + b" " + MARKER for key in keys]


def open_folder(home, create):
    """The ~/.ssh folder, or None when it does not exist and `create` is false."""
    parent = os.open(home, os.O_RDONLY | os.O_DIRECTORY)
    try:
        if create:
            try:
                os.mkdir(FOLDER, 0o700, dir_fd=parent)
            except FileExistsError:
                pass
        try:
            folder = os.open(FOLDER, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
        except FileNotFoundError:
            return None
        except OSError as error:
            if error.errno in (errno.ELOOP, errno.ENOTDIR):
                raise Refused("folder") from None
            raise
    finally:
        os.close(parent)
    if os.fstat(folder).st_uid != os.getuid():
        os.close(folder)
        raise Refused("owner")
    return folder


def read_current(folder):
    """The file's bytes and permission bits, or None when there is no file."""
    try:
        descriptor = os.open(
            NAME, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_NOCTTY, dir_fd=folder
        )
    except FileNotFoundError:
        return None
    except OSError as error:
        if error.errno == errno.ELOOP:
            raise Refused("link") from None
        if error.errno in (errno.ENXIO, errno.EOPNOTSUPP):
            raise Refused("special") from None
        raise
    try:
        metadata = os.fstat(descriptor)
        if not stat.S_ISREG(metadata.st_mode):
            raise Refused("special")
        if metadata.st_uid != os.getuid():
            raise Refused("owner")
        data = bytearray()
        while len(data) <= MAX_BYTES:
            chunk = os.read(descriptor, MAX_BYTES + 1 - len(data))
            if not chunk:
                break
            data += chunk
        if len(data) > MAX_BYTES:
            raise Refused("size")
        return bytes(data), stat.S_IMODE(metadata.st_mode) & 0o777
    finally:
        os.close(descriptor)


def split(data):
    """The lines of `data` with their newlines; only the last one can be without."""
    lines = data.split(b"\n")
    last = lines.pop()
    return [line + b"\n" for line in lines] + ([last] if last else [])


def is_ours(line):
    """Whether `line` is nothing but an Ed25519 key with our comment."""
    fields = line.split()
    return len(fields) == 3 and fields[0] == KEY_TYPE and fields[2] == MARKER


def sort_out(data):
    """The lines of `data` without their newlines: everyone else's, then ours."""
    others, ours = [], []
    for line in split(data):
        (ours if is_ours(line) else others).append(line.rstrip(b"\n"))
    return others, ours


def compose(data, wanted):
    """`data` with exactly the `wanted` lines of ours: those already there stay where they
    are, the missing ones go to the end, and nothing else moves or changes."""
    missing = list(wanted)
    kept = []
    for line in split(data):
        if not is_ours(line):
            kept.append(line)
        elif line.rstrip(b"\n") in missing:
            missing.remove(line.rstrip(b"\n"))
            kept.append(line)
    if missing and kept and not kept[-1].endswith(b"\n"):
        kept[-1] += b"\n"
    return b"".join(kept) + b"".join(line + b"\n" for line in missing)


def replace(folder, data, mode):
    temporary = "." + NAME + "." + secrets.token_hex(8) + ".tmp"
    descriptor = os.open(
        temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=folder
    )
    try:
        try:
            view = memoryview(data)
            while view:
                view = view[os.write(descriptor, view):]
            os.fchmod(descriptor, mode)
            os.fsync(descriptor)
        finally:
            os.close(descriptor)
        os.rename(temporary, NAME, src_dir_fd=folder, dst_dir_fd=folder)
    except BaseException:
        try:
            os.unlink(temporary, dir_fd=folder)
        except FileNotFoundError:
            pass
        raise
    os.fsync(folder)


def is_intact(folder, before, wanted):
    """Whether the file still has every line of `before` that is not ours, in the same
    order, and of ours exactly the `wanted` ones."""
    current = read_current(folder)
    if current is None:
        return False
    others, ours = sort_out(current[0])
    remaining = iter(others)
    is_kept = all(line in remaining for line in sort_out(before)[0])
    return is_kept and sorted(ours) == sorted(wanted)


def restore(folder, previous):
    """Puts back what was there before the change."""
    if previous is None:
        try:
            os.unlink(NAME, dir_fd=folder)
        except FileNotFoundError:
            pass
        os.fsync(folder)
    else:
        replace(folder, previous[0], previous[1])


def update(source, output, home):
    wanted = wanted_lines(source)
    folder = open_folder(home, create=bool(wanted))
    if folder is None:
        return report(output, "saved")
    try:
        # Two updates from Claude Manager never interleave; the lock ends with the descriptor.
        fcntl.flock(folder, fcntl.LOCK_EX)
        previous = read_current(folder)
        before = b"" if previous is None else previous[0]
        after = compose(before, wanted)
        if len(after) > MAX_BYTES:
            raise Refused("size")
        if after != before:
            replace(folder, after, 0o600 if previous is None else previous[1])
            if not is_intact(folder, before, wanted):
                restore(folder, previous)
                return report(output, "reverted")
    finally:
        os.close(folder)
    report(output, "saved")


def main(arguments, source, output):
    if arguments:
        raise ValueError("unexpected arguments")
    home = pwd.getpwuid(os.getuid()).pw_dir
    try:
        update(source, output, home)
    except Refused as refusal:
        report(output, "refused", reason=refusal.reason)


if __name__ == "__main__":
    try:
        main(sys.argv[1:], sys.stdin.buffer, sys.stdout.buffer)
        sys.stdout.buffer.flush()
    except BaseException as error:
        print("authorized keys failed: " + type(error).__name__, file=sys.stderr)
        sys.exit(1)
