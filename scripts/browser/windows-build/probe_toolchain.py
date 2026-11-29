"""Run exact upstream toolchain discovery and DLL copying against the private SDK."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, guarded_run, require_space
from windows_space import install as install_space_accounting
from pins import source_pin

REVISION = source_pin()["revision"]
SOURCES = {
    "vs_toolchain.py": "1411047252167b429297aa694380ebbcd0103a4b4d0532bd6b79d17b4c10aa72",
    "gn_helpers.py": "de17be55d96e91db721b022b39daa94a9f9d6c8f99e257f523027b4aba04e279",
}


def main():
    install_space_accounting()
    root = checked_path(Path(__file__).resolve().parent)
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign toolchain probe workspace")
    for name, digest in SOURCES.items():
        path = root / name
        if (path.is_symlink() or not path.is_file() or path.stat().st_size > 65536
                or hashlib.sha256(path.read_bytes()).hexdigest() != digest):
            raise ValueError("Pinned official Chromium toolchain source differs")
    if not read_json(root / "sdk-debuggers-state.json").get("debuggers_ready"):
        raise ValueError("Verified same-version SDK debugger files required")
    sdk = checked_path(root / "windows-sdk")
    vs = checked_path(Path("C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools"))
    environment = dict(os.environ)
    for name in ("CC", "CXX", "INCLUDE", "LIB", "LIBPATH", "CFLAGS", "CXXFLAGS", "LDFLAGS",
                 "WINDOWSSDKDIR", "GYP_MSVS_OVERRIDE_PATH", "GYP_MSVS_VERSION", "vs2026_install"):
        environment.pop(name, None)
    environment.update({"DEPOT_TOOLS_WIN_TOOLCHAIN": "0", "GYP_MSVS_VERSION": "2022",
                        "GYP_MSVS_OVERRIDE_PATH": str(vs), "vs2022_install": str(vs),
                        "WINDOWSSDKDIR": str(sdk) + "\\", "PYTHONDONTWRITEBYTECODE": "1"})
    output = checked_path(root / "toolchain-probe")
    output.mkdir()
    runtime = output / "runtime-copy"
    runtime.mkdir()
    policy = SpacePolicy()
    report = {"source_revision": REVISION, "source_urls": {
        name: f"https://raw.githubusercontent.com/chromium/chromium/{REVISION}/build/{name}" for name in SOURCES},
        "source_sha256": SOURCES, "global_environment_changed": False,
        "chromium_gn": "not_run", "chromium_compile": "not_run", "runtime_gate": "not_run",
        "upstream_toolchain_discovery": "not_run", "upstream_runtime_copy": "not_run"}
    try:
        arguments = [sys.executable, str(root / "vs_toolchain.py"), "get_toolchain_dir"]
        log = output / "discovery.log"
        with log.open("xb") as stream:
            guarded_run(arguments, root, root, policy, environment, stream)
        values = {}
        for line in log.read_text().splitlines():
            if " = " in line:
                key, value = line.split(" = ", 1)
                values[key] = json.loads(value)
        if (values.get("vs_version") != "2022" or values.get("sdk_version") != "10.0.28000.0"
                or Path(values.get("sdk_path", "")) != sdk or Path(values.get("vs_path", "")) != vs):
            raise ValueError("Upstream toolchain discovery selected different inputs")
        report["upstream_toolchain_discovery"] = "passed"
        report["selected"] = values
        arguments = [sys.executable, str(root / "vs_toolchain.py"), "copy_dlls", str(runtime), "Release", "x64"]
        with (output / "runtime-copy.log").open("xb") as stream:
            guarded_run(arguments, root, root, policy, environment, stream)
        expected = {row["name"]: row["sha256"] for row in read_json(root / "sdk-debuggers-state.json")["files"]}
        dia = vs / "DIA SDK/bin/amd64/msdia140.dll"
        expected["msdia140.dll"] = hashlib.sha256(dia.read_bytes()).hexdigest()
        for name, digest in expected.items():
            target = runtime / name
            if target.is_symlink() or not target.is_file() or hashlib.sha256(target.read_bytes()).hexdigest() != digest:
                raise ValueError("Upstream runtime copy did not preserve the verified debugger DLL")
        report["upstream_runtime_copy"] = "passed"
        report["runtime_files"] = sorted(path.name for path in runtime.iterdir())
        report["space"] = require_space(root, policy)
    finally:
        (root / "toolchain-probe-state.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
