"""Build and verify the private Kernel Job launcher with the pinned compiler."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))

from archive_workspace import owned_workspace
from job_verify import verify
from prepare_support import atomic_json, checked_path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--attempt", type=int, choices=range(1, 10), default=1)
    args = parser.parse_args()
    previous, root, guard = owned_workspace()
    source = checked_path(root / "r/target/browser-engine/w/src")
    output = checked_path(previous / "build-job" / ("attempt-" + str(args.attempt)))
    output.mkdir(parents=True)
    temporary = output / "tmp"
    temporary.mkdir()
    code = Path(__file__).resolve().parent
    package = checked_path(previous / "portable-toolchain")
    vc = package / "VC/Tools/MSVC/14.44.35207"
    sdk = package / "Windows Kits/10"
    environment = dict(os.environ)
    for name in ("CL", "_CL_", "LINK", "_LINK_", "LIBPATH", "CFLAGS", "CXXFLAGS", "LDFLAGS"):
        environment.pop(name, None)
    environment.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
    environment["INCLUDE"] = ";".join(str(path) for path in [vc / "include", *[
        sdk / "Include/10.0.28000.0" / name for name in ("um", "shared", "winrt", "ucrt", "cppwinrt")]])
    environment["LIB"] = ";".join(str(path) for path in (
        vc / "lib/x64", sdk / "Lib/10.0.28000.0/um/x64", sdk / "Lib/10.0.28000.0/ucrt/x64"))
    compiler = source / "third_party/llvm-build/Release+Asserts/bin/clang-cl.exe"
    command = [str(compiler), "-fuse-ld=lld", "/nologo", "/std:c++20", "/EHsc", "/W4", "/WX", "/O2", "/MT",
               "/utf-8", "/DNOMINMAX", "/DWIN32_LEAN_AND_MEAN", "/winsysroot" + str(package),
               "/I" + str(code), str(code / "build_job.cc"), str(code / "dispatch_paths.cc"),
               "/Fe:build-job.exe", "/link", "bcrypt.lib", "shell32.lib"]
    bootstrap = source / "out/CmGateWindows" / ("build-job-bootstrap-" + str(args.attempt) + ".py")
    if bootstrap.exists():
        raise ValueError("Preserve the existing Job bootstrap")
    bootstrap.write_text("import subprocess\nsubprocess.run(" + repr(command) + ",check=True)\n")
    dispatcher = previous / "gn-dispatcher/attempt-3/gn-python.exe"
    if hashlib.sha256(dispatcher.read_bytes()).hexdigest() != "28c2c98291ab7f05a2c37a42c7b07f0d81cf6f14131d3e25374edf49153e6f00":
        raise ValueError("The previously verified compiler bootstrap dispatcher changed")
    report = {"owner": "claude-manager/windows-build-job-v1", "status": "running",
              "space_before": guard(), "runtime_gate": "not_run", "pid_tree_used": False,
              "bootstrap_dispatcher_sha256": hashlib.sha256(dispatcher.read_bytes()).hexdigest()}
    try:
        with (output / "compiler.log").open("xb") as stream:
            child = subprocess.Popen([str(dispatcher), str(bootstrap)], cwd=output, env=environment,
                                     stdout=stream, stderr=subprocess.STDOUT)
            try:
                result = child.wait(timeout=180)
            except BaseException:
                if child.poll() is None:
                    child.terminate()
                    child.wait(timeout=10)
                raise
        report["compile_exit"] = result
        if result:
            raise RuntimeError("The pinned compiler failed the Job launcher; preserve compiler.log")
        launcher = output / "build-job.exe"
        report["verification"] = verify(launcher, previous / "runtime/python/python.exe", output, environment)
        report.update({"status": "ready", "launcher_sha256": hashlib.sha256(launcher.read_bytes()).hexdigest(),
                       "source_sha256": {name: hashlib.sha256((code / name).read_bytes()).hexdigest()
                                         for name in ("build_job.cc", "dispatch_paths.cc", "dispatch_paths.h",
                                                      "job_fixture.py", "job_verify.py", "build_job.py")}})
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        try:
            report["space_after"] = guard()
        except (OSError, ValueError) as error:
            report.update({"status": "failed_preserved", "space_error": type(error).__name__})
        atomic_json(output / "receipt.json", report)
    if report["status"] != "ready":
        raise RuntimeError("The private Job failed its final guard")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
