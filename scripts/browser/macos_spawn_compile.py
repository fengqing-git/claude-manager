#!/usr/bin/env python3
"""Check the controlled-spawn C++ with actual GN flags, without relinking Core."""

import argparse
import concurrent.futures
import hashlib
import json
import re
import shlex
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

import macos_pipeline as chain
import macos_spawn_patch as patch
from prepare_support import atomic_json, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments
from space_guard import guarded_run, require_space
import run as build


def collect(environment):
    sources = {p for recipe in chain.RECIPES for p in recipe.PATHS
               if p.endswith((".cc", ".mm"))}
    sources |= {p for p in chain.ADDITIONS if p.endswith(".cc")}
    selected = {p: [] for p in sources}
    pattern = re.compile(r"^build ([^:]+): (?:cxx|objcxx) ../../([^ |]+)")
    result = subprocess.run(
        ["rg", "--no-ignore", "--hidden", "--no-heading", "--no-filename", "--glob", "*.ninja",
         "^build .*: (cxx|objcxx) ../../", str(build.OUTPUT / "obj")],
        check=True, capture_output=True, text=True)
    for line in result.stdout.splitlines():
        match = pattern.match(line)
        if match and match[2] in selected:
            selected[match[2]].append(match[1])
    missing = sorted(p for p, targets in selected.items() if not targets)
    if missing != ["chrome/browser/updater/browser_updater_helper_client_mac.mm"]:
        raise ValueError("Unexpected source missing from GN graph: " + repr(missing))
    all_targets = sorted({t for targets in selected.values() for t in targets})
    result = subprocess.run(
        [str(patch.SOURCE / "third_party/ninja/ninja"), "-t", "commands", "-s", *all_targets],
        cwd=build.OUTPUT, env=environment, check=True, capture_output=True, text=True)
    raw = {}
    for line in result.stdout.splitlines():
        arguments = shlex.split(line)
        if "-o" not in arguments:
            raise ValueError("Expected one direct compile command per object")
        raw[arguments[arguments.index("-o") + 1]] = arguments
    if set(raw) != set(all_targets):
        raise ValueError("GN command inventory differs from object targets")
    commands = []
    for source, targets in sorted(selected.items()):
        for target in sorted(targets):
            command = raw[target]
            expected = patch.SOURCE / "third_party/llvm-build/Release+Asserts/bin/clang++"
            if not command or (build.OUTPUT / command[0]).resolve() != expected.resolve():
                raise ValueError("Expected the pinned direct Clang command")
            arguments = [command[0]]
            skip = False
            for argument in command[1:]:
                if skip:
                    skip = False
                elif argument in ("-MF", "-o"):
                    skip = True
                elif argument not in ("-MMD", "-c"):
                    arguments.append(argument)
            arguments.append("-fsyntax-only")
            commands.append({"source": source, "target": target, "argv": arguments,
                "sha256": hashlib.sha256((patch.SOURCE / source).read_bytes()).hexdigest()})
    return commands, missing


def worker(path):
    data = json.loads(Path(path).read_text())
    commands = data["commands"]
    def check(item):
        result = subprocess.run(item["argv"], cwd=build.OUTPUT,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        return {"target": item["target"], "returncode": result.returncode,
                "output": result.stdout}
    results = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as executor:
        futures = [executor.submit(check, item) for item in commands]
        for future in concurrent.futures.as_completed(futures):
            result = future.result()
            results.append(result)
            print(json.dumps(result), flush=True)
    Path(str(path) + ".results.json").write_text(json.dumps(results, indent=2) + "\n")
    return int(any(result["returncode"] for result in results))


def execute(source_filter=None, policy=None):
    policy = policy or SpacePolicy()
    environment, revision, lock_hash = patch.validate()
    for name in ("LIBRARY_PATH", "CPATH", "C_INCLUDE_PATH", "CPLUS_INCLUDE_PATH",
                 "OBJC_INCLUDE_PATH", "SDKROOT", "CC", "CXX", "CFLAGS", "CPPFLAGS",
                 "CXXFLAGS", "LDFLAGS"):
        environment.pop(name, None)
    with preparation_lock(patch.ROOT):
        space = require_space(patch.ROOT, policy)
        commands, missing = collect(environment)
        if source_filter:
            commands = [item for item in commands if item["source"] in source_filter]
            if set(item["source"] for item in commands) != set(source_filter):
                raise ValueError("Requested source has no controlled-spawn GN command")
        name = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") + "-spawn-syntax"
        evidence = patch.STATE / name
        metadata = Path(str(evidence) + ".json")
        data = {"source_revision": revision, "source_lock_sha256": lock_hash,
                "commands": commands, "not_in_unbranded_build": missing,
                "space_before": space, "mode": "GN flags with -fsyntax-only",
                "status": "running", "runtime_gate": "not_run"}
        atomic_json(metadata, data)
        print(json.dumps({"targets": len(commands), "evidence": str(evidence)}), flush=True)
        try:
            with Path(str(evidence) + ".log").open("xb") as output:
                data["space_after"] = guarded_run(
                    [sys.executable, str(Path(__file__).resolve()), "--worker",
                     str(metadata)], build.OUTPUT,
                    patch.ROOT, policy, environment, output)
            data["status"] = "passed"
        except BaseException:
            data["status"] = "failed_preserved"
            raise
        finally:
            atomic_json(metadata, data)
            print(json.dumps({"status": data["status"], "evidence": str(evidence)}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--source", action="append")
    add_space_arguments(parser)
    args = parser.parse_args()
    if args.worker:
        raise SystemExit(worker(args.worker))
    execute(args.source, SpacePolicy(args.budget_gib, args.headroom_gib))
