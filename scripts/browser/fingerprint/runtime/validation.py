"""Validate observed APIs and compare identity separately from execution noise."""

from __future__ import annotations

import copy
import hashlib
import json
import math
import re

from .config import encoded
from .glyphs import validate_glyphs
from .screen import account_identity_sample, native_screen_changes, validate_device_screen, validate_native_screen
from .readback import identity_readback, validate_readback
from .gpu_validation import validate_gpu_readback

REALMS = ("main", "iframe", "dedicated", "shared", "service", "oopif")
BASELINE_REALMS = REALMS[:4]
GLOBAL_TYPES = {"main": "Window", "iframe": "Window", "dedicated": "DedicatedWorkerGlobalScope",
                "shared": "SharedWorkerGlobalScope", "service": "ServiceWorkerGlobalScope", "oopif": "Window"}
MAX_PROBE_BYTES = 2 * 1024 * 1024
SHA256 = re.compile(r"[0-9a-f]{64}\Z")


def ensure(condition, message):
    if not condition:
        raise ValueError(message)


def bounded_json(value):
    budget = [100000]

    def visit(item, depth):
        budget[0] -= 1
        ensure(budget[0] >= 0 and depth <= 16, "Fingerprint JSON structural bound exceeded")
        if item is None or type(item) in {bool, int}:
            return
        if type(item) is float:
            ensure(math.isfinite(item), "Nonfinite fingerprint measurement")
        elif isinstance(item, str):
            ensure(len(item) <= 8192, "Fingerprint string bound exceeded")
        elif isinstance(item, list):
            ensure(len(item) <= 2048, "Fingerprint array bound exceeded")
            for child in item:
                visit(child, depth + 1)
        elif isinstance(item, dict):
            ensure(len(item) <= 256 and all(isinstance(key, str) and len(key) <= 128 for key in item),
                   "Fingerprint object bound exceeded")
            for child in item.values():
                visit(child, depth + 1)
        else:
            raise ValueError("Only ordinary JSON fingerprint values are allowed")

    visit(value, 0)
    ensure(len(encoded(value)) <= MAX_PROBE_BYTES, "Fingerprint evidence byte bound exceeded")


def digest(value):
    data = json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
    return hashlib.sha256(data).hexdigest()


def _hash(value):
    return isinstance(value, str) and SHA256.fullmatch(value) is not None


def validate_device(value):
    ensure(isinstance(value, dict), "Actual device API observations are required")
    ensure(type(value.get("hardwareConcurrency")) is int and 1 <= value["hardwareConcurrency"] <= 1024,
           "Invalid hardwareConcurrency observation")
    ensure(isinstance(value.get("language"), str) and 0 < len(value["language"]) <= 64,
           "A real browser language observation is required")
    ensure(isinstance(value.get("languages"), list) and value["language"] in value["languages"],
           "Browser language APIs disagree")
    ensure(isinstance(value.get("timezone"), str) and 0 < len(value["timezone"]) <= 128,
           "A real browser timezone observation is required")
    coverage = {"navigator": "executed"}
    for key in ("webgl", "webgl2", "webgpu"):
        api = value.get(key)
        ensure(isinstance(api, dict) and type(api.get("supported")) is bool, "Missing actual graphics API coverage")
        coverage[key] = "executed" if api["supported"] else "not_supported"
        if api["supported"] and key != "webgpu":
            ensure(_hash(api.get("pixels")) and isinstance(api.get("params"), dict) and api["params"],
                   "A graphics adapter label is not a pixel readback test")
    if value["webgl2"]["supported"]:
        pbo = value.get("pbo", {})
        required = ("typed_matches_pbo", "canaries_preserved", "binding_preserved", "pack_state_preserved",
                    "invalid_pack_error", "invalid_pack_preserved", "invalid_typed_error", "invalid_typed_preserved")
        ensure(all(pbo.get(key) is True for key in required) and _hash(pbo.get("pixels")),
               "WebGL PBO/readback behavior is inconsistent")
        floats = value.get("floatPbo", {})
        ensure(type(floats.get("supported")) is bool, "Floating point PBO coverage is missing")
        if floats["supported"]:
            ensure(all(floats.get(key) is True for key in ("typed_matches_pbo", "alpha_preserved", "canaries_preserved",
                                                         "unaligned_error", "unaligned_preserved"))
                   and _hash(floats.get("pixels")), "Floating point PBO behavior is inconsistent")
    screen = value.get("screen")
    if screen:
        ensure(all(screen.get(key) is True for key in ("css_width_matches", "css_height_matches", "css_dpr_matches")),
               "Screen APIs and CSS media queries disagree")
    return coverage


