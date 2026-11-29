#!/usr/bin/env python3
"""Verify or import only the locked official WebRTC source distribution tree."""

import argparse
import hashlib
import json
import os
import shutil
import sys
import uuid
from pathlib import Path

import prepare
from official_archive import (DEPENDENCY, IMPORT_RECEIPT, OWNER, file_identity,
    identity, load_manifest, rule_for, verify_active_override, verify_archive,
    verify_controls, verify_tree)
from prepare_support import (MARKER, PreparationError, assert_owned, atomic_json,
    checked_path, checkout_paths, child_environment, load_lock, markers,
    preparation_lock, verify_checkout)
from space_guard import SpacePolicy, require_space


def verify_stage(root, work, stage, lock, platform, git, environment):
    stage = checked_path(stage)
    if stage.parent != work or not stage.name.startswith("official-webrtc-import-"):
        raise PreparationError("Select an isolated official-webrtc-import stage in this workspace")
    rule, archive_hash = rule_for(lock, platform)
    verify_archive(root, rule)
    manifest = load_manifest(stage / "receipt.json", rule)
    verify_controls(work / "src", manifest, rule, git, environment)
    verify_tree(stage / "webrtc", manifest, rule)
    return rule, archive_hash, manifest


def install_configuration(work, lock, platform):
    path = work / ".gclient"
    if path.is_symlink() or not path.is_file():
        raise PreparationError("The managed .gclient configuration is missing")
    expected = prepare.configuration(lock, platform, work)
    if path.read_bytes() == expected:
        return
    if path.read_bytes() != prepare.configuration(lock, platform):
        raise PreparationError("The existing .gclient contains an unapproved dependency override")
    temporary = path.with_name(".gclient.official-archive-new")
    with temporary.open("xb") as output:
        output.write(expected)
        output.flush()
        os.fsync(output.fileno())
    os.replace(temporary, path)


def import_stage(root, work, stage, lock, lock_hash, platform, git, environment, policy):
    with preparation_lock(root):
        require_space(root, policy)
        if (work / IMPORT_RECEIPT).exists():
            provenance = verify_active_override(work, lock, platform, git, environment)
            install_configuration(work, lock, platform)
            return provenance
        prepare.inspect_checkout(work, lock, platform, git, environment)
        rule, archive_hash, manifest = verify_stage(root, work, stage, lock, platform, git, environment)
        target = checked_path(work / DEPENDENCY)
        if not target.is_dir() or {entry.name for entry in target.iterdir()} != {".git"}:
            raise PreparationError("Only the existing failed .git-only WebRTC directory may be preserved")
        checked_path(target / ".git")
        if not (target / ".git").is_dir():
            raise PreparationError("The failed dependency must contain an ordinary .git directory")
        selected = checked_path(stage / "webrtc")
        if selected.stat().st_dev != target.parent.stat().st_dev:
            raise PreparationError("Source imports must use an atomic same-filesystem move")
        preserved = checked_path(work / "preserved-source-checkouts")
        owner = {"owner": OWNER, "kind": "preserved-source-checkouts", "source_lock_sha256": lock_hash}
        if not assert_owned(preserved, owner):
            preserved.mkdir(mode=0o700, exist_ok=True)
            atomic_json(preserved / MARKER, owner)
        name = "webrtc-" + uuid.uuid4().hex
        backup = preserved / name
        with (preserved / (name + ".gclient.original")).open("xb") as original:
            original.write((work / ".gclient").read_bytes())
        before = identity(target)
        receipt = {
            "owner": OWNER, "state": "prepared", "platform": platform,
            "source_lock_sha256": lock_hash, "archive_lock_sha256": archive_hash,
            "source_revision": rule["source_revision"], "dependency_path": DEPENDENCY,
            "tree_receipt": (stage / "receipt.json").relative_to(work).as_posix(),
            "archive_sha256": rule["archive"]["sha256"], "tree_sha256": rule["selected_tree"]["sha256"],
            "preserved_path": backup.relative_to(work).as_posix(),
            "preserved_identity": {"device": before.st_dev, "inode": before.st_ino},
            "git_revision_verified": False, "build_status": "not_run", "runtime_gate": "not_run",
        }
        path = work / IMPORT_RECEIPT
        atomic_json(path, receipt)
        target.rename(backup)
        receipt["state"] = "preserved"
        atomic_json(path, receipt)
        selected.rename(target)
        receipt["state"] = "moved"
        atomic_json(path, receipt)
        verify_tree(target, manifest, rule)
        after = identity(backup)
        if (before.st_dev, before.st_ino) != (after.st_dev, after.st_ino):
            raise PreparationError("The preserved failed checkout identity changed")
        receipt["state"] = "complete"
        atomic_json(path, receipt)
        install_configuration(work, lock, platform)
        return verify_active_override(work, lock, platform, git, environment)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--platform", choices=("macos-arm64", "windows-x64"), default="macos-arm64")
    parser.add_argument("--work-dir", type=Path)
    parser.add_argument("--stage", type=Path, required=True)
    parser.add_argument("--import", dest="perform_import", action="store_true")
    args = parser.parse_args(argv)
    try:
        lock, lock_hash = load_lock(prepare.HERE / "source-lock.json")
        root, work = checkout_paths(prepare.REPOSITORY, args.platform, args.work_dir)
        root_marker, work_marker = markers(args.platform, lock_hash)
        if not assert_owned(root, root_marker) or not assert_owned(work, work_marker):
            raise PreparationError("An existing pinned managed workspace is required")
        git = shutil.which("git")
        if not git:
            raise PreparationError("Git is required")
        environment = child_environment(root, work / "depot_tools")
        verify_checkout(git, work / "src", lock["chromium_repository"], lock["platforms"][args.platform]["revision"], environment)
        if args.perform_import:
            result = import_stage(root, work, args.stage, lock, lock_hash, args.platform, git, environment, SpacePolicy())
        else:
            rule, _, _ = verify_stage(root, work, args.stage, lock, args.platform, git, environment)
            result = {"verified_stage": str(args.stage), "dependency_path": DEPENDENCY,
                      "tree_sha256": rule["selected_tree"]["sha256"], "git_revision_verified": False,
                      "build_status": "not_run", "runtime_gate": "not_run"}
        print(json.dumps(result, indent=2))
        return 0
    except (PreparationError, ValueError, OSError, RuntimeError) as error:
        print("Official source import refused: " + str(error), file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
