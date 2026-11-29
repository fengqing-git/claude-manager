"""Real Core HTTPS through the staged Rust CLI and authenticated controlled proxy."""

from collections import deque
import time
from urllib.parse import urlsplit
import uuid

from controlled_proxy import ControlledProxy
from profiles import create_identity, read_identity
from win_browser import Browser
from win_rust_broker import capture as capture_broker

TRANSPORT_ERRORS = frozenset({"net::ERR_PROXY_CONNECTION_FAILED", "net::ERR_NETWORK_ACCESS_DENIED",
    "net::ERR_CONNECTION_CLOSED", "net::ERR_CONNECTION_RESET", "net::ERR_NAME_NOT_RESOLVED", "net::ERR_TIMED_OUT"})


def navigate(browser, session, url):
    return browser.client.call("Page.navigate", {"url": url}, session, timeout=60)


def certificate_observer(browser, session):
    observations = deque(maxlen=32)
    def observe(event):
        parameters = event.get("params", {})
        if (event.get("method") != "Network.responseReceived" or event.get("sessionId") != session or
                parameters.get("type") != "Document"):
            return
        response = parameters.get("response", {})
        host = urlsplit(response.get("url", "")).hostname
        if host not in {"example.com", "expired.badssl.com"}:
            return
        details = response.get("securityDetails", {})
        observations.append({"url": response.get("url"), "host": host, "security_state": response.get("securityState"),
                             "tls_protocol": details.get("protocol"), "issuer": details.get("issuer"),
                             "valid_from": details.get("validFrom"), "valid_to": details.get("validTo")})
    browser.client.event_handler = observe
    browser.client.call("Network.enable", session=session)
    browser.client.call("Network.setCacheDisabled", {"cacheDisabled": True}, session=session)
    return observations


def verified_document(browser, target, session, observations):
    url = "https://example.com/?cm_rust_gate=" + uuid.uuid4().hex
    observations.clear()
    if navigate(browser, session, url).get("errorText"):
        raise RuntimeError("Actual Rust HTTPS navigation failed")
    browser.wait_document(session, url)
    page = browser.client.evaluate("({title:document.title,host:location.hostname,secure:isSecureContext,"
                                   "ready:document.readyState==='complete'})", session)
    if page != {"title": "Example Domain", "host": "example.com", "secure": True, "ready": True}:
        raise RuntimeError("The actual Rust HTTPS document did not complete")
    now = time.time()
    certificates = [row for row in observations if row["url"] == url and row["host"] == "example.com" and
                    row["security_state"] == "secure" and row["tls_protocol"] and
                    isinstance(row["valid_from"], (int, float)) and isinstance(row["valid_to"], (int, float)) and
                    row["valid_from"] <= now <= row["valid_to"]]
    if not certificates:
        raise RuntimeError("Native Chromium did not report a current verified certificate")
    return {"page": page, "tls": certificates[-1], "window": browser.visible_window(target)}


def close_browser(browser, rounds):
    try:
        browser.close()
    finally:
        rounds.append(dict(browser.report))
    cleanup, broker = browser.report["cleanup"], browser.report["broker"]
    if (cleanup["exit_code"] != 0 or cleanup["forced"] or cleanup["remaining_job_processes"] != 0 or
            broker["exit_code"] != 0 or broker["forced_cleanup"] or not broker["owned_job_clean"] or
            not broker["stopped"] or not broker["binary_identity_unchanged"] or not broker["configuration_unchanged"] or
            not broker["bridge"]["threads_stopped"] or broker["bridge"]["error_types"]):
        raise RuntimeError("The actual Core or staged Rust broker did not cleanly drain")


