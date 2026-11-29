"""Run the pinned GN toolchain setup entry against the owned portable SDK."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

from archive_workspace import owned_workspace
from pins import source_pin
from prepare_support import checked_path
from space_guard import terminate_owned

REVISION = source_pin()["revision"]


def main():
    previous, root, guard = owned_workspace()
    source = checked_path(root / "r/target/browser-engine/w/src")
    setup = source / "build/toolchain/win/setup_toolchain.py"
    environment = dict(os.environ)
    for name in ("INCLUDE", "LIB", "LIBPATH", "CL", "_CL_", "LINK", "_LINK_", "VSINSTALLDIR"):
        environment.pop(name, None)
    vs = "C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools"
    environment.update({"DEPOT_TOOLS_WIN_TOOLCHAIN": "0", "GYP_MSVS_VERSION": "2022",
                        "GYP_MSVS_OVERRIDE_PATH": vs, "vs2022_install": vs,
                        "WINDOWSSDKDIR": str(previous / "windows-sdk") + "\\",
                        "PYTHONDONTWRITEBYTECODE": "1"})
    git = "C:/Program Files/Git/cmd/git.exe"
    revision = subprocess.check_output([git, "-C", str(source), "rev-parse", "HEAD"], text=True).strip()
    original = subprocess.check_output([git, "-C", str(source), "show", "HEAD:build/toolchain/win/setup_toolchain.py"])
    if revision != REVISION or setup.is_symlink() or setup.read_bytes() != original:
        raise ValueError("An unchanged pinned upstream setup script is required")
    output = checked_path(previous / "toolchain-setup-probe")
    output.mkdir()
    temporary = output / "tmp"
    temporary.mkdir()
    environment.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
    report = {"source_revision": revision, "upstream_setup_sha256": hashlib.sha256(original).hexdigest(),
              "global_environment_changed": False, "status": "running", "runtime_gate": "not_run",
              "space_before": guard()}
    command = [sys.executable, str(setup), vs, str(previous / "windows-sdk"),
               str(previous / "toolchain-probe/runtime-copy"), "win", "x64", "none"]
    try:
        with (output / "setup.log").open("xb") as log:
            process = subprocess.Popen(command, cwd=source, env=environment, stdout=log,
                                       stderr=subprocess.STDOUT,
                                       creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
            try:
                result = process.wait(timeout=120)
            except BaseException:
                terminate_owned(process)
                raise
        report["returncode"] = result
        report["status"] = "complete" if result == 0 else "failed_preserved"
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        try:
            report["space_after"] = guard()
        except (OSError, ValueError) as error:
            report.update({"status": "failed_preserved", "space_after_error": type(error).__name__})
        (output / "receipt.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))
    return report["returncode"] if report["status"] == "complete" else report.get("returncode") or 1


if __name__ == "__main__":
    raise SystemExit(main())
