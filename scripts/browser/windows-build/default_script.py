"""Bind nested GN evaluations to the verified owned interpreter dispatcher."""

from datetime import datetime, timezone
import difflib
import hashlib
import json
import os
from pathlib import PureWindowsPath
import subprocess

ORIGINAL_LINE = b'script_executable = "//third_party/cpython3/host/bin/python3"\n'
RECEIPT = "gn-default-script.json"
SCOPE = "owned_build_configuration_only"


def pinned_dotfile_sha256(source):
    data = subprocess.check_output(["C:/Program Files/Git/cmd/git.exe", "--no-optional-locks", "-C", str(source),
                                    "show", "HEAD:.gn"])
    return hashlib.sha256(data).hexdigest()


def render(data, interpreter, expected_sha256=None):
    if expected_sha256 is None or hashlib.sha256(data).hexdigest() != expected_sha256:
        raise ValueError("The pinned GN dotfile differs from its preserved original")
    path = PureWindowsPath(interpreter)
    if (not path.is_absolute() or not path.drive or any(value in interpreter for value in ('$', '"', '\n', '\r', '\0'))
            or ".." in path.parts):
        raise ValueError("An absolute literal Windows dispatcher path is required")
    if data.count(ORIGINAL_LINE) != 1:
        raise ValueError("Expected exactly one pinned GN interpreter assignment")
    replacement = ('script_executable = "' + path.as_posix() + '"\n').encode()
    return data.replace(ORIGINAL_LINE, replacement, 1)


def configuration(previous, source, state):
    from native_context import REVISION, file_hash
    from prepare_support import read_json
    from toolchain_config import extended

    receipt = state / RECEIPT
    if file_hash(receipt) is None:
        return None
    item = read_json(receipt)
    interpreter = extended(previous)
    original_sha256 = pinned_dotfile_sha256(source)
    backup = state / "gn-before-default-script.gn"
    patch = state / "gn-default-script.patch"
    if (item.get("owner") != "claude-manager/windows-gn-default-script-v1"
            or item.get("source_revision") != REVISION or item.get("scope") != SCOPE
            or item.get("path") != str(source / ".gn")
            or item.get("before_path") != str(backup)
            or item.get("before_sha256") != original_sha256
            or file_hash(backup) != original_sha256
            or item.get("dispatcher") != str(interpreter)
            or item.get("dispatcher_sha256") != file_hash(interpreter)
            or item.get("patch") != str(patch)
            or item.get("patch_sha256") != file_hash(patch)):
        raise ValueError("The owned GN default interpreter provenance changed")
    expected = render(backup.read_bytes(), str(interpreter), original_sha256)
    digest = hashlib.sha256(expected).hexdigest()
    if item.get("after_sha256") != digest or file_hash(source / ".gn") != digest:
        raise ValueError("The owned GN default interpreter overlay changed")
    return item


def main():
    from native_context import REVISION, context, file_hash, git
    from prepare_support import atomic_json, preparation_lock
    from toolchain_config import extended

    previous, _, work, source, state, environment, guard = context(require_patches=True)
    interpreter = extended(previous)
    path = source / ".gn"
    receipt = state / RECEIPT
    backup = state / "gn-before-default-script.gn"
    patch = state / "gn-default-script.patch"
    if any(value.exists() or value.is_symlink() for value in (receipt, backup, patch)):
        raise ValueError("Preserve the existing GN interpreter overlay evidence")
    with preparation_lock(work.parent):
        guard()
        original_sha256 = pinned_dotfile_sha256(source)
        if file_hash(path) != original_sha256:
            raise ValueError("The pinned original GN dotfile changed")
        original = path.read_bytes()
        if git(source, environment, "hash-object", ".gn") != git(source, environment, "rev-parse", "HEAD:.gn"):
            raise ValueError("The GN dotfile differs from the pinned source object")
        rendered = render(original, str(interpreter), original_sha256)
        with backup.open("xb") as stream:
            stream.write(original)
        difference = "".join(difflib.unified_diff(original.decode().splitlines(keepends=True),
                rendered.decode().splitlines(keepends=True), fromfile="a/.gn", tofile="b/.gn"))
        with patch.open("xb") as stream:
            stream.write(difference.encode())
        temporary = state / "gn-default-script-new.gn"
        with temporary.open("xb") as stream:
            stream.write(rendered)
        os.replace(temporary, path)
        report = {"owner": "claude-manager/windows-gn-default-script-v1",
                  "source_revision": REVISION, "created_at": datetime.now(timezone.utc).isoformat(),
                  "scope": SCOPE, "path": str(path), "before_path": str(backup),
                  "before_sha256": original_sha256, "after_sha256": file_hash(path),
                  "dispatcher": str(interpreter), "dispatcher_sha256": file_hash(interpreter),
                  "patch": str(patch), "patch_sha256": file_hash(patch),
                  "native_cpp_changed": False, "existing_native_tests_reexecuted": False}
        atomic_json(receipt, report)
        configuration(previous, source, state)
    print(json.dumps({"receipt": str(receipt), "sha256": file_hash(receipt), "scope": SCOPE}))


if __name__ == "__main__":
    main()
