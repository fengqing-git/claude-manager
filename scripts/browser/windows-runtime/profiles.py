"""Persistent test identities; corrupt or missing existing identities never rotate."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import sys


def check_account(account):
    if not isinstance(account, str) or not re.fullmatch(r"[0-9a-f]{32}", account):
        raise ValueError("Canonical diagnostic account identity required")


def create_identity(directory: Path, account, native=None):
    check_account(account)
    directory.mkdir(mode=0o700)
    (directory / "profile").mkdir(mode=0o700)
    seed = os.urandom(32)
    if sys.platform == "win32":
        if native is None or directory != native.root / "state/profiles" / account:
            raise ValueError("A verified native identity writer is required")
        native.write_seed(account, seed)
    else:
        descriptor = os.open(directory / "identity.bin", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(seed)
    metadata = {"account": account, "algorithm": 1, "seed_sha256": hashlib.sha256(seed).hexdigest()}
    with (directory / "identity.json").open("x") as stream:
        json.dump(metadata, stream)


def read_identity(directory: Path, account, native=None):
    check_account(account)
    for path in (directory, directory / "identity.bin", directory / "identity.json"):
        info = path.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise ValueError("Reparse diagnostic identity refused")
    metadata_path = directory / "identity.json"
    info = metadata_path.stat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > 1024:
        raise ValueError("Invalid diagnostic identity metadata")
    metadata = json.loads(metadata_path.read_bytes())
    path = directory / "identity.bin"
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    if sys.platform == "win32":
        if native is None or directory != native.root / "state/profiles" / account:
            raise ValueError("A verified native identity reader is required")
        seed = native.read_seed(account)
    else:
        descriptor = os.open(path, flags)
        try:
            info = os.fstat(descriptor)
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size != 32:
                raise ValueError("Diagnostic seed corrupt; refusing to replace it")
            seed = os.read(descriptor, 33)
        finally:
            os.close(descriptor)
    if (not isinstance(metadata, dict) or set(metadata) != {"account", "algorithm", "seed_sha256"} or
            metadata["account"] != account or type(metadata["algorithm"]) is not int or metadata["algorithm"] != 1 or
            len(seed) != 32 or hashlib.sha256(seed).hexdigest() != metadata["seed_sha256"]):
        raise ValueError("Diagnostic identity mismatch; refusing to rotate it")
    return seed
