#!/usr/bin/env python3
"""Run local GN or ninja with preserved logs and the existing disk guard."""

import argparse
import json
import os
import shutil
import xml.etree.ElementTree as ElementTree
from datetime import datetime, timezone
from pathlib import Path

from apply_patches import MAC, validate
from platforms import MACOS, add_arguments, before_dchecks_off, layout
from platforms import build_args as platform_args
from prepare_support import atomic_json, checked_path, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments
from space_guard import guarded_run, require_space

OUTPUT = MAC.output
ARGS = platform_args(MACOS)
TESTS = MAC.tests
COMPILER_ENVIRONMENT = ("LIBRARY_PATH", "CPATH", "C_INCLUDE_PATH", "CPLUS_INCLUDE_PATH",
                        "OBJC_INCLUDE_PATH", "SDKROOT", "CC", "CXX", "CFLAGS",
                        "CPPFLAGS", "CXXFLAGS", "LDFLAGS", "GTEST_TOTAL_SHARDS",
                        "GTEST_SHARD_INDEX", "GTEST_FILTER", "GTEST_REPEAT", "GTEST_OUTPUT")
WINDOWS_COMPILER_ENVIRONMENT = ("INCLUDE", "LIB", "LIBPATH", "CL", "_CL_", "LINK", "_LINK_")


def build_args(production=False, platform=MACOS):
    return platform_args(platform, production)


def validate_transition(previous, production=False, diagnostic=False, platform=MACOS):
    if production and diagnostic:
        raise ValueError("Choose only one build mode")
    accepted = [build_args(production, platform)]
    if production:
        accepted.append(build_args(False, platform))
    if diagnostic:
        accepted.append(build_args(True, platform))
    if previous in accepted or previous in [before_dchecks_off(value) for value in accepted]:
        return
    raise ValueError("The output has foreign build arguments or needs an explicit mode switch")


def hook_commands(target):
    python = str(target.python)
    script = str(target.source / "build/util/lastchange.py")
    return [
        [python, script, "-o", "build/util/LASTCHANGE"],
        [python, script, "--minibranch-out", "build/util/MINIBRANCH"],
        [python, script, "-m", "GPU_LISTS_VERSION", "--revision-id-only",
         "--header", "gpu/config/gpu_lists_version.h"],
        [python, script, "-m", "SKIA_COMMIT_HASH", "-s", "third_party/skia",
         "--header", "skia/ext/skia_commit_hash.h"],
        [python, script, "-m", "DAWN_COMMIT_HASH", "-s", "third_party/dawn",
         "--revision", "gpu/webgpu/DAWN_VERSION",
         "--header", "gpu/webgpu/dawn_commit_hash.h"],
    ]


