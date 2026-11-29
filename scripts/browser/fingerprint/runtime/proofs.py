"""Strict contracts for native evidence, distinct from JavaScript observations."""

from __future__ import annotations

from pathlib import Path
import re

from .validation import SHA256, ensure

IDENTITY_FIELDS = {"pid", "startTimeUs", "executable", "processGroup"}
NONCE = re.compile(r"[0-9a-f]{32}\Z")
TOKEN = re.compile(r"[A-Za-z0-9_-]{1,128}\Z")


def identity(value, executable=None):
    ensure(isinstance(value, dict) and set(value) == IDENTITY_FIELDS, "An exact native process identity is required")
    ensure(all(type(value[key]) is int and value[key] > 0 for key in ("pid", "startTimeUs", "processGroup"))
           and value["pid"] > 1 and isinstance(value["executable"], str)
           and Path(value["executable"]).is_absolute(), "Invalid native process identity")
    if executable is not None:
        ensure(value["executable"] == str(executable), "The native executable differs from the signed fixture bundle")


def hash_value(value):
    return isinstance(value, str) and SHA256.fullmatch(value) is not None


def nonce_value(value):
    return isinstance(value, str) and NONCE.fullmatch(value) is not None


def validate_attestation(value, manifest, output, account):
    fields = {"version", "diagnosticNative", "fakeMedia", "sandboxValidated", "browserIdentity",
              "privateSampleSha256", "profile", "profileVerified", "nativeFlags"}
    ensure(isinstance(value, dict) and set(value) == fields and type(value.get("version")) is int
           and value["version"] == 1, "An exact versioned native attestation is required")
    ensure(all(value.get(key) is True for key in ("diagnosticNative", "fakeMedia", "sandboxValidated", "profileVerified")),
           "Fake media requires a diagnostic native process and its validated sandbox")
    ensure(value["privateSampleSha256"] == manifest["sample_source_sha256"]
           and hash_value(value["privateSampleSha256"]), "The native hook sampled another private source")
    identity(value["browserIdentity"], manifest["native_bundle_main"])
    ensure(value["profile"] == str(Path(output) / account / "browser"), "The native process uses another account profile")
    flags = value["nativeFlags"]
    ensure(isinstance(flags, dict) and set(flags) == {"fakeDevice", "noSandboxAbsent", "remoteDebuggingPipe"}
           and all(item is True for item in flags.values()), "Native diagnostic flags were not verified")


def validate_permissions(value, modes):
    fields = {"version", "origin", "settings", "queries", "speechUserGesture", "userActivation", "documentVisible"}
    ensure(isinstance(value, dict) and set(value) == fields and value.get("version") == 1
           and type(value["version"]) is int and value["origin"] == "https://example.com",
           "Exact owned-origin permission evidence is required")
    expected = ({"local-fonts": "granted"} if modes["fonts"] else {})
    if modes["media"]:
        expected.update({"camera": "granted", "microphone": "granted"})
    ensure(value["settings"] == expected and value["queries"] == expected,
           "Native permission settings and actual browser queries disagree")
    ensure(type(value["speechUserGesture"]) is bool and type(value["userActivation"]) is bool
           and value["documentVisible"] is True
           and (not modes["speech"] or value["speechUserGesture"] and value["userActivation"]),
           "Muted speech requires actual diagnostic user activation")


def validate_service_proof(value, manifest):
    fields = {"version", "nonce", "script", "scope", "fulfilledRequests", "activated", "unregistered",
              "privateSampleSha256", "scriptSha256"}
    ensure(isinstance(value, dict) and set(value) == fields and value.get("version") == 1
           and type(value["version"]) is int and nonce_value(value.get("nonce")), "Versioned owned ServiceWorker proof is required")
    scope = "https://example.com/__cm_fingerprint/" + value["nonce"] + "/"
    ensure(value["scope"] == scope and value["script"] == scope + "worker.js"
           and type(value["fulfilledRequests"]) is int and value["fulfilledRequests"] == 1
           and value["activated"] is True and value["unregistered"] is True
           and value["privateSampleSha256"] == manifest["sample_source_sha256"]
           and hash_value(value["scriptSha256"]), "ServiceWorker source, activation, or cleanup was not verified")


