"""Run a frozen loopback-only TURN test snapshot inside the existing owned Job."""

from __future__ import annotations

import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import traceback
import unittest

FILES = {"turn_frames.py", "turn_server.py", "turn_probe.js", "test_turn_frames.py", "test_turn_server.py"}


def context():
    directory = Path(__file__).resolve().parent
    if directory.parent.name != "state" or not re.fullmatch(r"canary-tests-[0-9a-f]{32}", directory.name):
        raise ValueError("An exact owned canary test snapshot is required")
    root = directory.parent.parent
    sys.path.insert(0, str(root / "tools"))
    from harness_context import architecture, digest, ordinary, owned, read_json
    from win_file import acl_digest
    checked, guard = owned()
    if checked != root:
        raise ValueError("Foreign canary test root")
    ordinary(directory)
    configuration = read_json(directory / "execution-manifest.json")
    if (set(configuration) != {"runner_sha256", "source_manifest_sha256", "arguments"} or
            configuration["runner_sha256"] != digest(Path(__file__)) or configuration["arguments"] != []):
        raise ValueError("The ordinary test runner or its arguments changed")
    manifest_path = directory / "source-manifest.json"
    manifest = read_json(manifest_path)
    if (digest(manifest_path) != configuration["source_manifest_sha256"] or
            set(manifest) != {"kind", "source_files"} or manifest["kind"] != "windows_turn_canary_test_source_v1"):
        raise ValueError("The frozen source manifest changed")
    rows = manifest["source_files"]
    if not isinstance(rows, list) or len(rows) != len(FILES) or {row.get("path") for row in rows} != FILES:
        raise ValueError("Exactly five frozen canary files are required")
    identities = {}
    for row in rows:
        if (not isinstance(row, dict) or set(row) != {"path", "bytes", "sha256"} or
                type(row["bytes"]) is not int or not 0 < row["bytes"] <= 64 * 1024 or
                not re.fullmatch(r"[0-9a-f]{64}", row["sha256"])):
            raise ValueError("A bounded frozen source file is required")
        path = directory / row["path"]
        ordinary(path)
        info = path.stat()
        if info.st_nlink != 1 or info.st_size != row["bytes"] or digest(path) != row["sha256"]:
            raise ValueError("The physically copied canary source changed")
        identities[row["path"]] = {"sha256": row["sha256"], "bytes": info.st_size,
                                   "file_id": info.st_ino, "acl_sha256": acl_digest(path)}
    return directory, root, guard, identities, architecture(), configuration


def worker(directory):
    import turn_server
    instances = []
    original = turn_server.TurnCanary
    class TrackedCanary(original):
        def __enter__(self):
            instances.append(self)
            return super().__enter__()
    turn_server.TurnCanary = TrackedCanary
    output = io.StringIO()
    result = {"passed": False, "external_network_used": False, "core_runtime_gate": "not_run",
              "new_wfp_objects": 0, "listeners": []}
    try:
        suite = unittest.defaultTestLoader.loadTestsFromNames(["test_turn_frames", "test_turn_server"])
        result["discovered_tests"] = suite.countTestCases()
        completed = unittest.TextTestRunner(stream=output, verbosity=2).run(suite)
        result.update({"tests": completed.testsRun, "failures": len(completed.failures),
                       "errors": len(completed.errors), "skipped": len(completed.skipped),
                       "unexpected_successes": len(completed.unexpectedSuccesses)})
        for canary in instances:
            snapshot = canary.snapshot()
            result["listeners"].append({"snapshot": snapshot,
                "all_listener_handles_closed": all(stream.fileno() == -1 for stream in canary.sockets.values()),
                "live_threads": sum(thread.is_alive() for thread in canary.threads)})
        result["passed"] = (result["discovered_tests"] == 8 and completed.testsRun == 8 and
            completed.wasSuccessful() and not completed.skipped and not completed.unexpectedSuccesses and
            len(instances) == 3 and all(row["all_listener_handles_closed"] and row["live_threads"] == 0 and
                row["snapshot"]["threads_stopped"] and row["snapshot"]["remaining_clients"] == 0
                for row in result["listeners"]))
    finally:
        result["cleanup_error_types"] = []
        for canary in instances:
            try:
                canary.close()
            except Exception as error:
                result["cleanup_error_types"].append(type(error).__name__)
                result["passed"] = False
        turn_server.TurnCanary = original
        with (directory / "unittest.log").open("x", encoding="utf-8") as stream:
            stream.write(output.getvalue())
        with (directory / "worker-result.json").open("x") as stream:
            json.dump(result, stream, indent=2)
    return 0 if result["passed"] else 1


