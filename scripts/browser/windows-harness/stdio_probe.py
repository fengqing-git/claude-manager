"""Real Windows Rust CLI frames over an owned private NPFS-to-stdio relay."""

from __future__ import annotations

import base64
import hashlib
import json
import struct
import subprocess
import time
import uuid
import traceback
from pathlib import Path

from harness_context import architecture, budget, digest, ordinary, owned, read_json, record
from harness_environment import child_environment
from harness_run import build_job, resources, verify_inputs
from mock_socks import MockSocks
from private_config import create as create_config
from stdio_bridge import StdioBridge
from source_unpack import allowed_source, safe_name
from win_api import WinApi
from win_file import acl_digest


def call(endpoint, identifier, operation, **fields):
    payload = json.dumps({"v": 1, "id": identifier, "op": operation, **fields}, separators=(",", ":")).encode()
    endpoint.write_all(struct.pack(">I", len(payload)), 5)
    endpoint.write_all(payload, 5)
    length = struct.unpack(">I", endpoint.read_exact(4, 10))[0]
    if not 0 < length <= 65536:
        raise ValueError("Bounded real Rust response required")
    response = json.loads(endpoint.read_exact(length, 10))
    if response.get("v") != 1 or response.get("id") != identifier:
        raise ValueError("Actual Rust response identity differs")
    return response


def observe(path):
    return {"sha256": digest(path), "acl_sha256": acl_digest(path), "bytes": path.stat().st_size,
            "links": path.stat().st_nlink}


def source_identity(root):
    rows = []
    for row in read_json(root / "payload-manifest.json")["files"]:
        if row["role"] != "source":
            continue
        if not safe_name(row["path"]) or not allowed_source(row["path"]):
            raise ValueError("Source identity escaped the strict allowlist")
        path = root / "source" / row["path"]
        ordinary(path)
        current = observe(path)
        if current["sha256"] != row["sha256"] or current["bytes"] != row["bytes"] or current["links"] != 1:
            raise ValueError("Actual harness source bytes changed")
        rows.append({"path": row["path"], **current})
    if not 1 <= len(rows) <= 4096:
        raise ValueError("Bounded source identity required")
    return {"file_count": len(rows), "bytes_and_acl_sha256": hashlib.sha256(
        json.dumps(rows, sort_keys=True, separators=(",", ":")).encode()).hexdigest()}


def case(root, mock, extended, result):
    api = WinApi()
    directory = root / "state" / ("stdio-" + uuid.uuid4().hex)
    directory.mkdir()
    config = directory / "config.json"
    value = {"schema_version": 1, "account_id": uuid.uuid4().hex,
             "proxy": {"address": "127.0.0.1:" + str(mock.port), "username": mock.username, "password": mock.password},
             "dns_resolvers": ["8.8.8.8"]}
    create_config(config, value)
    result["config_before"] = observe(config)
    result["passed"] = False
    server, client = api.local_pair(api.current_sid(), True)
    process, bridge = None, None
    expected_frames = 1
    try:
        with (directory / "stderr.log").open("xb") as stderr:
            process = subprocess.Popen([str(root / "tools/harness-job.exe"), "--harness-stdio", str(config)],
                                       cwd=root / "source/spikes/browser", env=child_environment(root), bufsize=0,
                                       stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=stderr,
                                       creationflags=subprocess.CREATE_NEW_PROCESS_GROUP | 0x08000000)
            result["owned_wrapper_pid"] = process.pid
            bridge = StdioBridge(server, process).start()
            if not extended:
                response = call(client, 1, "connect", connection=1, ip="127.0.0.1", port=443)
                if response != {"v": 1, "id": 1, "ok": False, "error": "rejected"}:
                    raise ValueError("Real Rust CLI did not reject the loopback destination")
                result["loopback_destination_error"] = "rejected"
            else:
                response = call(client, 1, "resolve", host="example.com")
                if response != {"v": 1, "id": 1, "ok": True, "addresses": ["1.1.1.1"]}:
                    raise ValueError("Real authenticated-proxy DNS response differs")
                if call(client, 2, "connect", connection=1, ip="1.1.1.1", port=443) != {"v": 1, "id": 2, "ok": True}:
                    raise ValueError("Real authenticated-proxy CONNECT failed")
                nonce = b"\x00\xffgate\x80\x01"
                if call(client, 3, "write", connection=1, data=base64.b64encode(nonce).decode()).get("count") != len(nonce):
                    raise ValueError("Real Rust CLI write was incomplete")
                received, identifier = bytearray(), 4
                while len(received) < len(nonce):
                    response = call(client, identifier, "read", connection=1, limit=len(nonce) - len(received))
                    block = base64.b64decode(response.get("data", ""), validate=True)
                    if not response.get("ok") or not 0 < len(block) <= len(nonce) - len(received):
                        raise ValueError("Real Rust CLI binary read was incomplete")
                    received.extend(block)
                    identifier += 1
                if received != nonce:
                    raise ValueError("Real Rust CLI binary read differs")
                if call(client, identifier, "close", connection=1) != {"v": 1, "id": identifier, "ok": True}:
                    raise ValueError("Real Rust CLI close failed")
                expected_frames = identifier
                result["dns_connect_write_read_close"] = True
            client.close()
            process.wait(timeout=15)
            bridge.close()
            if process.returncode != 0:
                raise RuntimeError("Real Rust CLI did not exit normally on private EOF")
            if bridge.report["requests"] != expected_frames or bridge.report["responses"] != expected_frames:
                raise RuntimeError("Actual relay request and response counts differ")
        stderr_text = (directory / "stderr.log").read_text(errors="replace")
        if "cm_rust_owned_job primary_exit=0 remaining=0 forced=0" not in stderr_text:
            raise RuntimeError("Actual private CLI job did not drain")
        result.update({"passed": True, "exit_code": 0, "eof_exit_normal": True, "owned_job_clean": True,
                       "bridge": bridge.report})
    finally:
        client.close()
        server.close()
        if process is not None and process.poll() is None:
            process.kill()
            process.wait(timeout=10)
            result["forced_cleanup"] = True
        if bridge is not None:
            bridge.close()
        result["config_after"] = observe(config)
        if result["config_before"] != result["config_after"]:
            result["passed"] = False
            raise RuntimeError("Diagnostic config bytes or ACL changed")


