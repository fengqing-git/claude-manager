#!/usr/bin/env python3
"""Generate, check or apply the recorded product layer for one platform.

Run after build/apply_patches.py. On macOS, macos_spawn_patch.py applies the
controlled-spawn layer on top of this one.
"""

import argparse
import json
import sys
from datetime import datetime, timezone
from pathlib import Path

import product_layers
from recipe_patch import digest, make_patch, read_text, render, write_new_text

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "build"))
from apply_patches import file_hash, run, validate
from platforms import add_arguments, layout
from prepare_support import atomic_json, checked_path, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space

OWNER = "claude-manager/product-layer-v1"
GROUP = "product-layer"
STATE_NAME = "product-layer-state.json"
SPAWN_STATE_NAME = "macos-spawn-state.json"


def load_state(target):
    path = target.state / STATE_NAME
    if not path.exists():
        return None
    state = json.loads(read_text(path))
    if (state.get("owner") != OWNER or state.get("platform") != target.platform or
            state.get("source") != str(target.source)):
        raise ValueError("Unexpected product layer state")
    return state


def fresh_originals(target, paths, additions):
    if (target.state / SPAWN_STATE_NAME).exists():
        raise ValueError("A controlled-spawn layer predates the product layer; "
                         "regenerate all layers on a fresh pinned checkout")
    originals = {}
    for path in paths:
        current = target.source / path
        if path not in additions:
            originals[path] = read_text(current)
        elif current.exists() and read_text(current) != additions[path]:
            # The groups may create a recipe source verbatim; anything else is foreign.
            raise ValueError("A product layer addition already exists: " + path)
    return originals


def read_baseline(target, paths, additions):
    state = load_state(target)
    if state is None:
        return fresh_originals(target, paths, additions), None
    baseline = Path(state["baseline"])
    if not baseline.is_relative_to(target.state) or baseline.resolve() != baseline:
        raise ValueError("Unexpected product baseline location")
    originals = {}
    for path, expected in state["originals"].items():
        saved = baseline / path
        if saved.resolve() != saved or digest(saved.read_bytes()) != expected:
            raise ValueError("Product layer baseline changed: " + path)
        originals[path] = read_text(saved)
    expected = set(paths) - set(additions)
    if not set(originals).issubset(expected):
        raise ValueError("The product recipe would remove an original path")
    for path in expected - set(originals):
        originals[path] = read_text(target.source / path)
    return originals, state


def pending(target, state, desired):
    """Return only the outputs that differ from what this layer last applied."""
    if state is None:
        return dict(desired)
    outputs = state["outputs"]
    if not set(outputs).issubset(desired):
        raise ValueError("The product recipe would abandon a previously applied path")
    changed = {path: text for path, text in desired.items()
               if outputs.get(path) != digest(text.encode())}
    for path in changed:
        if path in outputs and file_hash(target.source / path) != outputs[path]:
            raise ValueError("A later layer or local edit changed " + path +
                             "; regenerate all layers on a fresh pinned checkout")
    return changed


def save_state(target, baseline, originals, desired):
    for path, text in originals.items():
        saved = baseline / path
        if not saved.exists():
            saved.parent.mkdir(parents=True, exist_ok=True)
            write_new_text(saved, text)
    atomic_json(target.state / STATE_NAME, {
        "owner": OWNER, "platform": target.platform, "source": str(target.source),
        "baseline": str(baseline),
        "originals": {path: digest(text.encode()) for path, text in originals.items()},
        "outputs": {path: digest(text.encode()) for path, text in desired.items()}})


def execute(target, apply_patch=False, check=False, policy=None):
    policy = policy or SpacePolicy()
    environment, revision, lock_hash = validate(target)
    additions = product_layers.additions(target.platform)
    paths = product_layers.paths(target.platform)
    with preparation_lock(target.root):
        space = require_space(target.root, policy)
        originals, state = read_baseline(target, paths, additions)
        desired = render(additions, product_layers.recipes(target.platform), originals,
                         target.source)
        if check:
            if state is None:
                raise ValueError("The product layer has not been applied")
            if state["outputs"] != {path: digest(text.encode()) for path, text in desired.items()}:
                raise ValueError("Product layer sources do not match the recipe")
            return {"status": "matches", "platform": target.platform, "files": len(paths),
                    "runtime_gate": "not_run"}
        after = pending(target, state, desired)
        before = {path: read_text(target.source / path) if (target.source / path).exists() else None
                  for path in after}
        patch, records = make_patch(before, after)
        if not records:
            return {"status": "unchanged", "platform": target.platform, "files": len(paths),
                    "runtime_gate": "not_run"}
        evidence = target.state / (datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") +
                                   "-" + GROUP)
        checked_path(evidence)
        evidence.mkdir(mode=0o700)
        baseline = Path(state["baseline"]) if state else evidence / "original"
        patch_path = evidence / (GROUP + ".patch")
        write_new_text(patch_path, patch)
        receipt = {"owner": OWNER, "platform": target.platform, "source_revision": revision,
                   "source_lock_sha256": lock_hash, "space": space,
                   "patch": str(patch_path), "sha256": digest(patch.encode()),
                   "files": records, "applied": False, "runtime_gate": "not_run"}
        atomic_json(evidence / "receipt.json", receipt)
        run(["git", "apply", "--check", "--whitespace=error", str(patch_path)],
            environment, target.source)
        if apply_patch:
            receipt_path = target.state / "patch-receipt.json"
            prior_receipt = receipt_path.read_bytes()
            (evidence / "prior-patch-receipt.json").write_bytes(prior_receipt)
            bundle = json.loads(prior_receipt)
            record = {"group": GROUP, "reason": OWNER, "patch": str(patch_path),
                      "sha256": receipt["sha256"], "applied": False, "files": records}
            bundle["patches"].append(record)
            atomic_json(receipt_path, bundle)
            run(["git", "apply", "--whitespace=error", str(patch_path)], environment, target.source)
            if any(file_hash(target.source / item["path"]) != item["after_sha256"] for item in records):
                raise ValueError("Product layer apply did not match its recorded hashes")
            record["applied"] = True
            atomic_json(receipt_path, bundle)
            receipt["applied"] = True
            atomic_json(evidence / "receipt.json", receipt)
            save_state(target, baseline, originals, desired)
        return {"status": "applied" if apply_patch else "prepared", "platform": target.platform,
                "evidence": str(evidence), "files": len(records), "runtime_gate": "not_run"}


def applied(target):
    state = load_state(target)
    return state is not None and bool(state.get("outputs"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    add_arguments(parser)
    add_space_arguments(parser)
    choice = parser.add_mutually_exclusive_group()
    choice.add_argument("--apply", action="store_true")
    choice.add_argument("--check", action="store_true")
    options = parser.parse_args()
    selected = layout(options.platform, options.work_dir)
    print(json.dumps(execute(selected, options.apply, options.check,
                             SpacePolicy(options.budget_gib, options.headroom_gib))))
