"""Strict virtual media evidence; actual pixels/PCM are checked separately from identity."""

import hashlib
import json
import math
import re

from .media_assets import MEDIA_EVIDENCE_LIMIT
from .media_audio import check_audio, number
from .media_png import decode_png, require
from .media_video import check_video
from .media_processed import check as processed_audio
from .media_lifecycle import check as permission_lifecycle

HASH = re.compile(r"[0-9a-f]{64}\Z")
TOKEN = re.compile(r"[A-Za-z0-9_-]{1,128}\Z")
KINDS = {"audioinput", "videoinput", "audiooutput"}
ALLOW = {"main": "", "iframe": "camera 'self'; microphone 'self'; geolocation 'none'",
         "oopif": "camera https://example.org; microphone https://example.org; geolocation 'none'"}
VIDEO = {"width": 640, "height": 480, "frameRate": 30, "aspectRatio": 4 / 3}
AUDIO = {"sampleRate": 48000, "channelCount": 1, "sampleSize": 16, "latency": 0.01}


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()).hexdigest()


def bounded(value):
    budget = [1000000]
    def visit(item, depth):
        budget[0] -= 1
        require(budget[0] >= 0 and depth <= 18, "Virtual media structure exceeded its bound")
        if item is None or type(item) in {bool, int}: return
        if type(item) is float: require(math.isfinite(item), "Nonfinite virtual media metadata")
        elif isinstance(item, str): require(len(item) <= 4096, "Virtual media string exceeded its bound")
        elif isinstance(item, list):
            require(len(item) <= 524288, "Virtual media array exceeded its bound")
            for child in item: visit(child, depth + 1)
        elif isinstance(item, dict):
            require(len(item) <= 128 and all(isinstance(key, str) and len(key) <= 128 for key in item),
                    "Virtual media object exceeded its bound")
            for child in item.values(): visit(child, depth + 1)
        else: raise ValueError("Ordinary bounded media JSON is required")
    visit(value, 0)
    require(len(json.dumps(value, separators=(",", ":"), allow_nan=False).encode()) <= MEDIA_EVIDENCE_LIMIT,
            "Virtual media evidence exceeded its dedicated byte bound")


def native_proof(value, role, manifest, proofs):
    fields = {"context", "privateMediaSampleSha256", "origin", "mainTargetId", "targetId", "mainFrameId",
              "frameId", "parentFrameId", "executionContextId", "targetType", "parentPolicy",
              "permissionOrigin", "permissionSettings"}
    require(isinstance(value, dict) and set(value) in (fields, fields | {"permissionParameters"}) and value["context"] == role,
            "Exact native virtual media target proof is required")
    origin = "https://example.org" if role == "oopif" else "https://example.com"
    require(value["privateMediaSampleSha256"] == manifest.get("media_source_sha256")
            and isinstance(value["privateMediaSampleSha256"], str) and HASH.fullmatch(value["privateMediaSampleSha256"])
            and value["origin"] == value["permissionOrigin"] == origin
            and value["permissionSettings"] == {"camera": "granted", "microphone": "granted"}
            and value["parentPolicy"] == ALLOW[role], "Native media source, delegated origin, or permission differs")
    if "permissionParameters" in value:
        require(value["permissionParameters"] == {"origin": "https://example.com", "embeddedOrigin": origin},
                "Native permission embedding/requesting parameters differ")
    require(all(isinstance(value[key], str) and TOKEN.fullmatch(value[key]) for key in
            ("mainTargetId", "targetId", "mainFrameId", "frameId"))
            and type(value["executionContextId"]) is int and 0 < value["executionContextId"] < 2**32
            and value["mainTargetId"] == value["mainFrameId"], "Native media frame/context tokens are invalid")
    if role == "main":
        require(value["targetType"] == "page" and value["targetId"] == value["frameId"] == value["mainFrameId"]
                and value["parentFrameId"] is None, "Actual media main target is not the owned top-level page")
    elif role == "iframe":
        require(value["targetType"] == "page" and value["targetId"] == value["mainTargetId"]
                and value["frameId"] != value["mainFrameId"] and value["parentFrameId"] == value["mainFrameId"],
                "Actual same-origin media iframe is not linked to the native parent")
    else:
        oop = proofs.get("oopProof", {})
        require(value["targetType"] == "iframe" and value["targetId"] == value["frameId"]
                and value["targetId"] != value["mainTargetId"] and value["parentFrameId"] == value["mainFrameId"]
                and all(value[key] == oop.get(other) for key, other in
                        (("mainTargetId", "mainTargetId"), ("targetId", "iframeTargetId"),
                         ("mainFrameId", "mainFrameId"), ("frameId", "frameId"))),
                "Virtual media did not execute in the separately attested real OOP target")
    return origin


