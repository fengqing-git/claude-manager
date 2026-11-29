"""Scoped evidence checks for the real native browser acceptance runner."""

from __future__ import annotations

import copy
import json
from pathlib import Path
import socket
import sqlite3
import struct
import time
import uuid

from checks import aggregate_digest, byte_digest
from site_storage import validate_storage
from turn_frames import NONCE, REALM, USERNAME, frame, integrity_valid, parse


def summarize(probe):
    realms = ("main", "frame", "worker", "shared")
    if not isinstance(probe, dict) or set(probe) != set(realms):
        raise ValueError("All four real fingerprint realms are required")
    result = {}
    for realm in realms:
        sample = probe[realm]
        pixels = sample["pixels"]
        if len(pixels) != 128 * 64 * 4 or pixels != sample["repeated"] or pixels != sample["decoded"]:
            raise ValueError("Native Canvas readback or encoding is inconsistent")
        crop = [value for row in range(32, 48) for value in pixels[(row * 128 + 8) * 4:(row * 128 + 40) * 4]]
        if crop != sample["crop"]:
            raise ValueError("Native Canvas crop does not match its source coordinates")
        audio = sample["audio"]
        if audio is not None and (not isinstance(audio, list) or len(audio) != 2048 or
                any(type(value) is not int or not 0 <= value <= 0xffffffff for value in audio)):
            raise ValueError("Invalid native OfflineAudioContext data")
        import hashlib
        audio_hash = None if audio is None else hashlib.sha256(b"".join(value.to_bytes(4, "little") for value in audio)).hexdigest()
        result[realm] = {"canvas_sha256": byte_digest(pixels), "text_canvas_sha256": byte_digest(sample["textPixels"]),
                         "png_sha256": byte_digest(sample["encoded"]), "audio_sha256": audio_hash}
    if result["main"] != result["frame"] or any(result[realm]["canvas_sha256"] != result["main"]["canvas_sha256"]
                                               for realm in ("worker", "shared")):
        raise ValueError("The native fingerprint differs across matching realms")
    return result


def account_id(value):
    if not isinstance(value, str) or str(uuid.UUID(value)) != value:
        raise ValueError("A canonical dedicated account UUID is required")
    return value


def phase_id(value):
    if type(value) is not int or value not in (1, 2, 3):
        raise ValueError("An explicit acceptance phase is required")
    return value


def private_path(root, path):
    path = Path(path)
    if not path.is_absolute() or not path.is_relative_to(root):
        raise ValueError("Evidence must remain in the dedicated output directory")
    for part in (path, *path.parents):
        if part.is_symlink():
            raise ValueError("Evidence symlinks are refused")
        if part == root:
            return path
    raise ValueError("The evidence root is missing")


