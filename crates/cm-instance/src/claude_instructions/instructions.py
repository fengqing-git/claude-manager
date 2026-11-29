"""Reads and replaces ~/.claude/CLAUDE.md as the account's own Linux user.

Never follows a symbolic link, never replaces anything but a regular file, and swaps in a
complete new file with rename(2). Every answer starts with one JSON line; a read follows it
with the file's bytes.
"""

import errno
import fcntl
import hashlib
import json
import os
import pwd
import re
import secrets
import stat
import sys

MAX_BYTES = 256 * 1024
FOLDER = ".claude"
NAME = "CLAUDE.md"
HEADER_LIMIT = 256
REVISION = re.compile(r"[0-9a-f]{64}")


class Refused(Exception):
    def __init__(self, reason):
        super().__init__(reason)
        self.reason = reason


def report(output, state, home, **fields):
    line = json.dumps(dict(state=state, home=home, **fields), separators=(",", ":"))
    output.write(line.encode("utf-8") + b"\n")


def open_folder(home, create):
    """The ~/.claude folder, or None when it does not exist and `create` is false."""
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


def read(output, home):
    folder = open_folder(home, create=False)
    if folder is None:
        return report(output, "missing", home)
    try:
        current = read_current(folder)
    finally:
        os.close(folder)
    if current is None:
        return report(output, "missing", home)
    report(output, "present", home)
    output.write(current[0])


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


def write(source, output, home):
    header = source.readline(HEADER_LIMIT)
    if not header.endswith(b"\n"):
        raise ValueError("invalid header")
    request = json.loads(header)
    if not isinstance(request, dict) or set(request) != {"expected"}:
        raise ValueError("invalid request")
    expected = request["expected"]
    if expected is not None and (type(expected) is not str or not REVISION.fullmatch(expected)):
        raise ValueError("invalid revision")
    data = source.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise Refused("size")
    if b"\0" in data:
        raise ValueError("not text")
    data.decode("utf-8")

    folder = open_folder(home, create=True)
    try:
        # Two saves from Claude Manager never interleave; the lock ends with the descriptor.
        fcntl.flock(folder, fcntl.LOCK_EX)
        current = read_current(folder)
        found = None if current is None else hashlib.sha256(current[0]).hexdigest()
        if found != expected:
            return report(output, "changed", home)
        if current is None or current[0] != data:
            replace(folder, data, 0o644 if current is None else current[1])
    finally:
        os.close(folder)
    report(output, "saved", home)


def main(arguments, source, output):
    if len(arguments) != 1 or arguments[0] not in ("read", "write"):
        raise ValueError("invalid operation")
    home = pwd.getpwuid(os.getuid()).pw_dir
    try:
        if arguments[0] == "read":
            read(output, home)
        else:
            write(source, output, home)
    except Refused as refusal:
        report(output, "refused", home, reason=refusal.reason)


if __name__ == "__main__":
    try:
        main(sys.argv[1:], sys.stdin.buffer, sys.stdout.buffer)
        sys.stdout.buffer.flush()
    except BaseException as error:
        print("instructions failed: " + type(error).__name__, file=sys.stderr)
        sys.exit(1)
