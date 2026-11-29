"""Add only true same-version x86 SDK/STL files and recheck both setup modes."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

from archive_workspace import owned_workspace
from pack_toolchain import digest, ordinary_tree
from portable_sdk_x86 import download, extract
from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, terminate_owned
from toolchain_layout_x86 import MSVC_VERSION, combined_setenv, environment


def main():
    previous, root, guard = owned_workspace()
    import space_guard

    def combined(requested):
        if Path(requested) != previous:
            raise ValueError("Unexpected x86 package budget root")
        return guard()["task_bytes"]

    space_guard.directory_usage = combined
    package = checked_path(previous / "portable-toolchain")
    if read_json(package / "receipt.json").get("status") != "ready":
        raise ValueError("The original x64 package must remain verified")
    destination = checked_path(previous / "x86-toolchain-source")
    destination.mkdir()
    report = {"status": "running", "sdk_version": "10.0.28000.2270", "target_cpu": "x86",
              "system_source_changed": False, "runtime_gate": "not_run", "files": []}
    try:
        policy = SpacePolicy()
        lock = read_json(previous / "sdk-x86-lock.json")
        if lock.get("id") != "microsoft.windows.sdk.cpp.x86":
            raise ValueError("Only the fixed official x86 SDK supplement is allowed")
        archive = destination / "microsoft.windows.sdk.cpp.x86.nupkg"
        report["package"] = download(previous, lock, archive, policy)
        extracted = destination / "extracted"
        report["extraction"] = extract(archive, extracted, previous, policy)
        vc = checked_path(Path("C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools/VC/Tools/MSVC") / MSVC_VERSION)
        sources = [(extracted / "c" / name / "x86", Path("Windows Kits/10/Lib/10.0.28000.0") / name / "x86")
                   for name in ("um", "ucrt", "ucrt_enclave") if (extracted / "c" / name / "x86").is_dir()]
        if len(sources) < 2:
            raise ValueError("The real x86 SDK library fragments are missing")
        sources.append((vc / "lib/x86", Path("VC/Tools/MSVC") / MSVC_VERSION / "lib/x86"))
        atl = (vc / "atlmfc/lib/x86").is_dir()
        if atl:
            sources.append((vc / "atlmfc/lib/x86", Path("VC/Tools/MSVC") / MSVC_VERSION / "atlmfc/lib/x86"))
        count = 0
        for origin, relative in sources:
            for source, child, size in ordinary_tree(origin):
                target = package / relative / child
                checked_path(target.parent).mkdir(parents=True, exist_ok=True)
                with source.open("rb") as incoming, target.open("xb") as outgoing:
                    shutil.copyfileobj(incoming, outgoing, length=1024 * 1024)
                checksum = digest(source)
                if target.stat().st_size != size or digest(target) != checksum:
                    raise ValueError("An x86 SDK/STL copy differs from its real source")
                report["files"].append({"path": target.relative_to(package).as_posix(), "bytes": size, "sha256": checksum})
                count += 1
                if count % 256 == 0:
                    guard()
        x64 = environment(vc / "bin/Hostx64/x64", (vc / "atlmfc/lib/x64").is_dir())
        x86 = environment(vc / "bin/Hostx64/x86", atl, cpu="x86")
        x86["PATH"].append([str(vc / "bin/Hostx64/x64")])
        if not (vc / "bin/Hostx64/x86/cl.exe").is_file():
            raise ValueError("The existing actual x64-hosted x86 compiler is missing")
        generated = combined_setenv(x64, x86)
        scripts = package / "Windows Kits/10/bin"
        old_cmd = scripts / "SetEnv.cmd"
        (destination / "SetEnv-before-x86.cmd").write_bytes(old_cmd.read_bytes())
        if (scripts / "SetEnv.x64.json").read_bytes() != generated["SetEnv.x64.json"]:
            raise ValueError("The x64 environment changed during the x86 supplement")
        for name in ("SetEnv.x86.json", "SetEnv.cmd"):
            path = scripts / name
            temporary = path.with_name(name + ".x86-new")
            with temporary.open("xb") as stream:
                stream.write(generated[name])
            os.replace(temporary, path)
        source = root / "r/target/browser-engine/w/src"
        env = dict(os.environ)
        temporary = destination / "tmp"
        temporary.mkdir()
        env.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
        env.update({"DEPOT_TOOLS_WIN_TOOLCHAIN": "1", "PYTHONDONTWRITEBYTECODE": "1"})
        report["setup_exits"] = {}
        for cpu in ("x86", "x64"):
            arguments = [sys.executable, str(source / "build/toolchain/win/setup_toolchain.py"),
                         str(package), str(package / "Windows Kits/10"),
                         "C:/Windows/System32;C:/Windows/SysWOW64;Arm64Unused", "win", cpu, "none"]
            with (destination / ("setup-" + cpu + ".log")).open("xb") as log:
                process = subprocess.Popen(arguments, cwd=source, env=env, stdout=log,
                                           stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
                try:
                    result = process.wait(timeout=120)
                except BaseException:
                    terminate_owned(process)
                    raise
            report["setup_exits"][cpu] = result
            if result or "10.0.26100.0" in (destination / ("setup-" + cpu + ".log")).read_text():
                raise RuntimeError("The actual x86/x64 packaged setup rejected the supplement")
        manifest = destination / "copied-files.json"
        manifest.write_text(json.dumps(report.pop("files"), indent=2))
        report.update({"status": "ready", "copied_files": count, "manifest_sha256": digest(manifest),
                       "generated_sha256": {name: hashlib.sha256(data).hexdigest() for name, data in generated.items()}})
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        report["space"] = guard()
        (destination / "receipt.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