def run(native, sid, result):
    result.update({"kind": "real_windows_core_https_rust_controlled_proxy", "passed": False,
                   "production_cm_netstack_used": False, "production_netstack_lifecycle": False,
                   "remote_account_proxy_used": False, "os_packet_containment": "not_verified",
                   "claude_login": "not_run", "rounds": [], "test_only_public_hosts": ["example.com", "expired.badssl.com"]})
    before = capture_broker(native.root)
    result["broker_identity_before"] = before
    account = uuid.uuid4().hex
    directory = native.root / "state/profiles" / account
    create_identity(directory, account, native)
    configuration = {"v": 1, "op": "configure", "account": account,
                     "name": "Rust controlled HTTPS diagnostic", "color": "#2E937E", "algorithm": 1,
                     "seed": read_identity(directory, account, native).hex(), "url": "https://example.com/",
                     "language": "en-US", "timezone": "UTC", "geo_latitude": None,
                     "geo_longitude": None, "geo_accuracy": None}
    browser = None
    proxy = ControlledProxy()
    try:
        with proxy:
            first = directory / "launch-rust-tls-1"
            first.mkdir()
            result["stage"] = "actual_core_and_rust_launch"
            browser = Browser(native, sid, directory, first, configuration, rust_proxy=proxy)
            target, session = browser.new_tab("https://example.com/")
            observations = certificate_observer(browser, session)
            result["stage"] = "valid_native_certificate"
            result["valid_https"] = verified_document(browser, target, session, observations)
            result["stage"] = "expired_certificate"
            invalid = navigate(browser, session, "https://expired.badssl.com/")
            result["invalid_certificate_error"] = invalid.get("errorText")
            if invalid.get("errorText") != "net::ERR_CERT_DATE_INVALID":
                raise RuntimeError("Native Chromium did not reject the expired certificate")
            result["stage"] = "controlled_proxy_interruption"
            proxy.set_enabled(False)
            outage = navigate(browser, session, "https://example.com/?cm_rust_gate=" + uuid.uuid4().hex)
            result["proxy_outage_error"] = outage.get("errorText")
            if outage.get("errorText") not in TRANSPORT_ERRORS:
                raise RuntimeError("The controlled proxy interruption did not stop actual Core navigation")
            proxy.set_enabled(True)
            result["stage"] = "controlled_proxy_recovery"
            result["proxy_recovery"] = verified_document(browser, target, session, observations)
            result["stage"] = "private_core_ipc_cut"
            browser.broker.close()
            cut = navigate(browser, session, "https://example.com/?cm_rust_gate=" + uuid.uuid4().hex)
            result["private_ipc_cut_error"] = cut.get("errorText")
            if cut.get("errorText") not in TRANSPORT_ERRORS:
                raise RuntimeError("The cut private IPC did not stop actual Core navigation")
            result["sandbox_before_restart"] = browser.sandbox_observation()
            closed, browser = browser, None
            close_browser(closed, result["rounds"])
            second = directory / "launch-rust-tls-2"
            second.mkdir()
            result["stage"] = "same_account_ipc_recovery"
            browser = Browser(native, sid, directory, second, configuration, rust_proxy=proxy)
            target, session = browser.new_tab("https://example.com/")
            observations = certificate_observer(browser, session)
            result["ipc_recovery"] = verified_document(browser, target, session, observations)
            result["sandbox_after_restart"] = browser.sandbox_observation()
            closed, browser = browser, None
            close_browser(closed, result["rounds"])
        result["controlled_proxy"] = dict(proxy.report)
        result["broker_identity_after"] = capture_broker(native.root)
        if (before != result["broker_identity_after"] or proxy.report["remaining_streams"] != 0 or
                proxy.report["dns_queries"] <= 0 or proxy.report["tcp_443_streams"] <= 0 or
                len(result["rounds"]) != 2 or any(r["production_cm_netstack_used"] is not True for r in result["rounds"])):
            raise RuntimeError("The actual Rust HTTPS diagnostic did not retain its identities or traffic evidence")
        result.update({"passed": True, "stage": "complete", "production_cm_netstack_used": True})
    finally:
        try:
            if browser is not None:
                close_browser(browser, result["rounds"])
        finally:
            result["controlled_proxy"] = dict(proxy.report)
