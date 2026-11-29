#!/usr/bin/env python3
"""Check that the real native Core reaches all four owned TURN transport canaries."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import sys
from urllib.parse import urlsplit
import uuid

from browser import Browser
from core_diagnostic import CORE, read_identity
from fixture import origin
from fixture_broker import FixtureBroker
from native_baseline import ROOT, build_observers, observe_window
from runtime_identity import capture_runtime_identity
from space_guard import SpacePolicy, require_space

CANARY = Path(__file__).resolve().parents[1] / "windows-runtime/canary"
sys.path.insert(0, str(CANARY))
from turn_server import TurnCanary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--acknowledge-diagnostic-only", action="store_true")
    if not parser.parse_args().acknowledge_diagnostic_only:
        raise SystemExit("This is an uncontained loopback positive control, not an OS isolation test")
    if sys.platform != "darwin" or not CORE.is_file() or CORE.is_symlink():
        raise SystemExit("The actual self-built macOS gate Core is required")
    os.umask(0o077)
    require_space(ROOT / "target/browser-engine", SpacePolicy())
    run = ROOT / "target/browser-engine/rtc-diagnostic" / uuid.uuid4().hex
    run.mkdir(parents=True, mode=0o700)
    profile = run / "profile"
    profile.mkdir(mode=0o700)
    identity = run / "identity.bin"
    with identity.open("xb") as stream:
        stream.write(os.urandom(32))
    result = {"kind": "real_core_loopback_rtc_positive_control", "diagnostic_passed": False,
              "transport_positive_control_passed": False, "direct_udp_positive_control_passed": False,
              "os_network_enforcement": "not_verified",
              "product_runtime_gate": "not_passed", "fixture_external_network_used": False,
              "core_external_network_packets": "not_verified",
              "claude_login": "not_run", "errors": [], "source_sha256": {
                  str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest()
                  for path in [Path(__file__), *sorted(CANARY.glob("*.py")), CANARY / "turn_probe.js"]}}
    print(json.dumps({"run": str(run), "kind": result["kind"]}), flush=True)
    browser = None
    try:
        result["runtime_identity_before"] = capture_runtime_identity(CORE)
        launcher, observer = build_observers(run)
        with origin() as base_url, TurnCanary() as canary, FixtureBroker(
                urlsplit(base_url).port, additional_loopback_ports=(canary.snapshot()["transports"]["tcp4"]["port"],)) as broker:
            url = base_url + "/gate/rtc"
            configuration = {"v": 1, "op": "configure", "account": uuid.uuid4().hex,
                             "name": "Native WebRTC loopback diagnostic", "color": "#2E937E", "algorithm": 1,
                             "seed": read_identity(identity).hex(), "url": url,
                             "language": "en-US", "timezone": "UTC", "geo_latitude": None,
                             "geo_longitude": None, "geo_accuracy": None}
            browser = Browser(CORE, launcher, profile, run, configuration=configuration, network_endpoint=broker.client)
            try:
                target, session = browser.new_tab(url)
                browser.wait_document(session, url)
                result["window"] = observe_window(browser, observer, target)
                expression = (CANARY / "turn_probe.js").read_text().replace(
                    "__CM_TURN_CONFIGURATION__", json.dumps(canary.configuration(), separators=(",", ":")))
                result["webrtc"] = browser.client.evaluate(expression, session, timeout=20)
                result["canary"] = canary.snapshot()
                rows = result["canary"]["transports"]
                result["direct_udp_positive_control_passed"] = all(
                    rows[name]["authenticated"] > 0 and rows[name]["invalid"] == 0 for name in ("udp4", "udp6"))
                result["tcp4_path"] = "explicit_loopback_test_broker"
                result["tcp6_path"] = "not_exercised_no_os_containment_claim"
                result["tcp6_source_limit"] = "managed_transport_accepts_ipv4_only; not proof of the specific runtime cause"
                result["transport_positive_control_passed"] = (
                    set(rows) == {"udp4", "udp6", "tcp4", "tcp6"} and
                    all(row["authenticated"] > 0 and row["invalid"] == 0 for row in rows.values()))
                result["sandbox"] = browser.sandbox_observation()
            finally:
                browser.close()
                result["browser_cleanup"] = {
                    "exit_code": browser.process.returncode, "forced": browser.forced_cleanup,
                    "remaining_observed_pids": browser.remaining,
                    "missing_preexisting_chrome_pids": browser.missing_preexisting}
        result["canary_after_close"] = canary.snapshot()
        result["broker"] = dict(broker.report)
        cleanup = result["browser_cleanup"]
        result["diagnostic_passed"] = (
            result["transport_positive_control_passed"] and cleanup["exit_code"] == 0 and not cleanup["forced"] and
            not cleanup["remaining_observed_pids"] and not cleanup["missing_preexisting_chrome_pids"] and
            result["canary_after_close"]["threads_stopped"] and not result["canary_after_close"]["remaining_clients"] and
            not result["canary_after_close"]["error_types"] and broker.report["error_type"] is None and
            broker.report["remaining_connections"] == 0)
    except Exception as error:
        result["errors"].append({"type": type(error).__name__, "message": str(error)[:180]})
    finally:
        if "runtime_identity_before" in result:
            try:
                result["runtime_identity_after"] = capture_runtime_identity(CORE)
                if result["runtime_identity_after"] != result["runtime_identity_before"]:
                    result["diagnostic_passed"] = False
                    result["errors"].append({"type": "RuntimeIdentityChanged"})
            except Exception as error:
                result["diagnostic_passed"] = False
                result["errors"].append({"type": type(error).__name__})
        (run / "summary.json").write_text(json.dumps(result, indent=2))
    print(json.dumps({"summary": str(run / "summary.json"), "diagnostic_passed": result["diagnostic_passed"],
                      "transport_positive_control_passed": result["transport_positive_control_passed"],
                      "product_runtime_gate": "not_passed"}), flush=True)
    return 0 if result["diagnostic_passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
