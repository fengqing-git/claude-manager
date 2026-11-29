#!/usr/bin/env python3
"""Supervise one exact DNS test and independently clean its name/GUID after failure."""

import argparse
import hashlib
import json
from pathlib import Path, PureWindowsPath
import re
import sys
import uuid

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "windows-harness"))
from transport import OLD, local_state, quote, remote


def selected(run):
    if not re.fullmatch(r"[0-9a-f]{32}", run):
        raise ValueError("A canonical owned DNS snapshot ID is required")
    local = HERE / ".build" / ("dns-" + run)
    metadata = local / "compile-identity.json"
    if local.is_symlink() or metadata.is_symlink() or metadata.stat().st_size > 8192:
        raise ValueError("A bounded ordinary successful compile identity is required")
    value = json.loads(metadata.read_text())
    _, root = local_state("6b67a5674ab5433aa2e6f82eef6d1dec")
    expected = str(PureWindowsPath(root) / "state" / ("dns-" + run))
    if (value.get("directory") != expected or
            not re.fullmatch(r"[0-9a-f]{64}", value.get("compile_sha256", "")) or
            not re.fullmatch(r"[0-9a-f]{64}", value.get("binary_sha256", "")) or
            type(value.get("binary_bytes")) is not int or not 0 < value["binary_bytes"] <= 4 * 1024**2 or
            value.get("private_job_launcher_sha256") != "358f8eb91d66da1b346aca7d1726697fd4c5f1fe36479055a3f0534297c7eec3" or
            PureWindowsPath(value.get("compile_receipt", "")).parent != PureWindowsPath(root) / "state" or
            not re.fullmatch(r"dns-attribution-compile-[0-9a-f]{32}\.json", PureWindowsPath(value["compile_receipt"]).name)):
        raise ValueError("Only the actual successful DNS compile artifact may be supervised")
    return local, value


def cleanup_script(value):
    binary = str(PureWindowsPath(value["directory"]) / "dns-attribution.exe")
    job = str(PureWindowsPath(OLD) / "build-job/attempt-1/build-job.exe")
    statements = []
    for label, path, checksum in (("binary", binary, value["binary_sha256"]),
                                   ("job", job, value["private_job_launcher_sha256"])):
        statements += ["$" + label + "Path=" + quote(path),
                       "if(([IO.File]::GetAttributes($" + label + "Path) -band [IO.FileAttributes]::ReparsePoint) -ne 0){throw 'Reparse cleanup artifact'}",
                       "$" + label + "Stream=[IO.File]::Open($" + label + "Path,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)",
                       "$" + label + "Hash=[Security.Cryptography.SHA256]::Create()",
                       "$" + label + "Digest=([BitConverter]::ToString($" + label + "Hash.ComputeHash($" + label + "Stream))).Replace('-','').ToLowerInvariant()",
                       "if($" + label + "Digest -ne " + quote(checksum) + "){throw 'Held cleanup bytes changed'}"]
    statements += ["try{", "& $jobPath $binaryPath --cleanup", "$cleanupExit=$LASTEXITCODE",
                   "}finally{$binaryStream.Dispose();$jobStream.Dispose();$binaryHash.Dispose();$jobHash.Dispose()}",
                   "if($cleanupExit -ne 0){exit $cleanupExit}"]
    return "\n".join(statements)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("snapshot_id")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--acknowledge-owned-dns-test-only", action="store_true")
    mode.add_argument("--cleanup-only", action="store_true")
    args = parser.parse_args()
    local, value = selected(args.snapshot_id)
    label = uuid.uuid4().hex
    result = {"kind": "external_owned_dns_supervisor_v1", "trace_requested": args.acknowledge_owned_dns_test_only,
              "core_runtime_gate": "not_run", "product_gate": "not_passed", "cleanup_verified": False}
    error = None
    try:
        if args.acknowledge_owned_dns_test_only:
            command = "& " + quote(OLD + r"\runtime\python\python.exe") + " -I -u " + quote(
                value["directory"] + r"\build_probe.py") + " --acknowledge-owned-dns-test-only --compile-receipt " + quote(
                value["compile_receipt"]) + " --compile-sha256 " + quote(value["compile_sha256"])
            remote(command + "\nif($LASTEXITCODE -ne 0){exit $LASTEXITCODE}", local / ("trace-supervisor-" + label + ".out"), timeout=240)
            result["trace_controller_completed"] = True
    except BaseException as caught:
        error = caught
        result["trace_controller_error_type"] = type(caught).__name__
    finally:
        output = local / ("external-cleanup-" + label + ".out")
        try:
            raw = remote(cleanup_script(value), output, timeout=60)
            result["cleanup"] = json.loads(raw)
            result["cleanup_output_sha256"] = hashlib.sha256(output.read_bytes()).hexdigest()
            if result["cleanup"] != {"kind": "exact_dns_session_cleanup", "clear": True}:
                raise RuntimeError("The exact session absence was not verified")
            result["cleanup_verified"] = True
        except BaseException as caught:
            result["cleanup_error_type"] = type(caught).__name__
            if error is None:
                error = caught
        with (local / ("supervisor-" + label + ".json")).open("x") as stream:
            json.dump(result, stream, indent=2)
    if error is not None:
        raise error
    print(json.dumps(result))


if __name__ == "__main__":
    main()
