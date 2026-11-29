"""Bounded private configuration, without changing the Rust acceptance schema."""

from __future__ import annotations

import json
import os
from pathlib import Path
import stat
from urllib.parse import urlsplit

MAX_CONFIG_BYTES = 65536
CONFIG_FIELDS = frozenset({
    "version", "bundle", "launcher", "output", "control", "origin", "local_origin",
    "proxy_port", "username", "password", "canary", "probe_expression",
    "storage_expression", "turn_expression", "packet_capture_gate",
})


def unique_object(pairs):
    value = {}
    for key, item in pairs:
        if key in value:
            raise ValueError("Duplicate JSON object keys are refused")
        value[key] = item
    return value


def encoded(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode("utf-8")


def private_directory(path):
    path = Path(path)
    info = path.lstat()
    if (not path.is_absolute() or path.resolve(strict=True) != path or not stat.S_ISDIR(info.st_mode)
            or info.st_uid != os.geteuid() or info.st_mode & 0o077):
        raise ValueError("A canonical private owned output directory is required")
    return path


def validate_config(value, output):
    output = private_directory(output)
    if (not isinstance(value, dict) or set(value) != CONFIG_FIELDS
            or type(value.get("version")) is not int or value["version"] != 1):
        raise ValueError("The exact native acceptance configuration schema is required")
    if value["output"] != str(output) or type(value["packet_capture_gate"]) is not bool:
        raise ValueError("The dedicated output scope must not change")
    for field in ("control", "canary"):
        path = Path(value[field])
        if path.parent != output or path.is_symlink():
            raise ValueError("Fixture paths must be direct private output children")
    for field in ("bundle", "launcher"):
        path = Path(value[field])
        if not path.is_absolute() or path.resolve(strict=True) != path:
            raise ValueError("Canonical existing native bundle paths are required")
    origin, local = urlsplit(value["origin"]), urlsplit(value["local_origin"])
    if (origin.scheme != "https" or origin.netloc != "example.com" or origin.path not in {"", "/"}
            or origin.query or origin.fragment or local.scheme != "http" or local.hostname != "127.0.0.1"
            or local.username is not None or local.password is not None or not local.port
            or local.path not in {"", "/"} or local.query or local.fragment):
        raise ValueError("Only the existing dedicated diagnostic origins are allowed")
    if type(value["proxy_port"]) is not int or not 1 <= value["proxy_port"] <= 65535:
        raise ValueError("A valid dedicated proxy port is required")
    for field, size in (("username", 32), ("password", 64)):
        item = value[field]
        if not isinstance(item, str) or len(item) != size or any(c not in "0123456789abcdef" for c in item):
            raise ValueError("Bounded dedicated proxy credentials are required")
    for field in ("probe_expression", "storage_expression", "turn_expression"):
        if not isinstance(value[field], str) or not value[field] or "\x00" in value[field]:
            raise ValueError("Bounded CDP expressions are required")
    data = encoded(value)
    if len(data) > MAX_CONFIG_BYTES:
        raise ValueError("Private CDP configuration exceeds the unchanged 65536-byte limit")
    return data


def write_config(output, value):
    data = validate_config(value, output)
    path = Path(output) / "private-config.json"
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "wb") as stream:
        stream.write(data)
    return path, len(data)


def read_private_json(path, bound=MAX_CONFIG_BYTES):
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(descriptor, "rb") as stream:
        info = os.fstat(stream.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.geteuid()
                or info.st_mode & 0o077 or info.st_size > bound):
            raise ValueError("A bounded private owned regular evidence file is required")
        data = stream.read(bound + 1)
    if len(data) > bound:
        raise ValueError("Evidence exceeded its byte limit while reading")
    return json.loads(data, object_pairs_hook=unique_object, parse_constant=lambda _: _reject_number())


def _reject_number():
    raise ValueError("Nonfinite JSON numbers are refused")
