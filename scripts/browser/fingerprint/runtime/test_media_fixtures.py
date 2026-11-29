"""Synthetic offline fixtures only; these never stand in for native capture acceptance."""

import copy
import base64
import hashlib
import struct
import zlib

from .media_validation import ALLOW, AUDIO, VIDEO


def sha(value):
    return hashlib.sha256(value.encode()).hexdigest()


def png(channels=3, width=640, height=480):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    pixels = bytearray()
    for y in range(height):
        pixels.append(0)
        for x in range(width):
            pixels.extend((20 + (x // 160) * 50, 40 + (y // 120) * 40, 80))
            if channels == 4: pixels.append(255)
    return list(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2 if channels == 3 else 6, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(bytes(pixels))) + chunk(b"IEND", b""))


def audio(rate=48000, tone=400):
    values = []
    for index in range(96 * 480):
        active = any(start <= index < start + 960 for start in (9600, 33600))
        values.append(0.9921875 if active and (index % round(rate / tone)) < round(rate / tone) // 2 else 0.0)
    return {"source": "AudioData.from.MediaStreamTrackProcessor", "frames": [
        {"sampleRate": 48000, "numberOfChannels": 1, "numberOfFrames": 480,
         "timestamp": 1000000 + index * 10000, "duration": 10000, "format": "f32-planar",
         "observedAt": 1000 + index * 10,
         "samples": list(struct.pack("<480f", *values[index * 480:(index + 1) * 480]))}
        for index in range(96)]}


def encoded_audio(count=64, offset=0):
    value = audio()
    value["frames"] = value["frames"][:count]
    for frame in value["frames"]:
        frame["pcmBase64"] = base64.b64encode(bytes(frame.pop("samples"))).decode()
        frame["observedAt"] += offset
    return value


def processing(settings, entries):
    result = {}
    for label, echo in (("enabled", True), ("remoteOnly", "remote-only")):
        wanted = {"sampleRate": 48000, "channelCount": 1, "deviceId": entries["audioinput"]["deviceId"],
                  "echoCancellation": echo, "autoGainControl": True, "noiseSuppression": True}
        result[label] = {"status": "fulfilled", "value": {
            "settings": {**copy.deepcopy(settings), **{key: wanted[key] for key in ("echoCancellation", "autoGainControl", "noiseSuppression")}},
            "constraints": {key: {"exact": value} for key, value in wanted.items()}, "audioFrames": encoded_audio(),
            "stop": {"trackState": "ended", "readableDone": True, "drainedFrames": 0}}}
    return result


def lifecycle(actual, frames, origin, native):
    def state(permission, suffix, ready):
        return {"origin": origin, "permissions": {"camera": permission, "microphone": permission},
                "tracks": [{"id": kind + suffix, "kind": kind, "state": ready} for kind in ("audio", "video")]}
    before = {"state": state("granted", "-original", "live"), "settings": copy.deepcopy(actual),
              "audioFrames": encoded_audio(8), "videoFrames": copy.deepcopy(frames[:2])}
    for frame in before["videoFrames"]: frame.pop("pixels", None)
    revoked_state = state("denied", "-original", "ended")
    revoked = {"state": revoked_state, "audioEOF": {"readableDone": True, "drainedFrames": 0},
        "videoEOF": {"readableDone": True, "drainedFrames": 0},
        "deniedCapture": {"status": "rejected", "error": {"name": "NotAllowedError"}},
        "ended": [{"id": kind + "-original", "kind": kind, "state": "ended", "trusted": True, "observedAt": 1200}
                  for kind in ("audio", "video")]}
    recovered = {"state": state("granted", "-recovered", "live"), "settings": copy.deepcopy(actual),
                 "audioFrames": encoded_audio(64, 1000), "videoFrames": copy.deepcopy(frames[:4])}
    for frame in recovered["videoFrames"]:
        frame.pop("pixels", None); frame["observedAt"] += 1000
    result = {"before": before, "revoked": {"status": "fulfilled", "value": revoked},
        "restoreReady": copy.deepcopy(revoked_state), "recovered": {"status": "fulfilled", "value": recovered},
        "permissionEvents": [{"permission": name, "state": setting, "trusted": True, "observedAt": at}
            for setting, at in (("denied", 1200), ("granted", 1300)) for name in ("camera", "microphone")]}
    proof = {"version": 1, "method": "Browser.setPermission", "origin": origin, "embeddingOrigin": "https://example.com",
        "targetId": native["targetId"], "frameId": native["frameId"], "executionContextId": native["executionContextId"],
        "nonce": "c" * 32, "revokeReady": copy.deepcopy(before["state"]), "restoreReady": copy.deepcopy(revoked_state),
        "actions": [{"params": {"permission": {"name": name}, "setting": setting, "origin": "https://example.com",
                    "embeddedOrigin": origin}, "result": {}}
                    for setting in ("denied", "granted") for name in ("camera", "microphone")],
        "cleanupActions": [], "privateCleanup": True}
    return {"status": "fulfilled", "value": result}, proof


def video_pixels():
    data = bytearray(20 + 55 * (x // 160) + 10 * (y // 120) for y in range(480) for x in range(640))
    data.extend(80 + 40 * (x // 80) for y in range(240) for x in range(320))
    data.extend(70 + 45 * (y // 60) for y in range(240) for x in range(320))
    points = []
    for index in range(16):
        x, y = (8, 32, 608, 632)[index % 4], (8, 32, 448, 472)[index // 4]
        luma, u, v = data[y * 640 + x], data[307200 + y // 2 * 320 + x // 2] - 128, data[384000 + y // 2 * 320 + x // 2] - 128
        rgb = [round(max(0, min(255, item))) for item in
               (luma + 1.5748 * v, luma - 0.187324 * u - 0.468124 * v, luma + 1.8556 * u)]
        points.append({"x": x, "y": y, "rgba": rgb + [255]})
    return {"source": "VideoFrame.copyTo", "format": "I420", "width": 640, "height": 480,
            "visibleRect": {"x": 0, "y": 0, "width": 640, "height": 480},
            "allocationSize": len(data), "layouts": [{"offset": 0, "stride": 640},
                {"offset": 307200, "stride": 320}, {"offset": 384000, "stride": 320}],
            "bytes": list(data), "rgbSamples": {"source": "VideoFrame.copyTo", "format": "RGBA", "colorSpace": "srgb",
                "allocationSize": 1228800, "layout": {"offset": 0, "stride": 2560}, "points": points}}


def manifest():
    return {"virtual_media": True, "media_profile_version": 1, "modes": {"fonts": False, "speech": False, "media": True},
            "media_source_sha256": "a" * 64, "sample_source_sha256": "b" * 64}


def proofs():
    return {"attestation": {"version": 1, "diagnosticNative": True, "fakeMedia": True,
               "privateSampleSha256": "b" * 64,
               "nativeFlags": {"fakeDevice": True, "noSandboxAbsent": True, "remoteDebuggingPipe": True}},
            "permissions": {"origin": "https://example.com", "queries": {"camera": "granted", "microphone": "granted"}},
            "oopProof": {"mainTargetId": "main-target", "iframeTargetId": "oop-target",
                         "mainFrameId": "main-target", "frameId": "oop-target"}}


def observation(account="one", phase=1, role="main"):
    origin = "https://example.org" if role == "oopif" else "https://example.com"
    entries = [{"kind": kind, "deviceId": sha(account + origin + kind),
                "groupId": sha(account + str(phase) + role),
                "label": label + " " + sha(account + origin + kind + "label")[:16]}
               for kind, label in (("audioinput", "Microphone"), ("videoinput", "Camera"), ("audiooutput", "Speaker"))]
    by_kind = {item["kind"]: item for item in entries}
    actual, tracks, input_capabilities = {}, [], []
    for kind, profile, device_kind in (("audio", AUDIO, "audioinput"), ("video", VIDEO, "videoinput")):
        entry = by_kind[device_kind]
        settings = {**profile, "deviceId": entry["deviceId"], "groupId": entry["groupId"]}
        capabilities = {key: {"min": value, "max": value} for key, value in profile.items()}
        capabilities.update(deviceId=entry["deviceId"], groupId=entry["groupId"])
        constraints = {key: {"exact": profile[key]} for key in (("width", "height", "frameRate")
                      if kind == "video" else ("sampleRate", "channelCount"))}
        constraints["deviceId"] = {"exact": entry["deviceId"]}
        if kind == "audio":
            settings.update(echoCancellation=False, autoGainControl=False, noiseSuppression=False)
            capabilities.update(echoCancellation=[True, False, "remote-only"], autoGainControl=[True, False],
                                noiseSuppression=[True, False], voiceIsolation=[False])
            for field in ("echoCancellation", "autoGainControl", "noiseSuppression"): constraints[field] = {"exact": False}
        else:
            capabilities.update(facingMode=[], resizeMode=["crop-and-scale"])
        actual[kind] = settings
        tracks.append({"kind": kind, "label": entry["label"], "settings": settings,
                       "capabilities": capabilities, "constraints": constraints})
        input_capabilities.append({"kind": device_kind, "deviceId": entry["deviceId"], "capabilities": copy.deepcopy(capabilities)})
    photo_bytes = png()
    payload = {"kind": "cm-account-capture-v1", "version": 1, "requiresNativeAttestation": True, "status": "executed",
        "before": copy.deepcopy(entries), "after": entries, "tracks": tracks, "inputCapabilities": input_capabilities,
        "applyExact": {"status": "fulfilled", "value": actual}, "ideal": {"status": "fulfilled", "value": copy.deepcopy(actual)},
        "incompatibleExact": {"status": "rejected", "error": {"name": "OverconstrainedError", "constraint": "width"}},
        "incompatibleAudio": {"status": "rejected", "error": {"name": "OverconstrainedError", "constraint": "sampleRate"}},
        "invalidPhoto": {"status": "rejected", "error": {"name": "NotSupportedError"}},
        "unsupportedPtz": {"status": "rejected", "error": {"name": "OverconstrainedError", "constraint": "zoom"}},
        "frameSource": "MediaStreamTrackProcessor", "frames": {"status": "fulfilled", "value": [
            {"codedWidth": 640, "codedHeight": 480, "displayWidth": 640, "displayHeight": 480,
             "timestamp": round(index * 1000000 / 30), "duration": 33333, "observedAt": 1000 + index * 1000 / 30,
             "format": "I420", "colorSpace": {"primaries": "bt709", "transfer": "iec61966-2-1", "matrix": "bt709", "fullRange": True}}
            for index in range(8)]},
        "audioFrames": {"status": "fulfilled", "value": audio()},
        "photo": {"status": "fulfilled", "value": {
            "capabilities": {"imageWidth": {"min": 640, "max": 640, "step": 0},
                             "imageHeight": {"min": 480, "max": 480, "step": 0},
                             "redEyeReduction": "never", "fillLightMode": ["off"]},
            "settings": {"imageWidth": 640, "imageHeight": 480}, "frame": {"width": 640, "height": 480},
            "photo": {"type": "image/png", "bytes": len(photo_bytes), "png": photo_bytes, "width": 640, "height": 480}}},
        "afterSettings": copy.deepcopy(actual), "videoStop": {"trackState": "ended", "readableDone": True, "drainedFrames": 0},
        "audioStop": {"trackState": "ended", "readableDone": True, "drainedFrames": 0},
        "stopped": [{"kind": "audio", "state": "ended"}, {"kind": "video", "state": "ended"}], "devicechangeCount": 0}
    payload["frames"]["value"][0]["pixels"] = video_pixels()
    frame_id = "main-target" if role == "main" else "same-frame" if role == "iframe" else "oop-target"
    native = {"context": role, "privateMediaSampleSha256": "a" * 64, "origin": origin,
        "mainTargetId": "main-target", "targetId": "oop-target" if role == "oopif" else "main-target",
        "mainFrameId": "main-target", "frameId": frame_id, "parentFrameId": None if role == "main" else "main-target",
        "executionContextId": 31, "targetType": "iframe" if role == "oopif" else "page", "parentPolicy": ALLOW[role],
        "permissionOrigin": origin, "permissionSettings": {"camera": "granted", "microphone": "granted"},
        "permissionParameters": {"origin": "https://example.com", "embeddedOrigin": origin}}
    realm = {"globalType": "Window", "document": True, "origin": origin, "locationOrigin": "null" if role == "iframe" else origin,
        "secure": True, "embedded": role != "main", "active": True, "visible": True,
        "permissions": {"camera": "granted", "microphone": "granted"}, "policy": {"camera": True, "microphone": True}}
    payload["processedAudio"] = processing(actual["audio"], by_kind)
    payload["devicechangeBeforeLifecycle"] = 0
    payload["permissionLifecycle"], native_lifecycle = lifecycle(actual, payload["frames"]["value"], origin, native)
    return {"version": 1, "native": native, "sample": {"kind": "cm-virtual-media-observation-v1", "realm": realm, "value": payload},
            "permissionLifecycle": native_lifecycle}
