"""Describe a private x64 toolchain through Chromium's packaged-SDK contract."""

from __future__ import annotations

import json
from pathlib import PureWindowsPath

SDK_VERSION = "10.0.28000.0"
MSVC_VERSION = "14.44.35207"


def environment(installed_bin, atl=False, cpu="x64"):
    if cpu not in ("x86", "x64"):
        raise ValueError("Only real x86 and x64 toolchain descriptions are supported")
    path = PureWindowsPath(installed_bin)
    if (not path.is_absolute() or path.drive.lower() != "c:" or ".." in path.parts
            or any(char in str(path) for char in '\r\n"%&|<>^!')):
        raise ValueError("An absolute ordinary compiler binary directory is required")
    vc = ["VC", "Tools", "MSVC", MSVC_VERSION]
    sdk = ["Windows Kits", "10"]
    includes = [vc + ["include"]]
    libraries = [vc + ["lib", cpu]]
    if atl:
        includes.append(vc + ["atlmfc", "include"])
        libraries.append(vc + ["atlmfc", "lib", cpu])
    includes += [sdk + ["Include", SDK_VERSION, name] for name in ("um", "shared", "winrt", "ucrt", "cppwinrt")]
    libraries += [sdk + ["Lib", SDK_VERSION, name, cpu] for name in ("um", "ucrt")]
    return {"VSINSTALLDIR": [[".\\"]], "VCINSTALLDIR": [["VC\\"]],
            "VCToolsInstallDir": [vc[:-1] + [vc[-1] + "\\"]], "INCLUDE": includes,
            "LIB": libraries, "LIBPATH": libraries,
            "PATH": [sdk + ["bin", SDK_VERSION, "x64"], [str(path)]]}


def combined_setenv(x64, x86):
    values = {"x64": x64, "x86": x86}
    files = {"SetEnv." + cpu + ".json": (json.dumps({"env": env}, indent=2) + "\n").encode()
             for cpu, env in values.items()}
    lines = ['@echo off', 'if "%~1"=="/x64" goto x64', 'if "%~1"=="/x86" goto x86', 'exit /b 2']
    for cpu, env in values.items():
        body = setenv_files(env)["SetEnv.cmd"].decode().splitlines()
        lines += [":" + cpu, *body[2:]]
    files["SetEnv.cmd"] = ("\r\n".join(lines) + "\r\n").encode()
    return files


def setenv_files(values):
    lines = ['@echo off', 'if not "%~1"=="/x64" exit /b 2', 'pushd "%~dp0..\\..\\.."',
             'if errorlevel 1 exit /b 1']
    for name, entries in values.items():
        parts = []
        for entry in entries:
            path = PureWindowsPath(*entry)
            value = str(path) if path.is_absolute() else "%cd%\\" + str(path)
            if name in ("VSINSTALLDIR", "VCINSTALLDIR", "VCToolsInstallDir") and not value.endswith("\\"):
                value += "\\"
            parts.append(value)
        selected = ";".join(parts) + (";%PATH%" if name == "PATH" else "")
        lines.append(f'set "{name}={selected}"')
    lines += ["popd", "exit /b 0", ""]
    return {"SetEnv.x64.json": (json.dumps({"env": values}, indent=2) + "\n").encode(),
            "SetEnv.cmd": "\r\n".join(lines).encode()}
