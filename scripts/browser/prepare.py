#!/usr/bin/env python3
"""Prepare pinned official Chromium sources; default to a read-only preflight."""

import argparse
import json
import platform as host_platform
import shutil
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

from prepare_support import (
    CHROMIUM, DEPOT, PreparationError, assert_owned, atomic_json,
    checked_path, checkout_paths, child_environment, initialize, load_lock,
    markers, preparation_lock, read_json, verify_checkout,
)
from space_guard import SpacePolicy, add_arguments as add_space_arguments
from space_guard import guarded_run, require_space, space_snapshot
from official_archive import DEPENDENCY, verify_active_override

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parent.parent
RECEIPT = "preparation-receipt.json"


def current_platform():
    machine = host_platform.machine().lower()
    if sys.platform == "darwin" and machine in {"arm64", "aarch64"}:
        return "macos-arm64"
    if sys.platform == "win32" and machine in {"amd64", "x86_64"}:
        return "windows-x64"
    return None


def configuration(lock, platform, work=None):
    return configuration_details(lock, platform, work)[0]


def configuration_details(lock, platform, work=None):
    target = lock["platforms"][platform]
    override = None
    if work is not None:
        git = shutil.which("git")
        if not git:
            raise PreparationError("Git is required to verify an official source import")
        override = verify_active_override(work, lock, platform, git,
                                         child_environment(work.parent, work / "depot_tools"))
    solution = {
        "name": "src", "url": CHROMIUM, "managed": False,
        "custom_deps": {DEPENDENCY: None} if override else {},
        "custom_vars": {"checkout_pgo_profiles": False},
    }
    return (
        "solutions = " + repr([solution]) + "\n"
        "target_os = " + repr([target["target_os"]]) + "\n"
        "target_os_only = True\n"
        "cache_dir = None\n"
    ).encode("utf-8"), override


def sync_command(depot, revision, windows=False):
    launcher = depot / ("gclient.bat" if windows else "gclient")
    return [str(launcher), "sync", "--nohooks", "--no-history", "--jobs", "2", "-r", "src@" + revision]


def inspect_checkout(work, lock, platform, git, environment):
    depot = work / "depot_tools"
    source = work / "src"
    for directory, repository, revision in (
        (depot, DEPOT, lock["depot_tools"]["revision"]),
        (source, CHROMIUM, lock["platforms"][platform]["revision"]),
    ):
        if directory.exists() or directory.is_symlink():
            verify_checkout(git, directory, repository, revision, environment)
    config = work / ".gclient"
    expected, provenance = configuration_details(lock, platform, work)
    if config.exists() or config.is_symlink():
        if config.is_symlink() or not config.is_file() or config.stat().st_size != len(expected) or config.read_bytes() != expected:
            raise PreparationError("Existing .gclient differs from the locked configuration")
    for name in (".gclient_entries", ".gclient_previous_sync_commits", RECEIPT):
        if (work / name).is_symlink():
            raise PreparationError(f"Refusing a symlink state file: {name}")
    return provenance


def preflight(repository, platform, requested, lock, lock_hash, policy):
    root, work = checkout_paths(repository, platform, requested)
    root_marker, work_marker = markers(platform, lock_hash)
    assert_owned(root, root_marker)
    owned = assert_owned(work, work_marker)
    git = shutil.which("git")
    if not git:
        raise PreparationError("Git must be installed before source preparation")
    environment = child_environment(root, work / "depot_tools")
    provenance = inspect_checkout(work, lock, platform, git, environment) if owned else None
    space = space_snapshot(root, policy)
    host = current_platform()
    return {
        "schema_version": 1,
        "platform": platform,
        "host_platform": host,
        "host_matches_target": host == platform,
        "work_directory": str(work),
        "budget_root": str(root),
        "source_lock_sha256": lock_hash,
        "chromium_revision": lock["platforms"][platform]["revision"],
        "chromium_version": lock["platforms"][platform]["version"],
        "depot_tools_revision": lock["depot_tools"]["revision"],
        "source_substitutions": [provenance] if provenance else [],
        "git": git,
        "space": space,
        "can_prepare": host == platform and space["can_prepare"],
        "runtime_gate": {"status": "not_run", "reason": "Source preparation does not build or execute a browser"},
    }


def update_receipt(work, report, stage, status, error=None):
    path = work / RECEIPT
    receipt = read_json(path) if path.exists() else dict(report, stages={})
    if receipt.get("source_lock_sha256") != report["source_lock_sha256"] or receipt.get("platform") != report["platform"]:
        raise PreparationError("Existing receipt belongs to a different source lock or platform")
    receipt["runtime_gate"] = report["runtime_gate"]
    receipt["build_status"] = "not_run"
    receipt["space"] = report["space"]
    receipt["source_substitutions"] = report.get("source_substitutions", [])
    record = {"status": status, "at": datetime.now(timezone.utc).isoformat()}
    if error is not None:
        record["error"] = str(error)[:1024]
    receipt.setdefault("stages", {})[stage] = record
    atomic_json(path, receipt)


