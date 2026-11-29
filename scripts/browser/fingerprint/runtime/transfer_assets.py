"""Explicit private Canvas transfer probe; the inline configuration remains bounded."""

import hashlib
import json
import os
from pathlib import Path
import re
import stat

from .compact import compact_script
from .config import private_directory
from .media_assets import context_limit as media_context_limit

FILE = "fingerprint-canvas-transfer.js"
SOURCE_LIMIT = 32768
EVIDENCE_LIMIT = 2 * 1024 * 1024
CONTEXTS = {"canvasTransferMain": "main", "canvasTransferIframe": "iframe", "canvasTransferOop": "oopif"}
PREFIX = "async function canvasTransferSample(options = {}) {"


def selected(manifest):
    if not isinstance(manifest, dict):
        raise ValueError("A private Canvas transfer manifest is required")
    enabled = manifest.get("canvas_transfers", False)
    version, size = manifest.get("canvas_transfer_profile_version"), manifest.get("canvas_transfer_source_bytes", 0)
    if type(enabled) is not bool or type(size) is not int:
        raise ValueError("Explicit Canvas transfer mode and size are required")
    if enabled:
        if type(version) is not int or version != 1:
            raise ValueError("Only Canvas transfer profile v1 is supported")
    elif version is not None or manifest.get("canvas_transfer_source_sha256") is not None or size != 0:
        raise ValueError("Unrequested Canvas transfer claims are refused")
    return enabled


def context_limit(manifest):
    if not isinstance(manifest, dict):
        return media_context_limit(manifest)
    return media_context_limit(manifest) + (21 if selected(manifest) else 0)


def sample_source():
    data = (Path(__file__).resolve().parents[1] / "canvas_transfer/probe.js").read_bytes()
    if not 0 < len(data) <= SOURCE_LIMIT:
        raise ValueError("Owned Canvas transfer probe exceeds its bound")
    body = compact_script(data.decode("utf-8")).rstrip(";\n")
    source = PREFIX + "\nconst probe=" + body + ";\n" + """
const value=await probe(options);
return {kind:'cm-canvas-transfer-observation-v1',realm:{globalType:globalThis.constructor.name,
document:typeof document==='object',origin:globalThis.origin,locationOrigin:location.origin,
secure:isSecureContext,embedded:window!==window.top,visible:document.visibilityState==='visible'},value};
}
"""
    if "\0" in source or len(source.encode()) > SOURCE_LIMIT:
        raise ValueError("Standalone Canvas transfer source exceeds its unchanged bound")
    return source


def write_asset(output, enabled):
    output = private_directory(output)
    if type(enabled) is not bool:
        raise ValueError("Canvas transfer opt-in must be boolean")
    if not enabled:
        return {"canvas_transfers": False, "canvas_transfer_profile_version": None,
                "canvas_transfer_source_sha256": None, "canvas_transfer_source_bytes": 0}
    data = sample_source().encode()
    fd = os.open(output / FILE, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as stream:
        os.fchmod(stream.fileno(), 0o600)
        stream.write(data)
    return {"canvas_transfers": True, "canvas_transfer_profile_version": 1,
            "canvas_transfer_source_sha256": hashlib.sha256(data).hexdigest(),
            "canvas_transfer_source_bytes": len(data)}


def read_asset(output, manifest):
    output = private_directory(output)
    enabled = selected(manifest)
    try:
        fd = os.open(output / FILE, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except FileNotFoundError:
        if enabled:
            raise ValueError("Selected Canvas transfer source is missing") from None
        return None
    with os.fdopen(fd, "rb") as stream:
        before = os.fstat(stream.fileno())
        if (not enabled or not stat.S_ISREG(before.st_mode) or before.st_nlink != 1
                or before.st_uid != os.geteuid() or stat.S_IMODE(before.st_mode) != 0o600
                or not 0 < before.st_size <= SOURCE_LIMIT):
            raise ValueError("Expected a private owned bounded Canvas transfer source")
        data = stream.read(SOURCE_LIMIT + 1)
        after = os.fstat(stream.fileno())
    stamp = lambda row: (row.st_dev, row.st_ino, row.st_size, row.st_uid, row.st_mode, row.st_nlink,
                         row.st_mtime_ns, row.st_ctime_ns)
    if (stamp(before) != stamp(after) or len(data) != before.st_size
            or len(data) != manifest.get("canvas_transfer_source_bytes")
            or hashlib.sha256(data).hexdigest() != manifest.get("canvas_transfer_source_sha256")):
        raise ValueError("Private Canvas transfer source changed or differs from its manifest")
    source = data.decode("utf-8")
    if not source.startswith(PREFIX) or "\0" in source:
        raise ValueError("Expected a standalone Canvas transfer function")
    return source


def save_observation(output, name, value):
    output = private_directory(output)
    if not re.fullmatch(r"fingerprint-context-[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}-[123]-canvasTransfer(?:Main|Iframe|Oop)\.json", name):
        raise ValueError("Canonical private Canvas transfer evidence name required")
    data = json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()
    if not 0 < len(data) <= EVIDENCE_LIMIT:
        raise ValueError("Canvas transfer evidence exceeds its dedicated bound")
    fd = os.open(output / name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as stream:
        os.fchmod(stream.fileno(), 0o600)
        stream.write(data)