def validate_oop_proof(value, manifest):
    fields = {"version", "nonce", "origin", "url", "mainTargetId", "iframeTargetId", "mainFrameId", "frameId",
              "mainOrigin", "frameTreeLinked", "targetType", "attached", "documentFulfilled",
              "rendererIdentities", "targetPidAttributed"}
    ensure(isinstance(value, dict) and set(value) == fields and value.get("version") == 1
           and type(value["version"]) is int and nonce_value(value.get("nonce")), "Versioned OOP target and process evidence is required")
    ensure(value["origin"] == "https://example.org" and value["mainOrigin"] == "https://example.com"
           and value["url"] == "https://example.org/?cm_fingerprint=" + value["nonce"]
           and value["targetType"] == "iframe" and value["frameTreeLinked"] is True
           and value["attached"] is True and value["documentFulfilled"] is True
           and value["targetPidAttributed"] is False, "Cross-site out-of-process frame attribution was not verified")
    ensure(all(isinstance(value[key], str) and TOKEN.fullmatch(value[key]) for key in (
        "mainTargetId", "iframeTargetId", "mainFrameId", "frameId"))
        and value["mainTargetId"] != value["iframeTargetId"] and value["mainFrameId"] != value["frameId"],
        "Main and OOP frame targets must be distinct")
    renderers = value["rendererIdentities"]
    ensure(isinstance(renderers, list) and 2 <= len(renderers) <= 64, "Separate native renderer processes must be observed")
    app = Path(manifest["native_bundle_main"]).parents[2]
    seen = set()
    for row in renderers:
        ensure(isinstance(row, dict) and set(row) == {"identity", "sandboxed", "outboundDenied", "fileWriteDenied"}
               and all(row.get(key) is True for key in ("sandboxed", "outboundDenied", "fileWriteDenied")),
               "Every native renderer requires its original file and outbound sandbox")
        identity(row["identity"])
        executable = Path(row["identity"]["executable"])
        ensure(executable.is_relative_to(app / "Contents/Frameworks")
               and executable.name == "Chromium Helper (Renderer)" and row["identity"]["pid"] not in seen,
               "The OOP evidence contains an unrelated or duplicated renderer")
        seen.add(row["identity"]["pid"])


def validate_font_proof(value, manifest):
    fields = {"version", "nonce", "url", "fontSha256", "fulfilledRequests", "cacheControlNoStore"}
    ensure(isinstance(value, dict) and set(value) == fields and value.get("version") == 1
           and type(value["version"]) is int and nonce_value(value.get("nonce")), "Versioned owned web font evidence is required")
    ensure(value["url"] == "https://example.com/__cm_fingerprint/" + value["nonce"] + "/font.woff"
           and value["fontSha256"] == manifest.get("font_fixture_sha256") and hash_value(value["fontSha256"])
           and type(value["fulfilledRequests"]) is int and 1 <= value["fulfilledRequests"] <= 4
           and value["cacheControlNoStore"] is True, "The remote font was not tied to the selected local fixture bytes")


def validate_captured_proof(value, manifest, output, account, modes):
    fields = {"version", "captureGateActive", "scope", "newWorkerOrIframeCreated", "attestation", "permissions", "fontProof"}
    ensure(isinstance(value, dict) and set(value) == fields and type(value.get("version")) is int
           and value["version"] == 1 and value["captureGateActive"] is True
           and value["scope"] == "repeat_same_origin_main_only" and value["newWorkerOrIframeCreated"] is False,
           "The capture hook must cover only a repeated same-origin main document")
    validate_attestation(value["attestation"], manifest, output, account)
    validate_permissions(value["permissions"], modes)
    if modes["fonts"] and manifest.get("font_fixture_sha256") is not None:
        validate_font_proof(value["fontProof"], manifest)
    else:
        ensure(value["fontProof"] is None, "An unselected web font cannot be claimed as captured")
