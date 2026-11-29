"""Validate the source agent's real v1 compile, gtest and GN runtime export."""

from __future__ import annotations

import hashlib
from pathlib import Path, PureWindowsPath
import re
import xml.etree.ElementTree as ET

from core_manifest import ordinary, read_json, regular_digest, relative_name
from core_native import WRITER, WRITER_SHA256, executed_cases
from core_revalidation import ORIGINAL as REVALIDATED_STAGE, verify as verify_revalidation

SOURCE = Path("D:/cmcg-a439552780d64d54/r/target/browser-engine/w/src")
STATE = SOURCE.parent / "native-build-win"
GN_REVISION = "0035961837fbcfe875d855744b3eda4fd2eefb43"
GN_SHA256 = "57d0d1352df29eb3bb950c8f7c9bcc9c906bf4d63eed7689d3513acb54d93808"
GN_LABEL = "//chrome:chrome"
TESTS = frozenset({"cm_browser_bootstrap_unittests", "cm_account_fingerprint_unittests", "cm_browser_network_unittests"})
DEBUG_TESTS = frozenset({
    "CmBrowserDebugPipe.AcceptsDistinctPipesAndRemovesInheritance",
    "CmBrowserDebugPipe.RejectsZeroNoncanonicalOverflowAndNonPipeHandles",
    "CmBrowserDebugPipe.RejectsRepeatedControlNetworkAndDuplicatedObjects",
})
REQUIRED_ARGS = {
    "target_os": '"win"', "target_cpu": '"x64"', "is_debug": "false", "is_component_build": "true",
    "is_official_build": "false", "dcheck_always_on": "false", "symbol_level": "0", "blink_symbol_level": "0", "v8_symbol_level": "0",
    "use_remoteexec": "false", "use_reclient": "false", "use_siso": "false", "cm_browser_gate_build": "true",
}


