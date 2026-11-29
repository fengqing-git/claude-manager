import json
import os
import re
import secrets
import stat
import sys

MAX_BYTES = 8 * 1024 * 1024


def directory(base, token, create):
    if re.fullmatch(r"[0-9a-f]{32}", token) is None:
        raise ValueError("invalid session")
    path = os.path.join(base, "cm-paste-" + token)
    if create:
        os.mkdir(path, 0o700)
    descriptor = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    metadata = os.fstat(descriptor)
    if metadata.st_uid != os.getuid() or stat.S_IMODE(metadata.st_mode) != 0o700:
        os.close(descriptor)
        raise ValueError("invalid directory")
    return path, descriptor


def save(source, base="/tmp"):
    header = source.readline(256)
    if not header.endswith(b"\n"):
        raise ValueError("invalid header")
    request = json.loads(header)
    if set(request) != {"session", "create"} or type(request["create"]) is not bool:
        raise ValueError("invalid request")
    data = source.read(MAX_BYTES + 1)
    if not data.startswith(b"\x89PNG\r\n\x1a\n") or len(data) > MAX_BYTES:
        raise ValueError("invalid image")
    path, descriptor = directory(base, request["session"], request["create"])
    name = secrets.token_hex(16) + ".png"
    created = False
    try:
        handle = os.open(
            name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600,
            dir_fd=descriptor,
        )
        created = True
        with os.fdopen(handle, "wb") as target:
            target.write(data)
        return {"path": path + "/" + name}
    except BaseException:
        if created:
            os.unlink(name, dir_fd=descriptor)
        raise
    finally:
        os.close(descriptor)


def clean(token, base="/tmp"):
    try:
        path, descriptor = directory(base, token, False)
    except FileNotFoundError:
        return
    try:
        names = os.listdir(descriptor)
        if any(re.fullmatch(r"[0-9a-f]{32}\.png", name) is None for name in names):
            raise ValueError("unexpected session file")
        for name in names:
            os.unlink(name, dir_fd=descriptor)
    finally:
        os.close(descriptor)
    os.rmdir(path)


if __name__ == "__main__":
    try:
        if len(sys.argv) == 2 and sys.argv[1] == "save":
            print(json.dumps(save(sys.stdin.buffer), separators=(",", ":")))
        elif len(sys.argv) == 2 and sys.argv[1] == "clean":
            clean(sys.stdin.buffer.read(33).decode("ascii"))
        else:
            raise ValueError("invalid operation")
    except BaseException:
        print("image transfer failed", file=sys.stderr)
        sys.exit(1)
