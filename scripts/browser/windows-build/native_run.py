"""Run Windows local generators, GN, bounded native targets or real gtests with preserved receipts."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import subprocess
import sys

from native_context import REVISION, TESTS, context, file_hash, git, install_budget
from native_args import before_dchecks_off, expected_args
from native_results import validate
from toolchain_config import extended
from prepare_support import atomic_json, checked_path, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space
from windows_job_guard import guarded_run, launcher
from default_script import RECEIPT
from native_history import HISTORY, sources as patched_sources

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    parser.add_argument("--stage", choices=("hooks", "minibranch", "rc", "gen", "compile", "test"), required=True)
    parser.add_argument("--target", action="append", default=[])
    parser.add_argument("--jobs", type=int, choices=range(1, 17), default=4)
    parser.add_argument("--keep-going", type=int, choices=range(0, 17), default=1,
                        help="Failed ninja edges tolerated before stopping; 0 reports every failure")
    parser.add_argument("--production", action="store_true",
                        help="Build the product core (cm_browser_gate_build = false) in out/CmProd")
    args = parser.parse_args()
    policy = SpacePolicy(budget_gib=args.budget_gib, headroom_gib=args.headroom_gib)
    previous, root, work, source, state, environment, guard = context(require_patches=True, policy=policy)
    arguments = expected_args(previous, production=args.production)
    install_budget(previous, root, work.parent, guard)
    output = checked_path(source / ("out/CmProd" if args.production else "out/CmGateWindows"))
    gn = source / "buildtools/win/gn.exe"
    ninja = source / "third_party/ninja/ninja.exe"
    for path in (gn, ninja):
        if path.is_symlink() or not path.is_file():
            raise ValueError("Pinned native GN and ninja dependencies are required")
    commands = []
    results = []
    if args.stage == "hooks":
        script = str(source / "build/util/lastchange.py")
        commands = [
            [sys.executable, script, "-o", "build/util/LASTCHANGE"],
            [sys.executable, script, "-m", "GPU_LISTS_VERSION", "--revision-id-only", "--header", "gpu/config/gpu_lists_version.h"],
            [sys.executable, script, "-m", "SKIA_COMMIT_HASH", "-s", "third_party/skia", "--header", "skia/ext/skia_commit_hash.h"],
            [sys.executable, script, "-m", "DAWN_COMMIT_HASH", "-s", "third_party/dawn", "--revision", "gpu/webgpu/DAWN_VERSION", "--header", "gpu/webgpu/dawn_commit_hash.h"],
        ]
    elif args.stage == "minibranch":
        commands = [[sys.executable, str(source / "build/util/lastchange.py"),
                     "--minibranch-out", "build/util/MINIBRANCH"]]
    elif args.stage == "rc":
        commands = [[str(source / "third_party/cpython3/host/bin/python3.exe"),
                     str(source / "third_party/depot_tools/download_from_google_storage.py"),
                     "--no_resume", "--bucket", "chromium-browser-clang/rc", "-s",
                     str(source / "build/toolchain/win/rc/win/rc.exe.sha1")]]
    elif args.stage == "gen":
        if output.exists():
            current = (output / "args.gn").read_text()
            if current == before_dchecks_off(previous, args.production):
                (output / "args.gn").write_bytes(arguments.encode())
            elif current != arguments:
                raise ValueError("Foreign Windows gate build arguments")
        else:
            output.mkdir(parents=True)
            (output / "args.gn").write_bytes(arguments.encode())
        commands = [[str(gn), "gen", str(output), "--fail-on-unused-args",
                     "--script-executable=" + str(extended(previous))]]
    elif args.stage == "compile":
        if (output / "args.gn").read_text() != arguments:
            raise ValueError("The Windows gate build arguments changed")
        if not args.target or any(not value or value.startswith("-") for value in args.target):
            raise ValueError("Explicit native target names required")
        keep_going = [] if args.keep_going == 1 else ["-k", str(args.keep_going)]
        commands = [[str(ninja), "-C", str(output), "-j", str(args.jobs), *keep_going, *args.target]]
    else:
        if not args.target or any(value not in TESTS for value in args.target):
            raise ValueError("Only the dedicated native gtest executables may run")
        for target in args.target:
            binary = output / (target + ".exe")
            if binary.is_symlink() or not binary.is_file():
                raise ValueError("Compile the native test executable before running it")
            commands.append([str(binary)])
    name = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") + "-" + args.stage
    report_path = state / (name + ".json")
    log_path = state / (name + ".log")
    if args.stage == "test":
        for command in commands:
            result = state / (name + "-" + Path(command[0]).stem + ".results.xml")
            command += ["--gtest_output=xml:" + str(result), "--test-launcher-jobs=1"]
            results.append(result)
    report = {"source_revision": REVISION, "stage": args.stage, "production": args.production, "commands": commands,
              "cwd": str(source), "log": str(log_path), "status": "running",
              "patch_receipt_sha256": hashlib.sha256((state / "patch-receipt.json").read_bytes()).hexdigest(),
              "combined_patch_sha256": patched_sources(
                  state, json.loads((state / "patch-receipt.json").read_text()))[1],
              "patch_history_sha256": file_hash(state / HISTORY),
              "build_args_sha256": hashlib.sha256(arguments.encode()).hexdigest(),
              "atl_receipt_sha256": hashlib.sha256((previous / "atl-source/receipt.json").read_bytes()).hexdigest(),
              "dotfile_configuration_sha256": file_hash(state / RECEIPT),
              "job_launcher": str(launcher()),
              "job_launcher_sha256": hashlib.sha256(launcher().read_bytes()).hexdigest(),
              "space_policy": {"budget_gib": policy.budget_gib,
                  "headroom_gib": policy.headroom_gib, "margin_gib": policy.margin_gib},
              "native_tests": "not_run", "runtime_gate": "not_run"}
    with preparation_lock(work.parent):
        report["space_before"] = require_space(work.parent, policy)
        atomic_json(report_path, report)
        try:
            with log_path.open("xb") as stream:
                for command in commands:
                    guarded_run(command, source, work.parent, policy, environment, stream)
            if args.stage == "test":
                report["native_tests"] = []
                for result, target in zip(results, args.target):
                    report["native_tests"].append(validate(result, target))
            if args.stage == "minibranch":
                generated = source / "build/util/MINIBRANCH"
                checksum = file_hash(generated)
                if checksum is None or generated.stat().st_size > 128:
                    raise ValueError("The official MINIBRANCH hook did not create bounded metadata")
                report["generated_files"] = [{"path": str(generated), "sha256": checksum,
                                               "text": generated.read_text(encoding="utf-8")}]
            if args.stage == "rc":
                generated = source / "build/toolchain/win/rc/win/rc.exe"
                checksum = file_hash(generated)
                if checksum is None or generated.stat().st_size > 16 * 1024 * 1024:
                    raise ValueError("The official RC hook did not create a bounded executable")
                expected = (source / "build/toolchain/win/rc/win/rc.exe.sha1").read_text().strip()
                pinned = git(source, environment, "show", "HEAD:build/toolchain/win/rc/win/rc.exe.sha1").strip()
                actual = hashlib.sha1(generated.read_bytes()).hexdigest()
                if expected != pinned or actual != expected:
                    raise ValueError("The downloaded RC differs from its checked-in SHA1")
                report["generated_files"] = [{"path": str(generated), "sha256": checksum, "sha1": actual,
                                               "source": "official_rc_win_DEPS_hook"}]
            report.update({"status": "complete", "returncode": 0})
        except BaseException as error:
            report["status"] = "failed_preserved"
            report["error_type"] = type(error).__name__
            if isinstance(error, subprocess.CalledProcessError):
                report["returncode"] = error.returncode
            raise
        finally:
            try:
                report["space_after"] = guard()
            except (OSError, ValueError) as error:
                report["space_after_error"] = str(error)
                report["status"] = "failed_preserved"
            atomic_json(report_path, report)
            print(json.dumps({"receipt": str(report_path), "status": report["status"], "runtime_gate": "not_run"}))
    if report["status"] != "complete":
        raise RuntimeError("Native stage did not complete; inspect its preserved receipt")


if __name__ == "__main__":
    main()
