#!/usr/bin/env python3
"""Apply only the reviewed native patches to the owned pinned checkout."""

import argparse
import hashlib
import json
import os
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from platforms import MACOS, add_arguments, layout
from prepare_support import (assert_owned, atomic_json, checked_path,
                             child_environment, load_lock, markers,
                             preparation_lock)
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space

REPOSITORY = HERE.parents[2]
MAC = layout(MACOS)
ROOT = MAC.root
WORK = MAC.work
SOURCE = MAC.source
STATE = MAC.state
GROUPS = ("network", "fingerprint", "bootstrap")
OWNER = "claude-manager/native-build-v1"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def run(command, environment, cwd=SOURCE, **options):
    return subprocess.run(command, cwd=cwd, env=environment, check=True,
                          capture_output=True, **options)


def inventory(patch):
    paths = []
    for line in patch.splitlines():
        if line.startswith("+++ b/"):
            path = line[6:]
            if path.startswith("/") or ".." in Path(path).parts or "\t" in path:
                raise ValueError("Unsafe patch destination")
            if path in paths:
                raise ValueError("Repeated patch destination")
            paths.append(path)
    if not paths:
        raise ValueError("Empty native patch")
    return paths


def file_hash(path):
    if path.is_symlink() or path.resolve() != path:
        raise ValueError("A patch target has a symlink ancestor")
    return digest(path.read_bytes()) if path.exists() else None


def receipt_platform(receipt):
    # Receipts written before Windows support carry no platform field.
    return receipt.get("platform", MACOS)


def validate(target=MAC):
    lock, lock_hash = load_lock(HERE.parent / "source-lock.json")
    expected = markers(target.platform, lock_hash)
    if not assert_owned(target.root, expected[0]) or not assert_owned(target.work, expected[1]):
        raise ValueError("Expected the previously prepared owned checkout")
    environment = child_environment(target.root, target.work / "depot_tools")
    if os.name == "nt":
        environment["PYTHONUTF8"] = "1"
    revision = lock["platforms"][target.platform]["revision"]

    def git(*arguments):
        return run(["git", *arguments], environment, target.source, text=True).stdout.strip()

    if (Path(git("rev-parse", "--show-toplevel")) != target.source or
            git("config", "--get-all", "remote.origin.url") != lock["chromium_repository"] or
            git("rev-parse", "HEAD") != revision or
            git("rev-parse", "--is-shallow-repository") != "true"):
        raise ValueError("The main checkout differs from the official source lock")
    receipt = json.loads((target.work / "preparation-receipt.json").read_text(encoding="utf-8"))
    if (receipt.get("chromium_revision") != revision or
            receipt.get("source_lock_sha256") != lock_hash or
            receipt.get("stages", {}).get("source", {}).get("status") != "complete"):
        raise ValueError("Source preparation did not complete for the locked version")
    checked_path(target.state)
    if (target.state / "patch-receipt.json").exists():
        applied = json.loads((target.state / "patch-receipt.json").read_text(encoding="utf-8"))
        if (applied.get("owner") != OWNER or
                receipt_platform(applied) != target.platform or
                applied.get("source_revision") != revision or
                applied.get("source_lock_sha256") != lock_hash):
            raise ValueError("Foreign native patch receipt")
        expected_paths = {}
        for record in applied["patches"]:
            if record["applied"]:
                for file in record["files"]:
                    expected_paths[file["path"]] = file["after_sha256"]
        if any(file_hash(target.source / path) != value for path, value in expected_paths.items()):
            raise ValueError("Owned native sources changed outside their patch receipt")
        modified = run(["git", "diff", "--name-only"], environment, target.source,
                       text=True).stdout.splitlines()
        if any(path not in expected_paths for path in modified):
            raise ValueError("Unowned main-source modifications were preserved")
    return environment, revision, lock_hash


def generation_command(group, target, output):
    command = [sys.executable, "-B", str(HERE.parent / group / "generate_patch.py"),
               "--source", str(target.source), "--output", str(output)]
    if group != "network":
        command += ["--platform", target.platform]
    return command


