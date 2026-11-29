"""Compile an SDK probe using only isolated SDK headers/libraries and existing MSVC."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys

from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, require_space


def run(compiler="cl", label="sdk-smoke", source_name="sdk_smoke.cpp"):
    if label not in {"sdk-smoke", "sdk-clang-smoke"} or source_name not in {"sdk_smoke.cpp", "clang_smoke.cpp"}:
        raise ValueError("Unknown SDK smoke fixture")
    root = checked_path(Path(__file__).resolve().parent)
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign SDK workspace")
    sdk_state = json.loads((root / "sdk-state.json").read_text())
    if not sdk_state.get("packages_prepared") or not sdk_state.get("ntddi_win11_br_defined"):
        raise RuntimeError("The isolated SDK has not completed verification")
    sdk = checked_path(root / "windows-sdk")
    output = root / label
    if output.exists():
        raise RuntimeError("SDK smoke destination already exists")
    output.mkdir()
    temporary = output / "tmp"
    temporary.mkdir()
    source = root / source_name
    if source.is_symlink() or not source.is_file():
        raise RuntimeError("Ordinary owned SDK probe source required")
    require_space(root, SpacePolicy())
    include = ";".join(["%VCToolsInstallDir%include"] + [str(sdk / "Include/10.0.28000.0" / name)
                                                       for name in ("ucrt", "shared", "um", "winrt", "cppwinrt")])
    libraries = ";".join(["%VCToolsInstallDir%lib\\x64", str(sdk / "Lib/10.0.28000.0/ucrt/x64"),
                          str(sdk / "Lib/10.0.28000.0/um/x64")])
    command = "cl" if compiler == "cl" else '"' + str(compiler) + '"'
    batch = "\r\n".join([
        "@echo off",
        *[f'set "{name}={temporary}"' for name in ("TEMP", "TMP", "TMPDIR")],
        'call "C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools\\VC\\Auxiliary\\Build\\vcvars64.bat" > vcvars.log 2>&1',
        "if errorlevel 1 exit /b %errorlevel%",
        f'set "WINDOWSSDKDIR={sdk}\\"',
        'set "WindowsSDKVersion=10.0.28000.0\\"',
        f'set "INCLUDE={include}"', f'set "LIB={libraries}"',
        f'set "PATH={sdk / "bin/10.0.28000.0/x64"};%PATH%"',
        f'{command} /nologo /std:c++20 /EHsc /W4 /WX /O2 /MT /showIncludes "{source}" /Fe:sdk-smoke.exe > compiler.log 2>&1',
        "if errorlevel 1 exit /b %errorlevel%",
        "sdk-smoke.exe > probe.json",
        "exit /b %errorlevel%", "",
    ])
    (output / "smoke.cmd").write_text(batch)
    result = subprocess.run(["cmd.exe", "/d", "/c", str(output / "smoke.cmd")],
                            cwd=output, timeout=120, check=False)
    log = (output / "compiler.log").read_bytes()
    if b"10.0.26100.0" in log:
        raise RuntimeError("The SDK probe used an existing system SDK header")
    record = {"compiler_exit": result.returncode, "compiler": str(compiler), "sdk_root": str(sdk),
              "system_sdk_fallback": False, "global_environment_changed": False,
              "native_runtime_gate": "not_run"}
    if result.returncode == 0:
        record["probe"] = json.loads((output / "probe.json").read_text())
    (root / (label + "-state.json")).write_text(json.dumps(record, indent=2))
    print(json.dumps(record, indent=2))
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(run())
