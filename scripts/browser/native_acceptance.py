#!/usr/bin/env python3
"""Serve temporary acceptance fixtures; never launch Chromium or touch real accounts.

Start this runner, then separately run the ignored Rust test with the printed
BROWSER_NATIVE_ACCEPTANCE_CONFIG path. A successful Rust run closes the fixture.
All output, including failed observations, remains in the new private directory.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "gate"))
sys.path.insert(0, str(HERE / "windows-runtime/canary"))

from native_acceptance_fixture import AcceptanceFixture


def expressions(canary):
    sample = (HERE / "gate/sample.js").read_text()
    probe = (HERE / "gate/probe.js").read_text().replace("__CM_SAMPLE_SOURCE__", sample.strip())
    probe = probe[:probe.index("  await navigator.serviceWorker.register")] + "  return {main, frame, worker, shared};\n})()"
    site = (HERE / "gate/site_storage.js").read_text().replace("__CM_STORAGE_OWNER__", "__OWNER__").replace(
        "__CM_STORAGE_EXPECTED__", "__EXPECTED__")
    storage = """(async () => {
      const owner = __OWNER__, expected = __EXPECTED__;
      const read = () => ({local_storage:localStorage.getItem('cm_native_owner'),
        cookie:document.cookie.split('; ').find(v=>v.startsWith('cm_native_owner='))?.slice(16) ?? null});
      const before=read();
      if(before.cookie!==expected || before.local_storage!==expected)
        return {before,after:null,site_storage:null};
      localStorage.setItem('cm_native_owner',owner);
      document.cookie='cm_native_owner='+owner+'; Max-Age=3600; SameSite=Strict; Path=/';
      const site_storage=await """ + site + ";return {before,after:read(),site_storage};})()"
    turn = (HERE / "windows-runtime/canary/turn_probe.js").read_text().replace(
        "__CM_TURN_CONFIGURATION__", json.dumps(canary, separators=(",", ":")))
    return {"probe_expression": probe, "storage_expression": storage, "turn_expression": turn}


def create_output(path):
    path = path.parent.resolve(strict=True) / path.name
    if path.exists() or path.is_symlink() or path.name in {"", ".", ".."}:
        raise ValueError("A new dedicated output directory is required")
    path.mkdir(mode=0o700)
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--launcher", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--packet-capture-gate", action="store_true",
                        help="Pause the first network checks until a separately authorized packet capture starts")
    arguments = parser.parse_args()
    if sys.platform != "darwin" or not 60 <= arguments.timeout <= 7200:
        raise ValueError("A bounded native macOS acceptance session is required")
    os.umask(0o077)
    output = create_output(arguments.output)
    (output / ".cm-native-acceptance.json").write_text('{"owner":"claude-manager/native-acceptance-v1"}\n')
    fixture = AcceptanceFixture(output)
    try:
        fixture.start()
        canary = output / "native-write-canary.txt"
        canary.write_text("This dedicated existing file is only a sandbox-policy query target.\n")
        config = {"version": 1, "bundle": str(arguments.bundle.resolve(strict=True)),
                  "launcher": str(arguments.launcher.resolve(strict=True)), "output": str(output),
                  "control": str(fixture.control), "origin": fixture.origin,
                  "local_origin": fixture.local_origin,
                  "proxy_port": fixture.proxy.port, "username": fixture.proxy.username.decode(),
                  "password": fixture.proxy.password.decode(), "canary": str(canary),
                  "packet_capture_gate": arguments.packet_capture_gate,
                  **expressions(fixture.canary.configuration())}
        configuration = output / "private-config.json"
        configuration.write_text(json.dumps(config, indent=2))
        source = {name: hashlib.sha256((HERE / name).read_bytes()).hexdigest() for name in
                  ("native_acceptance.py", "native_acceptance_fixture.py", "native_acceptance_proxy.py", "native_acceptance_evidence.py",
                   "native_packet_capture.py", "native_packet_capture_root.py",
                   "gate/probe.js", "gate/sample.js", "gate/site_storage.js", "gate/controlled_proxy.py")}
        fixture.evidence.save("fixture-sources.json", source)
        print(json.dumps({"configuration": str(configuration), "output": str(output),
                          "rust_test": "native_account_acceptance", "core_launched": False,
                          "proxy_routing": "dedicated_endpoints_provisioned_by_test"}), flush=True)
        if not fixture.finished.wait(arguments.timeout):
            raise TimeoutError("The Rust acceptance test did not finish; evidence is retained")
    finally:
        fixture.close()


if __name__ == "__main__":
    main()