def apply(target=MAC, policy=None):
    policy = policy or SpacePolicy()
    environment, revision, lock_hash = validate(target)
    with preparation_lock(target.root):
        space = require_space(target.root, policy)
        if target.state.exists():
            raise ValueError("The build state already exists; preserve and inspect it")
        status = run(["git", "status", "--porcelain", "--untracked-files=no"],
                     environment, target.source, text=True).stdout
        if status:
            raise ValueError("The pinned main checkout has tracked changes")
        target.state.mkdir(mode=0o700)
        patches = target.state / "patches"
        patches.mkdir()
        receipt = {"schema_version": 1, "owner": OWNER, "platform": target.platform,
                   "at": datetime.now(timezone.utc).isoformat(),
                   "source_revision": revision, "source_lock_sha256": lock_hash,
                   "patches": [], "space": space,
                   "compile_status": "not_run", "tests": "not_run",
                   "runtime_gate": "not_run"}
        atomic_json(target.state / "patch-receipt.json", receipt)
        try:
            for group in GROUPS:
                output = patches / (group + ".patch")
                result = run(generation_command(group, target, output), environment, target.source)
                (patches / (group + ".generation.json")).write_bytes(result.stdout)
                patch = output.read_bytes()
                paths = inventory(patch.decode("utf-8"))
                record = {"group": group, "patch": str(output),
                          "sha256": digest(patch), "applied": False,
                          "files": [{"path": path,
                                     "before_sha256": file_hash(target.source / path)}
                                    for path in paths]}
                receipt["patches"].append(record)
                atomic_json(target.state / "patch-receipt.json", receipt)
            for record in receipt["patches"]:
                output = Path(record["patch"])
                run(["git", "apply", "--check", "--whitespace=error", str(output)],
                    environment, target.source)
                run(["git", "apply", "--whitespace=error", str(output)], environment, target.source)
                record["applied"] = True
                for file in record["files"]:
                    file["after_sha256"] = file_hash(target.source / file["path"])
                atomic_json(target.state / "patch-receipt.json", receipt)
            receipt["status"] = "applied"
        except BaseException as error:
            receipt["status"] = "failed_preserved"
            receipt["error_type"] = type(error).__name__
            raise
        finally:
            atomic_json(target.state / "patch-receipt.json", receipt)
    print(json.dumps({"receipt": str(target.state / "patch-receipt.json"),
                      "platform": target.platform,
                      "status": receipt["status"], "runtime_gate": "not_run"}))


def revert(target=MAC):
    environment, revision, lock_hash = validate(target)
    with preparation_lock(target.root):
        receipt = json.loads((target.state / "patch-receipt.json").read_text(encoding="utf-8"))
        if (receipt.get("owner") != OWNER or
                receipt_platform(receipt) != target.platform or
                receipt.get("source_revision") != revision or
                receipt.get("source_lock_sha256") != lock_hash):
            raise ValueError("Foreign native patch receipt")
        for record in reversed(receipt["patches"]):
            if not record["applied"]:
                continue
            patch = Path(record["patch"])
            if patch.parent != target.state / "patches" or patch.is_symlink() or digest(patch.read_bytes()) != record["sha256"]:
                raise ValueError("The preserved patch changed")
            if any(file_hash(target.source / file["path"]) != file["after_sha256"]
                   for file in record["files"]):
                raise ValueError("Local changes differ from the owned patch; preserved")
            run(["git", "apply", "--reverse", "--check", str(patch)], environment, target.source)
            run(["git", "apply", "--reverse", str(patch)], environment, target.source)
            record["applied"] = False
            atomic_json(target.state / "patch-receipt.json", receipt)
        receipt["status"] = "reverted"
        atomic_json(target.state / "patch-receipt.json", receipt)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    add_arguments(parser)
    add_space_arguments(parser)
    parser.add_argument("--revert", action="store_true")
    options = parser.parse_args()
    selected = layout(options.platform, options.work_dir)
    policy = SpacePolicy(options.budget_gib, options.headroom_gib)
    revert(selected) if options.revert else apply(selected, policy)
