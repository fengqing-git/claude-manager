"""Compile and execute the SDK probe with the real packaged /winsysroot layout."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import time

from archive_workspace import owned_workspace
from prepare_support import checked_path, read_json
from space_guard import terminate_owned


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--attempt", type=int, choices=range(1, 9), default=1)
    args = parser.parse_args()
    previous, root, guard = owned_workspace()
    package = checked_path(previous / "portable-toolchain")
    if read_json(package / "receipt.json").get("status") != "ready":
        raise ValueError("The packaged toolchain must first pass upstream setup")
    compiler = root / "r/target/browser-engine/w/src/third_party/llvm-build/Release+Asserts/bin/clang-cl.exe"
    checked_path(compiler.parent)
    if compiler.is_symlink() or not compiler.is_file():
        raise ValueError("The pinned Clang executable is required")
    suffix = "" if args.attempt == 1 else "-" + str(args.attempt)
    output = checked_path(previous / ("packaged-clang-smoke" + suffix))
    output.mkdir()
    temporary = output / "tmp"
    temporary.mkdir()
    child_environment = dict(os.environ)
    child_environment.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
    batch = "\r\n".join([
        "@echo off", 'set "CL="', 'set "_CL_="', 'set "LINK="', 'set "_LINK_="',
        f'call "{package / "Windows Kits/10/bin/SetEnv.cmd"}" /x64 > setenv.log 2>&1',
        "if errorlevel 1 exit /b %errorlevel%",
        f'"{compiler}" -v -fuse-ld=lld /nologo /std:c++20 /EHsc /W4 /WX /O2 /MT /showIncludes '
        f'"/winsysroot{package}" "{previous / "clang_smoke.cpp"}" /Fe:probe.exe > compiler.log 2>&1',
        "if errorlevel 1 exit /b %errorlevel%", "probe.exe > probe.json", "exit /b %errorlevel%", "",
    ])
    (output / "smoke.cmd").write_text(batch)
    record = {"scope": "packaged_clang_sdk_smoke_only", "status": "running", "space_before": guard(),
              "chromium_gn": "not_run", "chromium_native_tests": "not_run", "runtime_gate": "not_run"}
    try:
        process = subprocess.Popen(["cmd.exe", "/d", "/c", str(output / "smoke.cmd")], cwd=output,
                                   env=child_environment,
                                   creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
        started = time.monotonic()
        try:
            while process.poll() is None:
                if time.monotonic() - started > 120:
                    raise TimeoutError("The packaged Clang probe timed out")
                time.sleep(0.25)
        except BaseException:
            terminate_owned(process)
            raise
        record["returncode"] = process.returncode
        if process.returncode:
            raise RuntimeError("Packaged Clang compilation or probe execution failed")
        original_log = (output / "compiler.log").read_text(errors="replace")
        log = original_log.lower().replace("\\", "/")
        installed_headers = ("c:/program files (x86)/microsoft visual studio/2022/"
                             "buildtools/vc/tools/msvc/14.44.35207/include")
        if ("10.0.26100.0" in log or installed_headers in log
                or (package / "Windows Kits/10/Include/10.0.28000.0").as_posix().lower() not in log):
            raise ValueError("The compiler did not use only the private SDK/STL headers")
        linker = str(compiler.parent / "lld-link.exe").casefold()
        actual_linkers = []
        for line in original_log.splitlines():
            match = re.match(r'\s*("(?:\\.|[^"\\])*")\s', line)
            if match:
                selected = Path(json.loads(match.group(1)))
                if selected.name.casefold() in ("lld-link", "lld-link.exe"):
                    actual_linkers.append(str(selected.with_suffix(".exe")).casefold())
        if actual_linkers != [linker]:
            raise ValueError("The probe did not invoke the pinned lld-link executable")
        probe = read_json(output / "probe.json")
        if probe != {"pointer_bits": 64, "clang_major": 24, "ntddi_win11_br": 167772178, "stdlib_count": 3}:
            raise ValueError("The real packaged SDK/STL probe returned unexpected values")
        record.update({"status": "passed", "probe": probe, "private_headers_only": True})
    except BaseException as error:
        record.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        try:
            record["space_after"] = guard()
        except (OSError, ValueError) as error:
            record.update({"status": "failed_preserved", "space_after_error": type(error).__name__})
        (output / "receipt.json").write_text(json.dumps(record, indent=2))
    if record["status"] != "passed":
        raise RuntimeError("The packaged compiler fixture failed its final guard")
    print(json.dumps(record, indent=2))


if __name__ == "__main__":
    main()
