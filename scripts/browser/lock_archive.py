#!/usr/bin/env python3
"""Derive archive-lock.json from a downloaded official source archive.

The archive must already be complete at source-archives/<name>.part (or its final
name) under the managed budget root. Nothing in it is executed or unpacked: the
tool checks Google's published size and MD5, the pinned DEPS and VERSION bytes
and, when the pinned WebRTC Git checkout is present, that the archived WebRTC
tree equals it byte for byte.
"""

import argparse
import base64
import hashlib
import json
import re
import subprocess
import sys
import tarfile
import urllib.request
from pathlib import Path

from official_archive import DEPENDENCY, relative_path
from prepare import REPOSITORY
from prepare_support import (PreparationError, atomic_json, checkout_paths, child_environment,
                             load_lock, verify_checkout)

HERE = Path(__file__).resolve().parent
BUCKET = "chromium-browser-official"
MAX_MEMBER = 256 * 1024 * 1024


def metadata(name):
    url = f"https://storage.googleapis.com/storage/v1/b/{BUCKET}/o/{name}"
    with urllib.request.urlopen(url, timeout=60) as incoming:
        raw = incoming.read(65537)
    value = json.loads(raw)
    if len(raw) > 65536 or value.get("name") != name or not re.fullmatch(r"[0-9]+", value.get("generation", "")):
        raise PreparationError("Unexpected official archive metadata")
    return value


def digests(path):
    sha, md5 = hashlib.sha256(), hashlib.md5(usedforsecurity=False)
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
            md5.update(chunk)
    return sha.hexdigest(), base64.b64encode(md5.digest()).decode("ascii")


def selected(archive, version):
    prefix = f"chromium-{version}/"
    tree = prefix + "third_party/webrtc/"
    controls, files = {}, []
    with tarfile.open(archive, "r|xz") as package:
        for member in package:
            control = member.name in (prefix + "DEPS", prefix + "chrome/VERSION")
            if member.isdir() or not (control or member.name.startswith(tree)):
                continue
            if not member.isfile() or member.size > MAX_MEMBER:
                raise PreparationError("Selected members must be bounded ordinary files")
            with package.extractfile(member) as stream:
                data = stream.read()
            if control:
                controls[member.name[len(prefix):]] = data
                continue
            name = member.name[len(tree):]
            relative_path(name)
            files.append({"path": name, "bytes": len(data), "executable": bool(member.mode & 0o111),
                          "sha256": hashlib.sha256(data).hexdigest()})
    files.sort(key=lambda entry: entry["path"])
    if len(controls) != 2 or len(files) < 1000 or len({entry["path"] for entry in files}) != len(files):
        raise PreparationError("The archive lacks its controls or WebRTC tree")
    return controls, files


def same_as_checkout(checkout, files):
    """True when every archived file is the checked-out one; extra Git files are listed."""
    for entry in files:
        path = checkout / entry["path"]
        if path.is_symlink() or not path.is_file():
            return False, []
        data = path.read_bytes()
        if (hashlib.sha256(data).hexdigest() != entry["sha256"]
                or bool(path.stat().st_mode & 0o111) != entry["executable"]):
            return False, []
    tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=checkout).decode().split("\0")
    archived = {entry["path"] for entry in files}
    return True, sorted(name for name in tracked if name and name not in archived)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--platform", choices=("macos-arm64", "windows-x64"), default="macos-arm64")
    parser.add_argument("--work-dir", type=Path)
    parser.add_argument("--write", action="store_true", help="Replace archive-lock.json")
    options = parser.parse_args()
    lock, _ = load_lock(HERE / "source-lock.json")
    target = lock["platforms"][options.platform]
    if any(value["revision"] != target["revision"] for value in lock["platforms"].values()):
        raise PreparationError("Both platforms must share one pin")
    root, work = checkout_paths(REPOSITORY, options.platform, options.work_dir)
    environment = child_environment(root, work / "depot_tools")
    verify_checkout("git", work / "src", lock["chromium_repository"], target["revision"], environment)
    name = f"chromium-{target['version']}.tar.xz"
    final = root / "source-archives" / name
    partial = final.with_name(name + ".part")
    if not final.exists():
        if partial.is_symlink() or not partial.is_file():
            raise PreparationError("Download the official archive first")
        partial.rename(final)
    published = metadata(name)
    sha, md5 = digests(final)
    if final.stat().st_size != int(published["size"]) or md5 != published["md5Hash"]:
        raise PreparationError("The archive differs from Google's published size or MD5")
    controls, files = selected(final, target["version"])
    for path, data in controls.items():
        if data != subprocess.check_output(["git", "show", "HEAD:" + path], cwd=work / "src", env=environment):
            raise PreparationError("The archived controls differ from the pinned Git source: " + path)
    match = re.search(rb"webrtc_git'\) \+ '/src\.git' \+ '@' \+ '([0-9a-f]{40})'", controls["DEPS"])
    if not match:
        raise PreparationError("DEPS has no WebRTC revision")
    expected = match.group(1).decode("ascii")
    archive = {"filename": name, "generation": published["generation"], "bytes": final.stat().st_size,
               "md5_base64": md5, "sha256": sha,
               "url": f"https://commondatastorage.googleapis.com/{BUCKET}/{name}?generation=" + published["generation"]}
    rule = {"chromium_version": target["version"], "source_revision": target["revision"],
            "dependency_path": DEPENDENCY, "expected_git_revision": expected,
            "archive": {key: archive[key] for key in
                        ("filename", "url", "generation", "bytes", "md5_base64", "sha256")},
            "selected_tree": {"files": len(files), "bytes": sum(entry["bytes"] for entry in files),
                              "sha256": hashlib.sha256(json.dumps(files, sort_keys=True,
                                  separators=(",", ":")).encode()).hexdigest()},
            "source_controls": {path: hashlib.sha256(data).hexdigest() for path, data in sorted(controls.items())}}
    atomic_json(final.with_suffix(final.suffix + ".json"), {
        "version": target["version"], "git_revision_expected": target["revision"],
        "url": archive["url"], "generation": archive["generation"], "bytes": archive["bytes"],
        "md5_base64": md5, "sha256": sha, "download_complete": True, "git_revision_verified": False})
    report = {"rule": rule, "webrtc_checkout": "missing"}
    checkout = work / DEPENDENCY
    if (checkout / ".git").exists():
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=checkout, text=True).strip()
        equal, extra = same_as_checkout(checkout, files)
        report["webrtc_checkout"] = {"revision": head, "expected_revision": head == expected,
                                     "archive_equals_checkout": equal, "git_only_files": len(extra),
                                     "git_only_examples": extra[:5]}
    if options.write:
        document = {"schema_version": 1, "imports": {name: rule for name in sorted(lock["platforms"])}}
        (HERE / "archive-lock.json").write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (PreparationError, OSError, subprocess.SubprocessError) as error:
        print("Archive lock refused: " + str(error), file=sys.stderr)
        raise SystemExit(2)