def main():
    root, guard = owned()
    result = {"kind": "real_windows_rust_cli_private_stdio", "passed": False, "cases": [],
              "architecture": architecture(), "core_runtime_gate": "not_run", "os_wfp": "not_run",
              "claude_login": "not_run", "external_network_used": False, "credentials_logged": False}
    try:
        result["space_before"] = budget(guard, root)
        result["versions"] = verify_inputs(root)["versions"]
        result["resources_before"] = resources()
        if not result["resources_before"]["available"]:
            raise RuntimeError("No resource margin for the owned CLI fixture")
        build_job(root, child_environment(root))
        binary = root / "target/x86_64-pc-windows-msvc/debug/cm-browser-gate-harness.exe"
        result["binary_before"] = observe(binary)
        result["source_before"] = source_identity(root)
        result["payload_identity_before"] = observe(root / "payload-manifest.json")
        result["payload_manifest_before"] = digest(root / "payload-manifest.json")
        with MockSocks() as mock:
            for extended in (False, True):
                receipt = {"kind": "authenticated_socks_round_trip" if extended else "rejected_loopback_and_eof"}
                result["cases"].append(receipt)
                case(root, mock, extended, receipt)
            deadline = time.monotonic() + 5
            while mock.report["active_connections"] and time.monotonic() < deadline:
                time.sleep(0.02)
            if (mock.report["authenticated"] != 2 or mock.report["dns_queries"] != 1 or
                    mock.report["echo_connections"] != 1 or mock.report["active_connections"] or mock.report["error_types"]):
                raise RuntimeError("Owned loopback SOCKS fixture did not complete and drain")
            result["mock_proxy"] = dict(mock.report)
        result["binary_after"] = observe(binary)
        result["source_after"] = source_identity(root)
        result["payload_identity_after"] = observe(root / "payload-manifest.json")
        result["payload_manifest_after"] = digest(root / "payload-manifest.json")
        if any(result[name + "_before"] != result[name + "_after"]
               for name in ("binary", "source", "payload_identity", "payload_manifest")):
            raise RuntimeError("Rust source or binary identity changed")
        result.update({"passed": True, "space_after": guard()})
        return 0
    except Exception as error:
        result["error"] = {"type": type(error).__name__, "errno": getattr(error, "errno", None),
                           "winerror": getattr(error, "winerror", None),
                           "frames": [{"file": Path(frame.filename).name, "function": frame.name, "line": frame.lineno}
                                      for frame in traceback.extract_tb(error.__traceback__)]}
        return 1
    finally:
        print(str(record(root, "stdio-probe", result)), flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
