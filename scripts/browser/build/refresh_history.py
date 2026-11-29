"""Verify immutable patch bodies and the relationship between recorded native layers."""

import hashlib
import os
from pathlib import Path
import re
import stat

from apply_patches import inventory
from export_bundle import native_source_path


def audit_history(state, receipt):
    known, history = {}, []
    for record in receipt["patches"]:
        if record.get("applied") is not True:
            raise ValueError("An unfinished historical patch must be resolved before recomposition")
        path = Path(record["patch"])
        if not path.is_absolute() or not path.is_relative_to(state) or path.resolve() != path:
            raise ValueError("A historical patch is outside the owned build state")
        info = path.lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.geteuid()
                or info.st_mode & 0o022 or not 0 < info.st_size <= 16 * 1024 * 1024):
            raise ValueError("A historical patch is not an owned bounded ordinary file")
        payload = path.read_bytes()
        checksum = hashlib.sha256(payload).hexdigest()
        if len(payload) != info.st_size or checksum != record["sha256"]:
            raise ValueError("A historical patch body differs from its receipt")
        names = [native_source_path(item["path"]) for item in record["files"]]
        if len(names) != len(set(names)) or sorted(inventory(payload.decode("utf-8"))) != sorted(names):
            raise ValueError("A historical patch inventory differs from its receipt")
        for item in record["files"]:
            name = item["path"]
            before, after = item["before_sha256"], item["after_sha256"]
            if (before is not None and not re.fullmatch(r"[0-9a-f]{64}", before)) or not re.fullmatch(r"[0-9a-f]{64}", after):
                raise ValueError("A historical source hash is invalid")
            if name in known and known[name] != before:
                raise ValueError("A historical source hash chain is broken: " + name)
            known[name] = after
        history.append({"path": str(path), "sha256": checksum, "bytes": len(payload), "files": len(names)})
    return known, history


def audit_layers(product, spawn_originals, spawn_paths, known):
    overlap = set(product["outputs"]) & set(spawn_paths)
    if "chrome/common/cm_browser_mode.cc" not in overlap:
        raise ValueError("The controlled-spawn baseline is missing the managed mode")
    for path in overlap:
        original = spawn_originals.get(path)
        if original is None or hashlib.sha256(original.encode()).hexdigest() != product["outputs"][path]:
            raise ValueError("The controlled-spawn baseline does not follow the recorded product layer")
    for path, checksum in product["outputs"].items():
        if path not in spawn_paths and known.get(path) != checksum:
            raise ValueError("A product layer output differs from its recorded final source: " + path)
