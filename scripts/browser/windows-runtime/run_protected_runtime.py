#!/usr/bin/env python3
"""Install exact persistent WFP denial, run the limited Core gate, then drain and remove."""

import argparse
import json
from pathlib import PureWindowsPath
import re
import uuid

from deploy import HERE, load_run, quote, remote
from run_runtime import run


def operation(state, action, directory, controller_sha, source_sha):
    if action not in {"prepare", "cleanup", "status"}:
        raise ValueError("Unknown protected runtime operation")
    path = PureWindowsPath(directory)
    pattern = r"D:\\cm-browser-core-gate\\a439552780d64d54903e6a61a5c29647\\rust-harness\\[0-9a-f]{32}\\state\\wfp-[0-9a-f]{32}"
    if not re.fullmatch(pattern, str(path)) or any(not re.fullmatch(r"[0-9a-f]{64}", value) for value in (controller_sha, source_sha)):
        raise ValueError("Exact controller scope and two SHA-256 pins are required")
    root = PureWindowsPath(state["root"])
    args = [str(root / "runtime/python/python.exe"), "-I", "-u", str(root / "protection_entry.py"), action,
            "--controller-directory", str(path), "--controller-sha256", controller_sha,
            "--source-receipt-sha256", source_sha]
    return "& " + " ".join(quote(value) for value in args) + "\nif($LASTEXITCODE -ne 0){throw 'Exact Core WFP operation failed'}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    parser.add_argument("--controller-directory", required=True)
    parser.add_argument("--controller-sha256", required=True)
    parser.add_argument("--source-receipt-sha256", required=True)
    arguments = parser.parse_args()
    local, state = load_run(arguments.run_id)
    token = uuid.uuid4().hex
    parameters = (arguments.controller_directory, arguments.controller_sha256, arguments.source_receipt_sha256)
    report = {"kind": "protected_core_runtime_orchestration_v1", "prepared": False,
              "runtime_completed": False, "cleanup_verified": False, "product_gate": "not_passed"}
    failure = None
    cleanup_failure = None
    try:
        remote(operation(state, "prepare", *parameters), local / ("wfp-prepare-" + token + ".json"), timeout=180)
        report["prepared"] = True
        run(arguments.run_id, False)
        report["runtime_completed"] = True
    except BaseException as error:
        failure = error
        report["error_type"] = type(error).__name__
    finally:
        try:
            remote(operation(state, "cleanup", *parameters), local / ("wfp-cleanup-" + token + ".json"), timeout=180)
            report["cleanup_verified"] = True
        except BaseException as error:
            cleanup_failure = error
            report["cleanup_error_type"] = type(error).__name__
        (local / ("protected-runtime-" + token + ".json")).write_text(json.dumps(report, indent=2))
    if failure is not None:
        raise failure
    if cleanup_failure is not None:
        raise cleanup_failure
    print(json.dumps(report))


if __name__ == "__main__":
    main()
