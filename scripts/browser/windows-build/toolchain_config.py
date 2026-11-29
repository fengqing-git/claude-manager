"""Validate the ready private package and describe it without a Google hash."""

from __future__ import annotations

import hashlib
from pathlib import Path

from prepare_support import checked_path, read_json


def descriptor(previous):
    package = checked_path(previous / "portable-toolchain")
    report = read_json(package / "receipt.json")
    manifest = package / "copied-files.json"
    if (report.get("owner") != "claude-manager/windows-portable-toolchain-v1"
            or report.get("status") != "ready" or report.get("upstream_setup_exit") != 0
            or report.get("sdk_version") != "10.0.28000.0"
            or report.get("msvc_version") != "14.44.35207"
            or manifest.is_symlink() or not manifest.is_file()
            or manifest.stat().st_size > 32 * 1024 * 1024
            or hashlib.sha256(manifest.read_bytes()).hexdigest() != report.get("manifest_sha256")):
        raise ValueError("The private SDK/STL package has not passed upstream setup")
    system = checked_path(Path("C:/Windows"))
    return {"path": str(package), "version": "2022", "win_sdk": str(package / "Windows Kits/10"),
            "wdk": "", "runtime_dirs": [str(system / "System32"), str(system / "SysWOW64"), "Arm64Unused"]}


def extended_inputs(previous):
    package = checked_path(previous / "portable-toolchain")
    source = checked_path(previous / "x86-toolchain-source")
    report = read_json(source / "receipt.json")
    if (report.get("status") != "ready" or report.get("sdk_version") != "10.0.28000.2270"
            or report.get("target_cpu") != "x86" or report.get("setup_exits") != {"x86": 0, "x64": 0}
            or hashlib.sha256((source / "copied-files.json").read_bytes()).hexdigest() != report.get("manifest_sha256")):
        raise ValueError("The real x86 SDK/STL supplement has not passed both setup entries")
    atl_root = checked_path(previous / "atl-source")
    atl = read_json(atl_root / "receipt.json")
    if (atl.get("owner") != "claude-manager/windows-atl-supplement-v1" or atl.get("status") != "ready"
            or atl.get("payload_version") != "14.44.35208" or atl.get("toolset_directory_version") != "14.44.35207"
            or atl.get("setup_exits") != {"x86": 0, "x64": 0}
            or atl.get("generated_before_sha256") != report.get("generated_sha256")
            or hashlib.sha256((atl_root / "copied-files.json").read_bytes()).hexdigest() != atl.get("manifest_sha256")):
        raise ValueError("The exact original ATL supplement has not passed both setup entries")
    files = atl.get("generated_sha256", {})
    if set(files) != {"SetEnv.cmd", "SetEnv.x64.json", "SetEnv.x86.json"}:
        raise ValueError("The two-architecture environment manifest is incomplete")
    for name, digest in files.items():
        path = package / "Windows Kits/10/bin" / name
        if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError("The packaged x86/x64 environment changed")
    return files


def short_root(previous):
    return checked_path(Path("D:/cmcg-" + previous.name[:16]))


def setup_sha256(root):
    setup = root / "r/target/browser-engine/w/src/build/toolchain/win/setup_toolchain.py"
    if setup.is_symlink() or not setup.is_file():
        raise ValueError("The pinned setup script is missing")
    return hashlib.sha256(setup.read_bytes()).hexdigest()


def reverified(previous, root):
    from pins import source_pin

    report = read_json(root / "toolchain-reverify.json")
    if (report.get("owner") != "claude-manager/windows-toolchain-reverify-v1" or report.get("status") != "ready"
            or report.get("source_revision") != source_pin()["revision"]
            or report.get("setup_sha256") != setup_sha256(root)
            or report.get("setup_exits") != {"x64": 0, "x86": 0}
            or report.get("package") != str(previous / "portable-toolchain")
            or report.get("generated_sha256") != extended_inputs(previous)):
        raise ValueError("Reverify the packaged toolchain against the pinned source setup first")
    return report


def extended(previous):
    root = short_root(previous)
    reverified(previous, root)
    return dispatcher(previous, root)


def dispatcher(previous, root):
    from pins import source_pin

    setup_hash = setup_sha256(root)
    attempts = sorted((path for path in checked_path(root / "gn-dispatcher").glob("attempt-[1-9]") if path.is_dir()),
                      key=lambda path: path.name)
    if not attempts:
        raise ValueError("Build the native GN dispatcher for this source first")
    selected = checked_path(attempts[-1])
    ready = read_json(selected / "receipt.json")
    if (ready.get("owner") != "claude-manager/windows-gn-dispatcher-v1" or ready.get("status") != "ready"
            or ready.get("compile_exit") != 0 or ready.get("review_correction") != 2
            or ready.get("source_revision") != source_pin()["revision"]
            or ready.get("setup_sha256") != setup_hash
            or hashlib.sha256((selected / "gn-python.exe").read_bytes()).hexdigest() != ready.get("dispatcher_sha256")):
        raise ValueError("The exact native GN dispatcher has not completed verification")
    return selected / "gn-python.exe"
