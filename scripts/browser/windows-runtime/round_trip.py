"""Real web fingerprints, isolated storage, native tabs and sandbox observations."""

import json
from pathlib import Path

from checks import ProbeMismatch, summarize_probe
from site_storage import storage_expression, validate_storage
from win_browser import Browser


def run(native, sid, directory, configuration, origin, phase, previous, receipt):
    launch = directory / ("launch-" + str(phase))
    launch.mkdir()
    receipt.update({"completed": False, "phase": phase, "stage": "native_launch"})
    browser = None
    try:
        browser = Browser(native, sid, directory, launch, configuration,
                          port=int(origin.rsplit(":", 1)[1]))
        receipt["stage"] = "primary_navigation"
        url = configuration["url"]
        _, session = browser.new_tab(url)
        browser.wait_document(session, url)
        receipt["version"] = browser.start()
        receipt["stage"] = "profile_storage"
        account = configuration["account"]
        current = browser.client.evaluate("({storage:localStorage.getItem('cm_gate'),cookie:document.cookie})", session)
        expected = None if phase == 1 else account
        if current.get("storage") != expected or (phase == 1 and "cm_gate=" in current.get("cookie", "")):
            raise RuntimeError("Profile data was shared or not preserved")
        if phase == 2 and "cm_gate=" + account not in current.get("cookie", "").split("; "):
            raise RuntimeError("Diagnostic persistent cookie was not preserved")
        browser.client.evaluate("localStorage.setItem('cm_gate'," + json.dumps(account) + ");"
                                "document.cookie='cm_gate=" + account + "; Max-Age=3600; SameSite=Strict; Path=/';true", session)
        receipt["site_storage"] = browser.client.evaluate(storage_expression(account, phase), session, timeout=30)
        validate_storage(receipt["site_storage"], account, phase)
        second_url = origin + "/gate/" + account + "/tab"
        second, second_session = browser.new_tab(second_url)
        browser.wait_document(second_session, second_url)
        targets = browser.client.call("Target.getTargets")["targetInfos"]
        tabs = [row for row in targets if row.get("type") == "page" and
                row.get("url", "").startswith(origin + "/gate/" + account)]
        if len(tabs) < 2:
            raise RuntimeError("Native Chromium did not retain its account tabs")
        receipt["window"] = browser.visible_window(second)
        receipt["native_tab_count"] = len(tabs)
        receipt["stage"] = "five_native_realms"
        common = native.root / "common"
        expression = (common / "probe.js").read_text().replace(
            "__CM_SAMPLE_SOURCE__", (common / "sample.js").read_text().strip())
        try:
            probe = summarize_probe(browser.client.evaluate(expression, session, timeout=70))
        except ProbeMismatch as error:
            receipt["fingerprint_mismatch"] = error.summary
            raise
        receipt["fingerprint"] = probe
        if previous is not None and previous != probe:
            raise RuntimeError("Native account fingerprint changed after restart")
        receipt["stage"] = "native_sandbox_tokens"
        receipt["processes"] = browser.sandbox_observation()
        receipt.update({"completed": True, "stage": "complete", "cookie_storage_preserved": phase == 2,
                        "new_profile_started_empty": phase == 1})
        return probe
    finally:
        try:
            if browser is not None:
                browser.close()
                receipt["browser"] = browser.report
        finally:
            with (launch / "result.json").open("x") as stream:
                json.dump(receipt, stream, indent=2)