def validate_rendering(value, modes, document_realm, fake_attested=False):
    ensure(isinstance(value, dict), "Explicit rendering coverage is required")
    coverage = {name: "not_opted_in" for name in ("fonts", "speech", "media")}
    if not any(modes.values()):
        ensure(value == {"executed": False, "reason": "not_opted_in"}, "Unrequested rendering APIs executed")
        return coverage
    ensure(value.get("executed") is True, "The requested rendering probe did not execute")
    if modes["fonts"]:
        if "systemCjkGlyphs" in value:
            validate_glyphs(value["systemCjkGlyphs"])
        metrics = value.get("textMetrics", [])
        ensure(len(metrics) == 6 and all(item.get("finite") is True and item.get("positiveWidth") is True for item in metrics),
               "All multilingual TextMetrics samples must produce usable measurements")
        ensure(_hash(value.get("fontPolicy", {}).get("optionalMeasurementsHash")), "Font policy measurements are missing")
        web = value.get("fontPolicy", {}).get("webFont", {})
        if web.get("executed") is True:
            ensure(web.get("loaded") is True and web.get("changedFromFallback") is True,
                   "The owned web font did not affect actual text measurements")
        if document_realm:
            dom, svg = value.get("dom", {}), value.get("svg", {})
            ensure(dom.get("executed") is True and all(dom.get(key) is True for key in (
                "rectArithmeticConsistent", "elementAndRangeConsistent", "elementAndClientConsistent",
                "canvasAndLayoutConsistent")),
                   "DOM layout and Canvas text measurements disagree")
            ensure(all(svg.get(key) is True for key in ("finite", "lengthConsistent", "canvasConsistent")),
                   "SVG and Canvas text measurements disagree")
        coverage["fonts"] = "executed"
    speech, media = value.get("speech", {}), value.get("media", {})
    if modes["speech"] and document_realm:
        ensure(speech.get("supported") is True and speech.get("voices"), "Real local speech voices are unavailable")
        ensure(all(speech.get(key) is True for key in ("allLocal", "aliasesValid", "defaultLanguageConsistent")),
               "Speech voice aliases, routing, or account language are inconsistent")
        spoken = speech.get("speak", {})
        ensure(speech.get("speakExecuted") is True and spoken.get("outcome") == "ended"
               and spoken.get("events") == ["start", "end"], "Muted local speech did not actually start and finish")
        coverage["speech"] = "executed"
    elif modes["speech"]:
        coverage["speech"] = "not_exposed_in_worker"
    else:
        ensure(speech.get("supported") is False and speech.get("speakExecuted") is False,
               "Speech requires explicit opt-in")
    if modes["media"] and document_realm:
        ensure(media.get("supported") is True and "error" not in media and media.get("labelsValid") is True
               and media.get("groupsStableWithinDocument") is True
               and isinstance(media.get("devices"), list), "Real media enumeration, document group IDs, or label aliases failed")
        ensure(all(isinstance(row, dict) and set(row) == {"kind", "id", "group", "label"}
                   and row["kind"] in {"audioinput", "audiooutput", "videoinput"}
                   and all(isinstance(row[key], str) and len(row[key]) <= 1024
                           for key in ("id", "group", "label")) for row in media["devices"]),
               "Media device identity fields are malformed")
        coverage["media"] = "enumeration_only"
    elif modes["media"]:
        coverage["media"] = "not_exposed_in_worker"
    else:
        ensure(media.get("supported") is False and media.get("captureExecuted") is False,
               "Media enumeration requires explicit opt-in")
    if media.get("captureExecuted") is True:
        ensure(fake_attested and modes["media"], "Media capture requires native fake-device attestation")
        captures = media.get("captures", [])
        ensure(len(captures) == 2 and {item.get("kind") for item in captures} == {"audioinput", "videoinput"}
               and all(item.get("executed") is True and item.get("idMatches") is True
                       and item.get("groupMatches") is True and item.get("labelMatches") is True
                       and item.get("live") is True for item in captures),
               "Fake device IDs and actual track labels did not retain their correspondence")
        coverage["media"] = "fake_capture_executed"
    return coverage


