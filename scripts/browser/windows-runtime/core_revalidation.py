"""Bind the one reviewed post-execution XML revalidation to its original evidence."""

from pathlib import Path
import re

from core_manifest import ordinary, read_json, regular_digest
from core_native import PARSER_SHA256, WRITER, WRITER_SHA256

OLD = Path("D:/cm-browser-core-gate/a439552780d64d54903e6a61a5c29647")
ORIGINAL = "20261026T001537.670649Z-test.json"
COMPILED = "20261025T234514.551659Z-compile.json"
ORIGINAL_BUNDLE = "confirmed-dbb9c080a88648c6"
ORIGINAL_MANIFEST = "9f5a8117b0167fb0b927543f48314edafe14ed0e313b648820417c39800bd0ef"
REVALIDATION_BUNDLE = "confirmed-1e70e2c8e44d41ae"
REVALIDATION_MANIFEST = "74d484a95a8aa6d5d595292f914a5aa8b41e3825ef11cacc408df0277ecc6347"
REVALIDATOR_SHA256 = "ef9bff382103a259d784d3cf3481bb26ecd8bffc83739626a660d2cd121e7d5f"


def artifact(path, root):
    ordinary(path, root)
    return regular_digest(path)[0]


def checked_json(path, expected, root):
    ordinary(path, root)
    value, actual = read_json(path)
    if not isinstance(expected, str) or not re.fullmatch(r"[0-9a-f]{64}", expected) or actual != expected:
        raise ValueError("Pinned native revalidation evidence changed")
    return value


def verify(source, state, report, revision, patch, arguments, rows):
    metadata = report.get("revalidation")
    if not isinstance(metadata, dict) or report.get("new_executable_runs") is not False:
        raise ValueError("Explicit native revalidation metadata is required")
    original_path, compiled_path = state / ORIGINAL, state / COMPILED
    if Path(metadata.get("original_stage", "")) != original_path or Path(metadata.get("original_compile", "")) != compiled_path:
        raise ValueError("Only the reviewed original native execution may be revalidated")
    original = checked_json(original_path, metadata.get("original_stage_sha256"), state)
    compiled = checked_json(compiled_path, metadata.get("original_compile_sha256"), state)
    if (original.get("stage") != "test" or original.get("status") != "failed_preserved" or
            original.get("error_type") != "ValueError" or original.get("native_tests") != [] or
            "returncode" in original or "space_after_error" in original or
            original.get("space_after", {}).get("can_prepare") is not True or
            compiled.get("stage") != "compile" or compiled.get("status") != "complete" or
            type(compiled.get("returncode")) is not int or compiled["returncode"] != 0):
        raise ValueError("The original failure was not the reviewed post-execution XML rejection")
    for receipt in (original, compiled):
        if (receipt.get("source_revision") != revision or receipt.get("patch_receipt_sha256") != patch or
                receipt.get("build_args_sha256") != arguments):
            raise ValueError("Original native commands used another source or build configuration")
    bundle = OLD / "native-tools" / ORIGINAL_BUNDLE
    manifest_path = bundle / "tool-manifest.json"
    manifest = checked_json(manifest_path, ORIGINAL_MANIFEST, OLD)
    native_run = bundle / "native_run.py"
    native_run_sha = artifact(native_run, OLD)
    if native_run_sha != manifest["files"]["native_run.py"]:
        raise ValueError("Frozen original post-command marker source changed")
    reviewed = OLD / "native-tools" / REVALIDATION_BUNDLE
    reviewed_manifest = checked_json(reviewed / "tool-manifest.json", REVALIDATION_MANIFEST, OLD)
    for name, expected in (("native_results.py", PARSER_SHA256), ("native_revalidate.py", REVALIDATOR_SHA256)):
        if reviewed_manifest["files"][name] != expected or artifact(reviewed / name, OLD) != expected:
            raise ValueError("Reviewed XML parser or revalidation implementation changed")
    writer = source / WRITER
    if artifact(writer, source) != WRITER_SHA256:
        raise ValueError("Pinned native launcher summary writer changed")
    commands = original.get("commands")
    if not isinstance(commands, list) or len(commands) != 3 or report.get("commands") != commands:
        raise ValueError("All three original successful native commands are required")
    by_target = {row["target"]: row for row in rows}
    expected_artifacts, seen = [], set()
    for command in commands:
        if not isinstance(command, list) or not command:
            raise ValueError("Invalid original native command")
        target = Path(command[0]).stem
        if target not in by_target or target in seen:
            raise ValueError("Unexpected or repeated original native target")
        seen.add(target)
        executable = source / "out/CmGateWindows" / (target + ".exe")
        xml = state / (ORIGINAL.removesuffix(".json") + "-" + target + ".results.xml")
        if command != [str(executable), "--gtest_output=xml:" + str(xml), "--test-launcher-jobs=1"]:
            raise ValueError("Original native invocation differs from the reviewed command")
        if Path(by_target[target]["file"]) != xml or artifact(xml, state) != by_target[target]["xml_sha256"]:
            raise ValueError("Current native XML differs from the original executed artifact")
        expected_artifacts.append({"target": target, "executable": str(executable),
                                   "exe_sha256": artifact(executable, source), "xml": str(xml),
                                   "xml_sha256": artifact(xml, state)})
    expected = {"original_stage": str(original_path), "original_stage_sha256": artifact(original_path, state),
                "original_compile": str(compiled_path), "original_compile_sha256": artifact(compiled_path, state),
                "frozen_tools_manifest": str(manifest_path), "frozen_tools_manifest_sha256": ORIGINAL_MANIFEST,
                "original_native_run_sha256": native_run_sha,
                "zero_exit_evidence": "frozen_native_tests_empty_list_marker_is_after_all_guarded_commands_succeeded",
                "xml_writer": str(writer), "xml_writer_sha256": WRITER_SHA256,
                "xml_contract": "chromium-launcher-alltests-summary-v1", "parser_sha256": PARSER_SHA256,
                "artifacts": expected_artifacts, "new_executable_runs": False}
    if metadata != expected:
        raise ValueError("Native revalidation metadata differs from the reviewed original evidence")
