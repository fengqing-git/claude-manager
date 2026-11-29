"""Run only the new exact-Core WFP controller; this does not launch a browser."""

from __future__ import annotations

import ctypes as c
import hashlib
import json
from pathlib import Path
import re
import subprocess

from core_manifest import ordinary, read_json, regular_digest
from core_wfp_plan import native_text, verified_plan
from core_protection import KIND
from win_api import DWORD, HANDLE, INVALID, Security, WinApi

OLD = Path("D:/cm-browser-core-gate/a439552780d64d54903e6a61a5c29647")


def write_private(path, data, *, reader=None):
    if not isinstance(data, bytes) or not 0 < len(data) <= 1024 * 1024:
        raise ValueError("Bounded new private WFP record required")
    ordinary(path.parent, path.parent)
    api, descriptor = WinApi(), HANDLE()
    sid = api.current_sid()
    if reader is not None and (reader == sid or not re.fullmatch(r"S-1-[0-9]+(?:-[0-9]+)+", reader)):
        raise ValueError("A separate, canonical console reader is required")
    read_ace = "(A;;GRGX;;;" + reader + ")" if reader is not None else ""
    api.require(api.advapi.ConvertStringSecurityDescriptorToSecurityDescriptorW(
        "O:" + sid + "G:" + sid + "D:P(A;;GA;;;" + sid + ")(A;;GA;;;SY)" + read_ace, 1,
        c.byref(descriptor), None), "wfp_private_security")
    security = Security(c.sizeof(Security), descriptor, False)
    handle = None
    try:
        handle = api.kernel.CreateFileW(str(path), 0xc0020000, 1, c.byref(security), 1, 0x00200080, None)
        if handle in (None, INVALID):
            raise OSError(c.get_last_error(), "New WFP record creation failed")
        count = DWORD()
        api.require(api.kernel.WriteFile(handle, data, len(data), c.byref(count), None), "wfp_private_write")
        if count.value != len(data):
            raise OSError("Private WFP record write was incomplete")
        api.kernel.FlushFileBuffers.argtypes, api.kernel.FlushFileBuffers.restype = [HANDLE], c.c_int32
        api.require(api.kernel.FlushFileBuffers(handle), "wfp_private_flush")
    finally:
        api.close(handle)
        api.kernel.LocalFree(descriptor)


