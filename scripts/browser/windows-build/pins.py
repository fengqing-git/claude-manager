"""Read the Windows source pin and its approved official archive from the repository locks."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import re

PLATFORM = "windows-x64"
HERE = Path(__file__).resolve().parent
LOCKS = HERE.parent


def _read(name):
    path = LOCKS / name
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 65536:
        raise ValueError("Expected a small ordinary lock file: " + name)
    data = path.read_bytes()
    return json.loads(data.decode("utf-8")), hashlib.sha256(data).hexdigest()


def source_pin():
    lock, digest = _read("source-lock.json")
    target = lock["platforms"][PLATFORM]
    if (target.get("target_os"), target.get("target_cpu")) != ("win", "x64"):
        raise ValueError("The Windows source pin has the wrong target")
    if not re.fullmatch(r"[0-9a-f]{40}", target.get("revision", "")) or not re.fullmatch(
            r"[0-9]+(?:\.[0-9]+){3}", target.get("version", "")):
        raise ValueError("The Windows source pin is invalid")
    return {"version": target["version"], "revision": target["revision"],
            "depot_tools_revision": lock["depot_tools"]["revision"], "source_lock_sha256": digest}


def archive_rule():
    pin = source_pin()
    lock, digest = _read("archive-lock.json")
    rule = lock.get("imports", {}).get(PLATFORM)
    if not isinstance(rule, dict):
        raise ValueError("No official Windows source archive is approved")
    archive = rule["archive"]
    filename = "chromium-" + pin["version"] + ".tar.xz"
    expected_url = ("https://commondatastorage.googleapis.com/chromium-browser-official/" + filename
                    + "?generation=" + archive["generation"])
    if (rule.get("chromium_version") != pin["version"] or rule.get("source_revision") != pin["revision"]
            or rule.get("dependency_path") != "src/third_party/webrtc" or archive.get("filename") != filename
            or archive.get("url") != expected_url or not re.fullmatch(r"[0-9]+", archive["generation"])
            or not re.fullmatch(r"[0-9a-f]{64}", archive.get("sha256", ""))
            or not re.fullmatch(r"[0-9a-f]{40}", rule.get("expected_git_revision", ""))):
        raise ValueError("The approved Windows archive differs from the Windows source pin")
    return {**rule, "archive_lock_sha256": digest}


def source_artifacts():
    """Return observed hashes of downloaded (non-Git) tools for the pinned Windows revision."""
    path = HERE / "source-artifacts.json"
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 65536:
        raise ValueError("The Windows source artifact lock is missing")
    pinned = json.loads(path.read_text(encoding="utf-8")).get(source_pin()["revision"])
    if not isinstance(pinned, dict):
        raise ValueError("No observed source artifacts are recorded for the Windows source pin")
    return pinned
