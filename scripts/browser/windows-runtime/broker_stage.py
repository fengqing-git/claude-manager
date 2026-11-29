"""Physically clone only the already verified two-executable Rust diagnostic stage."""

import json
from pathlib import Path
import shutil

from core_manifest import capture as capture_core, ordinary, read_json, regular_digest
from core_source import verify
from win_file import acl_digest
from win_rust_broker import capture

SOURCE = Path("D:/cm-browser-runtime-gate/6c34126dcaa94947adb4b3e0c1ec1688")
SOURCE_STAGE_SHA256 = "8978f1b43f8ce3ddfd35eeab9a5359d01635c71adf385ce148a5655740e1970a"
SOURCE_PAYLOAD_SHA256 = "f6bfec4f93ffd940d0643014abf21f185c45f4b9c6dcb279a22753ed980b2fd1"
BINARY_SHA256 = {
    "cm-browser-gate-harness.exe": "ff98deb4a2b870c1817bd1573c83e730c67f3f420c48d8f965f20c49fb31bc6b",
    "win-rust-launch.exe": "96f41acd1eb53a41670ccd403e4e15ad273f692ee1cfa531710c1063f9389157",
}


def verified_source():
    identity = capture(SOURCE)
    if (identity["stage_manifest_sha256"] != SOURCE_STAGE_SHA256 or
            identity["source_payload_sha256"] != SOURCE_PAYLOAD_SHA256 or
            {name: row["sha256"] for name, row in identity["files"].items()} != BINARY_SHA256):
        raise ValueError("Only the actually exercised immutable Rust stage may be copied")
    return identity


def stage(root, *, copy):
    from core_stage import FLOOR, RESERVE, workspace
    guard = workspace(root)
    core = capture_core(root)
    manifest, _ = read_json(root / "core-stage.json")
    verify(root, manifest["source_receipt_sha256"])
    if root == SOURCE or (root / "broker").exists():
        raise ValueError("A fresh target broker directory is required")
    identity = verified_source()
    total = sum(row["bytes"] for row in identity["files"].values())
    before = guard()
    if before["available_growth_bytes"] < total + RESERVE or shutil.disk_usage(root).free < FLOOR + total + RESERVE:
        raise ValueError("Shared guard cannot reserve this exact Rust physical copy")
    result = {"kind": "verified_rust_physical_copy_plan", "bytes": total, "file_count": 2,
              "source_stage_sha256": SOURCE_STAGE_SHA256, "source_payload_sha256": SOURCE_PAYLOAD_SHA256,
              "source_acl_modified": False, "copied": False, "product_gate": "not_passed"}
    if not copy:
        return result
    source_acl = {name: acl_digest(SOURCE / "broker" / name) for name in (*BINARY_SHA256, "broker-stage.json")}
    directory = root / "broker"
    directory.mkdir()
    rows = []
    for name, expected in sorted(identity["files"].items()):
        source, target = SOURCE / "broker" / name, directory / name
        ordinary(source, SOURCE)
        original = regular_digest(source, expected["bytes"], bound=64 * 1024**2)[2]
        with source.open("rb") as incoming, target.open("xb") as outgoing:
            while block := incoming.read(1024 * 1024):
                if shutil.disk_usage(root).free < FLOOR + len(block):
                    raise ValueError("Disk floor reached during Rust physical copy")
                outgoing.write(block)
        checksum, size, copied = regular_digest(target, expected["bytes"], bound=64 * 1024**2)
        if checksum != expected["sha256"] or copied.st_ino == original.st_ino or copied.st_nlink != 1:
            raise ValueError("Rust physical copy bytes or file identity differ")
        rows.append({"path": name, "bytes": size, "sha256": checksum,
                     "source_file_id": original.st_ino, "copy_file_id": copied.st_ino})
    if verified_source() != identity or any(acl_digest(SOURCE / "broker" / name) != value for name, value in source_acl.items()):
        raise ValueError("Original exercised Rust stage changed while copying")
    record = {"kind": "physical_windows_gate_rust_stage_v1", "run_id": root.name, "platform": "windows-x64",
              "source_payload_sha256": SOURCE_PAYLOAD_SHA256, "source_stage_sha256": SOURCE_STAGE_SHA256,
              "source_acl_modified": False, "files": rows}
    with (directory / "broker-stage.json").open("x") as output:
        json.dump(record, output, indent=2)
    after = capture(root)
    if capture_core(root) != core:
        raise ValueError("The separately staged Chromium Core changed during Rust copying")
    return {**result, "copied": True, "identity": after, "space_after": guard()}