def validate_active_document(value, modes, manifest):
    rendering = value["rendering"]
    result = {"localFonts": False, "remoteFont": False, "mediaCapture": False, "speech": False}
    if modes["fonts"]:
        policy = rendering.get("fontPolicy", {})
        local = policy.get("localFonts", {})
        names = local.get("names", [])
        ensure(local.get("executed") is True and "error" not in local and local.get("count") == len(names)
               and 0 < len(names) <= 2048 and all(isinstance(row, dict) and all(
                   isinstance(row.get(key), str) and len(row[key]) <= 512
                   for key in ("postscriptName", "family", "fullName", "style"))
                   and row["postscriptName"] and row["family"] and row["fullName"] for row in names),
               "The permitted real local-font query did not return usable actual names")
        blob = local.get("blob", {})
        ensure(blob.get("postscriptName") in {"ArialMT", "TimesNewRomanPSMT"}
               and type(blob.get("size")) is int and 0 < blob["size"] <= 8 * 1024 * 1024
               and _hash(blob.get("hash")), "The permitted real local font could not be read as a blob")
        result["localFonts"] = True
        if manifest.get("font_fixture_sha256") is not None:
            web = policy.get("webFont", {})
            ensure(all(web.get(key) is True for key in ("executed", "loaded", "changedFromFallback",
                                                       "canvasAndLayoutConsistent", "canvasAndSvgConsistent")),
                   "The selected owned web font did not load and affect actual layout consistently")
            result["remoteFont"] = True
    if modes["media"]:
        ensure(rendering.get("media", {}).get("captureExecuted") is True, "Fake media must actually create live tracks")
        result["mediaCapture"] = True
    if modes["speech"]:
        result["speech"] = rendering.get("speech", {}).get("speakExecuted") is True
    return result


def normalized_sample(value):
    value = copy.deepcopy(value)
    realm = value.pop("realm", None)
    if "readback" in value:
        ensure(isinstance(realm, dict) and type(realm.get("document")) is bool,
               "Native readback identity requires its separately validated realm")
        value["readback"] = identity_readback(value["readback"], realm["document"])
    rendering = value.get("rendering", {})
    rendering.pop("context", None)
    speech = rendering.get("speech", {})
    speech.pop("speak", None)
    speech.pop("speakExecuted", None)
    if isinstance(speech.get("voices"), list):
        speech["voices"].sort(key=lambda item: (item["language"], item["uri"], item["name"]))
        speech["hash"] = digest(speech["voices"])
    media = rendering.get("media", {})
    media.pop("captures", None)
    media.pop("captureExecuted", None)
    if isinstance(media.get("devices"), list):
        members = {}
        for device in media["devices"]:
            if device["group"]:
                members.setdefault(device["group"], []).append([device["kind"], device["id"]])
        for device in media["devices"]:
            if device["group"]:
                device["group"] = "members:" + digest(sorted(members[device["group"]]))
        media["devices"].sort(key=lambda item: (item["kind"], item["id"], item["group"]))
        media["hash"] = digest(media["devices"])
    local = rendering.get("fontPolicy", {}).get("localFonts", {})
    if isinstance(local.get("names"), list):
        local["names"].sort(key=lambda item: (item["postscriptName"], item["family"], item["fullName"], item["style"]))
        local.pop("namesHash", None)
    return value


def validate_screen(value, document_realm, external_baseline=None):
    ensure(isinstance(value, dict) and type(value.get("executed")) is bool, "Explicit screen coverage is required")
    if value["executed"] is False:
        return "not_exposed_in_worker" if not document_realm else "not_verified"
    ensure(document_realm, "A Worker must not be presented as native window screen coverage")
    screen = value.get("value", {})
    if screen.get("kind") == "cm-screen-native-v2":
        result = validate_native_screen(screen, external_baseline)
        return "native_baseline_matched" if result["status"] == "matched_external_baseline" else "native_baseline_not_verified"
    ensure(screen.get("kind") == "cm-screen-v1" and screen.get("supported") is True,
           "A real fixed-screen snapshot is required")
    checks = screen.get("checks", {})
    required = {"supportedProfile", "workArea", "outerWindow", "viewport", "cssDeviceSize", "cssResolution",
                "cssViewport", "color", "singleDisplay"}
    ensure(required.issubset(checks) and all(item is True for item in checks.values()),
           "Native screen, window, viewport, CSS, or display capabilities disagree")
    return "legacy_virtual_snapshot_not_native"


def validate_sample(value, context, modes, fake_attested=False):
    bounded_json(value)
    ensure(isinstance(value, dict) and set(value) in ({"realm", "device", "rendering", "screen"},
            {"realm", "device", "rendering", "screen", "readback"}),
           "The exact realm sample envelope is required")
    realm = value["realm"]
    document_realm = context in {"main", "iframe", "oopif"}
    expected_origin = "https://example.org" if context == "oopif" else "https://example.com"
    ensure(isinstance(realm, dict) and realm.get("globalType") == GLOBAL_TYPES[context]
           and realm.get("document") is document_realm and realm.get("secure") is True
           and realm.get("origin") == expected_origin, "A real expected secure JavaScript realm is required")
    ensure(realm.get("embedded") is (context in {"iframe", "oopif"}), "Main/iframe execution was not distinguished")
    if modes["speech"] and document_realm:
        ensure(isinstance(realm.get("userActivation"), dict) and realm["userActivation"].get("hasBeenActive") is True,
               "Speech must execute in an actually activated diagnostic frame")
    coverage = validate_device(value["device"])
    coverage.update(validate_rendering(value["rendering"], modes, document_realm, fake_attested))
    coverage["screen"] = validate_screen(value["screen"], document_realm)
    validate_device_screen(value["device"], value["screen"])
    if "readback" in value:
        coverage["readback"] = validate_readback(value["readback"], document_realm)
        coverage["gpu_readback"] = validate_gpu_readback(value["device"], document_realm)
    return normalized_sample(value), coverage


