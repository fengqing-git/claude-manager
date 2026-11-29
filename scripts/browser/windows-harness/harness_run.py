"""Run only the snapshotted Windows harness with owned jobs and disk deadlines."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
from pathlib import Path
import re
import shutil
import subprocess
import time
import uuid
import traceback

from harness_context import FLOOR, LOG_RESERVE, OLD, TARGET_CAP, architecture, budget, digest, owned, read_json, record, usage
from harness_environment import LLVM, child_environment

CONFIG_TESTS = {
    "protected_owner_only_configuration_is_accepted",
    "inherited_dacl_and_hardlinked_configuration_are_refused",
    "oversized_configuration_and_partial_credentials_are_refused",
}


def verify_inputs(root):
    manifest = read_json(root / "payload-manifest.json")
    for row in manifest["files"]:
        if row["role"] == "source" and digest(root / "source" / row["path"]) != row["sha256"]:
            raise ValueError("The exact harness source or lockfile changed")
    reports = []
    for path in sorted((root / "state").glob("toolchain-*.json")):
        value = read_json(path)
        if value.get("passed") is True:
            reports.append(value)
    if len(reports) != 1:
        raise ValueError("One verified official Rust toolchain receipt is required")
    toolchain = reports[0]
    for component in toolchain["components"]:
        for row in component["files"]:
            path = root / "rust" / row["path"]
            if path.stat().st_size != row["bytes"] or digest(path) != row["sha256"]:
                raise ValueError("Official Rust toolchain bytes changed")
    return toolchain


def resources():
    code = ("$os=Get-CimInstance Win32_OperatingSystem;"
            "$logical=(Get-CimInstance Win32_Processor|Measure-Object NumberOfLogicalProcessors -Sum).Sum;"
            "$cpu=(Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter \"Name='_Total'\").PercentProcessorTime;"
            "[PSCustomObject]@{free_ram_bytes=([int64]$os.FreePhysicalMemory*1024);logical_processors=$logical;cpu_percent=$cpu}|ConvertTo-Json -Compress")
    output = subprocess.run(["C:/Windows/System32/WindowsPowerShell/v1.0/powershell.exe", "-NoProfile", "-NonInteractive",
                             "-Command", code], capture_output=True, text=True, timeout=20, check=True)
    import json
    value = json.loads(output.stdout)
    value["available"] = (value["free_ram_bytes"] >= 8 * 1024**3 and 0 <= value["cpu_percent"] <= 85 and
                          value["logical_processors"] * (100 - value["cpu_percent"]) / 100 >= 1)
    return value


def build_job(root, environment):
    target = root / "tools/harness-job.exe"
    receipt = root / "tools/job-build.json"
    if target.exists():
        if (digest(target) != read_json(receipt)["sha256"] or
                digest(root / "tools/harness_job.cc") != read_json(receipt)["source_sha256"]):
            raise ValueError("Owned Rust job executable changed")
        return target
    command = [LLVM + "/clang-cl.exe", "-fuse-ld=lld", "/nologo", "/std:c++20", "/EHsc", "/W4", "/WX", "/O2", "/MT", "/guard:cf",
               "/DNOMINMAX", "/DWIN32_LEAN_AND_MEAN", "/winsysroot" + str(OLD / "portable-toolchain"),
               str(root / "tools/harness_job.cc"), "/Fe:" + str(target), "/link", "/DYNAMICBASE", "/NXCOMPAT",
               "/HIGHENTROPYVA", "/INCREMENTAL:NO"]
    with (root / "state" / ("job-compiler-" + uuid.uuid4().hex + ".log")).open("xb") as log:
        result = subprocess.run(command, cwd=root / "tools", env=environment, stdout=log, stderr=subprocess.STDOUT,
                                timeout=120, check=False, creationflags=0x08004000)
    if result.returncode:
        raise RuntimeError("Owned native Rust job compilation failed; log retained")
    import json
    with receipt.open("x") as stream:
        json.dump({"compile_exit": result.returncode, "sha256": digest(target),
                   "source_sha256": digest(root / "tools/harness_job.cc")}, stream)
    return target


def command(stage, manifest):
    common = ["--offline", "--locked", "--manifest-path", str(manifest), "-p", "cm-browser-gate-harness"]
    if stage == "fmt":
        return ["fmt", "--manifest-path", str(manifest), "-p", "cm-browser-gate-harness", "--", "--check"]
    if stage == "clippy":
        return ["clippy", *common, "--all-targets", "--target", "x86_64-pc-windows-msvc", "--", "-D", "warnings"]
    if stage == "config":
        return ["test", *common, "--target", "x86_64-pc-windows-msvc", "--test", "config_windows", "--", "--nocapture"]
    if stage == "doc":
        return ["test", *common, "--doc", "--target", "x86_64-pc-windows-msvc"]
    return ["test", *common, "--all-targets", "--target", "x86_64-pc-windows-msvc"]


def run(stage):
    root, guard = owned()
    result = {"kind": "real_windows_rust_harness_stage", "stage": stage, "passed": False,
              "execution_completed": False, "architecture": architecture(), "tests": [],
              "browser_runtime_gate": "not_run", "production_runtime_gate": "not_passed"}
    child = None
    try:
        result["space_before"] = budget(guard, root)
        result["toolchain_versions"] = verify_inputs(root)["versions"]
        result["resources_before"] = resources()
        if not result["resources_before"]["available"]:
            result["status"] = "deferred_resources"
            return 75
        environment = child_environment(root)
        result["cargo_jobs"] = int(environment["CARGO_BUILD_JOBS"])
        result["payload_manifest_sha256"] = digest(root / "payload-manifest.json")
        result["tools_manifest_sha256"] = digest(root / "tools-manifest.json")
        program = build_job(root, environment)
        arguments = [str(program), *command(stage, root / "source/spikes/browser/Cargo.toml")]
        log_path = root / "state" / (stage + "-" + datetime.now(timezone.utc).strftime("%H%M%S%f") + ".log")
        result["log"] = str(log_path)
        result["arguments"] = arguments
        result["linker_sha256"] = digest(Path(LLVM) / "lld-link.exe")
        with log_path.open("xb") as log:
            child = subprocess.Popen(arguments, cwd=root / "source/spikes/browser", env=environment,
                                     stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
                                     creationflags=subprocess.CREATE_NEW_PROCESS_GROUP | 0x08000000)
            deadline, checked = time.monotonic() + 900, 0
            while child.poll() is None:
                if time.monotonic() > deadline or usage(root / "target") > TARGET_CAP or log_path.stat().st_size > LOG_RESERVE:
                    raise RuntimeError("Owned Rust stage reached its deadline or size cap")
                if shutil.disk_usage(root).free < FLOOR:
                    raise RuntimeError("Shared disk floor reached during Rust stage")
                if time.monotonic() - checked >= 10:
                    guard()
                    checked = time.monotonic()
                time.sleep(0.25)
        result["exit_code"] = child.returncode
        result["execution_completed"] = True
        text = log_path.read_text(errors="replace")
        result["owned_job_clean"] = "cm_rust_owned_job primary_exit=" + str(child.returncode) + " remaining=0 forced=0" in text
        cases = re.findall(r"^test ([^\r\n]+) \.\.\. (ok|FAILED|ignored)$", text, re.MULTILINE)
        result["tests"] = [{"name": name, "status": status} for name, status in cases]
        result["test_summaries"] = re.findall(r"^test result: [^\r\n]+", text, re.MULTILINE)
        if stage in {"full", "config"} and not cases:
            raise RuntimeError("The selected test stage executed no test cases")
        if stage == "config" and {name for name, status in cases if status == "ok"} != CONFIG_TESTS:
            raise RuntimeError("The three real Windows config tests did not all run")
        if child.returncode or not result["owned_job_clean"]:
            raise RuntimeError("Windows Rust stage failed; its original log is retained")
        if usage(root / "target") > TARGET_CAP:
            raise RuntimeError("Rust target cap exceeded at completion")
        verify_inputs(root)
        result.update({"passed": True, "status": "complete", "target_bytes": usage(root / "target"), "space_after": guard()})
        return 0
    except Exception as error:
        result["error"] = {"type": type(error).__name__, "errno": getattr(error, "errno", None),
                           "winerror": getattr(error, "winerror", None),
                           "filename": Path(str(getattr(error, "filename", ""))).name,
                           "frames": [{"file": Path(frame.filename).name, "function": frame.name, "line": frame.lineno}
                                      for frame in traceback.extract_tb(error.__traceback__)]}
        return 1
    finally:
        if child is not None and child.poll() is None:
            child.kill()
            child.wait(timeout=10)
            result["forced_owned_job_cleanup"] = True
        print(str(record(root, stage, result)), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", choices=("config", "full", "doc", "fmt", "clippy"))
    raise SystemExit(run(parser.parse_args().stage))
