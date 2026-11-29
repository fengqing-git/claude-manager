"""Install pinned public CLI bytes only in the new fixture VM's own user directory."""

import hashlib
import json
import os
from pathlib import Path
import pwd
import re
import stat
import subprocess
import sys

SIZE = 328459544
SHA256 = "55cdb8e162d190432696ea54010e0fca2e18d06fa7a7127fd563b9ffd4f22624"


def install(source):
    os.umask(0o077)
    request = json.loads(source.readline(256))
    if (set(request) != {"nonce", "size", "sha256"} or request["size"] != SIZE
            or request["sha256"] != SHA256 or type(request["nonce"]) is not str
            or re.fullmatch(r"[0-9a-f]{32}", request["nonce"]) is None):
        raise ValueError("invalid public CLI input")
    guest_home = Path(pwd.getpwuid(os.getuid()).pw_dir)
    for relative in [".local", ".local/bin", ".local/share", ".local/share/claude", ".local/share/claude/versions"]:
        directory = guest_home / relative
        directory.mkdir(mode=0o700, exist_ok=True)
        metadata = directory.lstat()
        if not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != os.getuid():
            raise ValueError("invalid fixture user directory")
    versions = guest_home / ".local/share/claude/versions"
    temporary = versions / (".cm-image-bootstrap-" + request["nonce"])
    target = versions / "2.1.316"
    if os.path.lexists(target):
        raise ValueError("the fresh fixture already has a CLI version file")
    digest = hashlib.sha256()
    remaining = SIZE
    descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o700)
    with os.fdopen(descriptor, "wb") as output:
        while remaining:
            block = source.read(min(1024 * 1024, remaining))
            if not block:
                raise ValueError("public CLI transfer was truncated")
            digest.update(block)
            output.write(block)
            remaining -= len(block)
        output.flush()
        os.fsync(output.fileno())
    if source.read(1) or digest.hexdigest() != SHA256:
        raise ValueError("public CLI transfer checksum differs")
    os.link(temporary, target, follow_symlinks=False)
    temporary.unlink()
    original = guest_home / ".local/bin/claude"
    if os.path.lexists(original):
        raise ValueError("the fresh fixture already has a claude entry")
    original.symlink_to(target)
    scratch = Path("/tmp/cm-image-public-" + request["nonce"])
    scratch.mkdir(mode=0o700)
    (scratch / "config").mkdir(mode=0o700)
    result = subprocess.run([str(target), "--bare", "--version"], cwd=scratch,
                            env={"PATH": "/usr/bin:/bin", "CLAUDE_CONFIG_DIR": str(scratch / "config"),
                                 "DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"},
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            timeout=20, check=True)
    if b"2.1.316" not in result.stdout:
        raise ValueError("public CLI version differs")
    return {"installedPublicCli": True, "binary": str(target), "sha256": SHA256,
            "bytes": SIZE, "version": result.stdout.decode().strip()}


if __name__ == "__main__":
    try:
        if sys.platform != "linux":
            raise ValueError("requires the fresh Linux fixture VM")
        print(json.dumps(install(sys.stdin.buffer)), flush=True)
    except BaseException:
        print("isolated public CLI bootstrap failed", file=sys.stderr, flush=True)
        raise SystemExit(1)
