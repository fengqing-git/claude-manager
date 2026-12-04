#!/usr/bin/env python3
"""Compile every patched production C++ source using its actual GN object target."""

import argparse
import json
import re
import subprocess

from apply_patches import STATE, validate
from prepare_support import atomic_json
from run import OUTPUT, execute
from space_guard import SpacePolicy, add_arguments as add_space_arguments

DISABLED_SOURCES = {
    # This updater source is behind enable_updater, disabled in unbranded Chromium.
    "chrome/browser/updater/browser_updater_helper_client_mac.mm",
}


def select_targets():
    environment, _, _ = validate()
    receipt = json.loads((STATE / "patch-receipt.json").read_text())
    sources = {file["path"] for record in receipt["patches"] if record["applied"]
               for file in record["files"] if file["path"].endswith((".cc", ".mm"))
               and not file["path"].endswith(("_test.cc", "_unittest.cc", "_unittest.mm", "_test_support.cc", "_test_main.cc"))
               and file["path"] not in DISABLED_SOURCES}
    source_pattern = "|".join(re.escape(path) for path in sorted(sources))
    pattern = r"^build [^:]+: (cxx|objcxx) \.\./\.\./(" + source_pattern + r")( |$)"
    result = subprocess.run(["rg", "--no-filename", "--no-heading", "--glob", "*.ninja",
                             "--hidden", "--no-ignore", pattern,
                             str(OUTPUT / "obj"), str(OUTPUT / "build.ninja")],
                            env=environment, text=True, capture_output=True, check=True)
    selected = {}
    for line in result.stdout.splitlines():
        match = re.match(r"build ([^:]+): (?:cxx|objcxx) \.\./\.\./([^ ]+)", line)
        if not match:
            raise ValueError("The generated ninja object rule has an unexpected format")
        target, source = match.groups()
        if any(part in target for part in ("unittest", "/test_support/", "/tests/")):
            continue
        selected.setdefault(source, []).append(target)
    if set(selected) != sources:
        raise ValueError("Patched production sources are missing actual object targets: " +
                         ", ".join(sorted(sources - set(selected))))
    atomic_json(STATE / "modified-targets.json", selected)
    return sorted({target for targets in selected.values() for target in targets})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--jobs", type=int, choices=range(1, 17), default=6)
    parser.add_argument("--keep-going", action="store_true")
    add_space_arguments(parser)
    args = parser.parse_args()
    policy = SpacePolicy(args.budget_gib, args.headroom_gib)
    targets = select_targets()
    print(json.dumps({"production_objects": len(targets), "runtime_gate": "not_run"}), flush=True)
    if not args.dry_run:
        execute("compile", targets, args.jobs, args.keep_going, policy=policy)
