"""Materialize only original signed ATL content into the owned toolchain layout."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess
import zipfile

from archive_workspace import owned_workspace
from portable_sdk_x86 import archive_members
from prepare_support import checked_path, read_json
from space_guard import terminate_owned
from toolchain_layout_x86 import combined_setenv, environment


def checksum(path):
    if path.is_symlink() or path.lstat().st_file_attributes & 0x400:
        raise ValueError("Linked ATL artifacts refused")
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    previous, root, guard = owned_workspace()
    source = checked_path(previous / "atl-source")
    lock = read_json(previous / "atl-verified-lock.json")
    signatures = read_json(source / "opc-signature-verification.json")
    expected_files = {item["file"] for item in lock["packages"]}
    if ({item["file"] for item in signatures} != expected_files or any(
            item.get("verify") != "Success" or item.get("signatures") != 1
            or item.get("signers") != ["Microsoft Corporation"] for item in signatures)):
        raise ValueError("Every original ATL OPC package must verify with its Microsoft signer")
    if checksum(source / "catalog-public.json") != lock["catalog_sha256"]:
        raise ValueError("The original public catalog changed")
    package = checked_path(previous / "portable-toolchain")
    base = "VC/Tools/MSVC/14.44.35207/atlmfc/"
    allowed = tuple("Contents/" + base + part for part in ("include/", "lib/x64/", "lib/x86/"))
    report = {"owner": "claude-manager/windows-atl-supplement-v1", "status": "running",
              "payload_version": lock["payload_version"], "toolset_directory_version": "14.44.35207",
              "catalog_sha256": lock["catalog_sha256"], "packages": lock["packages"],
              "system_vs_changed": False, "installer_executed": False, "files": [], "space_before": guard()}
    try:
        total = 0
        for item in lock["packages"]:
            path = source / item["file"]
            if path.stat().st_size != item["bytes"] or checksum(path) != item["sha256"]:
                raise ValueError("ATL original bytes differ from the catalog-pinned SHA and observed length")
            with zipfile.ZipFile(path) as archive:
                for entry, relative in archive_members(archive):
                    name = relative.as_posix()
                    if entry.is_dir() or not name.startswith(allowed):
                        continue
                    total += entry.file_size
                    if total > 64 * 1024 * 1024:
                        raise ValueError("The ATL supplement exceeded its fixed expansion bound")
                    destination = package / name.removeprefix("Contents/")
                    checked_path(destination.parent).mkdir(parents=True, exist_ok=True)
                    data = archive.read(entry)
                    digest = hashlib.sha256(data).hexdigest()
                    if destination.exists():
                        raise ValueError("Preserve pre-existing ATL data")
                    with destination.open("xb") as output:
                        output.write(data)
                    if checksum(destination) != digest:
                        raise ValueError("The ATL file copy changed original bytes")
                    report["files"].append({"path": destination.relative_to(package).as_posix(),
                                            "bytes": len(data), "sha256": digest})
        if not (package / base / "include/atldef.h").is_file() or not all(
                (package / base / "lib" / cpu / "atls.lib").is_file() for cpu in ("x86", "x64")):
            raise ValueError("The original ATL headers or true architecture libraries are missing")
        report["copied_bytes"] = total
        vc = Path("C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools/VC/Tools/MSVC/14.44.35207")
        x64 = environment(vc / "bin/Hostx64/x64", atl=True)
        x86 = environment(vc / "bin/Hostx64/x86", atl=True, cpu="x86")
        x86["PATH"].append([str(vc / "bin/Hostx64/x64")])
        generated = combined_setenv(x64, x86)
        expected = read_json(previous / "x86-toolchain-source/receipt.json")["generated_sha256"]
        report["generated_before_sha256"] = expected
        for name, data in generated.items():
            path = package / "Windows Kits/10/bin" / name
            if checksum(path) != expected[name]:
                raise ValueError("The prior packaged environment changed")
            with (source / (name + ".before-atl")).open("xb") as output:
                output.write(path.read_bytes())
            temporary = path.with_name(name + ".atl-new")
            with temporary.open("xb") as output:
                output.write(data)
            os.replace(temporary, path)
        report["generated_sha256"] = {name: hashlib.sha256(data).hexdigest() for name, data in generated.items()}
        env = dict(os.environ)
        temporary = source / "tmp"
        temporary.mkdir()
        env.update({name: str(temporary) for name in ("TEMP", "TMP", "TMPDIR")})
        env["DEPOT_TOOLS_WIN_TOOLCHAIN"] = "0"
        report["setup_exits"] = {}
        checkout = root / "r/target/browser-engine/w/src"
        for cpu in ("x86", "x64"):
            arguments = [str(previous / "gn-dispatcher/attempt-3/gn-python.exe"),
                         str(checkout / "build/toolchain/win/setup_toolchain.py"), str(vc.parents[3]),
                         str(package / "Windows Kits/10"), "C:/Windows/System32;C:/Windows/SysWOW64;Arm64Unused",
                         "win", cpu, "none"]
            with (source / ("setup-atl-" + cpu + ".log")).open("xb") as output:
                process = subprocess.Popen(arguments, cwd=checkout, env=env, stdout=output,
                                           stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
                try:
                    result = process.wait(timeout=60)
                except BaseException:
                    terminate_owned(process)
                    raise
            report["setup_exits"][cpu] = result
            if result:
                raise RuntimeError("The actual packaged setup rejected ATL")
        manifest = source / "copied-files.json"
        files = report.pop("files")
        manifest.write_text(json.dumps(files, indent=2))
        report.update({"status": "ready", "copied_files": len(files), "manifest_sha256": checksum(manifest),
                       "opc_signatures": signatures})
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        try:
            report["space_after"] = guard()
        except (OSError, ValueError) as error:
            report.update({"status": "failed_preserved", "space_error": type(error).__name__})
        (source / "receipt.json").write_text(json.dumps(report, indent=2))
    if report["status"] != "ready":
        raise RuntimeError("The ATL supplement failed its final guard")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
