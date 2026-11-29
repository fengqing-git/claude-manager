#!/usr/bin/env python3
"""Recompose the recorded macOS product and spawn layers without discarding build output."""

import argparse
import json
from datetime import datetime, timezone
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))

import macos_spawn_patch as spawn
import product_layers
import product_patch
from apply_patches import MAC, digest, file_hash, run, validate
from export_bundle import native_source_path
from prepare_support import atomic_json, checked_path, preparation_lock
from recipe_patch import make_patch, read_text, render, write_new_text
from refresh_history import audit_history, audit_layers
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space


def recompose(target, product_originals, spawn_originals):
    additions = product_layers.additions(target.platform)
    product = render(additions, product_layers.recipes(target.platform),
                     product_originals, target.source)
    overlap = set(product) & set(spawn_originals)
    expected_overlap = {"chrome/common/cm_browser_mode.cc"}
    if "chrome/common/cm_profile_crypto_entry.cc" in product:
        expected_overlap.add("chrome/app/chrome_main_delegate.cc")
    if overlap != expected_overlap:
        raise ValueError("Unexpected product/spawn overlap; review the composition")
    rebased = dict(spawn_originals)
    for path in overlap:
        rebased[path] = product[path]
    controlled_spawn = render(spawn.ADDITIONS, spawn.RECIPES, rebased, target.source)
    return product, rebased, {**product, **controlled_spawn}


def save_baseline(directory, values):
    for path, text in values.items():
        saved = directory / native_source_path(path)
        saved.parent.mkdir(parents=True, exist_ok=True)
        write_new_text(saved, text)


def refresh(reason, apply_patch=False, policy=None):
    policy = policy or SpacePolicy()
    environment, revision, lock_hash = validate(MAC)
    with preparation_lock(MAC.root):
        space = require_space(MAC.root, policy)
        receipt_path = MAC.state / "patch-receipt.json"
        previous_receipt = receipt_path.read_bytes()
        bundle = json.loads(previous_receipt)
        if bundle.get("status") != "applied":
            raise ValueError("Only a completely applied owned checkout can be recomposed")
        product_originals, product_state = product_patch.read_baseline(
            MAC, product_layers.paths(MAC.platform), product_layers.additions())
        spawn_paths = set(spawn.ADDITIONS) | {path for recipe in spawn.RECIPES for path in recipe.PATHS}
        spawn_originals, spawn_state = spawn.read_baseline(sorted(spawn_paths))
        if product_state is None or spawn_state is None:
            raise ValueError("Both recorded product and controlled-spawn layers are required")
        known, history = audit_history(MAC.state, bundle)
        layer_hashes = dict(known)
        for path, checksum in product_state["outputs"].items():
            original = product_originals.get(path)
            # Rendered no-op paths have no patch record and must still match their baseline.
            if (path not in known and original is not None
                    and digest(original.encode()) == checksum
                    and file_hash(MAC.source / native_source_path(path)) == checksum):
                layer_hashes[path] = checksum
        audit_layers(product_state, spawn_originals, spawn_paths, layer_hashes)
        product, rebased_spawn, desired = recompose(MAC, product_originals, spawn_originals)
        if not (set(product_state["outputs"]) | spawn_paths).issubset(desired):
            raise ValueError("The new recipes would abandon an existing layer output")
        additions = set(product_layers.additions()) | set(spawn.ADDITIONS)
        before = {}
        for path in desired:
            native_source_path(path)
            current = file_hash(MAC.source / path)
            if path in known and current != known[path]:
                raise ValueError("A recorded source changed before recomposition: " + path)
            if path in additions and current is not None and path not in known:
                raise ValueError("An unowned file occupies a new recipe path: " + path)
            before[path] = read_text(MAC.source / path) if current is not None else None
        patch, records = make_patch(before, desired)
        if not records:
            return {"status": "unchanged", "files": 0, "runtime_gate": "not_run"}
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
        evidence = checked_path(MAC.state / (stamp + "-product-refresh"))
        evidence.mkdir(mode=0o700)
        for name, data in (
            ("prior-patch-receipt.json", previous_receipt),
            ("prior-product-state.json", (MAC.state / product_patch.STATE_NAME).read_bytes()),
            ("prior-spawn-state.json", spawn.STATE_FILE.read_bytes()),
        ):
            with (evidence / name).open("xb") as output:
                output.write(data)
        save_baseline(evidence / "product-original", product_originals)
        save_baseline(evidence / "spawn-original", rebased_spawn)
        patch_path = evidence / "product-refresh.patch"
        write_new_text(patch_path, patch)
        report = {
            "owner": "claude-manager/product-refresh-v1", "reason": reason,
            "platform": MAC.platform, "source_revision": revision,
            "source_lock_sha256": lock_hash, "space": space,
            "patch": str(patch_path), "sha256": digest(patch.encode()),
            "files": records, "applied": False, "status": "prepared",
            "verified_history": history,
            "runtime_gate": "not_run", "compile_evidence": "not_run",
        }
        record = {"group": "product-refresh", "reason": reason,
                  "patch": str(patch_path), "sha256": report["sha256"],
                  "files": records, "applied": False}
        atomic_json(evidence / "receipt.json", report)
        mutation_started = False
        try:
            run(["git", "apply", "--check", "--whitespace=error", str(patch_path)],
                environment, MAC.source)
            if apply_patch:
                for item in records:
                    if file_hash(MAC.source / item["path"]) != item["before_sha256"]:
                        raise ValueError("A source changed after the reviewed patch was prepared")
                bundle["patches"].append(record)
                atomic_json(receipt_path, bundle)
                mutation_started = True
                run(["git", "apply", "--whitespace=error", str(patch_path)], environment, MAC.source)
                if any(file_hash(MAC.source / item["path"]) != item["after_sha256"] for item in records):
                    raise ValueError("Recomposed source differs from its recorded patch")
                record["applied"] = True
                atomic_json(receipt_path, bundle)
                product_patch.save_state(MAC, evidence / "product-original", product_originals, product)
                atomic_json(spawn.STATE_FILE, {
                    "owner": spawn.OWNER, "source": str(MAC.source),
                    "baseline": str(evidence / "spawn-original"),
                    "originals": {path: digest(text.encode()) for path, text in rebased_spawn.items()},
                })
                report.update(applied=True, status="applied")
        except BaseException as error:
            report.update(status="failed_preserved", error_type=type(error).__name__)
            if mutation_started:
                bundle["status"] = "failed_preserved"
                atomic_json(receipt_path, bundle)
            raise
        finally:
            atomic_json(evidence / "receipt.json", report)
        return {"status": report["status"], "files": len(records),
                "evidence": str(evidence), "sha256": report["sha256"],
                "runtime_gate": "not_run"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reason", required=True)
    parser.add_argument("--apply", action="store_true", help="Apply the fully checked recorded recomposition")
    add_space_arguments(parser)
    options = parser.parse_args()
    print(json.dumps(refresh(options.reason, options.apply,
                             SpacePolicy(options.budget_gib, options.headroom_gib))))
