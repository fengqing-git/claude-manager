"""Validate native frame attribution before checking actual Canvas transfer bytes."""

import hashlib
import json
import math
import re

from .readback_evidence import compare_domains
from .transfer_assets import CONTEXTS, EVIDENCE_LIMIT, selected

HASH = re.compile(r"[0-9a-f]{64}\Z")
TOKEN = re.compile(r"[A-Za-z0-9_-]{1,128}\Z")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def bounded(value):
    remaining = [300000]
    def visit(item, depth):
        remaining[0] -= 1
        require(remaining[0] >= 0 and depth <= 24, "Canvas transfer structure exceeded its bound")
        if item is None or type(item) in (bool, int): return
        if type(item) is float: require(math.isfinite(item), "Nonfinite Canvas transfer value")
        elif isinstance(item, str): require(len(item) <= 4096, "Canvas transfer string exceeded its bound")
        elif isinstance(item, list):
            require(len(item) <= 16384, "Canvas transfer array exceeded its bound")
            for child in item: visit(child, depth + 1)
        elif isinstance(item, dict):
            require(len(item) <= 128 and all(isinstance(key, str) and len(key) <= 128 for key in item),
                    "Canvas transfer object exceeded its bound")
            for child in item.values(): visit(child, depth + 1)
        else: raise ValueError("Unsupported Canvas transfer value")
    visit(value, 0)
    require(len(json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode())
            <= EVIDENCE_LIMIT, "Canvas transfer evidence exceeded its dedicated byte bound")


def native_frame(value, role, manifest, proofs):
    require(role in {"main", "iframe", "oopif"}, "Unknown Canvas transfer document role")
    fields = {"context", "privateTransferSampleSha256", "origin", "mainTargetId", "targetId",
              "mainFrameId", "frameId", "parentFrameId", "executionContextId", "targetType", "parentPolicy"}
    require(isinstance(value, dict) and set(value) == fields and value["context"] == role,
            "An exact native Canvas transfer frame proof is required")
    origin = "https://example.org" if role == "oopif" else "https://example.com"
    sha = value["privateTransferSampleSha256"]
    require(isinstance(sha, str) and HASH.fullmatch(sha) and sha == manifest.get("canvas_transfer_source_sha256")
            and value["origin"] == origin, "Native Canvas transfer source or origin differs")
    require(all(isinstance(value[key], str) and TOKEN.fullmatch(value[key]) for key in
                ("mainTargetId", "targetId", "mainFrameId", "frameId"))
            and value["mainTargetId"] == value["mainFrameId"]
            and type(value["executionContextId"]) is int and 0 < value["executionContextId"] < 2**32,
            "Native Canvas transfer frame/context tokens are invalid")
    if role == "main":
        require(value["targetType"] == "page" and value["targetId"] == value["frameId"] == value["mainFrameId"]
                and value["parentFrameId"] is None and value["parentPolicy"] == "",
                "Canvas transfer did not execute in the owned main target")
    elif role == "iframe":
        require(value["targetType"] == "page" and value["targetId"] == value["mainTargetId"]
                and value["frameId"] != value["mainFrameId"] and value["parentFrameId"] == value["mainFrameId"]
                and value["parentPolicy"] == "camera 'self'; microphone 'self'; geolocation 'none'",
                "Canvas transfer same-origin iframe lacks its native parent link")
    else:
        oop = proofs.get("oopProof", {})
        allow = ("camera https://example.org; microphone https://example.org; geolocation 'none'"
                 if manifest.get("virtual_media") is True else "camera 'none'; microphone 'none'; geolocation 'none'")
        require(value["targetType"] == "iframe" and value["targetId"] == value["frameId"]
                and value["targetId"] != value["mainTargetId"] and value["parentFrameId"] == value["mainFrameId"]
                and value["parentPolicy"] == allow and all(value[left] == oop.get(right) for left, right in
                    (("mainTargetId", "mainTargetId"), ("targetId", "iframeTargetId"),
                     ("mainFrameId", "mainFrameId"), ("frameId", "frameId"))),
                "Canvas transfer did not execute in the separately attested native OOP target")
    return origin


def validate(value, role, manifest, proofs):
    from ..canvas_transfer.validate import validate as validate_raw

    bounded(value)
    require(selected(manifest) and isinstance(value, dict) and set(value) == {"version", "native", "sample"}
            and type(value["version"]) is int and value["version"] == 1,
            "A selected versioned Canvas transfer observation is required")
    origin = native_frame(value["native"], role, manifest, proofs)
    sample = value["sample"]
    require(isinstance(sample, dict) and set(sample) == {"kind", "realm", "value"}
            and sample["kind"] == "cm-canvas-transfer-observation-v1", "Actual Canvas transfer sample is missing")
    realm = sample["realm"]
    require(isinstance(realm, dict) and realm.get("globalType") == "Window" and realm.get("document") is True
            and realm.get("origin") == origin and realm.get("secure") is True
            and realm.get("embedded") is (role != "main") and realm.get("visible") is True
            and isinstance(realm.get("locationOrigin"), str)
            and realm.get("locationOrigin") in ({origin, "null"} if role == "iframe" else {origin}),
            "Canvas transfer ran in an unexpected or inactive browser realm")
    checked = validate_raw(sample["value"])
    require(isinstance(checked, dict) and set(checked) >= {"ready", "coverage", "gaps", "identities"}
            and type(checked["ready"]) is bool and isinstance(checked["gaps"], list)
            and isinstance(checked["identities"], dict) and all(isinstance(key, str)
                and isinstance(item, str) and HASH.fullmatch(item) for key, item in checked["identities"].items()),
            "Independent Canvas transfer validation returned incomplete evidence")
    return checked


def summary(evidence):
    required = isinstance(evidence.manifest, dict) and selected(evidence.manifest)
    accounts = sorted({account for account, phase in evidence.rounds if phase == 1})
    result = compare_domains(evidence.transfer_samples, accounts, tuple(CONTEXTS))
    starts = {(account, phase) for account in accounts for phase in (1, 2)}
    starts.update(key for key in evidence.rounds if key[1] > 2)
    expected = {(account, phase, context) for account, phase in starts for context in CONTEXTS}
    missing = sorted(expected - evidence.transfer_samples.keys())
    result.update(required_by_manifest=required, profile_version=1 if required else None,
                  expected_contexts=len(expected), observed_contexts=len(evidence.transfer_samples),
                  missing=[list(key) for key in missing],
                  coverage={"/".join(map(str, key)): {"entries": len(row["coverage"]),
                      "sha256": hashlib.sha256(json.dumps(row["coverage"], sort_keys=True,
                          separators=(",", ":"), allow_nan=False).encode()).hexdigest(),
                      "ready": row["ready"], "gaps": row.get("gaps", [])}
                      for key, row in evidence.transfer_samples.items()})
    result["passed"] &= required and not missing
    return result