def prepare_depot(work, lock, git, run, environment):
    depot = work / "depot_tools"
    revision = lock["depot_tools"]["revision"]
    if depot.exists():
        verify_checkout(git, depot, DEPOT, revision, environment)
        return
    run([git, "clone", "--depth=1", "--no-checkout", "--no-tags", DEPOT, str(depot)], work)
    run([git, "fetch", "--depth=1", "--no-tags", "origin", revision], depot)
    run([git, "checkout", "--detach", revision], depot)
    verify_checkout(git, depot, DEPOT, revision, environment)


def prepare_source(work, lock, platform, git, run, environment):
    config = work / ".gclient"
    expected = configuration(lock, platform, work)
    if config.exists():
        if config.is_symlink() or config.read_bytes() != expected:
            raise PreparationError("Existing .gclient differs from the source lock")
    else:
        with config.open("xb") as output:
            output.write(expected)
    target = lock["platforms"][platform]
    run(sync_command(work / "depot_tools", target["revision"], platform == "windows-x64"), work)
    verify_checkout(git, work / "src", CHROMIUM, target["revision"], environment)
    version_file = work / "src" / "chrome" / "VERSION"
    if version_file.is_symlink() or version_file.stat().st_size > 1024:
        raise PreparationError("Invalid Chromium VERSION file")
    values = dict(line.split("=", 1) for line in version_file.read_text(encoding="ascii").splitlines() if "=" in line)
    version = ".".join(values[name] for name in ("MAJOR", "MINOR", "BUILD", "PATCH"))
    if version != target["version"]:
        raise PreparationError("Chromium VERSION differs from the source lock")


def execute(report, lock, lock_hash, policy, stage):
    root = Path(report["budget_root"])
    work = Path(report["work_directory"])
    if not report["can_prepare"]:
        raise PreparationError("Preflight refused this host or the reserved disk-space limits")
    require_space(root, policy)
    initialize(root, work, report["platform"], lock_hash)
    with preparation_lock(root):
        environment = child_environment(root, work / "depot_tools")
        for name in ("tmp", "vpython", "cipd", "xdg"):
            checked_path(root / "tool-cache" / name).mkdir(parents=True, exist_ok=True)
        inspect_checkout(work, lock, report["platform"], report["git"], environment)
        update_receipt(work, report, "preflight", "complete")
        stages = ["depot"] if stage == "depot" else ["depot", "source"]
        for selected in stages:
            update_receipt(work, report, selected, "running")
            log_path = work / (selected + ".log")
            print(f"Preparing {selected}; log: {log_path}", flush=True)
            try:
                if log_path.is_symlink():
                    raise PreparationError("A stage log is a symlink")
                with log_path.open("ab") as log:
                    def run(arguments, cwd):
                        snapshot = guarded_run(arguments, cwd, root, policy, environment, log)
                        report["space"] = snapshot
                    if selected == "depot":
                        prepare_depot(work, lock, report["git"], run, environment)
                    else:
                        prepare_source(work, lock, report["platform"], report["git"], run, environment)
                report["space"] = require_space(root, policy)
                update_receipt(work, report, selected, "complete")
            except BaseException as error:
                report["space"] = space_snapshot(root, policy)
                update_receipt(work, report, selected, "failed", error)
                raise
    print(f"Prepared sources only. Build and runtime gate remain not_run. Receipt: {work / RECEIPT}", flush=True)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--platform", choices=("macos-arm64", "windows-x64"), default=current_platform())
    parser.add_argument("--stage", choices=("preflight", "depot", "source"), default="preflight")
    parser.add_argument("--work-dir", type=Path, help="A direct child of this checkout's target/browser-engine directory")
    add_space_arguments(parser)
    args = parser.parse_args(argv)
    try:
        if args.platform is None:
            raise PreparationError("Select a supported --platform for a read-only preflight")
        lock, lock_hash = load_lock(HERE / "source-lock.json")
        policy = SpacePolicy(args.budget_gib, args.headroom_gib)
        report = preflight(REPOSITORY, args.platform, args.work_dir, lock, lock_hash, policy)
        print(json.dumps(report, indent=2, sort_keys=True), flush=True)
        if args.stage != "preflight":
            execute(report, lock, lock_hash, policy, args.stage)
        return 0 if report["can_prepare"] else 2
    except (PreparationError, ValueError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"Preparation refused: {error}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("Preparation interrupted; only its owned subprocess tree was stopped", file=sys.stderr)
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
