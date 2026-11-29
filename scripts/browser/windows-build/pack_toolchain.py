"""Copy a real private SDK/STL layout and exercise unchanged Chromium setup."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import time

from archive_workspace import owned_workspace
from prepare_support import checked_path, read_json
from space_guard import terminate_owned
from toolchain_layout import MSVC_VERSION, SDK_VERSION, environment, setenv_files


def ordinary_tree(source):
    checked_path(source)
    result = []
    for directory, names, files in os.walk(source, followlinks=False):
        for name in [*names, *files]:
            path = Path(directory) / name
            info = path.lstat()
            if info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT:
                raise ValueError("Linked packaged-toolchain source refused")
            if name in files:
                if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                    raise ValueError("Ordinary single-link packaged-toolchain source required")
                result.append((path, path.relative_to(source), info.st_size))
    return result


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(chunk)
    return result.hexdigest()


def main():
    previous, root, guard = owned_workspace()
    if not read_json(previous / "sdk-debuggers-state.json").get("debuggers_ready"):
        raise ValueError("Verified SDK components required")
    installed = checked_path(Path("C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools"))
    vc = checked_path(installed / "VC/Tools/MSVC" / MSVC_VERSION)
    source = checked_path(root / "r/target/browser-engine/w/src")
    selected = [(previous / "windows-sdk", Path("Windows Kits/10")),
                (vc / "include", Path("VC/Tools/MSVC") / MSVC_VERSION / "include"),
                (vc / "lib/x64", Path("VC/Tools/MSVC") / MSVC_VERSION / "lib/x64")]
    atl = (vc / "atlmfc/include").is_dir() and (vc / "atlmfc/lib/x64").is_dir()
    if atl:
        selected += [(vc / "atlmfc/include", Path("VC/Tools/MSVC") / MSVC_VERSION / "atlmfc/include"),
                     (vc / "atlmfc/lib/x64", Path("VC/Tools/MSVC") / MSVC_VERSION / "atlmfc/lib/x64")]
    inventory = [(path, target / relative, size)
                 for origin, target in selected for path, relative, size in ordinary_tree(origin)]
    dia = installed / "DIA SDK/bin/amd64/msdia140.dll"
    if dia.is_symlink() or not dia.is_file():
        raise ValueError("Existing VS DIA binary required")
    inventory.append((dia, Path("DIA SDK/bin/amd64/msdia140.dll"), dia.stat().st_size))
    total = sum(item[2] for item in inventory)
    before = guard()
    if total >= before["available_growth_bytes"]:
        raise ValueError("The private toolchain does not fit the existing combined budget")
    output = checked_path(previous / "portable-toolchain")
    output.mkdir()
    report = {"owner": "claude-manager/windows-portable-toolchain-v1", "status": "copying",
              "msvc_version": MSVC_VERSION, "sdk_version": SDK_VERSION, "planned_bytes": total,
              "space_before": before, "global_environment_changed": False,
              "system_source_changed": False, "runtime_gate": "not_run"}
    copied = []
    last_check = time.monotonic()
    try:
        for origin, relative, size in inventory:
            target = output / relative
            checked_path(target.parent)
            target.parent.mkdir(parents=True, exist_ok=True)
            with origin.open("rb") as stream, target.open("xb") as destination:
                shutil.copyfileobj(stream, destination, length=1024 * 1024)
            checksum = digest(origin)
            if target.stat().st_size != size or digest(target) != checksum:
                raise ValueError("Private toolchain copy changed source bytes")
            copied.append({"path": relative.as_posix(), "bytes": size, "sha256": checksum})
            if time.monotonic() - last_check >= 5:
                guard()
                last_check = time.monotonic()
        values = environment(vc / "bin/Hostx64/x64", atl)
        for name, data in setenv_files(values).items():
            with (output / "Windows Kits/10/bin" / name).open("xb") as stream:
                stream.write(data)
        (output / "copied-files.json").write_text(json.dumps(copied, indent=2))
        env = dict(os.environ)
        env.update({"DEPOT_TOOLS_WIN_TOOLCHAIN": "1", "GYP_MSVS_VERSION": "2022",
                    "PYTHONDONTWRITEBYTECODE": "1"})
        temporary = output / "tmp"
        temporary.mkdir()
        env.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
        arguments = [sys.executable, str(source / "build/toolchain/win/setup_toolchain.py"),
                     str(output), str(output / "Windows Kits/10"),
                     str(previous / "toolchain-probe/runtime-copy"), "win", "x64", "none"]
        with (output / "setup.log").open("xb") as log:
            process = subprocess.Popen(arguments, cwd=source, env=env, stdout=log,
                                       stderr=subprocess.STDOUT,
                                       creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
            try:
                result = process.wait(timeout=120)
            except BaseException:
                terminate_owned(process)
                raise
        report["upstream_setup_exit"] = result
        if result:
            raise RuntimeError("Packaged SDK setup failed; inspect its preserved upstream log")
        log = (output / "setup.log").read_text()
        if "10.0.26100.0" in log or "/winsysroot" not in log:
            raise ValueError("Packaged SDK setup selected unexpected inputs")
        report.update({"status": "ready", "copied_files": len(copied),
                       "manifest_sha256": digest(output / "copied-files.json")})
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        report["copied_files"] = len(copied)
        try:
            report["space_after"] = guard()
        except (OSError, ValueError) as error:
            report.update({"status": "failed_preserved", "space_after_error": type(error).__name__})
        (output / "receipt.json").write_text(json.dumps(report, indent=2))
    if report["status"] != "ready":
        raise RuntimeError("The packaged toolchain did not pass its final guard")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