def checksum(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def arguments(text):
    if not isinstance(text, str) or len(text) > 8192 or "\r" in text:
        raise ValueError("Bounded canonical GN arguments required")
    values = {}
    for line in text.splitlines():
        matched = re.fullmatch(r'([a-z_][a-z0-9_]*) = (true|false|[0-9]+|"[a-z0-9_]+")', line)
        if not matched or matched[1] in values:
            raise ValueError("Ambiguous gate GN argument")
        values[matched[1]] = matched[2]
    if values != REQUIRED_ARGS:
        raise ValueError("Reviewed gate GN arguments differ")


def linked_json(path_value, expected, state, *, name=None, bound=8 * 1024 * 1024):
    path = Path(path_value)
    if path.parent != state or (name is not None and path.name != name) or not checksum(expected):
        raise ValueError("Source receipt reference escaped its owned state")
    ordinary(path, state)
    value, digest = read_json(path, bound=bound)
    if digest != expected:
        raise ValueError("Source receipt bytes changed")
    return value


def native_xml(row, state, source=SOURCE):
    target = row.get("target")
    if target not in TESTS or row.get("status") != "passed" or type(row.get("tests")) is not int or not 0 < row["tests"] <= 4096:
        raise ValueError("Native tests must have completed real cases")
    path = Path(row["file"])
    if path.parent != state or path.suffix != ".xml" or not checksum(row.get("xml_sha256")):
        raise ValueError("Native test XML escaped its source state")
    ordinary(path, state)
    digest, _, _ = regular_digest(path, bound=2 * 1024 * 1024)
    if digest != row["xml_sha256"]:
        raise ValueError("Native test XML changed after export")
    names, launcher = executed_cases(ET.parse(path).getroot())
    if launcher:
        writer = source / WRITER
        ordinary(writer, source)
        if regular_digest(writer, bound=2 * 1024 * 1024)[0] != WRITER_SHA256:
            raise ValueError("The executed launcher XML does not match the pinned writer")
    if len(names) != row["tests"] or len(set(names)) != len(names) or names != row.get("cases"):
        raise ValueError("Native executed cases differ from the runtime export")
    if target == "cm_browser_bootstrap_unittests" and not DEBUG_TESTS.issubset(names):
        raise ValueError("Real Windows debug-pipe cases are missing")
    return {key: row[key] for key in ("file", "tests", "status", "cases")}


def dependency_names(report, value):
    if (report.get("runtime_deps_format") != "gn-desc-target-map-v1" or
            report.get("runtime_deps_label") != GN_LABEL or
            report.get("runtime_deps_gn_revision") != GN_REVISION or
            report.get("runtime_deps_gn_sha256") != GN_SHA256 or
            not isinstance(value, dict) or set(value) != {GN_LABEL}):
        raise ValueError("Exact pinned GN target-map description required")
    target = value[GN_LABEL]
    if not isinstance(target, dict) or set(target) != {"runtime_deps"}:
        raise ValueError("Only the requested GN runtime_deps property is allowed")
    names = target["runtime_deps"]
    if not isinstance(names, list) or not 1 <= len(names) <= 4096 or any(type(name) is not str for name in names):
        raise ValueError("Bounded actual GN runtime dependency names required")
    return names


def verify(root, expected_receipt, *, source=SOURCE, state=STATE):
    pin_lock, lock_digest = read_json(root / "source-lock.json", bound=65536)
    pin = pin_lock["platforms"]["windows-x64"]
    receipt_path = state / "runtime-receipt.json"
    ordinary(receipt_path, state)
    report, digest = read_json(receipt_path)
    if not checksum(expected_receipt) or digest != expected_receipt:
        raise ValueError("The explicitly selected source runtime receipt differs")
    if (report.get("schema_version") != 1 or type(report.get("schema_version")) is not int or
            report.get("owner") != "claude-manager/windows-core-runtime-v1" or report.get("platform") != "windows-x64" or
            report.get("target_cpu") != "x64" or report.get("version") != pin["version"] or
            report.get("source_revision") != pin["revision"] or report.get("source_lock_sha256") != lock_digest or
            type(report.get("compile_exit")) is not int or report["compile_exit"] != 0 or
            report.get("core_runtime_gate") != "not_run" or report.get("product_gate") != "not_passed"):
        raise ValueError("A completed pinned Windows gate source export is required")
    arguments(report.get("build_args"))
    args_digest = hashlib.sha256(report["build_args"].encode()).hexdigest()
    output = source / "out/CmGateWindows"
    if report.get("build_args_sha256") != args_digest or Path(report.get("output_root", "")) != output:
        raise ValueError("Gate output or argument receipt differs")
    ordinary(output / "args.gn", source)
    _, _, info = regular_digest(output / "args.gn", bound=8192)
    if info.st_size <= 0 or (output / "args.gn").read_text() != report["build_args"]:
        raise ValueError("Current GN arguments differ from the executed gate build")
    patch = linked_json(str(state / "patch-receipt.json"), report.get("patch_receipt_sha256"), state)
    if (patch.get("owner") != "claude-manager/windows-native-build-v1" or patch.get("status") != "applied" or
            patch.get("source_revision") != pin["revision"]):
        raise ValueError("Reviewed native patches were not applied")
    expected_sources = {}
    patches = patch.get("patches")
    if not isinstance(patches, list) or not 1 <= len(patches) <= 128:
        raise ValueError("Invalid native patch ledger")
    for item in patches:
        if item.get("applied") is True:
            for entry in item["files"]:
                name = relative_name(entry["path"]).as_posix()
                expected_sources[name] = entry["after_sha256"]
    if not expected_sources:
        raise ValueError("No real patched native sources in the build ledger")
    for name, expected in expected_sources.items():
        path = source / name
        ordinary(path, source)
        if not checksum(expected) or regular_digest(path)[0] != expected:
            raise ValueError("Patched native sources changed after compilation")
    compiled = linked_json(report["compile_receipt"], report["compile_receipt_sha256"], state)
    tested = linked_json(report["native_test_receipt"], report["native_test_receipt_sha256"], state)
    if (source == SOURCE or "dotfile_configuration" in report or "dotfile_configuration_sha256" in compiled):
        from core_gn import verify as verify_gn
        verify_gn(report, compiled, source, state)
    for receipt, stage in ((compiled, "compile"), (tested, "test")):
        if (receipt.get("stage") != stage or receipt.get("status") != "complete" or
                type(receipt.get("returncode")) is not int or receipt["returncode"] != 0 or
                receipt.get("source_revision") != pin["revision"] or
                receipt.get("patch_receipt_sha256") != report["patch_receipt_sha256"] or
                receipt.get("build_args_sha256") != args_digest):
            raise ValueError("Actual compile and test receipts must have completed together")
    if not any(isinstance(command, list) and "chrome" in command for command in compiled.get("commands", [])):
        raise ValueError("The completed compile was not a real full Chrome build")
    tests = report.get("native_tests")
    if not isinstance(tests, list) or len(tests) != 3 or {row.get("target") for row in tests} != TESTS:
        raise ValueError("All three dedicated native test executables are required")
    actual = [native_xml(row, state, source) for row in tests]
    if tested.get("native_tests") != actual:
        raise ValueError("Executed native test receipt differs from the XML export")
    commands = tested.get("commands", [])
    if len(commands) != 3 or any(not isinstance(command, list) or not command for command in commands):
        raise ValueError("Actual native test commands are missing")
    if {Path(command[0]) for command in commands} != {output / (target + ".exe") for target in TESTS}:
        raise ValueError("Native tests ran outside the selected build output")
    known_original = any(Path(row["file"]).name.startswith(REVALIDATED_STAGE.removesuffix(".json") + "-")
                         for row in tests)
    if known_original or "revalidation" in tested or tested.get("new_executable_runs") is False:
        verify_revalidation(source, state, tested, pin["revision"], report["patch_receipt_sha256"], args_digest, tests)
    description = linked_json(report["runtime_deps_path"], report["runtime_deps_sha256"], state,
                              name="chrome-runtime-deps.json", bound=1024 * 1024)
    dependencies = dependency_names(report, description)
    rows = report.get("runtime_deps")
    if not isinstance(dependencies, list) or not isinstance(rows, list) or not 1 <= len(rows) <= 4096 or len(rows) != len(dependencies):
        raise ValueError("Bounded actual GN runtime dependencies required")
    normalized = []
    for name in dependencies:
        relative = PureWindowsPath(name)
        if relative.root or relative.drive or ".." in relative.parts:
            raise ValueError("GN runtime data escaped the owned output")
        normalized.append(relative_name(relative.as_posix()).as_posix())
    if [row.get("path") for row in rows] != normalized or len(set(name.casefold() for name in normalized)) != len(rows):
        raise ValueError("Actual GN runtime dependencies differ from the exported files")
    for row in rows:
        if (set(row) != {"path", "source", "bytes", "sha256", "file_id", "device"} or
                Path(row["source"]) != output / row["path"] or type(row["bytes"]) is not int or
                not 0 <= row["bytes"] <= 4 * 1024**3 or not checksum(row["sha256"]) or
                not isinstance(row["file_id"], str) or not re.fullmatch(r"[1-9][0-9]{0,39}", row["file_id"]) or
                not isinstance(row["device"], str) or not re.fullmatch(r"0|[1-9][0-9]{0,39}", row["device"])):
            raise ValueError("Invalid real runtime dependency record")
    if "chrome.exe" not in normalized:
        raise ValueError("Actual GN runtime dependencies omit Chrome")
    return report, digest, sorted(rows, key=lambda row: row["path"])