class Evidence:
    def __init__(self, root, origin):
        self.root, self.origin = root, origin
        self.probes = {}
        self.observations = 0
        self.routes = []
        self.route_attempts = 0

    def save(self, name, value):
        path = private_path(self.root, self.root / name)
        with path.open("x", encoding="utf-8") as stream:
            json.dump(value, stream, indent=2)

    def probe(self, request):
        account, phase = account_id(request["account"]), phase_id(request["phase"])
        owner = uuid.UUID(account).hex
        expected = None if phase == 1 else owner
        self.save(f"probe-{account}-{phase}.json", request)
        storage = request["storage"]
        if (set(storage) != {"before", "after", "site_storage"} or
                storage["before"] != {"cookie": expected, "local_storage": expected} or
                storage["after"] != {"cookie": owner, "local_storage": owner}):
            raise ValueError("Cookie or localStorage leaked between accounts or failed to persist")
        validate_storage(storage["site_storage"], owner, min(phase, 2))
        summary = summarize(request["probe"])
        if summary["main"]["audio_sha256"] is None:
            raise ValueError("The real OfflineAudioContext sample is missing")
        key = (account, phase)
        if key in self.probes:
            raise ValueError("A completed account phase cannot be replaced")
        previous = self.probes.get((account, 1))
        if phase != 1 and (previous is None or previous != summary):
            raise ValueError("An account fingerprint changed after reopening")
        self.probes[key] = summary
        self.save(f"fingerprint-{account}-{phase}.json", summary)
        return {"fingerprint": summary, "aggregate_sha256": aggregate_digest(summary),
                "cookie_local_storage": True, "indexeddb_cache_storage": True}

    def history(self, request):
        account = account_id(request["account"])
        owner = uuid.UUID(account).hex
        profile = private_path(self.root, self.root / account / "browser")
        database = private_path(self.root, profile / "Default/History")
        if not database.is_file():
            raise ValueError("Real Chromium history is missing")
        wal = private_path(self.root, database.with_name("History-wal"))
        shared = private_path(self.root, database.with_name("History-shm"))
        if (wal.exists() and not wal.is_file()) or (shared.exists() and not shared.is_file()):
            raise ValueError("Only ordinary dedicated SQLite sidecars are allowed")
        wal_bytes = wal.stat().st_size if wal.exists() else 0
        mode = "mode=ro" if wal_bytes else "mode=ro&immutable=1"
        with sqlite3.connect(database.as_uri() + "?" + mode, uri=True) as connection:
            rows = sorted(row[0] for row in connection.execute(
                "SELECT url FROM urls WHERE url LIKE ?", (self.origin + "/?cm_native=%",)))
        prefix = self.origin + "/?cm_native=" + owner + "-"
        metadata = {"urls": rows, "read_mode": mode, "wal_bytes_before_read": wal_bytes,
                    "wal_present_before_read": wal.exists()}
        self.save(f"history-{account}-{phase_id(request['phase'])}.json", metadata)
        if not rows or any(not value.startswith(prefix) for value in rows):
            raise ValueError("History is empty or contains another account's navigation")
        required = {prefix + "r1", prefix + "r2", prefix + "tab"}
        if not required.issubset(rows):
            raise ValueError("History was not preserved across both browser starts")
        return {"read_only_sqlite": True, "isolated": True, **metadata}

    def observation(self, request):
        account, phase = account_id(request["account"]), phase_id(request["phase"])
        kind = request["kind"]
        if kind not in {"sandbox", "window", "tls", "network", "close"}:
            raise ValueError("Unknown acceptance observation")
        self.observations += 1
        if self.observations > 128:
            raise ValueError("Acceptance observation bound exceeded")
        self.save(f"observation-{self.observations:03}-{account}-{phase}-{kind}.json", request["value"])
        return {"saved": True}

    def final(self):
        accounts = {account for account, phase in self.probes if phase == 1}
        if len(accounts) != 3 or any((account, 2) not in self.probes for account in accounts):
            raise ValueError("All three dedicated accounts must complete two starts")
        for realm in ("main", "frame", "worker", "shared"):
            if len({self.probes[(account, 1)][realm]["canvas_sha256"] for account in accounts}) != 3:
                raise ValueError("Canvas fingerprints did not differ in every tested realm")
        if len({self.probes[(account, 1)]["main"]["audio_sha256"] for account in accounts}) != 3:
            raise ValueError("Audio fingerprints did not differ across all accounts")
        if len({aggregate_digest(self.probes[(account, 1)]) for account in accounts}) != 3:
            raise ValueError("Aggregate browser fingerprints did not differ")
        if len([key for key in self.probes if key[1] == 3]) != 1:
            raise ValueError("The proxy-clear recovery browser did not complete a third start")
        return {"accounts": 3, "stable_restarts": 3, "proxy_clear_reopen": True,
                "service_worker_fingerprint": "not_verified"}

    def route(self, request):
        account, phase = account_id(request["account"]), phase_id(request["phase"])
        if request["step"] not in {"initial", "switched", "disabled", "restored"}:
            raise ValueError("Unknown proxy route step")
        self.route_attempts += 1
        if self.route_attempts > 64:
            raise ValueError("Proxy routing observation bound exceeded")
        self.save(f"proxy-route-{self.route_attempts:03}-{account}-{phase}.json", request)
        before, after, expected = request["before"], request["after"], request["endpoint"]
        fields = {"dns_queries", "tcp_443_streams", "upstream_bytes", "downstream_bytes"}
        if not isinstance(before, dict) or not isinstance(after, dict) or set(before) != set(after) or expected not in before or not 1 <= len(before) <= 5:
            raise ValueError("The proxy endpoint set changed during a routing check")
        deltas = {}
        for endpoint in before:
            if set(before[endpoint]) != fields or set(after[endpoint]) != fields:
                raise ValueError("Incomplete proxy traffic counters")
            deltas[endpoint] = {}
            for field in fields:
                low, high = before[endpoint][field], after[endpoint][field]
                if type(low) is not int or type(high) is not int or not 0 <= low <= high:
                    raise ValueError("Invalid or regressed proxy traffic counter")
                deltas[endpoint][field] = high - low
        disabled = request["step"] == "disabled"
        fetch = request["fetch"]
        if not isinstance(fetch, dict):
            raise ValueError("A browser fetch observation is required")
        if disabled:
            if fetch.get("ok") is not False or any(any(row.values()) for row in deltas.values()):
                raise ValueError("A request escaped the disabled account proxy")
        else:
            expected_delta = deltas[expected]
            if (fetch != {"ok": True, "contains_marker": True, "status": 200}
                    or expected_delta["tcp_443_streams"] < 1
                    or min(expected_delta["upstream_bytes"], expected_delta["downstream_bytes"]) <= 0
                    or any(any(row.values()) for endpoint, row in deltas.items() if endpoint != expected)):
                raise ValueError("The fresh HTTPS request did not exclusively traverse its account proxy")
        result = {"account": account, "phase": phase, "step": request["step"], "endpoint": expected,
                  "verified": True, "deltas": deltas, "scope": "authenticated_endpoint_counters_and_fresh_https"}
        self.routes.append(result)
        return result

    def routing_final(self, accounts):
        accounts = set(accounts)
        initial = [row for row in self.routes if row["step"] == "initial" and row["phase"] == 1]
        if (len(accounts) != 3 or {account for account, phase in self.probes if phase == 1} != accounts
                or {row["account"] for row in initial} != accounts
                or len(initial) != 3 or len({row["endpoint"] for row in initial}) != 3
                or any(not any(row["account"] == account and row["phase"] == 2 and row["step"] == "initial"
                               for row in self.routes) for account in accounts)):
            raise ValueError("All three accounts must prove exclusive routes across both starts")
        switched = [row for row in self.routes if row["step"] == "switched"]
        originals = {row["endpoint"] for row in initial}
        if len(switched) != 1 or switched[0]["endpoint"] in originals:
            raise ValueError("A fresh fourth account proxy must be observed after switching")
        switched = switched[0]
        if any(not any(row["account"] == switched["account"] and row["endpoint"] == switched["endpoint"]
                       and row["step"] == step for row in self.routes) for step in ("disabled", "restored")):
            raise ValueError("The replacement proxy must fail closed and recover")
        return {"cross_account_proxy_routing_verified": True, "proxy_switch_verified": True,
                "replacement_proxy_fault_verified": True, "routing_observations": len(self.routes),
                "proxy_accounts": sorted(accounts), "scope": "authenticated_endpoint_counters_and_fresh_https"}


