"""Bind the owned one-line GN interpreter overlay to the actual Chrome build."""

from datetime import datetime, timedelta
import difflib
import hashlib
from pathlib import Path
import re

from core_manifest import ordinary, read_json, regular_digest

OLD = Path("D:/cm-browser-core-gate/a439552780d64d54903e6a61a5c29647")
REVISION = "1aa07b638799e59656559ae6c6649d4b197f555e"
ORIGINAL_SHA256 = "d923b0f1a4ebaa0fd505a2b685fa7fdf84e25ddfcd6394e6ed6bfdc2fecd541d"
DISPATCHER_SHA256 = "28c2c98291ab7f05a2c37a42c7b07f0d81cf6f14131d3e25374edf49153e6f00"
ORIGINAL_LINE = b'script_executable = "//third_party/cpython3/host/bin/python3"\n'
SCOPE = "owned_build_configuration_only"
FIELDS = {"owner", "source_revision", "created_at", "scope", "path", "before_path", "before_sha256",
          "after_sha256", "dispatcher", "dispatcher_sha256", "patch", "patch_sha256", "native_cpp_changed",
          "existing_native_tests_reexecuted"}


def same_path(value, expected):
    return isinstance(value, str) and Path(value) == expected


def contents(path, root, maximum):
    ordinary(path, root)
    checksum, _, _ = regular_digest(path, bound=maximum)
    value = path.read_bytes()
    if len(value) > maximum or hashlib.sha256(value).hexdigest() != checksum:
        raise ValueError("Owned GN configuration changed while reading")
    return value, checksum


def verify(report, compiled, source, state, *, old=OLD):
    selected = report.get("dotfile_configuration_sha256")
    path = state / "gn-default-script.json"
    if (not isinstance(selected, str) or not re.fullmatch(r"[0-9a-f]{64}", selected) or
            not same_path(report.get("dotfile_configuration"), path) or
            report.get("dotfile_configuration_scope") != SCOPE or
            compiled.get("dotfile_configuration_sha256") != selected or report.get("source_revision") != REVISION):
        raise ValueError("The full Chrome build is not bound to its owned GN configuration")
    ordinary(path, state)
    value, checksum = read_json(path, bound=65536)
    if not isinstance(value, dict) or set(value) != FIELDS or checksum != selected:
        raise ValueError("Exact GN configuration receipt bytes are required")
    try:
        created = datetime.fromisoformat(value["created_at"])
    except (ValueError, TypeError):
        raise ValueError("A bounded UTC GN configuration timestamp is required") from None
    if not isinstance(value["created_at"], str) or len(value["created_at"]) > 40 or created.utcoffset() != timedelta(0):
        raise ValueError("A UTC GN configuration timestamp is required")
    dispatcher = old / "gn-dispatcher/attempt-3/gn-python.exe"
    backup, patch = state / "gn-before-default-script.gn", state / "gn-default-script.patch"
    if (value["owner"] != "claude-manager/windows-gn-default-script-v1" or value["source_revision"] != REVISION or
            value["scope"] != SCOPE or value["native_cpp_changed"] is not False or
            value["existing_native_tests_reexecuted"] is not False or
            not same_path(value["path"], source / ".gn") or not same_path(value["before_path"], backup) or
            not same_path(value["patch"], patch) or not same_path(value["dispatcher"], dispatcher) or
            not same_path(report.get("script_executable"), dispatcher) or
            value["dispatcher_sha256"] != DISPATCHER_SHA256 or report.get("script_executable_sha256") != DISPATCHER_SHA256):
        raise ValueError("The reviewed build-only GN interpreter scope changed")
    original, before_sha = contents(backup, state, 65536)
    if before_sha != ORIGINAL_SHA256 or value["before_sha256"] != before_sha or original.count(ORIGINAL_LINE) != 1:
        raise ValueError("The original pinned GN dotfile differs")
    ordinary(dispatcher, old)
    if regular_digest(dispatcher, bound=4 * 1024**2)[0] != DISPATCHER_SHA256:
        raise ValueError("The actual verified native GN dispatcher changed")
    replacement = ('script_executable = "' + dispatcher.as_posix() + '"\n').encode()
    expected = original.replace(ORIGINAL_LINE, replacement, 1)
    current, after_sha = contents(source / ".gn", source, 65536)
    if (current != expected or value["after_sha256"] != after_sha or report.get("dotfile_sha256") != after_sha):
        raise ValueError("GN dotfile changes exceeded the single reviewed assignment")
    difference, diff_sha = contents(patch, state, 65536)
    expected_diff = "".join(difflib.unified_diff(original.decode().splitlines(keepends=True),
        expected.decode().splitlines(keepends=True), fromfile="a/.gn", tofile="b/.gn")).encode()
    if difference != expected_diff or value["patch_sha256"] != diff_sha or read_json(path, bound=65536)[1] != selected:
        raise ValueError("The actual GN diff or its receipt changed")
    return {"receipt_sha256": selected, "dotfile_sha256": after_sha,
            "dispatcher_sha256": DISPATCHER_SHA256, "scope": SCOPE}