def devices(value):
    require(isinstance(value, list) and len(value) == 3 and all(isinstance(item, dict) for item in value),
            "Each attested device kind must expose exactly one real-backed virtual entry")
    result = {}
    for item in value:
        require(set(item) == {"kind", "deviceId", "groupId", "label"} and isinstance(item["kind"], str)
                and item["kind"] in KINDS and item["kind"] not in result
                and all(isinstance(item[key], str) and HASH.fullmatch(item[key]) for key in ("deviceId", "groupId"))
                and isinstance(item["label"], str) and 0 < len(item["label"]) <= 256,
                "Public virtual device identity or cardinality is invalid")
        category = {"audioinput": "Microphone", "videoinput": "Camera", "audiooutput": "Speaker"}[item["kind"]]
        require(re.fullmatch(category + r" [0-9a-f]{16}", item["label"]) is not None,
                "A physical device label bypassed the stable account alias")
        result[item["kind"]] = item
    require(len({item["deviceId"] for item in value}) == 3 and len({item["groupId"] for item in value}) == 1,
            "Virtual kind IDs or aggregate group membership disagree")
    return result


def settings(value, kind, entries, processing=None):
    require(isinstance(value, dict), "Actual track settings are required")
    expected = VIDEO if kind == "video" else AUDIO
    require(all(number(value.get(key)) and abs(value[key] - target) <= 1e-10 for key, target in expected.items()),
            "Actual track settings disagree with the fixed capture output")
    entry = entries["videoinput" if kind == "video" else "audioinput"]
    require(value.get("deviceId") == entry["deviceId"] and value.get("groupId") == entry["groupId"],
            "Actual capture selected another public device ID or document group")
    if kind == "audio":
        expected_controls = {"echoCancellation": False if processing is None else processing,
                             "autoGainControl": processing is not None, "noiseSuppression": processing is not None}
        require(all(value.get(key) == wanted and type(value.get(key)) is type(wanted) for key, wanted in expected_controls.items()),
                "Actual diagnostic microphone processing differs from its native request")
    return {key: value[key] for key in expected}


def capabilities(value, kind, entries):
    require(isinstance(value, dict), "Actual track capabilities are required")
    expected = VIDEO if kind == "video" else AUDIO
    for key, target in expected.items():
        item = value.get(key)
        require(isinstance(item, dict) and set(item) == {"min", "max"}
                and all(number(item[field]) and abs(item[field] - target) <= 1e-10 for field in ("min", "max")),
                "Public capture capabilities disclose a variable physical format")
    entry = entries["videoinput" if kind == "video" else "audioinput"]
    require(value.get("deviceId") == entry["deviceId"] and value.get("groupId") == entry["groupId"],
            "Capability IDs disagree with selected capture and enumeration")
    if kind == "video":
        require(value.get("facingMode") == [] and value.get("resizeMode") == ["crop-and-scale"],
                "Fixed virtual camera facing/resize semantics differ")
        modes = {"whiteBalanceMode", "exposureMode", "focusMode"}
        controls = {"exposureCompensation", "exposureTime", "colorTemperature", "iso", "brightness",
                    "contrast", "saturation", "sharpness", "focusDistance", "pan", "tilt", "zoom"}
        require(set(value) <= {*expected, "deviceId", "groupId", "facingMode", "resizeMode", "torch", *modes, *controls},
                "Unexpected public video capability may disclose physical camera information")
        require(all(value[key] == [] for key in modes if key in value)
                and ("torch" not in value or value["torch"] is False),
                "Unsupported physical camera controls were exposed")
        for key in controls & value.keys():
            item = value[key]
            require(isinstance(item, dict) and set(item) in ({"min", "max"}, {"min", "max", "step"})
                    and all(number(child) and child == 0 for child in item.values()),
                    "Physical camera adjustment ranges leaked into the fixed virtual capture")
    else:
        echo = value.get("echoCancellation")
        require(isinstance(echo, list) and echo in ([True, False], [True, False, "remote-only"])
                and all(type(child) is bool for child in echo[:2]),
                "Physical-only AEC or unexpected microphone processing modes leaked into the virtual profile")
        require(all(value.get(key) == [True, False] and all(type(child) is bool for child in value[key])
                    for key in ("autoGainControl", "noiseSuppression"))
                and ("voiceIsolation" not in value or value["voiceIsolation"] == [False]
                     and all(type(child) is bool for child in value["voiceIsolation"]))
                and set(value) <= {*expected, "deviceId", "groupId", "echoCancellation", "autoGainControl",
                                   "noiseSuppression", "voiceIsolation"},
                "Actual microphone software controls or public capability fields differ")
    return {key: child for key, child in value.items() if key not in {"deviceId", "groupId"}}


