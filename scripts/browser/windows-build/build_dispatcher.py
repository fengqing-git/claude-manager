"""Build and verify an owned GN interpreter dispatcher using real Windows APIs."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import os
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))

from archive_workspace import owned_workspace
from dispatcher_verify import verify
from pins import source_pin
from prepare_support import checked_path
from space_guard import terminate_owned

GIT = "C:/Program Files/Git/cmd/git.exe"


def pinned_setup(source, revision):
    environment = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    environment.update({"GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull})
    head = subprocess.check_output([GIT, "--no-optional-locks", "-C", str(source), "rev-parse", "HEAD"],
                                   env=environment, text=True).strip()
    original = subprocess.check_output([GIT, "--no-optional-locks", "-C", str(source), "show",
                                        "HEAD:build/toolchain/win/setup_toolchain.py"], env=environment)
    setup = source / "build/toolchain/win/setup_toolchain.py"
    if head != revision or setup.is_symlink() or setup.read_bytes() != original:
        raise ValueError("The setup script differs from the pinned Windows source object")
    return setup, hashlib.sha256(original).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--attempt", type=int, choices=range(1, 10), default=1)
    args = parser.parse_args()
    previous, root, guard = owned_workspace()
    revision = source_pin()["revision"]
    source = checked_path(root / "r/target/browser-engine/w/src")
    setup, setup_hash = pinned_setup(source, revision)
    python = source / "third_party/cpython3/host/bin/python3.exe"
    output = checked_path(root / "gn-dispatcher" / ("attempt-" + str(args.attempt)))
    output.mkdir(parents=True)
    temporary = output / "tmp"
    temporary.mkdir()
    declarations = {"kSource": str(source), "kSetup": str(setup), "kPython": str(python),
                    "kInstalled": "C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools",
                    "kCombined": str(previous / "portable-toolchain"),
                    "kSdk": str(previous / "portable-toolchain/Windows Kits/10"),
                    "kTrace": str(output / "invocations.jsonl")}
    header = "#pragma once\n" + "\n".join(
        f'inline constexpr wchar_t {name}[] = LR"({value})";' for name, value in declarations.items())
    header += ('\n#ifdef CM_WRONG_SETUP_HASH\ninline constexpr char kSetupSha256[] = "' + "0" * 64 +
               f'";\n#else\ninline constexpr char kSetupSha256[] = "{setup_hash}";\n#endif\n')
    (output / "script_dispatcher_config.h").write_text(header)
    compiler = source / "third_party/llvm-build/Release+Asserts/bin/clang-cl.exe"
    package = previous / "portable-toolchain"
    vc = package / "VC/Tools/MSVC/14.44.35207"
    sdk = package / "Windows Kits/10"
    include = ";".join(str(path) for path in [vc / "include", *[
        sdk / "Include/10.0.28000.0" / name for name in ("um", "shared", "winrt", "ucrt", "cppwinrt")]])
    libraries = ";".join(str(path) for path in (vc / "lib/x64", sdk / "Lib/10.0.28000.0/um/x64", sdk / "Lib/10.0.28000.0/ucrt/x64"))
    code = Path(__file__).resolve().parent
    prefix = (f'"{compiler}" -fuse-ld=lld /nologo /std:c++20 /EHsc /W4 /WX /O2 /MT /utf-8 /DNOMINMAX /DWIN32_LEAN_AND_MEAN '
              f'"/winsysroot{package}" /I"{code}" /I"{output}" ')
    batch = ["@echo off", f'set "INCLUDE={include}"', f'set "LIB={libraries}"',
             'set "CL="', 'set "_CL_="', 'set "LINK="', 'set "_LINK_="']
    for main, name, define in (("script_dispatcher.cc", "gn-python.exe", ""),
                               ("script_dispatcher.cc", "wrong-hash.exe", "/DCM_WRONG_SETUP_HASH=1 "),
                               ("dispatch_contract_test.cc", "contract-test.exe", "")):
        batch += [prefix + define + f'"{code / main}" "{code / "dispatch_paths.cc"}" /Fe:{name} '
                  f'/link bcrypt.lib shell32.lib > {name}.compiler.log 2>&1', "if errorlevel 1 exit /b %errorlevel%"]
    batch += ["exit /b 0", ""]
    (output / "build.cmd").write_text("\r\n".join(batch))
    environment = dict(os.environ)
    environment.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
    report = {"owner": "claude-manager/windows-gn-dispatcher-v1", "status": "running",
              "source_revision": revision,
              "setup_sha256": setup_hash, "space_before": guard(), "runtime_gate": "not_run", "review_correction": 2}
    try:
        process = subprocess.Popen(["cmd.exe", "/d", "/c", str(output / "build.cmd")], cwd=output,
                                   env=environment, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
        try:
            result = process.wait(timeout=180)
        except BaseException:
            terminate_owned(process)
            raise
        report["compile_exit"] = result
        if result:
            raise RuntimeError("The native dispatcher build failed; compiler logs preserved")
        report["verification"] = verify(previous, source, output, python, environment)
        report.update({"status": "ready", "dispatcher_sha256": hashlib.sha256((output / "gn-python.exe").read_bytes()).hexdigest(),
                       "source_sha256": {name: hashlib.sha256((code / name).read_bytes()).hexdigest()
                                         for name in ("script_dispatcher.cc", "dispatch_paths.cc", "dispatch_paths.h", "dispatch_contract_test.cc")}})
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        try:
            report["space_after"] = guard()
        except (OSError, ValueError) as error:
            report.update({"status": "failed_preserved", "space_error": type(error).__name__})
        (output / "receipt.json").write_text(json.dumps(report, indent=2))
    if report["status"] != "ready":
        raise RuntimeError("The native dispatcher failed its final guard")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
