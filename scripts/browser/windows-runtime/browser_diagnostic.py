"""Actual Windows gate Core acceptance diagnostics; never product admission."""

import hashlib
from pathlib import Path
import uuid

from checks import aggregate_digest, history_urls
from core_manifest import capture
from fixture import origin
from native_runtime import NativeRuntime
from profiles import create_identity, read_identity
from round_trip import run as round_trip
from win_rust_broker import capture as capture_broker


def require_clean(report):
    cleanup = report["cleanup"]
    broker = report["broker"]
    if (cleanup["exit_code"] != 0 or cleanup["forced"] or cleanup["remaining_job_processes"] != 0 or
            broker["remaining_connections"] != 0 or not broker["stopped"] or broker["error_type"] is not None):
        raise RuntimeError("Owned browser or test broker did not cleanly drain")


def run(root: Path, sid):
    result = {"kind": "windows_real_gate_core_diagnostic", "passed": False, "profiles": [],
              "product_runtime_gate": "not_passed", "production_cm_netstack_used": False,
              "os_network_enforcement": "not_verified", "claude_login": "not_run",
              "fingerprint_and_persistence_passed": False, "https_via_test_broker": "not_run", "errors": []}
    before = None
    try:
        result["stage"] = "native_architecture_and_identity"
        native = NativeRuntime(root)
        result["architecture"] = native.architecture
        if native.api.current_sid() != sid:
            raise RuntimeError("Actual runtime identity differs from the console owner")
        result["stage"] = "runtime_manifest"
        before = capture(root)
        result["runtime_identity_before"] = before
        result["rust_broker_identity_before"] = capture_broker(root)
        profiles = root / "state/profiles"
        profiles.mkdir(exist_ok=True)
        with origin() as base:
            for number, color in enumerate(("#9565D8", "#2E937E", "#B67845"), 1):
                result["stage"] = "account_profiles_and_round_trips"
                account = uuid.uuid4().hex
                directory = profiles / account
                create_identity(directory, account, native)
                receipt = {"account": account, "rounds": []}
                result["profiles"].append(receipt)
                previous = None
                for phase in (1, 2):
                    seed = read_identity(directory, account, native)
                    configuration = {"v": 1, "op": "configure", "account": account,
                                     "name": "Account browser gate " + str(number), "color": color,
                                     "algorithm": 1, "seed": seed.hex(),
                                     "url": base + "/gate/" + account + "/" + str(phase),
                                     "language": "en-US", "timezone": "UTC", "geo_latitude": None,
                                     "geo_longitude": None, "geo_accuracy": None}
                    observation = {}
                    receipt["rounds"].append(observation)
                    previous = round_trip(native, sid, directory, configuration, base, phase, previous, observation)
                    product = observation["version"].get("product", "")
                    if not product.endswith("/" + before["version"]):
                        raise RuntimeError("Actual Chromium version differs from the pinned gate Core")
                    require_clean(observation["browser"])
                    if observation["browser"]["broker"]["connects"] == 0:
                        raise RuntimeError("Actual account traffic never reached the private IPC test broker")
                result["stage"] = "account_history"
                visits = history_urls(directory / "profile", base)
                expected = sorted(base + "/gate/" + account + suffix for suffix in ("/1", "/2", "/tab"))
                if visits != expected:
                    raise RuntimeError("Native account history was not preserved and isolated")
                receipt.update({"history_isolated": True, "history_preserved": True,
                                "identity_sha256": hashlib.sha256(seed).hexdigest(),
                                "aggregate_sha256": aggregate_digest(previous), "fingerprint_stable_after_restart": True})
        result["stage"] = "cross_account_fingerprints"
        if len({row["aggregate_sha256"] for row in result["profiles"]}) != 3:
            raise RuntimeError("Account aggregate fingerprints did not differ")
        for realm in ("main", "frame", "worker", "shared", "service"):
            values = {row["rounds"][0]["fingerprint"][realm]["canvas_sha256"] for row in result["profiles"]}
            if len(values) != 3:
                raise RuntimeError("Native account Canvas fingerprints did not differ in every realm")
        audio = {row["rounds"][0]["fingerprint"]["main"]["audio_sha256"] for row in result["profiles"]}
        if None in audio or len(audio) != 3:
            raise RuntimeError("Native account Audio fingerprints did not differ")
        result["fingerprint_and_persistence_passed"] = True
        from rust_tls_probe import run as rust_tls_probe
        result["stage"] = "real_https_rust_controlled_proxy"
        result["https_via_rust_broker"] = {}
        rust_tls_probe(native, sid, result["https_via_rust_broker"])
        result["production_cm_netstack_used"] = result["https_via_rust_broker"]["production_cm_netstack_used"]
        result["passed"] = True
        result["stage"] = "complete"
    except Exception as error:
        result["errors"].append({"type": type(error).__name__, "operation": getattr(error, "operation", None),
                                 "native_error": getattr(error, "code", None)})
    finally:
        if before is not None:
            try:
                result["runtime_identity_after"] = capture(root)
                if before != result["runtime_identity_after"]:
                    raise RuntimeError("Core runtime changed during diagnostic execution")
                result["rust_broker_identity_after"] = capture_broker(root)
                if result["rust_broker_identity_after"] != result.get("rust_broker_identity_before"):
                    raise RuntimeError("Rust broker runtime changed during diagnostic execution")
            except Exception as error:
                result["passed"] = False
                result["errors"].append({"type": type(error).__name__, "stage": "final_runtime_manifest"})
    return result
