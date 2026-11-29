"""Compile one immutable owned controller and run only its read-only self-test."""

import json
from pathlib import Path
import re
import subprocess
import sys
import traceback

NATIVE = {"common.h", "common.cc", "plan.h", "plan.cc", "policy.h", "policy.cc", "probe.h", "probe.cc",
          "controller.cc", "processes.cc"}


def main():
    directory = Path(__file__).resolve().parent
    root = directory.parent.parent
    if directory.parent.name != "state" or not re.fullmatch(r"wfp-[0-9a-f]{32}", directory.name):
        raise ValueError("Dedicated owned WFP compile directory required")
    sys.path.insert(0, str(root / "tools"))
    from harness_context import architecture, budget, digest, ordinary, owned, read_json, record, usage
    from harness_environment import LLVM, child_environment
    checked, guard = owned()
    if checked != root:
        raise ValueError("Foreign WFP compilation root")
    ordinary(directory)
    result = {"kind": "real_windows_core_wfp_compile_and_readonly_self_test", "passed": False,
              "compiler_jobs": 1, "priority": "BelowNormal", "new_wfp_objects": 0,
              "core_runtime_gate": "not_run", "packet_containment": "not_verified"}
    try:
        result["architecture"] = architecture()
        result["space_before"] = budget(guard, root, 64 * 1024**2)
        manifest = read_json(directory / "source-manifest.json")
        if set(manifest) != NATIVE | {"build_probe.py"}:
            raise ValueError("Unexpected WFP source inventory")
        for name, expected in manifest.items():
            path = directory / ("build_probe.py" if name == "build_probe.py" else "sources/" + name)
            ordinary(path)
            if path.stat().st_nlink != 1 or digest(path) != expected:
                raise ValueError("Immutable WFP controller source changed")
        result["source_manifest_sha256"] = digest(directory / "source-manifest.json")
        environment = child_environment(root)
        package = root.parent.parent / "portable-toolchain"
        job_directory = root.parent.parent / "build-job/attempt-1"
        job_receipt = read_json(job_directory / "receipt.json")
        launcher = job_directory / "build-job.exe"
        verification = job_receipt.get("verification", {})
        if (job_receipt.get("owner") != "claude-manager/windows-build-job-v1" or job_receipt.get("status") != "ready" or
                job_receipt.get("compile_exit") != 0 or job_receipt.get("pid_tree_used") is not False or
                not all(verification.get(name) is True for name in
                        ("argv_cwd_preserved", "binary_stdio_exit42", "stdio_handle_whitelist")) or
                any(verification.get(name) != {"child_and_grandchild_exited": True,
                    "positive_control_alive": True, "termination": mode, "pid_tree_used": False}
                    for name, mode in (("cancellation", "popen_held_handle_terminate"),
                                       ("parent_death", "parent_natural_exit"))) or
                launcher.stat().st_nlink != 1 or digest(launcher) != job_receipt.get("launcher_sha256")):
            raise ValueError("The existing private Kernel Job has not passed its original controls")
        result["private_job_launcher_sha256"] = digest(launcher)
        result["private_job_receipt_sha256"] = digest(job_directory / "receipt.json")
        stamp = Path(LLVM).parent / "cr_build_revision"
        if stamp.read_text().strip() != "llvmorg-24-init-7747-g62397f8b-67":
            raise ValueError("Pinned WFP compiler revision changed")
        program = directory / "wfp-controller.exe"
        if program.exists():
            raise ValueError("Preserve prior WFP executable and compile receipt")
        sources = [directory / "sources" / name for name in sorted(NATIVE) if name.endswith(".cc")]
        command = [str(Path(LLVM) / "clang-cl.exe"), "-fuse-ld=lld", "-v", "/nologo", "/std:c++20", "/EHsc", "/W4", "/WX",
                   "/O2", "/MT", "/guard:cf", "/winsysroot" + str(package), *map(str, sources), "/Fe:" + str(program),
                   "/link", "/DYNAMICBASE", "/NXCOMPAT", "/HIGHENTROPYVA", "/INCREMENTAL:NO", "Fwpuclnt.lib",
                   "Rpcrt4.lib", "Bcrypt.lib", "Advapi32.lib"]
        log_path = directory / "compiler.log"
        with log_path.open("xb") as log:
            compiled = subprocess.run([str(launcher), *command], cwd=directory, env=environment, stdin=subprocess.DEVNULL,
                                      stdout=log, stderr=subprocess.STDOUT, timeout=600, check=False,
                                      creationflags=0x08004000)
        result["compile_exit"] = compiled.returncode
        result["compiler_log_sha256"] = digest(log_path)
        if compiled.returncode:
            raise RuntimeError("WFP native compilation failed; compiler log retained")
        result["binary_sha256"] = digest(program)
        case = subprocess.run([str(launcher), str(program), "self-test"], cwd=directory, env=environment,
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=30, check=False,
                              creationflags=0x08004000)
        (directory / "self-test.stdout").write_bytes(case.stdout)
        (directory / "self-test.stderr").write_bytes(case.stderr)
        result["self_test_exit"] = case.returncode
        if len(case.stdout) > 65536 or len(case.stderr) > 65536:
            raise ValueError("Bounded read-only WFP self-test response required")
        value = json.loads(case.stdout)
        result["self_test"] = value
        if (case.returncode or value.get("passed") is not True or value.get("read_only_inspection") is not True or
                value.get("per_object_reader_acl") is not True or
                value.get("new_wfp_objects") != 0 or
                value.get("file_sha256") != digest(program) or value.get("file_id") != str(program.stat().st_ino) or
                value.get("file_bytes") != program.stat().st_size):
            raise ValueError("Native WFP self-test did not verify the actual executable identity")
        if usage(directory) > 64 * 1024**2:
            raise ValueError("WFP compile fixture exceeded its size cap")
        result.update({"passed": True, "space_after": guard()})
        return 0
    except Exception as error:
        result["error"] = {"type": type(error).__name__, "frames": [
            {"file": Path(frame.filename).name, "line": frame.lineno} for frame in traceback.extract_tb(error.__traceback__)]}
        return 1
    finally:
        print(str(record(root, "core-wfp-readonly", result)), flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
