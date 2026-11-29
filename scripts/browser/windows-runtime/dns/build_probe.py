"""Compile the fixed DNS reader; tracing needs an explicit bound compile receipt."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import traceback
import uuid

NATIVE = {"common.h", "common.cc", "probe.h", "controller.cc", "reader.cc", "session.cc", "fixture.cc", "report.cc"}


def launcher(root, digest, read_json):
    directory = root.parent.parent / "build-job/attempt-1"
    program = directory / "build-job.exe"
    receipt = read_json(directory / "receipt.json")
    verification = receipt.get("verification", {})
    if (receipt.get("owner") != "claude-manager/windows-build-job-v1" or receipt.get("status") != "ready" or
            receipt.get("compile_exit") != 0 or receipt.get("pid_tree_used") is not False or
            not all(verification.get(name) is True for name in
                ("argv_cwd_preserved", "binary_stdio_exit42", "stdio_handle_whitelist")) or
            any(verification.get(name) != {"child_and_grandchild_exited": True,
                "positive_control_alive": True, "termination": mode, "pid_tree_used": False}
                for name, mode in (("cancellation", "popen_held_handle_terminate"),
                                   ("parent_death", "parent_natural_exit"))) or
            program.stat().st_nlink != 1 or digest(program) != receipt.get("launcher_sha256")):
        raise ValueError("Only the already exercised private Kernel Job is accepted")
    return program, digest(directory / "receipt.json")


def compile_probe(directory, root, program, job, environment, digest, read_json, result):
    from harness_environment import LLVM
    stamp = Path(LLVM).parent / "cr_build_revision"
    if stamp.read_text().strip() != "llvmorg-24-init-7747-g62397f8b-67" or program.exists():
        raise ValueError("Pinned compiler and a fresh native output are required")
    sources = [directory / "sources" / name for name in sorted(NATIVE) if name.endswith(".cc")]
    command = [str(Path(LLVM) / "clang-cl.exe"), "-fuse-ld=lld", "/nologo", "/std:c++20", "/EHsc", "/W4", "/WX",
               "/O2", "/MT", "/guard:cf", "/DUNICODE", "/D_UNICODE", "/winsysroot" + str(root.parent.parent / "portable-toolchain"),
               *map(str, sources), "/Fe:" + str(program), "/link", "/DYNAMICBASE", "/NXCOMPAT", "/HIGHENTROPYVA",
               "/INCREMENTAL:NO", "Tdh.lib", "Advapi32.lib", "Dnsapi.lib", "Ws2_32.lib", "Fwpuclnt.lib",
               "Rpcrt4.lib", "Bcrypt.lib"]
    with (directory / "compiler.log").open("xb") as output:
        completed = subprocess.run([str(job), *command], cwd=directory, env=environment,
                                   stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT,
                                   timeout=600, check=False, creationflags=0x08004000)
    result["compile_exit"] = completed.returncode
    result["compiler_log_sha256"] = digest(directory / "compiler.log")
    if completed.returncode:
        raise RuntimeError("The bounded DNS native compile failed; diagnostics retained")
    result.update({"binary_sha256": digest(program), "binary_bytes": program.stat().st_size,
                   "binary_file_id": program.stat().st_ino})
    completed = subprocess.run([str(job), str(program), "--contract"], cwd=directory, env=environment,
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=30, check=False,
                               creationflags=0x08004000)
    (directory / "contract.stdout").write_bytes(completed.stdout)
    (directory / "contract.stderr").write_bytes(completed.stderr)
    result["contract_exit"] = completed.returncode
    if len(completed.stdout) > 65536 or len(completed.stderr) > 65536:
        raise ValueError("The no-trace reader contract response exceeded its bound")
    value = json.loads(completed.stdout)
    result["reader_contract"] = value
    if completed.returncode or value != {"kind": "dns_attribution_reader_contract", "passed": True,
                                        "cases": 7, "trace_sessions_started": 0, "dns_queries_issued": 0}:
        raise ValueError("The real registered-schema reader contract did not pass")


def bound_compile(directory, root, program, job, digest, read_json, args, result):
    receipt = args.compile_receipt
    if (receipt.parent != root / "state" or not re.fullmatch(r"dns-attribution-compile-[0-9a-f]{32}\.json", receipt.name) or
            not re.fullmatch(r"[0-9a-f]{64}", args.compile_sha256 or "") or digest(receipt) != args.compile_sha256):
        raise ValueError("A fixed successful native compile receipt is required before tracing")
    compiled = read_json(receipt)
    if (compiled.get("kind") != "windows_dns_attribution_compile_contract_v1" or compiled.get("passed") is not True or
            compiled.get("directory") != str(directory) or compiled.get("source_manifest_sha256") != result["source_manifest_sha256"] or
            compiled.get("binary_sha256") != digest(program) or compiled.get("binary_bytes") != program.stat().st_size or
            compiled.get("binary_file_id") != program.stat().st_ino or compiled.get("compile_exit") != 0 or
            compiled.get("contract_exit") != 0 or compiled.get("private_job_launcher_sha256") != digest(job)):
        raise ValueError("Native artifact or reviewed source changed before this explicit trace")
    result["compile_receipt_sha256"] = args.compile_sha256
    result["binary_sha256"] = digest(program)
    return compiled


def cleanup_probe(directory, program, job, environment, result):
    prefix = "cleanup-" + uuid.uuid4().hex
    cleanup = subprocess.run([str(job), str(program), "--cleanup"], cwd=directory, env=environment,
                             stdin=subprocess.DEVNULL, capture_output=True, timeout=30, check=False,
                             creationflags=0x08004000)
    (directory / (prefix + ".stdout")).write_bytes(cleanup.stdout)
    (directory / (prefix + ".stderr")).write_bytes(cleanup.stderr)
    result["cleanup_output_prefix"] = prefix
    result["cleanup_exit"] = cleanup.returncode
    result["cleanup"] = json.loads(cleanup.stdout) if len(cleanup.stdout) <= 65536 else None
    if cleanup.returncode or result["cleanup"] != {"kind": "exact_dns_session_cleanup", "clear": True}:
        raise RuntimeError("Only the matching name and GUID may be cleaned; retain this failure")


def trace_probe(directory, root, program, job, environment, digest, read_json, args, result):
    compiled = bound_compile(directory, root, program, job, digest, read_json, args, result)
    try:
        try:
            completed = subprocess.run([str(job), str(program), "--run"], cwd=directory, env=environment,
                                       stdin=subprocess.DEVNULL, capture_output=True, timeout=90, check=False,
                                       creationflags=0x08004000)
        except subprocess.TimeoutExpired as error:
            (directory / "trace.stdout").write_bytes(error.stdout or b"")
            (directory / "trace.stderr").write_bytes(error.stderr or b"")
            result["trace_deadline_exceeded"] = True
            raise
        (directory / "trace.stdout").write_bytes(completed.stdout)
        (directory / "trace.stderr").write_bytes(completed.stderr)
        result["trace_exit"] = completed.returncode
        if len(completed.stdout) > 65536 or len(completed.stderr) > 65536:
            raise ValueError("The fixed fixture-only trace response exceeded its bound")
        result["trace"] = json.loads(completed.stdout)
        if completed.returncode or result["trace"].get("passed") is not True:
            raise RuntimeError("The exact DNS attribution trace did not pass; no permission changes are permitted")
    finally:
        cleanup_probe(directory, program, job, environment, result)
    if digest(program) != compiled["binary_sha256"]:
        raise RuntimeError("The dedicated DNS probe executable changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--acknowledge-owned-dns-test-only", action="store_true")
    mode.add_argument("--cleanup-owned-dns-test-only", action="store_true")
    parser.add_argument("--compile-receipt", type=Path)
    parser.add_argument("--compile-sha256")
    args = parser.parse_args()
    directory = Path(__file__).resolve().parent
    root = directory.parent.parent
    if directory.parent.name != "state" or not re.fullmatch(r"dns-[0-9a-f]{32}", directory.name):
        raise ValueError("An exact newly owned DNS diagnostic directory is required")
    sys.path.insert(0, str(root / "tools"))
    from harness_context import architecture, budget, digest, ordinary, owned, read_json, record, usage
    from harness_environment import child_environment
    checked, guard = owned()
    if checked != root:
        raise ValueError("Foreign DNS diagnostic root")
    ordinary(directory)
    tracing = args.acknowledge_owned_dns_test_only
    cleanup_only = args.cleanup_owned_dns_test_only
    existing = tracing or cleanup_only
    if ((existing and not (args.compile_receipt and args.compile_sha256)) or
            (not existing and (args.compile_receipt or args.compile_sha256))):
        raise ValueError("Tracing requires explicit acknowledgement and both compile identity fields")
    label = "dns-attribution-trace" if tracing else "dns-attribution-cleanup" if cleanup_only else "dns-attribution-compile"
    kind = "windows_dns_attribution_cleanup_v1" if cleanup_only else (
        "windows_dns_attribution_trace_v1" if tracing else "windows_dns_attribution_compile_contract_v1")
    result = {"kind": kind,
              "passed": False, "directory": str(directory), "core_runtime_gate": "not_run", "new_wfp_objects": 0,
              "packet_containment": "not_verified", "compiler_jobs": 1, "priority": "BelowNormal",
              "trace_requested": tracing, "cleanup_only": cleanup_only, "other_query_payloads_persisted": False}
    try:
        result["architecture"] = architecture()
        result["space_before"] = budget(guard, root, 128 * 1024**2, reserve=64 * 1024**2)
        manifest = read_json(directory / "source-manifest.json")
        if set(manifest) != NATIVE | {"build_probe.py"}:
            raise ValueError("Unexpected source in the exact DNS fixture")
        for name, checksum in manifest.items():
            path = directory / (name if name == "build_probe.py" else "sources/" + name)
            ordinary(path)
            if path.stat().st_nlink != 1 or digest(path) != checksum:
                raise ValueError("The reviewed DNS source changed")
        result["source_manifest_sha256"] = digest(directory / "source-manifest.json")
        environment = child_environment(root)
        job, job_receipt = launcher(root, digest, read_json)
        result["private_job_launcher_sha256"] = digest(job)
        result["private_job_receipt_sha256"] = job_receipt
        program = directory / "dns-attribution.exe"
        if cleanup_only:
            bound_compile(directory, root, program, job, digest, read_json, args, result)
            cleanup_probe(directory, program, job, environment, result)
        elif tracing:
            trace_probe(directory, root, program, job, environment, digest, read_json, args, result)
        else:
            compile_probe(directory, root, program, job, environment, digest, read_json, result)
        if usage(directory) > 128 * 1024**2:
            raise ValueError("The bounded DNS fixture exceeded its size cap")
        result.update({"passed": True, "space_after": guard()})
        return 0
    except Exception as error:
        result["error"] = {"type": type(error).__name__, "frames": [
            {"file": Path(frame.filename).name, "line": frame.lineno} for frame in traceback.extract_tb(error.__traceback__)]}
        return 1
    finally:
        print(str(record(root, label, result)), flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
