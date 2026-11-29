#!/usr/bin/env python3
"""Generate and apply a recorded, repeatable macOS controlled-spawn patch.

Run after product_patch.py --platform macos-arm64 --apply; this layer only adds
the macOS process-launch and sandbox changes, plus the opt-in Cocoa first-frame
diagnostics, on top of the product layer.
"""

import argparse
import json
import sys
from datetime import datetime, timezone
from pathlib import Path

import macos_spawn_bootstrap
import macos_spawn_changes
import macos_spawn_sandbox
import macos_spawn_sources
import macos_spawn_test_source
import macos_spawn_transport
import product_patch
import ui_frame_diagnostics
from recipe_patch import digest, make_patch, render

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "build"))
from apply_patches import MAC, ROOT, SOURCE, STATE, file_hash, run, validate
from prepare_support import atomic_json, checked_path, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space

STATE_FILE = STATE / "macos-spawn-state.json"
OWNER = "claude-manager/macos-controlled-spawn-v1"
RECIPES = (macos_spawn_changes, macos_spawn_sandbox, macos_spawn_bootstrap, ui_frame_diagnostics)
ADDITIONS = {
    "base/process/cm_spawn_broker_mac.h": macos_spawn_sources.HEADER,
    "base/process/cm_spawn_broker_mac.cc": macos_spawn_sources.SOURCE,
    "base/process/cm_spawn_transport_mac.h": macos_spawn_transport.HEADER,
    "base/process/cm_spawn_transport_mac.cc": macos_spawn_transport.SOURCE,
    "sandbox/mac/cm_network_policy.h": macos_spawn_sandbox.POLICY,
    "base/process/cm_spawn_broker_mac_unittest.cc": macos_spawn_test_source.SOURCE,
}


def desired(originals):
    formatter = SOURCE / "buildtools/mac_arm64-format/clang-format"
    if not formatter.is_file():
        raise ValueError("Pinned macOS clang-format is missing")
    return render(ADDITIONS, RECIPES, originals, SOURCE, formatter)


def read_baseline(paths):
    if not STATE_FILE.exists():
        originals = {path: (SOURCE / path).read_text() for path in paths if path not in ADDITIONS}
        for path in ADDITIONS:
            if (SOURCE / path).exists():
                raise ValueError("A new controlled-spawn source already exists: " + path)
        return originals, None
    state = json.loads(STATE_FILE.read_text())
    if state.get("owner") != OWNER or state.get("source") != str(SOURCE):
        raise ValueError("Unexpected controlled-spawn state")
    baseline = Path(state["baseline"])
    if not baseline.is_relative_to(STATE) or baseline.resolve() != baseline:
        raise ValueError("Unexpected baseline location")
    originals = {}
    for path, expected in state["originals"].items():
        saved = baseline / path
        if saved.resolve() != saved or digest(saved.read_bytes()) != expected:
            raise ValueError("Controlled-spawn baseline changed: " + path)
        originals[path] = saved.read_text()
    expected = set(paths) - set(ADDITIONS)
    if not set(originals).issubset(expected):
        raise ValueError("The recipe would remove an original path")
    for path in expected - set(originals):
        originals[path] = (SOURCE / path).read_text()
    return originals, state


def execute(apply_patch=False, check=False, policy=None):
    policy = policy or SpacePolicy()
    environment, revision, lock_hash = validate()
    paths = sorted(set(ADDITIONS) | {p for recipe in RECIPES for p in recipe.PATHS})
    if not product_patch.applied(MAC):
        raise ValueError("Apply the macOS product layer before the controlled-spawn layer")
    with preparation_lock(ROOT):
        space = require_space(ROOT, policy)
        originals, state = read_baseline(paths)
        after = desired(originals)
        before = {path: (SOURCE / path).read_text() if (SOURCE / path).exists() else None
                  for path in paths}
        patch, records = make_patch(before, after)
        if check:
            if records:
                raise ValueError("Controlled-spawn sources do not match the recipe")
            return {"status": "matches", "files": len(paths), "runtime_gate": "not_run"}
        if not records:
            return {"status": "unchanged", "files": len(paths), "runtime_gate": "not_run"}
        evidence = STATE / (datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") + "-controlled-spawn")
        checked_path(evidence)
        evidence.mkdir(mode=0o700)
        baseline = Path(state["baseline"]) if state else evidence / "original"
        for path, text in originals.items():
            if not (baseline / path).exists():
                saved = baseline / path
                saved.parent.mkdir(parents=True, exist_ok=True)
                with saved.open("x") as output:
                    output.write(text)
        patch_path = evidence / "controlled-spawn.patch"
        patch_path.write_text(patch)
        receipt = {"owner": OWNER, "source_revision": revision,
                   "source_lock_sha256": lock_hash, "space": space,
                   "patch": str(patch_path), "sha256": digest(patch.encode()),
                   "files": records, "applied": False, "runtime_gate": "not_run"}
        atomic_json(evidence / "receipt.json", receipt)
        run(["git", "apply", "--check", "--whitespace=error", str(patch_path)], environment)
        if apply_patch:
            # Preserve the prior receipt before extending its authoritative inventory.
            receipt_path = STATE / "patch-receipt.json"
            prior_receipt = receipt_path.read_bytes()
            (evidence / "prior-patch-receipt.json").write_bytes(prior_receipt)
            bundle = json.loads(prior_receipt)
            record = {"group": "macos-controlled-spawn", "reason": OWNER,
                      "patch": str(patch_path), "sha256": receipt["sha256"],
                      "applied": False, "files": records}
            bundle["patches"].append(record)
            atomic_json(receipt_path, bundle)
            run(["git", "apply", "--whitespace=error", str(patch_path)], environment)
            if any(file_hash(SOURCE / item["path"]) != item["after_sha256"] for item in records):
                raise ValueError("Controlled-spawn apply did not match its recorded hashes")
            record["applied"] = True
            atomic_json(receipt_path, bundle)
            receipt["applied"] = True
            atomic_json(evidence / "receipt.json", receipt)
            atomic_json(STATE_FILE, {"owner": OWNER, "source": str(SOURCE),
                        "baseline": str(baseline),
                        "originals": {path: digest(text.encode()) for path, text in originals.items()}})
        return {"status": "applied" if apply_patch else "prepared",
                "evidence": str(evidence), "files": len(records),
                "runtime_gate": "not_run"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    choice = parser.add_mutually_exclusive_group()
    choice.add_argument("--apply", action="store_true")
    choice.add_argument("--check", action="store_true")
    options = parser.parse_args()
    print(json.dumps(execute(options.apply, options.check,
                             SpacePolicy(options.budget_gib, options.headroom_gib))))
