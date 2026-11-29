"""Real Chromium TLS validation and controlled private-broker outage diagnostics."""

from collections import deque
import time
from urllib.parse import urlsplit
import uuid

from profiles import create_identity, read_identity
from win_browser import Browser

TRANSPORT_ERRORS = frozenset({
    "net::ERR_PROXY_CONNECTION_FAILED", "net::ERR_NETWORK_ACCESS_DENIED",
    "net::ERR_CONNECTION_CLOSED", "net::ERR_CONNECTION_RESET",
    "net::ERR_NAME_NOT_RESOLVED", "net::ERR_TIMED_OUT",
})


def navigate(browser, session, url):
    return browser.client.call("Page.navigate", {"url": url}, session, timeout=60)


def run(native, sid, result):
    result.update({"passed": False, "production_cm_netstack_used": False,
                   "remote_account_proxy_used": False, "os_packet_containment": "not_verified",
                   "test_only_public_hosts": ["example.com", "expired.badssl.com"]})
    account = uuid.uuid4().hex
    directory = native.root / "state/profiles" / account
    create_identity(directory, account, native)
    launch = directory / "launch-tls"
    launch.mkdir()
    configuration = {"v": 1, "op": "configure", "account": account,
                     "name": "Controlled HTTPS diagnostic", "color": "#2E937E", "algorithm": 1,
                     "seed": read_identity(directory, account, native).hex(), "url": "https://example.com/",
                     "language": "en-US", "timezone": "UTC", "geo_latitude": None,
                     "geo_longitude": None, "geo_accuracy": None}
    browser = None
    try:
        result["stage"] = "native_https_launch"
        browser = Browser(native, sid, directory, launch, configuration, tls=True)
        target, session = browser.new_tab("https://example.com/")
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
            observations.append({"host": host, "status": response.get("status"),
                                 "security_state": response.get("securityState"), "tls_protocol": details.get("protocol"),
                                 "issuer": details.get("issuer"), "valid_from": details.get("validFrom"),
                                 "valid_to": details.get("validTo")})

        browser.client.event_handler = observe
        browser.client.call("Network.enable", session=session)
        browser.client.call("Network.setCacheDisabled", {"cacheDisabled": True}, session=session)
        result["stage"] = "valid_certificate"
        url = "https://example.com/?cm_gate=" + uuid.uuid4().hex
        positive = navigate(browser, session, url)
        if positive.get("errorText"):
            raise RuntimeError("Valid diagnostic HTTPS navigation was refused")
        browser.wait_document(session, url)
        page = browser.client.evaluate("({title:document.title,host:location.hostname,secure:isSecureContext,"
                                       "ready:document.readyState==='complete'})", session)
        if page != {"title": "Example Domain", "host": "example.com", "secure": True, "ready": True}:
            raise RuntimeError("Actual verified HTTPS document did not match")
        now = time.time()
        certificates = [row for row in observations if row["host"] == "example.com" and
                        row["security_state"] == "secure" and row["tls_protocol"] and
                        isinstance(row["valid_from"], (int, float)) and isinstance(row["valid_to"], (int, float)) and
                        row["valid_from"] <= now <= row["valid_to"]]
        if not certificates:
            raise RuntimeError("Chromium did not report a verified current TLS certificate")
        result["valid_https"] = {"page": page, "tls": certificates[-1], "window": browser.visible_window(target)}
        result["stage"] = "expired_certificate"
        negative = navigate(browser, session, "https://expired.badssl.com/")
        result["invalid_certificate_error"] = negative.get("errorText")
        if negative.get("errorText") != "net::ERR_CERT_DATE_INVALID":
            raise RuntimeError("Expired certificate did not produce its native certificate rejection")
        result["stage"] = "test_broker_pause"
        browser.broker.set_enabled(False)
        outage = navigate(browser, session, "https://example.com/?cm_gate=" + uuid.uuid4().hex)
        result["test_broker_pause_error"] = outage.get("errorText")
        if outage.get("errorText") not in TRANSPORT_ERRORS:
            raise RuntimeError("Paused test broker did not stop the navigation")
        result["stage"] = "test_broker_restore"
        browser.broker.set_enabled(True)
        restored_url = "https://example.com/?cm_gate=" + uuid.uuid4().hex
        restored = navigate(browser, session, restored_url)
        if restored.get("errorText"):
            raise RuntimeError("Restored test broker did not reconnect")
        browser.wait_document(session, restored_url)
        result["test_broker_restored"] = browser.client.evaluate("document.title==='Example Domain'", session)
        if result["test_broker_restored"] is not True:
            raise RuntimeError("Restored diagnostic HTTPS document did not complete")
        result["stage"] = "private_ipc_cut"
        browser.broker.close()
        interrupted = navigate(browser, session, "https://example.com/?cm_gate=" + uuid.uuid4().hex)
        result["private_ipc_cut_error"] = interrupted.get("errorText")
        if interrupted.get("errorText") not in TRANSPORT_ERRORS:
            raise RuntimeError("Cut private IPC did not stop the navigation")
        result["sandbox_processes"] = browser.sandbox_observation()
        result["passed"] = True
        result["stage"] = "complete"
    finally:
        if browser is not None:
            browser.close()
            result["browser"] = browser.report
            cleanup, broker = browser.report["cleanup"], browser.report["broker"]
            if (cleanup["exit_code"] != 0 or cleanup["forced"] or cleanup["remaining_job_processes"] != 0 or
                    not broker["stopped"] or broker["remaining_connections"] != 0 or broker["error_type"] is not None or
                    broker["dns_queries"] == 0 or broker["connects"] == 0):
                result["passed"] = False
                raise RuntimeError("Actual TLS browser or diagnostic broker did not cleanly drain")
