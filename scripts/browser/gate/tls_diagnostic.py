#!/usr/bin/env python3
"""Opt-in real Chromium TLS through Rust and an explicitly controlled SOCKS fixture."""

from __future__ import annotations

import argparse
from collections import deque
import hashlib
import json
import os
import sys
import time
from urllib.parse import urlsplit
import uuid

from browser import Browser
from controlled_proxy import ControlledProxy
from core_diagnostic import CORE
from native_baseline import HERE, ROOT, build_observers, observe_window
from rust_broker import RustBroker
from runtime_identity import capture_runtime_identity
from space_guard import SpacePolicy, require_space

HARNESS = ROOT / "target/browser-gate-harness/debug/cm-browser-gate-harness"
TRANSPORT_ERRORS = frozenset({
    "net::ERR_PROXY_CONNECTION_FAILED", "net::ERR_NETWORK_ACCESS_DENIED",
    "net::ERR_CONNECTION_CLOSED", "net::ERR_CONNECTION_RESET",
    "net::ERR_NAME_NOT_RESOLVED", "net::ERR_TIMED_OUT",
})


def navigate(browser, session, url):
    return browser.client.call("Page.navigate", {"url": url}, session=session, timeout=60)


def run_probe(run, result):
    launcher, observer = build_observers(run)
    profile = run / "profile"
    profile.mkdir(mode=0o700)
    account = uuid.uuid4().hex
    configuration = {"v": 1, "op": "configure", "account": account,
                     "name": "Controlled HTTPS diagnostic", "color": "#2E937E",
                     "algorithm": 1, "seed": os.urandom(32).hex(), "url": "https://example.com/",
                     "language": "en-US", "timezone": "UTC", "geo_latitude": None,
                     "geo_longitude": None, "geo_accuracy": None}
    proxy = ControlledProxy()
    result["controlled_proxy"] = proxy.report
    with proxy:
        broker = RustBroker(HARNESS, run, account, proxy)
        result["rust_broker"] = broker.report
        with broker:
            browser = Browser(CORE, launcher, profile, run, configuration=configuration,
                              network_endpoint=broker.client)
            try:
                target, session = browser.new_tab("https://example.com/")
                observations = deque(maxlen=32)

                def observe(event):
                    parameters = event.get("params", {})
                    if (event.get("method") != "Network.responseReceived" or
                            event.get("sessionId") != session or parameters.get("type") != "Document"):
                        return
                    response = parameters.get("response", {})
                    host = urlsplit(response.get("url", "")).hostname
                    if host not in {"example.com", "expired.badssl.com"}:
                        return
                    details = response.get("securityDetails", {})
                    observations.append({"host": host, "status": response.get("status"),
                                         "security_state": response.get("securityState"),
                                         "tls_protocol": details.get("protocol"),
                                         "issuer": details.get("issuer"),
                                         "valid_from": details.get("validFrom"),
                                         "valid_to": details.get("validTo")})

                browser.client.event_handler = observe
                browser.client.call("Network.enable", session=session)
                browser.client.call("Network.setCacheDisabled", {"cacheDisabled": True}, session=session)
                positive_url = "https://example.com/?cm_gate=" + uuid.uuid4().hex
                response = navigate(browser, session, positive_url)
                if response.get("errorText"):
                    raise RuntimeError("Valid HTTPS navigation was refused: " + response["errorText"])
                browser.wait_document(session, positive_url)
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline:
                    page = browser.client.evaluate(
                        "({title: document.title, host: location.hostname, secure: isSecureContext, "
                        "ready: document.readyState === 'complete'})", session)
                    if page == {"title": "Example Domain", "host": "example.com", "secure": True, "ready": True}:
                        break
                    time.sleep(0.05)
                else:
                    raise RuntimeError("Real HTTPS document did not complete")
                certificates = [row for row in observations if row["host"] == "example.com"]
                now = time.time()
                if not certificates or not any(
                        row["security_state"] == "secure" and row["tls_protocol"] and
                        isinstance(row["valid_from"], (int, float)) and
                        isinstance(row["valid_to"], (int, float)) and
                        row["valid_from"] <= now <= row["valid_to"] for row in certificates):
                    raise RuntimeError("Chromium did not report a verified valid TLS document")
                result["valid_https"] = {"page": page, "tls": certificates[-1],
                                         "window": observe_window(browser, observer, target)}
                negative = navigate(browser, session, "https://expired.badssl.com/")
                result["invalid_certificate_error"] = negative.get("errorText")
                if negative.get("errorText") != "net::ERR_CERT_DATE_INVALID":
                    raise RuntimeError("The expired certificate was not rejected with its native error")
                proxy.set_enabled(False)
                outage = navigate(browser, session, "https://example.com/?cm_gate=" + uuid.uuid4().hex)
                result["proxy_outage_error"] = outage.get("errorText")
                if outage.get("errorText") not in TRANSPORT_ERRORS:
                    raise RuntimeError("Controlled proxy outage did not stop navigation")
                proxy.set_enabled(True)
                recovery_url = "https://example.com/?cm_gate=" + uuid.uuid4().hex
                recovery = navigate(browser, session, recovery_url)
                if recovery.get("errorText"):
                    raise RuntimeError("Controlled proxy recovery did not reconnect")
                browser.wait_document(session, recovery_url)
                result["proxy_restored"] = browser.client.evaluate("document.title === 'Example Domain'", session)
                broker.interrupt_for_test()
                interrupted = navigate(browser, session, "https://example.com/?cm_gate=" + uuid.uuid4().hex)
                result["ipc_interruption_error"] = interrupted.get("errorText")
                if interrupted.get("errorText") not in TRANSPORT_ERRORS:
                    raise RuntimeError("Private IPC interruption did not stop navigation")
                processes = browser.sandbox_observation()
                roles = {row["role"].lower() for row in processes if row["sandbox_check"] == 1}
                if not {"renderer", "gpu"} <= roles:
                    raise RuntimeError("Native renderer/GPU sandbox was not observed")
                result["sandbox_processes"] = processes
            finally:
                browser.close()
                result["browser_cleanup"] = {
                    "exit_code": browser.process.returncode, "forced": browser.forced_cleanup,
                    "remaining_observed_pids": browser.remaining,
                    "missing_preexisting_chrome_pids": browser.missing_preexisting,
                    "missing_preexisting_details": [
                        {"pid": pid, "started": browser.tracker.before[pid][1],
                         "executable": browser.tracker.before[pid][2]}
                        for pid in browser.missing_preexisting],
                    "natural_helper_drain_seconds": browser.tracker.drain_seconds,
                }
        result["rust_broker"] = dict(broker.report)
    result["controlled_proxy"] = dict(proxy.report)
    clean = result["browser_cleanup"]
    result["diagnostic_passed"] = (
        result.get("proxy_restored") is True and clean["exit_code"] == 0 and not clean["forced"] and
        not clean["remaining_observed_pids"] and not clean["missing_preexisting_chrome_pids"] and
        broker.report["interrupted_for_test"] and broker.report["exit_code"] == -15 and
        not broker.report["forced_cleanup"] and proxy.report["remaining_streams"] == 0 and
        proxy.report["dns_queries"] > 0 and proxy.report["tcp_443_streams"] > 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--acknowledge-external-diagnostic-only", action="store_true")
    args = parser.parse_args()
    if not args.acknowledge_external_diagnostic_only:
        raise SystemExit("Explicitly acknowledge public HTTPS/DoH diagnostics; this is not product admission")
    if sys.platform != "darwin" or not CORE.is_file() or not HARNESS.is_file():
        raise SystemExit("Build both the actual Mac gate Chromium and standalone Rust harness first")
    os.umask(0o077)
    require_space(ROOT / "target/browser-engine", SpacePolicy())
    run = ROOT / "target/browser-engine/tls-diagnostic" / uuid.uuid4().hex
    run.mkdir(parents=True, mode=0o700)
    result = {"kind": "real_core_tls_controlled_socks_doh_diagnostic", "diagnostic_passed": False,
              "product_runtime_gate": "not_passed", "os_network_enforcement": "not_verified",
              "remote_account_proxy": "not_used", "production_cm_netstack_lifecycle": "not_used",
              "claude_login": "not_run", "errors": [],
              "source_sha256": {path.name: hashlib.sha256(path.read_bytes()).hexdigest()
                                for path in HERE.iterdir() if path.suffix in {".py", ".c", ".swift"}},
              "binary_sha256": {"core": hashlib.sha256(CORE.read_bytes()).hexdigest(),
                                "harness": hashlib.sha256(HARNESS.read_bytes()).hexdigest()}}
    print(json.dumps({"run": str(run)}), flush=True)
    try:
        result["runtime_identity_before"] = capture_runtime_identity(CORE)
        run_probe(run, result)
    except Exception as error:
        result["diagnostic_passed"] = False
        result["errors"].append({"type": type(error).__name__, "message": str(error)[:200]})
    finally:
        if "runtime_identity_before" in result:
            try:
                result["runtime_identity_after"] = capture_runtime_identity(CORE)
                if result["runtime_identity_before"] != result["runtime_identity_after"]:
                    raise RuntimeError("Native runtime changed during the diagnostic")
            except Exception as error:
                result["diagnostic_passed"] = False
                result["errors"].append({"type": type(error).__name__, "message": str(error)[:200]})
        (run / "summary.json").write_text(json.dumps(result, indent=2))
    print(json.dumps({"summary": str(run / "summary.json"), "diagnostic_passed": result["diagnostic_passed"],
                      "product_runtime_gate": "not_passed"}), flush=True)
    return 0 if result["diagnostic_passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