def fulfilled(value, label, gaps):
    require(isinstance(value, dict) and isinstance(value.get("status"), str)
            and value["status"] in {"fulfilled", "rejected", "not_exposed"},
            "Explicit actual " + label + " coverage is required")
    if value["status"] != "fulfilled":
        if value["status"] == "rejected":
            require(isinstance(value.get("error"), dict) and isinstance(value["error"].get("name"), str),
                    "Rejected media API lacks its real error")
        gaps.append(label + ":" + value["status"])
        return None
    return value.get("value")


def rejected(value, name, constraint=None):
    require(isinstance(value, dict) and value.get("status") == "rejected" and isinstance(value.get("error"), dict)
            and value["error"].get("name") in name
            and (constraint is None or value["error"].get("constraint") == constraint),
            "Unsupported logical media constraints did not reject with their actual API error")


def requested_constraints(value, kind, entries):
    expected = {"width": 640, "height": 480, "frameRate": 30} if kind == "video" else {
        "sampleRate": 48000, "channelCount": 1, "echoCancellation": False,
        "autoGainControl": False, "noiseSuppression": False}
    expected["deviceId"] = entries["videoinput" if kind == "video" else "audioinput"]["deviceId"]
    require(isinstance(value, dict) and set(value) == set(expected), "Actual getConstraints lost the original logical request")
    for key, wanted in expected.items():
        item = value[key]
        require(isinstance(item, dict) and set(item) == {"exact"} and item["exact"] == wanted
                and (type(item["exact"]) is bool if type(wanted) is bool else
                     isinstance(item["exact"], str) if isinstance(wanted, str) else number(item["exact"])),
                "Actual logical exact constraint was replaced by a physical source request")


def photo(value):
    require(isinstance(value, dict) and set(value) == {"capabilities", "settings", "frame", "photo"},
            "Actual ImageCapture capability, frame and encoded photo observations are required")
    require(isinstance(value["capabilities"], dict) and isinstance(value["settings"], dict),
            "Actual ImageCapture ranges and settings are missing")
    for key, size in (("imageWidth", 640), ("imageHeight", 480)):
        item = value["capabilities"].get(key)
        require(isinstance(item, dict) and item.get("min") == item.get("max") == size
                and type(item.get("step")) in {int, float} and item["step"] in {0, 1}
                and value["settings"].get(key) == size, "ImageCapture actual settings/capabilities dimensions differ")
    require(value["capabilities"].get("redEyeReduction") == "never"
            and value["capabilities"].get("fillLightMode") == ["off"]
            and value["frame"] == {"width": 640, "height": 480}, "Actual ImageCapture frame or supported controls differ")
    encoded = value["photo"]
    require(isinstance(encoded, dict) and encoded.get("type") == "image/png"
            and encoded.get("width") == 640 and encoded.get("height") == 480
            and type(encoded.get("bytes")) is int, "Decoded ImageCapture Blob is not the actual fixed PNG")
    return decode_png(encoded.get("png"), expected_bytes=encoded["bytes"])


