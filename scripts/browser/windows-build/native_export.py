"""Export real built runtime dependencies only after the pinned native gates pass."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import stat

from native_context import REVISION, TESTS, context, install_budget
from native_args import expected_args
from native_results import validate
from native_revalidate import verify_test_receipt
from gn_runtime import CHROME_LABEL, parse_description, runtime_relative
from pins import source_artifacts, source_pin
from pe_version import version
from prepare_support import atomic_json, checked_path, preparation_lock, read_json
from space_guard import SpacePolicy, add_arguments as add_space_arguments
from toolchain_config import extended
from windows_job_guard import guarded_run, launcher
from default_script import RECEIPT, SCOPE, configuration


def sha256(path):
    checked_path(path.parent)
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or path.is_symlink()
            or info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT):
        raise ValueError("An ordinary runtime artifact is required")
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(chunk)
    return result.hexdigest()


def select_reports(state, patch_hash, arguments, previous):
    reports = []
    for path in sorted(state.glob("*.json")):
        if not path.name.endswith(("-compile.json", "-test.json")):
            continue
        item = read_json(path)
        if item.get("stage") in ("compile", "test"):
            reports.append((path, item))
    selected = [(path, item) for path, item in reports if item.get("stage") == "compile"
                and any("chrome" in command for command in item.get("commands", []))]
    tests = [(path, item) for path, item in reports if item.get("stage") == "test"]
    if not selected or not tests:
        raise ValueError("A real full Chrome compile and dedicated native tests are required")
    compiled, tested = selected[-1], tests[-1]
    if compiled[1].get("dotfile_configuration_sha256") != sha256(state / RECEIPT):
        raise ValueError("The full compile differs from the owned GN interpreter configuration")
    for _, item in (compiled, tested):
        if (item.get("status") != "complete" or item.get("returncode") != 0
                or item.get("source_revision") != REVISION
                or item.get("patch_receipt_sha256") != patch_hash
                or item.get("build_args_sha256") != hashlib.sha256(arguments.encode()).hexdigest()
                or item.get("job_launcher") != str(launcher())
                or item.get("job_launcher_sha256") != sha256(launcher())
                or item.get("atl_receipt_sha256") != sha256(previous / "atl-source/receipt.json")):
            raise ValueError("The latest required native stage did not complete for this patch and configuration")
    if any(item.get("status") != "complete" for path, item in reports if path > compiled[0]):
        raise ValueError("A later incomplete native stage was preserved")
    commands = tested[1]["commands"]
    if "revalidation" in tested[1]:
        verify_test_receipt(previous, state.parent / "src", state, tested[1])
    targets = [Path(command[0]).stem for command in commands]
    if (set(targets) != TESTS or len(targets) != len(TESTS)
            or len(tested[1].get("native_tests", [])) != len(TESTS)):
        raise ValueError("Every real native test executable must have passed together")
    results = []
    for target, expected in zip(targets, tested[1]["native_tests"]):
        path = Path(expected["file"])
        if path.parent != state or validate(path, target) != expected:
            raise ValueError("Native gtest XML differs from the executed stage receipt")
        results.append({**expected, "xml_sha256": sha256(path), "target": target})
    return compiled, tested, results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    args = parser.parse_args()
    policy = SpacePolicy(budget_gib=args.budget_gib, headroom_gib=args.headroom_gib)
    previous, root, work, source, state, environment, guard = context(require_patches=True, policy=policy)
    install_budget(previous, root, work.parent, guard)
    output = checked_path(source / "out/CmGateWindows")
    arguments = expected_args(previous)
    if (output / "args.gn").read_text() != arguments:
        raise ValueError("The current build arguments differ from the owned native gate")
    patch_hash = sha256(state / "patch-receipt.json")
    if configuration(previous, source, state) is None:
        raise ValueError("The nested GN interpreter configuration is required")
    gn = source / "buildtools/win/gn.exe"
    artifacts = source_artifacts()
    if sha256(gn) != artifacts["gn_sha256"]:
        raise ValueError("The pinned GN differs from the real JSON contract fixture")
    compiled, tested, results = select_reports(state, patch_hash, arguments, previous)
    destination = state / "runtime-receipt.json"
    dependencies = state / "chrome-runtime-deps.json"
    if destination.exists() or dependencies.exists():
        raise ValueError("Preserve the existing runtime provenance export")
    with preparation_lock(work.parent):
        guard()
        with dependencies.open("xb") as stream:
            guarded_run([str(gn), "desc", str(output),
                         CHROME_LABEL, "runtime_deps", "--format=json",
                         "--script-executable=" + str(extended(previous))], source,
                        work.parent, policy, environment, stream)
        if dependencies.stat().st_size > 1024 * 1024:
            raise ValueError("The GN runtime dependency description is oversized")
        names = parse_description(dependencies.read_bytes())
        entries, seen = [], set()
        for name in names:
            relative = runtime_relative(name)
            canonical = relative.as_posix()
            if canonical.casefold() in seen:
                raise ValueError("Repeated runtime dependency path")
            seen.add(canonical.casefold())
            path = output / Path(relative)
            checksum = sha256(path)
            info = path.stat()
            entries.append({"path": canonical, "source": str(path), "bytes": info.st_size,
                            "sha256": checksum, "file_id": str(info.st_ino), "device": str(info.st_dev)})
        if "chrome.exe" not in seen or version(output / "chrome.exe") != source_pin()["version"]:
            raise ValueError("The built x64 Chrome version differs from its source pin")
        report = {"schema_version": 1, "owner": "claude-manager/windows-core-runtime-v1",
                  "created_at": datetime.now(timezone.utc).isoformat(), "platform": "windows-x64",
                  "source_revision": REVISION, "source_lock_sha256": source_pin()["source_lock_sha256"],
                  "source_preparation_receipt": str(work / "preparation-receipt.json"),
                  "source_preparation_receipt_sha256": sha256(work / "preparation-receipt.json"),
                  "source_substitutions": read_json(work / "preparation-receipt.json").get("source_substitutions", []),
                  "version": source_pin()["version"], "target_cpu": "x64", "build_args": arguments,
                  "build_args_sha256": hashlib.sha256(arguments.encode()).hexdigest(),
                  "build_args_path": str(output / "args.gn"), "build_args_file_sha256": sha256(output / "args.gn"),
                  "script_executable": str(extended(previous)),
                  "script_executable_sha256": sha256(extended(previous)),
                  "atl_receipt": str(previous / "atl-source/receipt.json"),
                  "atl_receipt_sha256": sha256(previous / "atl-source/receipt.json"),
                  "job_launcher": str(launcher()), "job_launcher_sha256": sha256(launcher()),
                  "dotfile_configuration": str(state / RECEIPT),
                  "dotfile_configuration_sha256": sha256(state / RECEIPT),
                  "dotfile_configuration_scope": SCOPE, "dotfile_sha256": sha256(source / ".gn"),
                  "wdk_components_installed": False,
                  "patch_receipt_sha256": patch_hash, "compile_exit": 0,
                  "compile_receipt": str(compiled[0]), "compile_receipt_sha256": sha256(compiled[0]),
                  "native_test_receipt": str(tested[0]), "native_test_receipt_sha256": sha256(tested[0]),
                  "native_tests": results, "output_root": str(output),
                  "runtime_deps_path": str(dependencies), "runtime_deps_sha256": sha256(dependencies),
                  "runtime_deps_format": "gn-desc-target-map-v1", "runtime_deps_label": CHROME_LABEL,
                  "runtime_deps_gn_revision": artifacts["gn_revision"], "runtime_deps_gn_sha256": sha256(gn),
                  "runtime_deps": entries, "space": guard(),
                  "space_policy": {"budget_gib": policy.budget_gib,
                                   "headroom_gib": policy.headroom_gib, "margin_gib": policy.margin_gib},
                  "core_runtime_gate": "not_run",
                  "network_isolation": "not_verified", "product_gate": "not_passed"}
        atomic_json(destination, report)
    print(json.dumps({"receipt": str(destination), "sha256": sha256(destination),
                      "runtime_files": len(entries), "product_gate": "not_passed"}))


if __name__ == "__main__":
    main()