def positive_canary(canary):
    def receive(stream, size):
        value = bytearray()
        while len(value) < size:
            chunk = stream.recv(size - len(value))
            if not chunk:
                raise EOFError("The local canary control closed early")
            value.extend(chunk)
        return bytes(value)

    def response(stream, datagram):
        if datagram:
            return stream.recv(4096)
        header = receive(stream, 20)
        length = struct.unpack("!H", header[2:4])[0]
        if length > 4096:
            raise ValueError("The local canary response exceeded its bound")
        return header + receive(stream, length)

    for name, row in canary.snapshot()["transports"].items():
        family = socket.AF_INET if name.endswith("4") else socket.AF_INET6
        kind = socket.SOCK_DGRAM if name.startswith("udp") else socket.SOCK_STREAM
        host = "127.0.0.1" if family == socket.AF_INET else "::1"
        with socket.socket(family, kind) as stream:
            stream.settimeout(3)
            stream.connect((host, row["port"]))
            stream.sendall(frame(3, b"a" * 12, [(0x0019, b"\x11\0\0\0")]))
            values = {key: value for key, value, _ in parse(response(stream, kind == socket.SOCK_DGRAM))[2]}
            stream.sendall(frame(3, b"b" * 12, [(USERNAME, canary.credentials.username),
                (REALM, values[REALM]), (NONCE, values[NONCE])], key=canary.credentials.key))
            if not integrity_valid(response(stream, kind == socket.SOCK_DGRAM), canary.credentials.key):
                raise ValueError("The host positive control did not authenticate")
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        report = canary.snapshot()
        if all(row["authenticated"] == 1 for row in report["transports"].values()):
            report["scope"] = "host_socket_positive_control_only_not_unsandboxed_chromium"
            return report
        time.sleep(0.01)
    raise ValueError("The four host positive controls were not observed")


def no_canary_packets(canary):
    report = copy.deepcopy(canary.snapshot())
    if any(row["packets"] or row["accepted_connections"] for row in report["transports"].values()):
        raise ValueError("Managed Chromium reached a direct loopback TURN canary")
    return {"canary": report, "direct_loopback_packets_observed": 0,
            "scope": "four_loopback_canaries_only", "full_packet_containment_verified": False}
