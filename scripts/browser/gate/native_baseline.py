#!/usr/bin/env python3
"""Run an isolated stock-Chrome diagnostic, never the product acceptance gate."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import subprocess
import sys
import uuid

from browser import Browser
from checks import ProbeMismatch, aggregate_digest, history_urls, summarize_probe
from fixture import origin
from site_storage import storage_expression, validate_storage

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from space_guard import SpacePolicy, require_space

CHROME_APP = Path("/Applications/Google Chrome.app")
CHROME = CHROME_APP / "Contents/MacOS/Google Chrome"


def checked_command(arguments, log, timeout=60):
    with log.open("xb") as output:
        result = subprocess.run(arguments, stdout=output, stderr=subprocess.STDOUT, timeout=timeout)
    if result.returncode:
        raise RuntimeError("Dedicated diagnostic command failed; see its local log")


def build_observers(run):
    launcher = run / "private-pipe-launcher"
    observer = run / "observe-windows"
    checked_command(["/usr/bin/xcrun", "clang", "-std=c11", "-Wall", "-Wextra", "-Werror",
                     str(HERE / "pipe_launcher.c"), "-o", str(launcher)],
                    run / "launcher-build.log")
    checked_command(["/usr/bin/xcrun", "swiftc", str(HERE / "observe_windows.swift"),
                     "-module-cache-path", str(run / "swift-module-cache"), "-o", str(observer)],
                    run / "observer-build.log")
    return launcher, observer


def observe_window(browser, observer, target):
    result = browser.client.call("Browser.getWindowForTarget", {"targetId": target})
    if result["bounds"].get("windowState") == "minimized":
        raise RuntimeError("Diagnostic browser window is minimized")
    processes = browser.client.call("SystemInfo.getProcessInfo")["processInfo"]
    browser_pids = [str(row["id"]) for row in processes if row["type"] == "browser"]
    if len(browser_pids) != 1:
        raise RuntimeError("Dedicated browser PID could not be determined")
    window = subprocess.run([str(observer), *browser_pids],
                            capture_output=True, text=True, timeout=5, check=True)
    windows = json.loads(window.stdout)
    visible = [row for row in windows if row["layer"] == 0 and
               row["bounds"].get("Width", 0) > 100 and row["bounds"].get("Height", 0) > 100]
    if not visible:
        raise RuntimeError("No visible native diagnostic window was observed")
    return {"devtools_window_id": result["windowId"], "native_windows": visible}


def round_trip(profile, run, launcher, observer, base_url, account, phase, previous,
               browser_factory=None):
    launch = run / ("launch-" + str(phase))
    launch.mkdir(mode=0o700)
    browser = (Browser(CHROME, launcher, profile, launch) if browser_factory is None
               else browser_factory(profile, launch))
    observation = {"completed": False, "stage": "primary_navigation"}
    try:
        primary_url = base_url + "/gate/" + account + "/" + str(phase)
        target, session = browser.new_tab(primary_url)
        browser.wait_document(session, primary_url)
        observation["stage"] = "profile_storage"
        current = browser.client.evaluate(
            "({storage: localStorage.getItem('cm_gate'), cookie: document.cookie})", session)
        expected = None if phase == 1 else account
        if current["storage"] != expected or (phase == 1 and "cm_gate=" in current["cookie"]):
            raise RuntimeError("Profile data was shared or not preserved")
        if phase == 2 and "cm_gate=" + account not in current["cookie"].split("; "):
            raise RuntimeError("Persistent diagnostic cookie was not preserved")
        browser.client.evaluate(
            "localStorage.setItem('cm_gate', " + json.dumps(account) + "); "
            "document.cookie='cm_gate=" + account + "; Max-Age=3600; SameSite=Strict; Path=/'; true",
            session,
        )
        observation["site_storage"] = browser.client.evaluate(
            storage_expression(account, phase), session, timeout=30)
        validate_storage(observation["site_storage"], account, phase)
        second_url = base_url + "/gate/" + account + "/tab"
        second, second_session = browser.new_tab(second_url)
        browser.wait_document(second_session, second_url)
        observation["stage"] = "native_window_and_probe"
        targets = browser.client.call("Target.getTargets")["targetInfos"]
        own_tabs = [row for row in targets if row["type"] == "page" and
                    row["url"].startswith(base_url + "/gate/" + account)]
        if len(own_tabs) < 2:
            raise RuntimeError("Native browser did not retain both tabs")
        observation["window"] = observe_window(browser, observer, second)
        expression = (HERE / "probe.js").read_text().replace(
            "__CM_SAMPLE_SOURCE__", (HERE / "sample.js").read_text().strip())
        try:
            probe = summarize_probe(browser.client.evaluate(expression, session, timeout=70))
        except ProbeMismatch as error:
            observation["fingerprint_mismatch"] = error.summary
            raise
        if previous is not None and probe != previous:
            raise RuntimeError("Diagnostic fingerprint changed after restart")
        processes = browser.sandbox_observation()
        roles = {row["role"].lower() for row in processes if row["sandbox_check"] == 1}
        if "renderer" not in roles or "gpu" not in roles:
            raise RuntimeError("Native renderer/GPU sandbox could not be confirmed")
        observation.update({
            "completed": True, "native_tab_count": len(own_tabs), "fingerprint": probe,
            "processes": processes, "cookie_storage_preserved": phase == 2,
            "new_profile_started_empty": phase == 1,
        })
        observation["stage"] = "complete"
        window_id = observation["window"]["native_windows"][0]["id"]
        capture = subprocess.run(
            ["/usr/sbin/screencapture", "-x", "-l", str(window_id), str(launch / "window.png")],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5,
        )
        observation["owned_window_capture_saved"] = capture.returncode == 0 and (launch / "window.png").is_file()
        require_space(ROOT / "target/browser-engine", SpacePolicy())
        return probe, observation
    finally:
        browser.close()
        observation["cleanup"] = {
            "exit_code": browser.process.returncode,
            "forced": browser.forced_cleanup, "remaining_observed_pids": browser.remaining,
            "missing_preexisting_chrome_pids": browser.missing_preexisting,
            "missing_preexisting_details": [
                {"pid": pid, "started": browser.tracker.before[pid][1],
                 "executable": browser.tracker.before[pid][2]}
                for pid in browser.missing_preexisting],
            "natural_helper_drain_seconds": browser.tracker.drain_seconds,
        }
        (launch / "result.json").write_text(json.dumps(observation, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profiles", type=int, choices=(1, 3), default=3)
    args = parser.parse_args()
    if sys.platform != "darwin" or not CHROME.is_file():
        raise SystemExit("This diagnostic requires macOS and stock Google Chrome")
    os.umask(0o077)
    require_space(ROOT / "target/browser-engine", SpacePolicy())
    run = ROOT / "target/browser-engine/native-baseline" / uuid.uuid4().hex
    run.mkdir(parents=True, mode=0o700)
    result = {
        "kind": "stock_chrome_diagnostic", "custom_core": False,
        "probe_schema": 2,
        "baseline_passed": False, "product_runtime_gate": "not_passed",
        "network_isolation_verified": False, "https_via_broker_verified": False,
        "claude_login_verified": False, "profiles": [], "errors": [],
        "host": {"system": platform.system(), "release": platform.release(),
                 "machine": platform.machine()},
        "source_sha256": {path.name: hashlib.sha256(path.read_bytes()).hexdigest()
                          for path in HERE.iterdir() if path.suffix in {".py", ".js", ".c", ".swift"}},
    }
    print(json.dumps({"run": str(run)}), flush=True)
    try:
        executable_digest = hashlib.sha256(CHROME.read_bytes()).hexdigest()
        result["stock_executable_sha256"] = executable_digest
        result["chrome_version"] = plistlib.loads(
            (CHROME_APP / "Contents/Info.plist").read_bytes())["CFBundleShortVersionString"]
        checked_command(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(CHROME_APP)],
                        run / "signature-before.log")
        launcher, observer = build_observers(run)
        accounts = [uuid.uuid4().hex for _ in range(args.profiles)]
        with origin() as base_url:
            for account in accounts:
                account_run = run / account
                account_run.mkdir(mode=0o700)
                profile = account_run / "profile"
                profile.mkdir(mode=0o700)
                receipt = {"account": account, "rounds": []}
                result["profiles"].append(receipt)
                first, observation = round_trip(
                    profile, account_run, launcher, observer, base_url, account, 1, None)
                receipt["rounds"].append(observation)
                second, observation = round_trip(
                    profile, account_run, launcher, observer, base_url, account, 2, first)
                receipt["rounds"].append(observation)
                visits = history_urls(profile, base_url)
                expected = [base_url + "/gate/" + account + suffix
                            for suffix in ("/1", "/2", "/tab")]
                if visits != sorted(expected):
                    raise RuntimeError("Browser history was not isolated and preserved")
                receipt.update({"history_isolated": True, "history_preserved": True,
                                "history_entry_count": len(visits),
                                "fingerprint_stable_after_restart": first == second,
                                "aggregate_sha256": aggregate_digest(second)})
        aggregates = {row["aggregate_sha256"] for row in result["profiles"]}
        result["cross_profile_fingerprint_distinct"] = len(aggregates) == args.profiles > 1
        result["cross_profile_fingerprint_expected"] = "stock diagnostic; no custom fingerprint patch"
        clean = all(round_["cleanup"]["exit_code"] == 0 and not round_["cleanup"]["forced"] and
                    not round_["cleanup"]["remaining_observed_pids"] and
                    not round_["cleanup"]["missing_preexisting_chrome_pids"]
                    for account in result["profiles"] for round_ in account["rounds"])
        checked_command(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(CHROME_APP)],
                        run / "signature-after.log")
        result["stock_executable_unchanged"] = hashlib.sha256(CHROME.read_bytes()).hexdigest() == executable_digest
        result["baseline_passed"] = clean and result["stock_executable_unchanged"]
    except Exception as error:
        result["baseline_passed"] = False
        # Exception messages from CDP are redacted by the bounded client.
        result["errors"].append({"type": type(error).__name__, "message": str(error)[:200]})
    finally:
        (run / "summary.json").write_text(json.dumps(result, indent=2))
    print(json.dumps({"summary": str(run / "summary.json"),
                      "baseline_passed": result["baseline_passed"],
                      "product_runtime_gate": "not_passed"}), flush=True)
    return 0 if result["baseline_passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
