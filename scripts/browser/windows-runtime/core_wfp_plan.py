"""Plan only persistent denial of executables from a verified, physically staged Core."""

from __future__ import annotations

import ctypes as c
import hashlib
from pathlib import Path, PureWindowsPath
import re
import uuid

from core_manifest import capture, ordinary, read_json, relative_name

MAX_TARGETS = 128
BROKER_NAMES = {"python.exe", "pythonw.exe", "cm-browser-gate-harness.exe", "harness-job.exe",
                "wfp-controller.exe", "gui-fixture.exe", "claude-manager.exe", "win-rust-launch.exe"}


def runtime_path(value):
    path = PureWindowsPath(value)
    if not re.fullmatch(r"D:\\cm-browser-runtime-gate\\[0-9a-f]{32}", str(path)):
        raise ValueError("Only one exact managed Core runtime root is allowed")
    return path


def select_targets(runtime, rows):
    root = runtime_path(runtime)
    targets, seen = [], set()
    for row in rows:
        name = relative_name(row["path"])
        if name.suffix.casefold() != ".exe":
            continue
        if name.name.casefold() in BROKER_NAMES:
            raise ValueError("The broker, controller and existing App cannot be protected Core targets")
        target = root / "core" / PureWindowsPath(name.as_posix())
        folded = str(target).casefold()
        if folded in seen or type(row.get("copy_file_id")) is not int or row["copy_file_id"] <= 0:
            raise ValueError("Repeated or unidentifiable Core executable")
        if (type(row.get("bytes")) is not int or not 0 < row["bytes"] <= 4 * 1024**3 or
                not isinstance(row.get("sha256"), str) or not re.fullmatch(r"[0-9a-f]{64}", row["sha256"])):
            raise ValueError("Invalid actual Core executable integrity record")
        seen.add(folded)
        targets.append({key: row[key] for key in ("path", "bytes", "sha256", "copy_file_id")})
        if len(targets) > MAX_TARGETS:
            raise ValueError("Core executable target count exceeds the reviewed bound")
    if not targets or not any(row["path"] == "chrome.exe" for row in targets):
        raise ValueError("The real Core executable set must contain chrome.exe")
    return sorted(targets, key=lambda row: row["path"])


def application_id(path):
    class Blob(c.Structure):
        _fields_ = [("size", c.c_uint32), ("data", c.POINTER(c.c_ubyte))]
    api = c.WinDLL("fwpuclnt.dll", use_last_error=True, winmode=0x800)
    api.FwpmGetAppIdFromFileName0.argtypes = [c.c_wchar_p, c.POINTER(c.POINTER(Blob))]
    api.FwpmGetAppIdFromFileName0.restype = c.c_uint32
    api.FwpmFreeMemory0.argtypes, api.FwpmFreeMemory0.restype = [c.c_void_p], None
    pointer = c.POINTER(Blob)()
    code = api.FwpmGetAppIdFromFileName0(str(path), c.byref(pointer))
    if code:
        raise OSError(code, "Core AppID lookup failed")
    try:
        if not pointer or not pointer.contents.data or not 2 <= pointer.contents.size <= 8192:
            raise ValueError("Bounded real Core AppID required")
        value = c.string_at(pointer.contents.data, pointer.contents.size)
        if len(value) % 2 or not value.endswith(b"\x00\x00") or "\x00" in value[:-2].decode("utf-16le"):
            raise ValueError("Canonical native AppID shape required")
        return value.hex()
    finally:
        api.FwpmFreeMemory0(c.byref(pointer))


def reader_sid(value):
    component = r"(?:0|[1-9][0-9]*)"
    if not isinstance(value, str) or not re.fullmatch(r"S-1-5-21-" + component + r"-" + component + r"-" + component + r"-" + component, value):
        raise ValueError("One exact local console reader SID is required")
    return value