def validate_extended(value, modes, fake_attested=False):
    bounded_json(value)
    ensure(isinstance(value, dict) and set(value) == {"version", "modes", "realms", "active"}
           and type(value["version"]) is int and value["version"] == 1 and value["modes"] == modes,
           "The versioned extended probe and explicit modes are required")
    ensure(isinstance(value["modes"], dict) and set(value["modes"]) == set(modes)
           and all(type(item) is bool for item in value["modes"].values()), "Fingerprint modes must be explicit booleans")
    active = value["active"]
    ensure(isinstance(active, dict) and set(active) == {"localFonts", "remoteFont", "mediaCapture", "nativeScreenEvents"}
           and all(isinstance(item, dict) and item.get("status") == "not_verified"
                   and isinstance(item.get("reason"), str) for item in active.values()),
           "Active operations require explicit missing-proof coverage until their native hook executes")
    ensure(isinstance(value["realms"], dict) and set(value["realms"]) == set(REALMS), "Every realm needs explicit coverage")
    normalized, coverage = {}, {}
    for context in REALMS:
        observation = value["realms"][context]
        ensure(isinstance(observation, dict), "Each realm observation must be an object")
        if observation.get("status") == "executed":
            normalized[context], api = validate_sample(observation.get("value"), context, modes, fake_attested)
            coverage[context] = {"status": "executed", "api": api}
        else:
            ensure(context not in BASELINE_REALMS and observation.get("status") == "not_verified"
                   and isinstance(observation.get("reason"), str), "An actual baseline JavaScript realm failed")
            coverage[context] = observation
    common_keys = ("hardwareConcurrency", "deviceMemory", "language", "languages", "timezone", "webgl", "webgl2")
    main = normalized["main"]["device"]
    for context in BASELINE_REALMS[1:]:
        other = normalized[context]["device"]
        ensure(all(main.get(key) == other.get(key) for key in common_keys),
               "Device identity disagrees across matching real execution contexts")
    main_screen, frame_screen = normalized["main"]["screen"], normalized["iframe"]["screen"]
    if main_screen.get("executed") and frame_screen.get("executed"):
        main_value, frame_value = main_screen["value"], frame_screen["value"]
        if main_value.get("kind") == "cm-screen-v1" or frame_value.get("kind") == "cm-screen-v1":
            ensure(main_value["screen"] == frame_value["screen"] and all(
                main_value["window"][key] == frame_value["window"][key]
                for key in ("outerWidth", "outerHeight", "devicePixelRatio")),
                "A legacy same-account iframe observed another virtual monitor")
        else:
            keys = ("width", "height", "availWidth", "availHeight", "availLeft", "availTop", "colorDepth", "pixelDepth")
            ensure(all(main_value["screen"].get(key) == frame_value["screen"].get(key) for key in keys)
                   and main_value["window"]["devicePixelRatio"] == frame_value["window"]["devicePixelRatio"],
                   "A same-account iframe disagrees about its native display or page zoom")
    return normalized, coverage


def compare_rounds(rounds):
    accounts = sorted({account for account, _ in rounds})
    ensure(len(accounts) == 3 and all((account, phase) in rounds for account in accounts for phase in (1, 2)),
           "Three dedicated accounts must each complete two clean starts")
    identity = {key: {context: account_identity_sample(sample) for context, sample in value.items()}
                for key, value in rounds.items()}
    raw_stable = {account: rounds[(account, 1)] == rounds[(account, 2)] for account in accounts}
    stable = {account: identity[(account, 1)] == identity[(account, 2)] for account in accounts}
    unique = {context: len({digest(identity[(account, 1)][context]) for account in accounts}) == 3
              for context in BASELINE_REALMS}
    return {"accounts": 3, "two_starts_completed": True, "stable_restarts": stable,
            "stability_scope": "account_identity_excluding_native_screen_environment",
            "raw_observation_stable_restarts": raw_stable,
            "native_screen_environment_changes": {account: {context: native_screen_changes(
                rounds[(account, 1)][context], rounds[(account, 2)][context]) for context in BASELINE_REALMS}
                for account in accounts},
            "aggregate_unique_per_realm": unique,
            "baseline_passed": all(stable.values()) and all(unique.values())}