def validate(value, role, manifest, proofs):
    bounded(value)
    require(isinstance(value, dict) and set(value) in ({"version", "native", "sample"},
            {"version", "native", "sample", "permissionLifecycle"})
            and type(value.get("version")) is int and value["version"] == 1, "Versioned private media observation is required")
    origin = native_proof(value["native"], role, manifest, proofs)
    attestation = proofs.get("attestation", {})
    require(type(attestation.get("version")) is int and attestation["version"] == 1 and attestation.get("fakeMedia") is True
            and attestation.get("diagnosticNative") is True
            and attestation.get("privateSampleSha256") == manifest.get("sample_source_sha256")
            and isinstance(attestation.get("nativeFlags"), dict)
            and set(attestation["nativeFlags"]) == {"fakeDevice", "noSandboxAbsent", "remoteDebuggingPipe"}
            and all(item is True for item in attestation["nativeFlags"].values())
            and proofs.get("permissions", {}).get("queries", {}).get("camera") == "granted"
            and proofs.get("permissions", {}).get("queries", {}).get("microphone") == "granted",
            "A prior validated native fake-device attestation and Main permission proof are required")
    sample = value["sample"]
    require(isinstance(sample, dict) and set(sample) == {"kind", "realm", "value"}
            and sample["kind"] == "cm-virtual-media-observation-v1", "Actual standalone media sample is missing")
    realm = sample["realm"]
    require(isinstance(realm, dict) and realm.get("globalType") == "Window" and realm.get("document") is True
            and realm.get("origin") == origin and realm.get("secure") is True
            and realm.get("embedded") is (role != "main") and realm.get("active") is True and realm.get("visible") is True
            and realm.get("permissions") == {"camera": "granted", "microphone": "granted"}
            and realm.get("policy") == {"camera": True, "microphone": True}
            and isinstance(realm.get("locationOrigin"), str)
            and realm["locationOrigin"] in ({"null", origin} if role == "iframe" else {origin}),
            "Virtual media did not execute in the actually active, permitted, delegated secure document")
    payload = sample["value"]
    require(isinstance(payload, dict) and payload.get("kind") == "cm-account-capture-v1"
            and type(payload.get("version")) is int and payload["version"] == 1
            and payload.get("requiresNativeAttestation") is True, "Actual versioned native capture probe is required")
    gaps, coverage, identities = [], {}, {}
    if "permissionParameters" not in value["native"]: gaps.append("initial_permission_pair:not_verified")
    if payload.get("status") != "executed":
        require(payload.get("status") in {"error", "not_exposed"}, "Selected virtual capture was not requested")
        return {"ready": False, "coverage": {"capture": payload["status"]}, "gaps": ["capture:" + payload["status"]],
                "identities": {}, "canonical": {}}
    require("error" not in payload and "cleanupError" not in payload, "Actual media probe failed or did not clean up")
    before, after = devices(payload.get("before")), devices(payload.get("after"))
    require(before == after, "Virtual device IDs/labels/groups changed when native capture started")
    for kind, entry in after.items():
        identities[kind + ".id"] = digest(entry["deviceId"])
        identities[kind + ".alias"] = digest(entry["label"])
    tracks = payload.get("tracks")
    require(isinstance(tracks, list) and len(tracks) == 2 and all(isinstance(item, dict) for item in tracks)
            and sorted(item.get("kind", "") for item in tracks) == ["audio", "video"], "Exactly two actual media tracks are required")
    canonical = {}
    inputs = payload.get("inputCapabilities")
    require(isinstance(inputs, list) and len(inputs) == 2 and all(isinstance(item, dict) for item in inputs)
            and sorted(item.get("kind", "") for item in inputs) == ["audioinput", "videoinput"],
            "Actual InputDeviceInfo.getCapabilities observations are required")
    for item in inputs:
        kind = "audio" if item["kind"] == "audioinput" else "video"
        require(item.get("deviceId") == after[item["kind"]]["deviceId"], "InputDeviceInfo selected another virtual ID")
        canonical[kind + ".deviceCapabilities"] = capabilities(item.get("capabilities"), kind, after)
    for track in tracks:
        kind = track["kind"]
        require(track.get("label") == after["audioinput" if kind == "audio" else "videoinput"]["label"],
                "Actual track and enumeration label aliases disagree")
        canonical[kind + ".settings"] = settings(track.get("settings"), kind, after)
        canonical[kind + ".capabilities"] = capabilities(track.get("capabilities"), kind, after)
        requested_constraints(track.get("constraints"), kind, after)
    for field in ("applyExact", "ideal"):
        result = fulfilled(payload.get(field), field, gaps)
        if result is not None:
            require(isinstance(result, dict) and set(result) == {"audio", "video"}, "Actual constraint result is incomplete")
            for kind in ("audio", "video"): settings(result[kind], kind, after)
    rejected(payload.get("incompatibleExact"), {"OverconstrainedError"}, "width")
    rejected(payload.get("incompatibleAudio"), {"OverconstrainedError"}, "sampleRate")
    frames = fulfilled(payload.get("frames"), "video_frames", gaps)
    if frames is not None:
        require(payload.get("frameSource") == "MediaStreamTrackProcessor", "Real track video frame source is required")
        coverage["video_frames"] = check_video(frames)
    audio = fulfilled(payload.get("audioFrames"), "audio_frames", gaps)
    if audio is not None: coverage["audio_frames"] = check_audio(audio)
    captured = fulfilled(payload.get("photo"), "image_capture", gaps)
    if captured is not None:
        coverage["image_capture"] = photo(captured)
        rejected(payload.get("invalidPhoto"), {"NotSupportedError", "OverconstrainedError"})
        rejected(payload.get("unsupportedPtz"), {"OverconstrainedError"}, "zoom")
    for label, maximum in (("videoStop", 4), ("audioStop", 32)):
        item = payload.get(label)
        if item is None and (frames is None if label == "videoStop" else audio is None):
            gaps.append(label + ":not_verified"); continue
        if isinstance(item, dict) and item.get("status") == "rejected":
            gaps.append(label + ":rejected"); continue
        require(isinstance(item, dict) and item.get("trackState") == "ended" and item.get("readableDone") is True
                and type(item.get("drainedFrames")) is int and 0 <= item["drainedFrames"] < maximum,
                "Actual stopped track readable did not reach bounded native EOF")
        coverage[label] = "executed_eof"
    require(isinstance(payload.get("afterSettings"), dict), "Actual final settings are missing")
    for kind in ("audio", "video"): settings(payload["afterSettings"].get(kind), kind, after)
    audio_capabilities = next(track["capabilities"]["echoCancellation"] for track in tracks if track["kind"] == "audio")
    coverage["processed_audio"] = processed_audio(payload.get("processedAudio"), after, audio_capabilities, settings, fulfilled, gaps)
    coverage["permission_lifecycle"] = permission_lifecycle(payload.get("permissionLifecycle"),
        value.get("permissionLifecycle"), value["native"], after, settings, gaps)
    stopped = payload.get("stopped")
    require(isinstance(stopped, list) and len(stopped) == 2 and all(isinstance(item, dict) for item in stopped)
            and sorted((item.get("kind"), item.get("state")) for item in stopped) == [("audio", "ended"), ("video", "ended")]
            and type(payload.get("devicechangeCount")) is int and 0 <= payload["devicechangeCount"] <= 32,
            "Native capture cleanup or bounded actual devicechange observation differs")
    if "devicechangeBeforeLifecycle" not in payload:
        gaps.append("devicechange_before_permissions:not_verified")
    else:
        require(type(payload["devicechangeBeforeLifecycle"]) is int and payload["devicechangeBeforeLifecycle"] == 0,
                "Fixed virtual devices changed before the native permission lifecycle")
    coverage.update(capture="executed", identity="executed", constraints="executed")
    coverage["devicechange"] = {"observed": payload["devicechangeCount"], "physical_hotplug": "not_tested"}
    return {"ready": not gaps, "coverage": coverage, "gaps": gaps, "identities": identities, "canonical": canonical,
            "not_tested": ["AEC effectiveness without an echo reference", "real hardware drivers and physical unplug"]}
