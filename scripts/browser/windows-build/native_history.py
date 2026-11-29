"""Validate the preserved delta chain before trusting its latest source hashes."""

import hashlib
import json
from pathlib import PurePosixPath
import re

HISTORY = "patch-history.json"
SHA256 = re.compile(r"[0-9a-f]{64}")
# One record per delta file: larger than read_json's limit for small state files.
HISTORY_LIMIT = 4 * 1024 * 1024
# A combined patch receipt lists every patched file, also beyond read_json's limit.
RECEIPT_LIMIT = 1024 * 1024


def read_bounded(path, limit, label):
    if path.is_symlink() or not path.is_file() or path.stat().st_size > limit:
        raise ValueError(f"Expected a bounded ordinary {label}: {path}")
    return json.loads(path.read_text(encoding="utf-8"))


def read_history(path):
    return read_bounded(path, HISTORY_LIMIT, "patch history")


def read_receipt(path):
    return read_bounded(path, RECEIPT_LIMIT, "patch receipt")


def checked_hash(value, optional=False):
    if optional and value is None:
        return
    if not isinstance(value, str) or not SHA256.fullmatch(value):
        raise ValueError("Invalid native patch history hash")


def sources(state, patched):
    expected = {}
    for item in patched["patches"]:
        if item["applied"]:
            expected.update({entry["path"]: entry["after_sha256"] for entry in item["files"]})
    current = patched["patches"][0]["sha256"]
    checked_hash(current)
    history = state / HISTORY
    if not history.exists():
        return expected, current
    records = read_history(history)["applied"]
    if not isinstance(records, list) or not records:
        raise ValueError("Empty native patch history")
    for record in records:
        for name in ("delta_sha256", "from_combined_sha256", "to_combined_sha256"):
            checked_hash(record[name])
        if record["from_combined_sha256"] != current:
            raise ValueError("Native patch history is not a continuous chain")
        delta = state / "patches" / ("delta-" + record["delta_sha256"][:16] + ".patch")
        if delta.is_symlink() or hashlib.sha256(delta.read_bytes()).hexdigest() != record["delta_sha256"]:
            raise ValueError("Preserved native delta changed")
        seen = set()
        for entry in record["files"]:
            name = entry["path"]
            path = PurePosixPath(name)
            if (not name or path.is_absolute() or ".." in path.parts or "\\" in name
                    or ":" in name or name in seen):
                raise ValueError("Unsafe or repeated native delta path")
            seen.add(name)
            checked_hash(entry["before_sha256"], optional=True)
            checked_hash(entry["after_sha256"])
            if name in expected and entry["before_sha256"] != expected[name]:
                raise ValueError("Native delta does not start at its recorded source hash")
            expected[name] = entry["after_sha256"]
        if not seen:
            raise ValueError("Native delta has no source files")
        current = record["to_combined_sha256"]
    return expected, current
