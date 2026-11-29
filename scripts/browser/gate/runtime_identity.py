"""Verify the complete owned component build without modifying its evidence."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import stat

REPOSITORY = Path(__file__).resolve().parents[3]
ENGINE_ROOT = REPOSITORY / "target/browser-engine"
SOURCE_LOCK = REPOSITORY / "scripts/browser/source-lock.json"
CORE_RELATIVE = Path("Chromium.app/Contents/MacOS/Chromium")
MAX_METADATA = 8 * 1024 * 1024
MAX_BINARIES = 4096
CHUNK = 1024 * 1024


def _fail(message):
    raise RuntimeError("Native runtime identity refused: " + message)


def _unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            _fail("duplicate metadata member")
        result[key] = value
    return result


def _stamp(metadata):
    return (metadata.st_dev, metadata.st_ino, metadata.st_size,
            metadata.st_mtime_ns, metadata.st_ctime_ns, metadata.st_mode, metadata.st_uid)


def _read_regular(path, limit=None, expected_size=None):
    descriptor = os.open(path, os.O_RDONLY | os.O_CLOEXEC | os.O_NONBLOCK | os.O_NOFOLLOW)
    try:
        before = os.fstat(descriptor)
        if not stat.S_ISREG(before.st_mode) or before.st_uid != os.geteuid():
            _fail("file is not a regular file owned by the current user")
        if limit is not None and before.st_size > limit:
            _fail("metadata exceeds its size bound")
        if expected_size is not None and before.st_size != expected_size:
            _fail("runtime binary size differs from inspection")
        digest, contents, count = hashlib.sha256(), bytearray(), 0
        while chunk := os.read(descriptor, CHUNK):
            count += len(chunk)
            if expected_size is not None and count > expected_size:
                _fail("runtime binary grew while hashing")
            if limit is not None:
                if count > limit:
                    _fail("metadata grew beyond its size bound")
                contents.extend(chunk)
            digest.update(chunk)
        if (_stamp(before) != _stamp(os.fstat(descriptor)) or
                _stamp(before) != _stamp(path.stat()) or count != before.st_size):
            _fail("file changed while hashing")
        return bytes(contents), digest.hexdigest(), count
    finally:
        os.close(descriptor)


def _metadata(path):
    if path.resolve(strict=True) != path:
        _fail("metadata has a symlink ancestor")
    contents, digest, _ = _read_regular(path, MAX_METADATA)
    value = json.loads(contents, object_pairs_hook=_unique_object)
    if not isinstance(value, dict):
        _fail("metadata is not an object")
    return value, digest


def _path(text, root):
    if not isinstance(text, str):
        _fail("path is not a string")
    path = Path(text)
    if not path.is_absolute() or str(path) != text or ".." in path.parts:
        _fail("path is not an absolute normalized path")
    resolved = path.resolve(strict=True)
    if not path.is_relative_to(root) or not resolved.is_relative_to(root) or resolved == root:
        _fail("path leaves the owned output")
    return path, resolved


def _manifest_digest(rows):
    return hashlib.sha256(json.dumps(
        rows, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def _runtime_paths(output):
    framework = output / "Chromium.app/Contents/Frameworks/Chromium Framework.framework"
    paths = {output / CORE_RELATIVE, framework / "Chromium Framework"}
    paths.update(output.glob("*.dylib"))
    paths.update(framework.rglob("*.dylib"))
    for helper in framework.rglob("*.app"):
        metadata_path, resolved = _path(str(helper / "Contents/Info.plist"), output)
        content, _, _ = _read_regular(resolved, MAX_METADATA)
        if metadata_path.resolve(strict=True) != resolved:
            _fail("helper metadata changed while reading")
        executable = plistlib.loads(content).get("CFBundleExecutable")
        if not isinstance(executable, str) or "/" in executable or executable in ("", ".", ".."):
            _fail("invalid helper executable name")
        paths.add(helper / "Contents/MacOS" / executable)
    if len(paths) > MAX_BINARIES:
        _fail("runtime inventory exceeds its bound")
    return {str(path) for path in paths}


def _full_compile(state, output):
    for path in sorted(state.glob("*-compile.json"), reverse=True):
        report, digest = _metadata(path)
        commands = report.get("commands")
        if not isinstance(commands, list) or not commands or not isinstance(commands[0], list):
            _fail("malformed compile receipt")
        if commands[0][-1:] != ["chrome"]:
            continue
        command = commands[0]
        if (len(commands) != 1 or command[:3] != [
                str(output.parents[1] / "third_party/ninja/ninja"), "-C", str(output)] or
                report.get("cwd") != str(output.parents[1]) or
                report.get("stage") != "compile" or report.get("status") != "complete"):
            _fail("latest full Chrome compile did not complete for this output")
        return path, report, digest
    _fail("no full Chrome compile receipt")


def capture_runtime_identity(core: Path) -> dict:
    """Hash the same complete build before and after a real runtime diagnostic."""
    root = ENGINE_ROOT
    work = root / "macos-arm64"
    output = work / "src/out/CmGate"
    state = work / "native-build"
    if root.resolve(strict=True) != root or Path(core) != output / CORE_RELATIVE:
        _fail("only the fixed owned macOS gate output is accepted")
    lock, lock_digest = _metadata(SOURCE_LOCK)
    pin = lock["platforms"]["macos-arm64"]
    root_marker, _ = _metadata(root / ".cm-browser-prepare.json")
    marker, _ = _metadata(work / ".cm-browser-prepare.json")
    if (root_marker != {"kind": "budget-root", "owner": "claude-manager/browser-prepare-v1"} or
            marker != {"kind": "checkout", "owner": "claude-manager/browser-prepare-v1",
                       "platform": "macos-arm64", "source_lock_sha256": lock_digest}):
        _fail("source preparation ownership differs")
    if output.resolve(strict=True) != output or state.resolve(strict=True) != state:
        _fail("build directories have symlink ancestors")
    inspection_path = inspection = inspection_digest = None
    for path in sorted(state.glob("bundle-inspection-*.json"), reverse=True):
        candidate, digest = _metadata(path)
        if type(candidate.get("schema_version")) is int and candidate["schema_version"] == 1:
            inspection_path, inspection, inspection_digest = path, candidate, digest
            break
    if inspection is None:
        _fail("no schema 1 bundle inspection")
    compile_path, compile_report, compile_digest = _full_compile(state, output)
    for report in (inspection, compile_report):
        if (report.get("source_revision") != pin["revision"] or
                report.get("source_lock_sha256") != lock_digest):
            _fail("source pin differs from the source lock")
    if (inspection.get("compile_receipt") != str(compile_path) or
            inspection.get("bundle") != str(output / "Chromium.app") or
            inspection.get("version") != pin["version"] or
            inspection.get("component_build") is not True or
            inspection.get("private_cdp_gate_build") is not True or
            inspection.get("mock_keychain_gate_only") is not True):
        _fail("inspection does not describe the latest gate build")
    rows = inspection.get("runtime_manifest")
    if not isinstance(rows, list) or not 1 <= len(rows) <= MAX_BINARIES:
        _fail("invalid runtime manifest size")
    paths, resolved_paths, by_path = [], set(), {}
    for row in rows:
        if (not isinstance(row, dict) or set(row) != {"path", "bytes", "sha256"} or
                type(row["bytes"]) is not int or row["bytes"] <= 0 or
                not isinstance(row["sha256"], str) or not re.fullmatch(r"[0-9a-f]{64}", row["sha256"])):
            _fail("invalid runtime manifest member")
        path, resolved = _path(row["path"], output)
        if str(path) in by_path or resolved in resolved_paths:
            _fail("duplicate runtime binary")
        paths.append(str(path))
        by_path[str(path)] = row
        resolved_paths.add(resolved)
    if (paths != sorted(paths) or
            _manifest_digest(rows) != inspection.get("runtime_manifest_sha256")):
        _fail("runtime manifest order or digest differs")
    if set(paths) != _runtime_paths(output):
        _fail("runtime binary inventory differs from inspection")
    records = []
    for key in ("main", "framework"):
        record = inspection.get(key)
        if not isinstance(record, dict):
            _fail("missing binary description")
        records.append(record)
    for key in ("helpers", "component_libraries", "bundled_libraries"):
        group = inspection.get(key)
        if not isinstance(group, list) or any(not isinstance(record, dict) for record in group):
            _fail("missing binary group")
        records.extend(group)
    if (len(records) != len(rows) or len({record.get("path") for record in records}) != len(rows) or
            inspection["main"].get("path") != str(core)):
        _fail("main or binary descriptions differ from manifest")
    for record in records:
        if {key: record.get(key) for key in ("path", "bytes", "sha256")} != by_path.get(record.get("path")):
            _fail("binary description differs from manifest")
    for row in rows:
        path, resolved = _path(row["path"], output)
        _, digest, size = _read_regular(resolved, expected_size=row["bytes"])
        if (size != row["bytes"] or digest != row["sha256"] or
                path.resolve(strict=True) != resolved):
            _fail("runtime binary bytes differ from inspection")
    if set(paths) != _runtime_paths(output):
        _fail("runtime inventory changed while hashing")
    if (_metadata(inspection_path)[1] != inspection_digest or
            _metadata(compile_path)[1] != compile_digest or _metadata(SOURCE_LOCK)[1] != lock_digest):
        _fail("build evidence changed while hashing")
    return {"schema_version": 1, "inspection": str(inspection_path),
            "inspection_sha256": inspection_digest,
            "manifest_sha256": inspection["runtime_manifest_sha256"],
            "binary_count": len(rows), "source_revision": pin["revision"],
            "source_lock_sha256": lock_digest, "version": pin["version"],
            "compile_receipt": str(compile_path), "compile_receipt_sha256": compile_digest,
            "core": str(core)}
