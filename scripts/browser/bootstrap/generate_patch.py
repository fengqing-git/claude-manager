#!/usr/bin/env python3
"""Generate the pinned Chrome bootstrap patch without modifying its checkout."""

import argparse
import difflib
import hashlib
import json
import os
import subprocess
from pathlib import Path

from patch_edits import INPUTS, edit_sources
from patch_edits import replace_once
import control_close
import diagnostic_build
import regional
import geolocation

HERE = Path(__file__).resolve().parent
LOCK = HERE.parent / "source-lock.json"
ADDITIONS = {
    **{name: "chrome/common/" + name for name in (
        "cm_browser_config.h", "cm_browser_config.cc", "cm_browser_config_test.cc",
        "cm_browser_geolocation.h", "cm_browser_geolocation.cc", "cm_browser_geolocation_test.cc",
        "cm_browser_debug_pipe_test.cc",
        "cm_browser_ipc.h", "cm_browser_ipc.cc", "cm_browser_mode.h", "cm_browser_mode.cc")},
    "cm_browser_control.h": "chrome/browser/cm_browser_control.h",
    "cm_browser_control.cc": "chrome/browser/cm_browser_control.cc",
}


def digest(content):
    return hashlib.sha256(content.encode("utf-8")).hexdigest()


def git(source, *arguments):
    environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    environment.update({"GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull})
    return subprocess.check_output(["git", *arguments], cwd=source, env=environment).decode("utf-8")


def addition(name):
    source = (HERE / name).read_text(encoding="utf-8")
    if name == 'cm_browser_control.cc':
        return control_close.apply(source, replace_once)
    if name == 'cm_browser_mode.cc':
        return diagnostic_build.mode(geolocation.mode(regional.mode(source, replace_once), replace_once), replace_once)
    return source


def generate(source, platform):
    lock = json.loads(LOCK.read_text(encoding="utf-8"))
    revision = lock["platforms"][platform]["revision"]
    source = Path(source).absolute()
    if source.is_symlink() or source.resolve() != source:
        raise ValueError("Use a real source directory without symlink ancestors")
    if git(source, "rev-parse", "HEAD").strip() != revision:
        raise ValueError("The Chromium revision differs from the locked platform")
    if git(source, "config", "--get-all", "remote.origin.url").strip() != lock["chromium_repository"]:
        raise ValueError("The checkout origin differs from the official source lock")
    originals = {}
    for path in INPUTS:
        original = git(source, "show", "HEAD:" + path)
        file = source / path
        if file.is_symlink() or file.resolve() != file or file.read_bytes() != original.encode("utf-8"):
            raise ValueError("A Chrome bootstrap target has local changes: " + path)
        originals[path] = original
    changed = edit_sources(originals)
    edits = {path: (originals[path], changed[path]) for path in INPUTS}
    for name, destination in ADDITIONS.items():
        if (source / destination).exists() or (source / destination).is_symlink():
            raise ValueError("A Chrome bootstrap addition already exists")
        edits[destination] = ("", addition(name))
    chunks, records = [], []
    for path, (before, after) in sorted(edits.items()):
        chunks.append("diff --git a/" + path + " b/" + path + "\n")
        if not before:
            chunks.append("new file mode 100644\n")
        chunks.extend(difflib.unified_diff(before.splitlines(True), after.splitlines(True),
            fromfile="a/" + path if before else "/dev/null", tofile="b/" + path))
        records.append({"path": path, "before_sha256": digest(before), "after_sha256": digest(after)})
    patch = "".join(chunks)
    return patch, {
        "platform": platform, "revision": revision, "patch_sha256": digest(patch),
        "files": records, "build_status": "not_run", "runtime_gate": "not_run",
        "requires": ["native Blink fingerprint patch", "native network broker patch"],
        "limitations": ["Generated against pinned source; Chromium has not been compiled or executed",
                        "Windows local overlapped named-pipe validation requires Windows runtime verification",
                        "Renderer and worker seed ordering requires real browser acceptance"],
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--platform", required=True, choices=("macos-arm64", "windows-x64"))
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args(argv)
    patch, receipt = generate(args.source, args.platform)
    output = args.output.absolute()
    receipt_path = output.with_suffix(output.suffix + ".json")
    if output.resolve().is_relative_to(args.source.resolve()):
        raise ValueError("Patch output must be outside the read-only Chromium checkout")
    if output.exists() or output.is_symlink() or receipt_path.exists() or receipt_path.is_symlink() or not output.parent.is_dir():
        raise ValueError("Choose new patch and receipt files in an existing directory")
    with output.open("x", encoding="utf-8", newline="\n") as file:
        file.write(patch)
    with receipt_path.open("x", encoding="utf-8", newline="\n") as file:
        json.dump(receipt, file, indent=2)
        file.write("\n")
    print(json.dumps({"patch": str(output), "sha256": receipt["patch_sha256"],
                      "build_status": "not_run", "runtime_gate": "not_run"}))


if __name__ == "__main__":
    main()
