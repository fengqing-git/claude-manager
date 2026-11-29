"""Require live, exact WFP denial before a diagnostic Core process may start."""

from __future__ import annotations

import hashlib
from pathlib import Path, PureWindowsPath
import subprocess

from core_manifest import capture, ordinary, read_json, regular_digest
from core_wfp_plan import native_text, runtime_path, select_targets

KIND = "protected_core_admission_v1"
FIELDS = {"kind", "runtime_root", "controller_sha256", "plan"}


def bound_plan(root, record, identity):
    if not isinstance(record, dict) or set(record) != FIELDS or record.get("kind") != KIND:
        raise ValueError("Exact protected Core admission record required")
    wanted = runtime_path(str(root))
    if runtime_path(record["runtime_root"]) != wanted:
        raise ValueError("The protection belongs to another Core runtime")
    plan = record["plan"]
    encoded = native_text(plan)
    if (PureWindowsPath(plan["runtime_root"]) != wanted or
            plan["stage_manifest_sha256"] != identity["stage_manifest_sha256"]):
        raise ValueError("The protected Core stage changed")
    return plan, encoded


def validate_status(value, plan):
    target_count = len(plan["targets"])
    if (not isinstance(value, dict) or value.get("kind") != "exact_core_wfp_status" or
            value.get("run_id") != plan["run_id"] or
            value.get("reader_sid") != plan["reader_sid"] or
            type(value.get("targets")) is not int or value["targets"] != target_count or
            type(value.get("filters")) is not int or value["filters"] != target_count * 6 or
            type(value.get("expected_filters")) is not int or value["expected_filters"] != target_count * 6 or
            value.get("sublayer_present") is not True or value.get("persistent_policy") is not True or
            value.get("dynamic_session") is not False or value.get("scope_verified") is not True or
            value.get("all_filters_persistent_and_exact_app_id") is not True):
        raise ValueError("Every exact Core WFP denial must be present before launch")


def require_core_protection(root: Path):
    root = Path(root)
    ordinary(root, root)
    record_path = root / "core-protection.json"
    ordinary(record_path, root)
    record, record_hash = read_json(record_path, bound=1024 * 1024)
    identity = capture(root)
    plan, encoded = bound_plan(root, record, identity)
    from win_api import WinApi
    if WinApi().current_sid() != plan["reader_sid"]:
        raise ValueError("The exact protected console reader is required")
    manifest, _ = read_json(root / "core-stage.json")
    expected = select_targets(str(root), manifest["files"])
    actual = select_targets(str(root), plan["targets"])
    if actual != expected or plan["source_receipt_sha256"] != manifest["source_receipt_sha256"]:
        raise ValueError("The WFP plan does not cover the complete current Core")
    inspector = root / "core-wfp-inspector.exe"
    ordinary(inspector, root)
    digest, _, _ = regular_digest(inspector, bound=4 * 1024 * 1024)
    if digest != record["controller_sha256"] or len(digest) != 64:
        raise ValueError("The read-only native WFP inspector changed")
    result = subprocess.run([str(inspector), "inspect", plan["run_id"]], input=encoded,
                            cwd=root, capture_output=True, timeout=30, check=False,
                            creationflags=0x08004000)
    if len(result.stdout) > 65536 or len(result.stderr) > 65536 or result.returncode:
        raise RuntimeError("The live native WFP admission check failed")
    import json
    value = json.loads(result.stdout.decode("utf-8", errors="strict"))
    validate_status(value, plan)
    if read_json(record_path, bound=1024 * 1024)[1] != record_hash or regular_digest(inspector)[0] != digest:
        raise ValueError("Core protection changed while inspecting live WFP state")
    return {"kind": KIND, "plan_sha256": hashlib.sha256(encoded).hexdigest(),
            "controller_sha256": digest, "status": value}