def make_plan(runtime, manifest, identity, *, reader, app_id=application_id, run_id=None):
    root = runtime_path(runtime)
    if (manifest.get("kind") != "physical_windows_gate_core_stage_v1" or manifest.get("run_id") != root.name or
            not re.fullmatch(r"[0-9a-f]{64}", manifest.get("source_receipt_sha256", "")) or
            manifest.get("native_tests_passed") is not True or
            not re.fullmatch(r"[0-9a-f]{64}", identity.get("stage_manifest_sha256", ""))):
        raise ValueError("Only the verified physical Core stage may create a WFP plan")
    targets = select_targets(root, manifest["files"])
    run = run_id or uuid.uuid4().hex
    if not re.fullmatch(r"[0-9a-f]{32}", run):
        raise ValueError("One dedicated Core WFP run ID is required")
    for row in targets:
        row["app_id_hex"] = app_id(root / "core" / PureWindowsPath(row["path"]))
        row["filter_keys"] = [str(uuid.uuid4()) for _ in range(6)]
    return {"kind": "exact_staged_core_wfp_plan_v2", "run_id": run, "runtime_root": str(root),
            "reader_sid": reader_sid(reader),
            "stage_manifest_sha256": identity["stage_manifest_sha256"],
            "source_receipt_sha256": manifest["source_receipt_sha256"], "sublayer_key": str(uuid.uuid4()),
            "targets": targets, "dynamic_session": False, "persistent": True,
            "core_runtime_gate": "not_run", "product_gate": "not_passed"}


def native_text(plan):
    if (plan.get("kind") != "exact_staged_core_wfp_plan_v2" or
            not re.fullmatch(r"[0-9a-f]{32}", plan.get("run_id", "")) or
            any(not re.fullmatch(r"[0-9a-f]{64}", plan.get(name, ""))
                for name in ("stage_manifest_sha256", "source_receipt_sha256")) or
            plan.get("dynamic_session") is not False or plan.get("persistent") is not True):
        raise ValueError("The exact persistent, non-dynamic Core policy is required")
    selected = select_targets(plan["runtime_root"], plan["targets"])
    if [row["path"] for row in selected] != [row["path"] for row in plan["targets"]]:
        raise ValueError("The complete Core target list must be canonical and sorted")
    keys = [plan["sublayer_key"], *(key for row in plan["targets"] for key in row["filter_keys"])]
    if len(set(keys)) != len(keys) or any(str(uuid.UUID(key)) != key or uuid.UUID(key).int == 0 for key in keys):
        raise ValueError("Every WFP key must be canonical, unique and nonzero")
    lines = ["CM_CORE_WFP_V2", plan["run_id"], str(runtime_path(plan["runtime_root"])),
             plan["stage_manifest_sha256"], plan["source_receipt_sha256"], plan["sublayer_key"],
             str(len(plan["targets"])), reader_sid(plan["reader_sid"])]
    for row in plan["targets"]:
        if len(row["filter_keys"]) != 6 or not re.fullmatch(r"(?:[0-9a-f]{2}){2,8192}", row["app_id_hex"]):
            raise ValueError("A native AppID and six exact layer keys are required")
        blob = bytes.fromhex(row["app_id_hex"])
        if len(blob) < 4 or len(blob) % 2 or not blob.endswith(b"\x00\x00") or "\x00" in blob[:-2].decode("utf-16le"):
            raise ValueError("A nonempty, terminated native AppID is required")
        lines.extend([row["path"], row["sha256"], str(row["bytes"]), str(row["copy_file_id"]),
                      row["app_id_hex"], *row["filter_keys"]])
    data = ("\n".join(lines) + "\n").encode("ascii", errors="strict")
    if len(data) > 1024 * 1024:
        raise ValueError("Core WFP plan exceeds its bound")
    return data


def verified_plan(root: Path, expected_source_receipt, *, run_id=None):
    from core_source import verify
    ordinary(root, root)
    identity = capture(root)
    manifest, checksum = read_json(root / "core-stage.json")
    if manifest["source_receipt_sha256"] != expected_source_receipt or checksum != identity["stage_manifest_sha256"]:
        raise ValueError("Selected real Core source receipt changed")
    verify(root, expected_source_receipt)
    fields = (root / "gate-config.txt").read_text().splitlines()
    if len(fields) != 5 or fields[0] != "CM_BROWSER_GUI_GATE_V1" or fields[1] != root.name:
        raise ValueError("The exact protected console configuration is required")
    plan = make_plan(root, manifest, identity, reader=fields[2], run_id=run_id)
    if capture(root) != identity:
        raise ValueError("Core runtime changed while preparing its WFP plan")
    return plan, hashlib.sha256(native_text(plan)).hexdigest()
