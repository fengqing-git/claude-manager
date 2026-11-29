"""Verify every physically staged gate runtime file before and after execution."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import stat

MAX_MANIFEST = 8 * 1024 * 1024
MAX_FILE = 4 * 1024**3
MAX_TOTAL = 16 * 1024**3


def ordinary(path: Path, root: Path):
    if not path.is_relative_to(root) or path.resolve(strict=True) != path:
        raise ValueError("Canonical staged runtime path required")
    for member in (path, *path.parents):
        info = member.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise ValueError("Reparse staged runtime path refused")
        if member == root:
            break


def regular_digest(path, expected=None, *, bound=MAX_FILE):
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    descriptor = os.open(path, flags)
    try:
        before = os.fstat(descriptor)
        if (not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or not 0 <= before.st_size <= bound or
                getattr(before, "st_file_attributes", 0) & 0x400 or
                (expected is not None and before.st_size != expected)):
            raise ValueError("Invalid staged runtime file shape")
        digest = hashlib.sha256()
        total = 0
        while data := os.read(descriptor, 1024 * 1024):
            total += len(data)
            if total > before.st_size:
                raise ValueError("Staged runtime file grew during hashing")
            digest.update(data)
        after = os.fstat(descriptor)
        if (total != before.st_size or (before.st_dev, before.st_ino, before.st_mtime_ns, before.st_size) !=
                (after.st_dev, after.st_ino, after.st_mtime_ns, after.st_size)):
            raise ValueError("Staged runtime changed during hashing")
        return digest.hexdigest(), total, before
    finally:
        os.close(descriptor)


def relative_name(value):
    if not isinstance(value, str) or not 1 <= len(value) <= 512:
        raise ValueError("Invalid runtime relative path")
    path = PurePosixPath(value)
    if path.is_absolute() or value != path.as_posix() or any(part in {".", ".."} for part in path.parts):
        raise ValueError("Runtime path traversal refused")
    for part in path.parts:
        if (not re.fullmatch(r"[A-Za-z0-9_.+\-]+", part) or part.endswith((".", " ")) or
                part.split(".")[0].upper() in {"CON", "PRN", "AUX", "NUL", *["COM" + str(i) for i in range(1, 10)],
                                              *["LPT" + str(i) for i in range(1, 10)]}):
            raise ValueError("Ambiguous Windows runtime path refused")
    return path


def read_json(path, *, bound=MAX_MANIFEST):
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    descriptor = os.open(path, flags)
    try:
        before = os.fstat(descriptor)
        if (not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or not 0 < before.st_size <= bound or
                getattr(before, "st_file_attributes", 0) & 0x400):
            raise ValueError("Invalid ordinary runtime metadata")
        raw = bytearray()
        while len(raw) <= bound:
            block = os.read(descriptor, min(65536, bound + 1 - len(raw)))
            if not block:
                break
            raw.extend(block)
        after = os.fstat(descriptor)
        if (len(raw) != before.st_size or before.st_size != after.st_size or before.st_mtime_ns != after.st_mtime_ns):
            raise ValueError("Runtime metadata changed while reading")
    finally:
        os.close(descriptor)
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError("Duplicate runtime metadata key")
            result[key] = value
        return result
    def reject_constant(value):
        raise ValueError("Non-finite runtime metadata value")
    return json.loads(raw.decode("utf-8", errors="strict"), object_pairs_hook=unique,
                      parse_constant=reject_constant), hashlib.sha256(raw).hexdigest()


def inventory(core):
    result = []
    for path in core.rglob("*"):
        ordinary(path, core)
        if path.is_dir():
            continue
        if not stat.S_ISREG(path.lstat().st_mode):
            raise ValueError("Nonregular runtime inventory member")
        result.append(path.relative_to(core).as_posix())
        if len(result) > 20000:
            raise ValueError("Runtime inventory exceeds its bound")
    return sorted(result)


def capture(root):
    if root != root.resolve(strict=True):
        raise ValueError("Canonical runtime root required")
    core = root / "core"
    ordinary(core, root)
    manifest_path = root / "core-stage.json"
    ordinary(manifest_path, root)
    manifest, metadata_digest = read_json(manifest_path)
    ordinary(root / "source-lock.json", root)
    lock, lock_digest = read_json(root / "source-lock.json", bound=65536)
    pin = lock["platforms"]["windows-x64"]
    if (not isinstance(manifest, dict) or manifest.get("kind") != "physical_windows_gate_core_stage_v1" or
            manifest.get("run_id") != root.name or manifest.get("platform") != "windows-x64" or
            manifest.get("version") != pin["version"] or manifest.get("source_revision") != pin["revision"] or
            manifest.get("source_lock_sha256") != lock_digest or manifest.get("cm_browser_gate_build") is not True or
            manifest.get("native_tests_passed") is not True or type(manifest.get("compile_exit")) is not int or
            manifest.get("compile_exit") != 0 or
            manifest.get("source_acl_modified") is not False):
        raise ValueError("Staged Core provenance differs from the pinned gate build")
    files = manifest.get("files")
    if not isinstance(files, list) or not 1 <= len(files) <= 20000:
        raise ValueError("Invalid staged runtime manifest size")
    names, folded, total = [], set(), 0
    for row in files:
        if (not isinstance(row, dict) or set(row) != {"path", "bytes", "sha256", "source_file_id", "copy_file_id"} or
                type(row["bytes"]) is not int or not 0 <= row["bytes"] <= MAX_FILE or
                not isinstance(row["sha256"], str) or not re.fullmatch(r"[0-9a-f]{64}", row["sha256"]) or
                any(type(row[key]) is not int or row[key] <= 0 for key in ("source_file_id", "copy_file_id")) or
                row["source_file_id"] == row["copy_file_id"]):
            raise ValueError("Invalid staged runtime manifest member")
        relative = relative_name(row["path"])
        path = core / relative
        ordinary(path, core)
        if row["path"].lower() in folded:
            raise ValueError("Aliased runtime manifest member")
        folded.add(row["path"].lower())
        names.append(row["path"])
        digest, size, info = regular_digest(path, row["bytes"])
        if digest != row["sha256"] or info.st_ino != row["copy_file_id"]:
            raise ValueError("Staged Core bytes or physical file identity changed")
        total += size
        if total > MAX_TOTAL:
            raise ValueError("Staged Core total exceeds the diagnostic bound")
    if names != sorted(names) or "chrome.exe" not in names or names != inventory(core):
        raise ValueError("Staged Core runtime inventory differs")
    if read_json(manifest_path)[1] != metadata_digest or read_json(root / "source-lock.json", bound=65536)[1] != lock_digest:
        raise ValueError("Staged Core provenance changed during hashing")
    return {"platform": "windows-x64", "version": pin["version"], "source_revision": pin["revision"],
            "source_lock_sha256": lock_digest, "stage_manifest_sha256": metadata_digest,
            "file_count": len(files), "bytes": total, "private_pipe_gate_build": True}
