#!/usr/bin/env python3
"""Preserve and apply an incremental correction from the reviewed patch recipes."""

import argparse
import difflib
import importlib.util
import json
import sys
from pathlib import Path

from apply_patches import (GROUPS, HERE, ROOT, SOURCE, STATE, digest, file_hash,
                           run, validate)
from prepare_support import atomic_json, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space


def desired(group, environment):
    directory = HERE.parent / group
    sys.path.insert(0, str(directory))
    sys.modules.pop("patch_edits", None)
    spec = importlib.util.spec_from_file_location("cm_recipe_" + group,
                                                directory / "generate_patch.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    paths = module.TARGETS if group == "fingerprint" else module.INPUTS
    originals = {path: run(["git", "show", "HEAD:" + path], environment,
                           text=True).stdout for path in paths}
    if group == "fingerprint":
        files = {path: module.transform(path, text) for path, text in originals.items()}
    elif group == "bootstrap":
        files = module.edit_sources(originals)
    else:
        sources, tests = module.source_lists()
        files = module.edit_sources(originals, sources, tests)
        files.update({"services/network/" + name: (directory / name).read_text()
                      for name in sources + tests})
    if group != "network":
        files.update({path: module.addition(name) if group == "bootstrap" else (directory / name).read_text()
                      for name, path in module.ADDITIONS.items()})
    sys.path.pop(0)
    return files


def refresh(reason, policy=None):
    policy = policy or SpacePolicy()
    environment, _, _ = validate()
    with preparation_lock(ROOT):
        require_space(ROOT, policy)
        receipt = json.loads((STATE / "patch-receipt.json").read_text())
        if receipt["status"] != "applied":
            raise ValueError("Only an applied owned patch bundle can be corrected")
        known = {file["path"] for record in receipt["patches"] for file in record["files"]}
        files = {}
        for group in GROUPS:
            files.update(desired(group, environment))
        if not known.issubset(files):
            raise ValueError("The base-only refresh cannot replace product or controlled-spawn sources; use product_patch.py or macos_spawn_patch.py for those layers, or reapply all recipes on a fresh pinned checkout")
        chunks, records = [], []
        for path, text in sorted(files.items()):
            original_hash = file_hash(SOURCE / path)
            if path not in known and original_hash is not None:
                raise ValueError("A new recipe file would overwrite existing source data")
            before = (SOURCE / path).read_text() if original_hash is not None else ""
            if text == before:
                continue
            chunks.append("diff --git a/" + path + " b/" + path + "\n")
            if original_hash is None:
                chunks.append("new file mode 100644\n")
            chunks.extend(difflib.unified_diff(before.splitlines(True), text.splitlines(True),
                          fromfile="a/" + path if original_hash is not None else "/dev/null",
                          tofile="b/" + path))
            records.append({"path": path, "before_sha256": original_hash,
                            "after_sha256": digest(text.encode())})
        if not records:
            raise ValueError("No source corrections are required")
        name = "correction-" + str(len(receipt["patches"]) - len(GROUPS) + 1)
        patch = STATE / "patches" / (name + ".patch")
        payload = "".join(chunks).encode()
        with patch.open("xb") as output:
            output.write(payload)
        record = {"group": name, "reason": reason, "patch": str(patch),
                  "sha256": digest(payload), "applied": False, "files": records}
        receipt["patches"].append(record)
        atomic_json(STATE / "patch-receipt.json", receipt)
        run(["git", "apply", "--check", "--whitespace=error", str(patch)], environment)
        run(["git", "apply", "--whitespace=error", str(patch)], environment)
        record["applied"] = True
        if any(file_hash(SOURCE / file["path"]) != file["after_sha256"] for file in records):
            raise ValueError("The applied correction differs from its preserved patch")
        atomic_json(STATE / "patch-receipt.json", receipt)
        print(json.dumps({"patch": str(patch), "sha256": record["sha256"],
                          "files": len(records), "runtime_gate": "not_run"}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reason", required=True)
    add_space_arguments(parser)
    args = parser.parse_args()
    refresh(args.reason, SpacePolicy(args.budget_gib, args.headroom_gib))
