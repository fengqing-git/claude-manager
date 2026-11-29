#!/usr/bin/env python3
"""Exercise the real patched core against an owned IPC/HTTP test fixture."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import sys
from urllib.parse import urlsplit
import uuid

from browser import Browser
from checks import aggregate_digest, history_urls
from fixture import origin
from fixture_broker import FixtureBroker
from native_baseline import HERE, ROOT, build_observers, round_trip
from runtime_identity import capture_runtime_identity
from space_guard import SpacePolicy, require_space

CORE = ROOT / "target/browser-engine/macos-arm64/src/out/CmGate/Chromium.app/Contents/MacOS/Chromium"


def read_identity(path):
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK)
    try:
        metadata = os.fstat(descriptor)
        if (not stat.S_ISREG(metadata.st_mode) or metadata.st_size != 32 or
                metadata.st_uid != os.geteuid() or metadata.st_nlink != 1 or
                metadata.st_mode & 0o077):
            raise RuntimeError("Dedicated identity is corrupt; refusing to replace it")
        seed = os.read(descriptor, 33)
        if len(seed) != 32:
            raise RuntimeError("Dedicated identity changed while reading")
        return seed
    finally:
        os.close(descriptor)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--acknowledge-diagnostic-only", action="store_true")
    args = parser.parse_args()
    if not args.acknowledge_diagnostic_only:
        raise SystemExit("This diagnostic does not establish OS network isolation or product readiness")
    if sys.platform != "darwin" or not CORE.is_file() or CORE.is_symlink():
        raise SystemExit("Build the macOS gate core first; no stock-browser substitution is accepted")
    os.umask(0o077)
    require_space(ROOT / "target/browser-engine", SpacePolicy())
    run = ROOT / "target/browser-engine/core-diagnostic" / uuid.uuid4().hex
    run.mkdir(parents=True, mode=0o700)
    result = {
        "kind": "patched_core_loopback_diagnostic", "custom_core": True,
        "diagnostic_passed": False, "product_runtime_gate": "not_passed",
        "broker_kind": "test_only_owned_loopback_fixture",
        "production_cm_netstack_used": False, "os_network_enforcement": "not_verified",
        "https_via_broker": "not_run", "claude_login": "not_run",
        "fingerprint_and_persistence_passed": False,
        "own_process_cleanup_completed": False, "preexisting_process_set_unchanged": False,
        "profiles": [], "errors": [],
        "source_sha256": {path.name: hashlib.sha256(path.read_bytes()).hexdigest()
                          for path in HERE.iterdir() if path.suffix in {".py", ".js", ".c", ".swift"}},
        "core_sha256": hashlib.sha256(CORE.read_bytes()).hexdigest(),
    }
    print(json.dumps({"run": str(run), "kind": result["kind"]}), flush=True)
    try:
        result["runtime_identity_before"] = capture_runtime_identity(CORE)
        launcher, observer = build_observers(run)
        with origin() as base_url:
            port = urlsplit(base_url).port
            for number, color in enumerate(("#9565D8", "#2E937E", "#B67845"), start=1):
                account = uuid.uuid4().hex
                account_run = run / account
                account_run.mkdir(mode=0o700)
                profile = account_run / "profile"
                profile.mkdir(mode=0o700)
                identity = account_run / "identity.bin"
                with identity.open("xb") as stream:
                    stream.write(os.urandom(32))
                receipt = {"account": account, "rounds": []}
                result["profiles"].append(receipt)
                previous = None
                for phase in (1, 2):
                    seed = read_identity(identity)
                    configuration = {
                        "v": 1, "op": "configure", "account": account,
                        "name": "Account browser gate " + str(number), "color": color,
                        "algorithm": 1, "seed": seed.hex(),
                        "url": base_url + "/gate/" + account + "/" + str(phase),
                        "language": "en-US", "timezone": "UTC", "geo_latitude": None,
                        "geo_longitude": None, "geo_accuracy": None,
                    }
                    with FixtureBroker(port) as broker:
                        def factory(profile_path, launch_path):
                            return Browser(CORE, launcher, profile_path, launch_path,
                                           configuration=configuration, network_endpoint=broker.client)
                        probe, observation = round_trip(
                            profile, account_run, launcher, observer, base_url,
                            account, phase, previous, browser_factory=factory)
                        receipt["rounds"].append(observation)
                        previous = probe
                    observation["fixture_broker"] = dict(broker.report)
                    if (broker.report["connects"] == 0 or broker.report["remaining_connections"] != 0
                            or broker.report["error_type"] is not None):
                        raise RuntimeError("Native transport did not complete and close fixture streams")
                visits = history_urls(profile, base_url)
                expected = sorted(base_url + "/gate/" + account + suffix for suffix in ("/1", "/2", "/tab"))
                if visits != expected:
                    raise RuntimeError("Native core history was not preserved and isolated")
                receipt.update({"history_isolated": True, "history_preserved": True,
                                "fingerprint_stable_after_restart": True,
                                "identity_sha256": hashlib.sha256(seed).hexdigest(),
                                "aggregate_sha256": aggregate_digest(previous)})
        if len({row["aggregate_sha256"] for row in result["profiles"]}) != 3:
            raise RuntimeError("Per-account aggregate fingerprints were not different")
        for realm in ("main", "frame", "worker", "shared", "service"):
            values = {row["rounds"][0]["fingerprint"][realm]["canvas_sha256"] for row in result["profiles"]}
            if len(values) != 3:
                raise RuntimeError("Per-account Canvas fingerprints were not different in " + realm)
        audio = {row["rounds"][0]["fingerprint"]["main"]["audio_sha256"] for row in result["profiles"]}
        if len(audio) != 3 or None in audio:
            raise RuntimeError("Per-account offline Audio fingerprints were not different")
        result["fingerprint_and_persistence_passed"] = True
        clean = all(round_["cleanup"]["exit_code"] == 0 and not round_["cleanup"]["forced"] and
                    not round_["cleanup"]["remaining_observed_pids"]
                    for profile in result["profiles"] for round_ in profile["rounds"])
        unchanged = all(not round_["cleanup"]["missing_preexisting_chrome_pids"]
                        for profile in result["profiles"] for round_ in profile["rounds"])
        result["own_process_cleanup_completed"] = clean
        result["preexisting_process_set_unchanged"] = unchanged
        result["diagnostic_passed"] = clean and unchanged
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
    print(json.dumps({"summary": str(run / "summary.json"),
                      "diagnostic_passed": result["diagnostic_passed"],
                      "product_runtime_gate": "not_passed"}), flush=True)
    return 0 if result["diagnostic_passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
