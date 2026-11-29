"""Revalidate original launcher XML without rewriting or rerunning its failed stage."""

from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import stat

from native_args import expected_args
from native_context import REVISION, TESTS, context, install_budget
from native_results import validate
from prepare_support import atomic_json, checked_path, preparation_lock, read_json

ORIGINAL = "20261026T001537.670649Z-test.json"
COMPILED = "20261025T234514.551659Z-compile.json"
TOOLS = "confirmed-dbb9c080a88648c6"
TOOLS_SHA = "9f5a8117b0167fb0b927543f48314edafe14ed0e313b648820417c39800bd0ef"
WRITER_SHA = "b24ed7f28b453b7688af41b1d58c37a86f5a67e667fd2ac6601603f7751d4b00"


def digest(path):
    checked_path(path.parent)
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or getattr(info, "st_file_attributes", 0) & 0x400:
        raise ValueError("An ordinary single-link revalidation artifact is required")
    checksum = hashlib.sha256()
    with path.open("rb") as stream:
        for part in iter(lambda: stream.read(1024 * 1024), b""):
            checksum.update(part)
    return checksum.hexdigest()


def original_evidence(previous, source, state):
    original, compiled = read_json(state / ORIGINAL), read_json(state / COMPILED)
    if (original.get("stage") != "test" or original.get("status") != "failed_preserved"
            or original.get("error_type") != "ValueError" or original.get("native_tests") != []
            or "returncode" in original or "space_after_error" in original
            or original.get("space_after", {}).get("can_prepare") is not True
            or compiled.get("stage") != "compile" or compiled.get("status") != "complete"
            or compiled.get("returncode") != 0):
        raise ValueError("Only the known post-execution XML-parser rejection may be revalidated")
    patch = digest(state / "patch-receipt.json")
    arguments = hashlib.sha256(expected_args(previous).encode()).hexdigest()
    for item in (original, compiled):
        if (item.get("source_revision") != REVISION or item.get("patch_receipt_sha256") != patch
                or item.get("build_args_sha256") != arguments):
            raise ValueError("The original execution used another patch or configuration")
    bundle = checked_path(previous / "native-tools" / TOOLS)
    manifest_path = bundle / "tool-manifest.json"
    if digest(manifest_path) != TOOLS_SHA:
        raise ValueError("The reviewed original execution-control flow changed")
    manifest = read_json(manifest_path)
    native_run = bundle / "native_run.py"
    if digest(native_run) != manifest["files"]["native_run.py"]:
        raise ValueError("The frozen post-execution marker source changed")
    writer = source / "base/test/launcher/test_results_tracker.cc"
    if digest(writer) != WRITER_SHA:
        raise ValueError("The pinned Chromium launcher XML writer changed")
    output = source / "out/CmGateWindows"
    commands = original.get("commands", [])
    if len(commands) != 3:
        raise ValueError("All three original native commands are required")
    results, artifacts, targets = [], [], []
    for command in commands:
        target = Path(command[0]).stem
        xml = state / (ORIGINAL.removesuffix(".json") + "-" + target + ".results.xml")
        executable = output / (target + ".exe")
        if command != [str(executable), "--gtest_output=xml:" + str(xml), "--test-launcher-jobs=1"]:
            raise ValueError("The original command differs from the dedicated test invocation")
        targets.append(target)
        results.append(validate(xml, target))
        artifacts.append({"target": target, "executable": str(executable), "exe_sha256": digest(executable),
                          "xml": str(xml), "xml_sha256": digest(xml)})
    if set(targets) != TESTS or len(set(targets)) != 3:
        raise ValueError("The exact three native targets must have executed")
    metadata = {"original_stage": str(state / ORIGINAL), "original_stage_sha256": digest(state / ORIGINAL),
                "original_compile": str(state / COMPILED), "original_compile_sha256": digest(state / COMPILED),
                "frozen_tools_manifest": str(manifest_path), "frozen_tools_manifest_sha256": TOOLS_SHA,
                "original_native_run_sha256": digest(native_run),
                "zero_exit_evidence": "frozen_native_tests_empty_list_marker_is_after_all_guarded_commands_succeeded",
                "xml_writer": str(writer), "xml_writer_sha256": WRITER_SHA,
                "xml_contract": "chromium-launcher-alltests-summary-v1",
                "parser_sha256": digest(Path(__file__).parent / "native_results.py"),
                "artifacts": artifacts, "new_executable_runs": False}
    return original, results, metadata


def verify_test_receipt(previous, source, state, report):
    original, results, metadata = original_evidence(previous, source, state)
    if (report.get("revalidation") != metadata or report.get("native_tests") != results
            or report.get("commands") != original["commands"] or report.get("returncode") != 0
            or report.get("stage") != "test" or report.get("status") != "complete"):
        raise ValueError("The original XML/executable/stage bindings changed after revalidation")


def main():
    previous, root, work, source, state, _, guard = context(require_patches=True)
    install_budget(previous, root, work.parent, guard)
    with preparation_lock(work.parent):
        before = guard()
        original, results, metadata = original_evidence(previous, source, state)
        report = {key: original[key] for key in ("source_revision", "commands", "cwd", "log",
            "patch_receipt_sha256", "build_args_sha256", "atl_receipt_sha256", "job_launcher", "job_launcher_sha256")}
        report.update({"stage": "test", "status": "complete", "returncode": 0, "native_tests": results,
                       "revalidation": metadata, "space_before": before, "space_after": guard(),
                       "runtime_gate": "not_run", "new_executable_runs": False})
        verify_test_receipt(previous, source, state, report)
        name = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") + "-test.json"
        destination = state / name
        if destination.exists():
            raise ValueError("Preserve an existing test revalidation receipt")
        atomic_json(destination, report)
    print(json.dumps({"receipt": str(destination), "sha256": digest(destination),
                      "tests": sum(item["tests"] for item in results), "new_executable_runs": False}))


if __name__ == "__main__":
    main()
