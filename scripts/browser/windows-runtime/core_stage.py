"""Plan or physically clone the real GN runtime under the shared owned-task budget."""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import sys

from core_manifest import MAX_TOTAL, capture, ordinary, read_json, regular_digest
from core_source import SOURCE, STATE, verify
from win_file import acl_digest, numeric_version

OLD = Path("D:/cm-browser-core-gate/a439552780d64d54903e6a61a5c29647")
RESERVE = 576 * 1024**2
FLOOR = 37 * 1024**3


def workspace(root):
    if (sys.platform != "win32" or root != root.resolve(strict=True) or root.parent != Path("D:/cm-browser-runtime-gate") or
            root.name != Path(__file__).resolve().parent.name):
        raise ValueError("Only the new exact Windows runtime root is accepted")
    ordinary(root, root)
    marker, _ = read_json(root / ".cm-browser-runtime-gate.json", bound=4096)
    if marker != {"owner": "claude-manager/windows-runtime-gate-v1", "run_id": root.name}:
        raise ValueError("Foreign Core staging root")
    spec = importlib.util.spec_from_file_location("approved_core_staging_budget", OLD / "archive_workspace_v2.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    previous, _, guard = module.owned_workspace()
    if root not in module.runtime_roots(previous):
        raise ValueError("New Core runtime root is not in the shared exact-root budget")
    return guard


def source_file(row, output):
    path = output / row["path"]
    ordinary(path, output)
    digest, size, info = regular_digest(path, row["bytes"])
    if digest != row["sha256"] or str(info.st_ino) != row["file_id"] or str(info.st_dev) != row["device"]:
        raise ValueError("Actual built runtime bytes or file identity changed")
    return path, size, info


def stage(root, receipt_sha, *, copy):
    guard = workspace(root)
    report, receipt_digest, rows = verify(root, receipt_sha)
    output = SOURCE / "out/CmGateWindows"
    total = sum(row["bytes"] for row in rows)
    from broker_stage import verified_source
    broker_identity = verified_source()
    broker_bytes = sum(row["bytes"] for row in broker_identity["files"].values())
    if not 0 < total <= MAX_TOTAL or (root / "core").exists() or (root / "core-stage.json").exists():
        raise ValueError("Fresh bounded Core staging directory required")
    before = guard()
    if (before["available_growth_bytes"] < total + broker_bytes + RESERVE or
            shutil.disk_usage(root).free < FLOOR + total + broker_bytes + RESERVE):
        raise ValueError("Shared task budget cannot reserve the exact Core plus profiles/logs")
    source_acl = {str(output): acl_digest(output)}
    for row in rows:
        path, _, _ = source_file(row, output)
        source_acl[str(path)] = acl_digest(path)
    if numeric_version(output / "chrome.exe") != report["version"]:
        raise ValueError("Actual AMD64 Core numeric version differs from its source pin")
    plan = {"kind": "exact_gn_core_runtime_copy_plan", "source_receipt_sha256": receipt_digest,
            "file_count": len(rows), "bytes": total, "profile_log_reserve_bytes": RESERVE,
            "rust_broker_bytes": broker_bytes, "rust_broker_source_stage_sha256": broker_identity["stage_manifest_sha256"],
            "free_space_floor_bytes": FLOOR, "shared_guard": before, "core_copied": False,
            "source_acl_modified": False, "product_runtime_gate": "not_passed"}
    if not copy:
        return plan
    core = root / "core"
    core.mkdir()
    copied, growth_since_guard = [], 0
    for row in rows:
        path, size, original = source_file(row, output)
        destination = core / row["path"]
        destination.parent.mkdir(parents=True, exist_ok=True)
        with path.open("rb") as incoming, destination.open("xb") as outgoing:
            while block := incoming.read(1024 * 1024):
                if shutil.disk_usage(root).free < FLOOR + len(block):
                    raise ValueError("Free-space floor reached during Core physical copy")
                outgoing.write(block)
                growth_since_guard += len(block)
                if growth_since_guard >= 256 * 1024**2:
                    outgoing.flush()
                    guard()
                    growth_since_guard = 0
        copied_digest, copied_size, copied_info = regular_digest(destination, size)
        if (copied_digest != row["sha256"] or copied_size != size or
                copied_info.st_ino == original.st_ino or copied_info.st_nlink != 1 or
                source_file(row, output)[2].st_mtime_ns != original.st_mtime_ns):
            raise ValueError("Core physical copy identity changed")
        copied.append({"path": row["path"], "bytes": size, "sha256": copied_digest,
                       "source_file_id": original.st_ino, "copy_file_id": copied_info.st_ino})
    for name, expected in source_acl.items():
        if acl_digest(Path(name)) != expected:
            raise ValueError("Source ACL changed while staging Core")
    if verify(root, receipt_sha)[1:] != (receipt_digest, rows):
        raise ValueError("Source provenance changed while copying Core")
    after = guard()
    record = {"kind": "physical_windows_gate_core_stage_v1", "run_id": root.name, "platform": "windows-x64",
              "version": report["version"], "source_revision": report["source_revision"],
              "source_lock_sha256": report["source_lock_sha256"], "cm_browser_gate_build": True,
              "native_tests_passed": True, "compile_exit": 0, "source_acl_modified": False,
              "source_acl_observed_unchanged": len(source_acl), "source_receipt": str(STATE / "runtime-receipt.json"),
              "source_receipt_sha256": receipt_digest, "source_output": str(output),
              "runtime_deps_sha256": report["runtime_deps_sha256"], "files": copied,
              "space_before": before, "space_after": after, "profile_log_reserve_bytes": RESERVE,
              "product_runtime_gate": "not_passed", "os_packet_containment": "not_run"}
    with (root / "core-stage.json").open("x") as stream:
        json.dump(record, stream, indent=2)
    verified = capture(root)
    from broker_stage import stage as stage_broker
    broker = stage_broker(root, copy=True)
    return {**plan, "core_copied": True, "runtime_identity": verified, "rust_broker": broker}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--source-receipt-sha256", required=True)
    parser.add_argument("--copy-exact-runtime-deps", action="store_true")
    args = parser.parse_args()
    print(json.dumps(stage(args.root, args.source_receipt_sha256, copy=args.copy_exact_runtime_deps)), flush=True)