def execute(stage, targets, jobs, keep_going=False, production=False, diagnostic=False,
            target=MAC, policy=None):
    policy = policy or SpacePolicy()
    environment, revision, lock_hash = validate(target)
    output_directory = target.output
    environment["PATH"] = str(target.python_directory) + os.pathsep + environment["PATH"]
    removed_environment = []
    stripped = COMPILER_ENVIRONMENT + (WINDOWS_COMPILER_ENVIRONMENT if target.windows else ())
    for variable in stripped:
        if environment.pop(variable, None) is not None:
            removed_environment.append(variable)
    checked_path(output_directory)
    receipt = json.loads((target.state / "patch-receipt.json").read_text(encoding="utf-8"))
    if receipt.get("status") != "applied":
        raise ValueError("Apply the reviewed native patches before building")
    if not target.gn.is_file() or not target.ninja.is_file():
        raise ValueError("Pinned GN and ninja dependencies are missing")
    with preparation_lock(target.root):
        before = require_space(target.root, policy)
        arguments = build_args(production, target.platform)
        previous_arguments = None
        if stage == "hooks":
            commands = hook_commands(target)
        elif stage == "gen":
            if output_directory.exists():
                previous_arguments = (output_directory / "args.gn").read_text(encoding="utf-8")
                validate_transition(previous_arguments, production, diagnostic, target.platform)
                if previous_arguments != arguments:
                    (output_directory / "args.gn").write_bytes(arguments.encode("utf-8"))
            else:
                output_directory.mkdir(parents=True)
                (output_directory / "args.gn").write_bytes(arguments.encode("utf-8"))
            commands = [[str(target.gn), "gen", str(output_directory), "--fail-on-unused-args"]]
        elif stage == "test":
            if not targets or any(name not in target.tests for name in targets):
                raise ValueError("Specify only the bounded native test executables")
            commands = []
            for name in targets:
                binary = target.executable(name)
                if binary.is_symlink() or not binary.is_file():
                    raise ValueError("Build the native test executable before running it")
                commands.append([str(binary)])
        else:
            if (output_directory / "args.gn").read_text(encoding="utf-8") != arguments:
                raise ValueError("The build arguments differ from the owned gate build")
            if not targets or any(not name or name.startswith("-") for name in targets):
                raise ValueError("Specify explicit ninja targets")
            commands = [[str(target.ninja), "-C", str(output_directory), "-j", str(jobs), *targets]]
            if keep_going:
                commands[0][1:1] = ["-k", "0"]
        name = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") + "-" + stage
        log = target.state / (name + ".log")
        report = target.state / (name + ".json")
        evidence = {"source_revision": revision, "source_lock_sha256": lock_hash,
                    "platform": target.platform,
                    "commands": commands, "cwd": str(target.source), "log": str(log),
                    "budget_root": str(target.root),
                    "stage": stage, "status": "running", "space_before": before,
                    "build_mode": "production" if production else "gate",
                    "diagnostic_explicit": diagnostic,
                    "previous_arguments": previous_arguments,
                    "removed_compiler_environment": removed_environment,
                    "runtime_gate": "not_run", "native_tests": "not_run"}
        if stage == "test":
            results = []
            for command in commands:
                result = target.state / (name + "-" + Path(command[0]).stem + ".results.xml")
                command += ["--gtest_output=xml:" + str(result), "--test-launcher-jobs=1"]
                results.append(result)
        atomic_json(report, evidence)
        try:
            with log.open("xb") as output:
                for command in commands:
                    evidence["space_after"] = guarded_run(command, target.source, target.root,
                        policy, environment, output)
            if stage == "test":
                evidence["native_tests"] = []
                for result in results:
                    outcome = ElementTree.parse(result).getroot()
                    count = int(outcome.attrib.get("tests", "0"))
                    if (outcome.tag != "testsuites" or count <= 0 or
                            int(outcome.attrib.get("failures", "-1")) != 0 or
                            int(outcome.attrib.get("errors", "-1")) != 0):
                        raise ValueError("Native test results were missing or failed")
                    evidence["native_tests"].append({"result": str(result),
                                                     "tests": count, "status": "passed"})
            evidence["status"] = "complete"
        except BaseException as error:
            evidence["status"] = "failed_preserved"
            evidence["error_type"] = type(error).__name__
            if hasattr(error, "returncode"):
                evidence["returncode"] = error.returncode
            raise
        finally:
            evidence["free_bytes_at_exit"] = shutil.disk_usage(target.root).free
            atomic_json(report, evidence)
            print(json.dumps({"receipt": str(report), "log": str(log),
                              "status": evidence["status"], "runtime_gate": "not_run"}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    add_arguments(parser)
    add_space_arguments(parser)
    parser.add_argument("--stage", choices=("hooks", "gen", "compile", "test"), required=True)
    parser.add_argument("--target", action="append", default=[])
    parser.add_argument("--jobs", type=int, choices=range(1, 17), default=4)
    parser.add_argument("--keep-going", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--production", action="store_true", help="Build the product core without diagnostic pipe or mock Keychain")
    mode.add_argument("--diagnostic", action="store_true", help="Explicitly enable the private acceptance-test interfaces")
    options = parser.parse_args()
    execute(options.stage, options.target, options.jobs, options.keep_going, options.production,
            options.diagnostic, layout(options.platform, options.work_dir),
            SpacePolicy(options.budget_gib, options.headroom_gib))