class CoreFirewall:
    def __init__(self, directory, expected_controller_sha256):
        self.directory = Path(directory)
        if (self.directory.parent.name != "state" or not re.fullmatch(r"wfp-[0-9a-f]{32}", self.directory.name) or
                not re.fullmatch(r"[0-9a-f]{32}", self.directory.parent.parent.name) or
                self.directory.parent.parent.parent != OLD / "rust-harness"):
            raise ValueError("A dedicated child of the owned Rust root is required")
        ordinary(self.directory, self.directory)
        identity, _ = read_json(self.directory.parent.parent / ".cm-browser-rust-harness.json")
        if identity != {"owner": "claude-manager/windows-rust-harness-v1", "run_id": self.directory.parent.parent.name}:
            raise ValueError("Foreign Core WFP controller owner")
        self.program = self.directory / "wfp-controller.exe"
        self.controller_sha = expected_controller_sha256
        self.report = {"kind": "scoped_core_firewall_controller", "events": [], "core_runtime_gate": "not_run",
                       "os_packet_containment": "not_verified", "product_gate": "not_passed"}
        self.check_controller()

    def check_controller(self):
        ordinary(self.program, self.directory)
        if not re.fullmatch(r"[0-9a-f]{64}", self.controller_sha) or regular_digest(self.program)[0] != self.controller_sha:
            raise ValueError("The selected native WFP controller changed")

    def prepare(self, runtime, source_receipt_sha256):
        plan, checksum = verified_plan(Path(runtime), source_receipt_sha256, run_id=self.directory.name[4:])
        data = native_text(plan)
        if hashlib.sha256(data).hexdigest() != checksum:
            raise ValueError("Native Core WFP plan encoding changed")
        write_private(self.directory / "core-wfp.plan", data)
        write_private(self.directory / "core-wfp.json", json.dumps(plan, separators=(",", ":")).encode())
        self.report["plan_sha256"] = checksum
        self.report["target_count"] = len(plan["targets"])
        return plan

    def call(self, action, expected_exit=0):
        if action not in {"status", "status-clear", "status-blocked", "install", "install-crash", "remove", "self-test"}:
            raise ValueError("Unknown scoped WFP controller operation")
        self.check_controller()
        if action != "self-test":
            plan, _ = read_json(self.directory / "core-wfp.json")
            expected_plan = hashlib.sha256(native_text(plan)).hexdigest()
            if regular_digest(self.directory / "core-wfp.plan", bound=1024 * 1024)[0] != expected_plan:
                raise ValueError("The native WFP plan differs from its immutable journal")
        result = subprocess.run([str(self.program), action], cwd=self.directory, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=30, check=False, creationflags=0x08004000)
        if len(result.stdout) > 65536 or len(result.stderr) > 65536:
            raise ValueError("Native WFP response exceeded its bound")
        text = result.stdout.decode("utf-8", errors="strict")
        value = json.loads(text)
        self.report["events"].append({"action": action, "exit_code": result.returncode, "value": value})
        if result.returncode != expected_exit:
            raise RuntimeError("Scoped WFP controller failed; its original response is retained")
        if action != "self-test":
            expected = len(plan["targets"]) * 6
            if (value.get("kind") != "exact_core_wfp_status" or value.get("run_id") != plan["run_id"] or
                    value.get("targets") != len(plan["targets"]) or value.get("expected_filters") != expected or
                    value.get("scope_verified") is not True or value.get("dynamic_session") is not False or
                    value.get("reader_sid") != plan["reader_sid"]):
                raise ValueError("Native WFP state does not match this exact Core plan")
        return value

    def install(self, *, abrupt_controller_exit=False):
        try:
            self.call("status-clear")
            self.call("install-crash" if abrupt_controller_exit else "install", 77 if abrupt_controller_exit else 0)
            result = self.call("status-blocked")
            if result.get("all_filters_persistent_and_exact_app_id") is not True:
                raise ValueError("Every staged Core executable must be blocked before launch")
            return result
        except Exception as error:
            self.report["install_error_type"] = type(error).__name__
            try:
                self.remove()
            except Exception as cleanup:
                self.report["cleanup_error_type"] = type(cleanup).__name__
            raise

    def remove(self):
        self.call("remove")
        result = self.call("status-clear")
        if result.get("filters") != 0 or result.get("sublayer_present") is not False:
            raise ValueError("This run's exact WFP objects were not fully removed")
        self.report["rules_removed"] = True
        return result

    def export_readonly_admission(self, runtime):
        root = Path(runtime)
        ordinary(root, root)
        plan, _ = read_json(self.directory / "core-wfp.json")
        if str(root) != plan["runtime_root"]:
            raise ValueError("The WFP admission must name the protected runtime")
        from core_manifest import capture
        identity = capture(root)
        if identity["stage_manifest_sha256"] != plan["stage_manifest_sha256"]:
            raise ValueError("The protected Core manifest changed")
        self.call("status-blocked")
        features = self.call("self-test")
        if features.get("read_only_inspection") is not True or features.get("per_object_reader_acl") is not True:
            raise ValueError("The selected controller lacks live read-only admission")
        fields = (root / "gate-config.txt").read_text().splitlines()
        if (len(fields) != 5 or fields[0] != "CM_BROWSER_GUI_GATE_V1" or fields[1] != root.name or
                fields[3] != WinApi().current_sid() or fields[2] != plan["reader_sid"]):
            raise ValueError("Protected runtime console configuration changed")
        self.check_controller()
        code = self.program.read_bytes()
        if hashlib.sha256(code).hexdigest() != self.controller_sha:
            raise ValueError("The exact controller changed before its physical copy")
        inspector = root / "core-wfp-inspector.exe"
        write_private(inspector, code, reader=fields[2])
        record = {"kind": KIND, "runtime_root": str(root),
                  "controller_sha256": self.controller_sha, "plan": plan}
        write_private(root / "core-protection.json", json.dumps(record, separators=(",", ":")).encode(), reader=fields[2])
        if regular_digest(inspector)[0] != self.controller_sha:
            raise ValueError("The physically copied WFP inspector differs")
        return {"read_only_admission_written": True, "controller_sha256": self.controller_sha}
