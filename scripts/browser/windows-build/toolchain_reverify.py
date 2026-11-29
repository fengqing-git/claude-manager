"""Rehash the private packaged toolchain and run the pinned source's setup in packaged mode."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import time

from archive_workspace import owned_workspace
from build_dispatcher import pinned_setup
from pack_toolchain import digest
from pins import source_pin
from prepare_support import atomic_json, checked_path, read_json
from space_guard import terminate_owned
from toolchain_config import descriptor, extended_inputs

GENERATED = {"Windows Kits/10/bin/SetEnv.cmd", "Windows Kits/10/bin/SetEnv.x64.json",
             "Windows Kits/10/bin/SetEnv.x86.json"}
PACKAGE_RECORDS = {"receipt.json", "copied-files.json", "setup.log"}


def expected_files(previous):
    expected = {}
    for name in ("portable-toolchain", "x86-toolchain-source", "atl-source"):
        manifest = previous / name / "copied-files.json"
        if manifest.is_symlink() or manifest.stat().st_size > 32 * 1024 * 1024:
            raise ValueError("Packaged toolchain manifest is not an ordinary bounded file")
        for item in json.loads(manifest.read_text()):
            key = item["path"].casefold()
            if key in expected and expected[key] != item:
                raise ValueError("Packaged toolchain manifests disagree")
            expected[key] = item
    return expected


def rehash(package, expected):
    seen = set()
    total = 0
    for directory, names, files in os.walk(package, followlinks=False):
        for name in [*names, *files]:
            path = Path(directory) / name
            info = path.lstat()
            if path.is_symlink() or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
                raise ValueError("Linked packaged-toolchain member refused")
            if name in names:
                continue
            relative = path.relative_to(package).as_posix()
            if relative in PACKAGE_RECORDS or relative in GENERATED:
                continue
            item = expected.get(relative.casefold())
            if (item is None or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                    or info.st_size != item["bytes"] or digest(path) != item["sha256"]):
                raise ValueError("Packaged toolchain member differs from its manifests: " + relative)
            seen.add(relative.casefold())
            total += info.st_size
    if seen != set(expected):
        raise ValueError("Packaged toolchain is missing manifest members")
    return len(seen), total


def main():
    previous, root, guard = owned_workspace()
    revision = source_pin()["revision"]
    source = checked_path(root / "r/target/browser-engine/w/src")
    setup, setup_hash = pinned_setup(source, revision)
    package = checked_path(previous / "portable-toolchain")
    descriptor(previous)
    generated = extended_inputs(previous)
    output = checked_path(root / "toolchain-reverify")
    output.mkdir()
    temporary = output / "tmp"
    temporary.mkdir()
    python = source / "third_party/cpython3/host/bin/python3.exe"
    report = {"owner": "claude-manager/windows-toolchain-reverify-v1", "status": "running",
              "source_revision": revision, "setup_sha256": setup_hash, "package": str(package),
              "generated_sha256": generated, "space_before": guard(),
              "global_environment_changed": False, "system_source_changed": False, "runtime_gate": "not_run"}
    try:
        started = time.monotonic()
        report["files_verified"], report["bytes_verified"] = rehash(package, expected_files(previous))
        report["rehash_seconds"] = round(time.monotonic() - started, 1)
        environment = {key: value for key, value in os.environ.items()
                       if key not in {"INCLUDE", "LIB", "LIBPATH", "CL", "_CL_", "LINK", "_LINK_", "VSINSTALLDIR"}}
        environment.update({"DEPOT_TOOLS_WIN_TOOLCHAIN": "1", "GYP_MSVS_VERSION": "2022",
                            "PYTHONDONTWRITEBYTECODE": "1"})
        environment.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
        report["setup_exits"] = {}
        for cpu in ("x64", "x86"):
            log = output / ("setup-" + cpu + ".log")
            arguments = [str(python), str(setup), str(package), str(package / "Windows Kits/10"),
                         "C:/Windows/System32", "win", cpu, "none"]
            with log.open("xb") as stream:
                process = subprocess.Popen(arguments, cwd=source, env=environment, stdout=stream,
                                           stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
                try:
                    result = process.wait(timeout=180)
                except BaseException:
                    terminate_owned(process)
                    raise
            report["setup_exits"][cpu] = result
            text = log.read_text(errors="replace")
            if result or "/winsysroot" not in text or "10.0.26100.0" in text:
                raise RuntimeError("The pinned setup did not select the packaged " + cpu + " toolchain")
        for name, value in generated.items():
            if hashlib.sha256((package / "Windows Kits/10/bin" / name).read_bytes()).hexdigest() != value:
                raise ValueError("The packaged environment changed during setup")
        report["status"] = "ready"
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__, "error": str(error)[:300]})
        raise
    finally:
        try:
            report["space_after"] = guard()
        except (OSError, ValueError) as error:
            report.update({"status": "failed_preserved", "space_after_error": type(error).__name__})
        atomic_json(root / "toolchain-reverify.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