def controller(directory, root, guard, before, architecture, configuration):
    from harness_context import budget, digest, read_json, record
    result = {"kind": "real_windows_turn_canary_tests_v1", "passed": False, "architecture": architecture,
              "source_manifest_sha256": configuration["source_manifest_sha256"],
              "runner_sha256": configuration["runner_sha256"], "source_identity_before": before,
              "external_network_used": False, "core_runtime_gate": "not_run", "new_wfp_objects": 0,
              "product_runtime_gate": "not_passed", "forced_cleanup": False, "priority": "BelowNormal"}
    try:
        result["space_before"] = budget(guard, root, 1024**2, reserve=64 * 1024**2)
        job_directory = root.parent.parent / "build-job/attempt-1"
        launcher = job_directory / "build-job.exe"
        receipt = read_json(job_directory / "receipt.json")
        verification = receipt.get("verification", {})
        if (receipt.get("owner") != "claude-manager/windows-build-job-v1" or receipt.get("status") != "ready" or
                receipt.get("compile_exit") != 0 or receipt.get("pid_tree_used") is not False or
                not all(verification.get(name) is True for name in
                    ("argv_cwd_preserved", "binary_stdio_exit42", "stdio_handle_whitelist")) or
                any(verification.get(name) != {"child_and_grandchild_exited": True,
                    "positive_control_alive": True, "termination": mode, "pid_tree_used": False}
                    for name, mode in (("cancellation", "popen_held_handle_terminate"),
                                       ("parent_death", "parent_natural_exit"))) or
                launcher.stat().st_nlink != 1 or digest(launcher) != receipt.get("launcher_sha256")):
            raise ValueError("Only the actual verified private Kernel Job may execute these tests")
        result["private_job_launcher_sha256"] = digest(launcher)
        result["private_job_receipt_sha256"] = digest(job_directory / "receipt.json")
        with (directory / "worker.stdout").open("xb") as stdout, (directory / "worker.stderr").open("xb") as stderr:
            process = subprocess.run([str(launcher), sys.executable, "-I", "-u", str(Path(__file__).resolve()), "--worker"],
                                     cwd=directory, stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr,
                                     timeout=90, check=False, creationflags=0x08004000)
        result["private_job_exit"] = process.returncode
        result["worker"] = read_json(directory / "worker-result.json")
        result["source_identity_after"] = context()[3]
        if process.returncode or result["worker"].get("passed") is not True or result["source_identity_after"] != before:
            raise RuntimeError("Actual Windows canary tests did not pass or retain their source identity")
        result.update({"passed": True, "space_after": guard()})
        return 0
    except Exception as error:
        result["error"] = {"type": type(error).__name__, "frames": [
            {"file": Path(frame.filename).name, "line": frame.lineno} for frame in traceback.extract_tb(error.__traceback__)]}
        return 1
    finally:
        print(str(record(root, "canary-windows", result)), flush=True)


if __name__ == "__main__":
    directory, root, guard, identity, architecture, configuration = context()
    sys.path.insert(0, str(directory))
    if sys.argv[1:] == ["--worker"]:
        raise SystemExit(worker(directory))
    if sys.argv[1:]:
        raise ValueError("No unreviewed ordinary runner arguments are accepted")
    raise SystemExit(controller(directory, root, guard, identity, architecture, configuration))
