"""Require native permission commands, trusted events, natural EOF and real recovery."""

import re

from .media_audio import check_encoded_audio, number
from .media_clock import check_public_clock
from .media_png import require

TOKEN = re.compile(r"[A-Za-z0-9_-]{1,128}\Z")


def operation(value, label, gaps):
    if value is None:
        gaps.append(label + ":not_verified"); return None
    require(isinstance(value, dict) and value.get("status") in {"fulfilled", "rejected", "not_exposed", "not_requested"},
            "Explicit actual permission lifecycle coverage is required")
    if value["status"] != "fulfilled":
        if value["status"] == "rejected":
            require(isinstance(value.get("error"), dict) and isinstance(value["error"].get("name"), str),
                    "Lifecycle failure must retain its actual API error")
        gaps.append(label + ":" + value["status"]); return None
    return value.get("value")


def state(value, origin, permission, track_state):
    require(isinstance(value, dict) and set(value) == {"origin", "permissions", "tracks"}
            and value["origin"] == origin and value["permissions"] == {"camera": permission, "microphone": permission},
            "Actual lifecycle document/permission state differs")
    tracks = value["tracks"]
    require(isinstance(tracks, list) and len(tracks) == 2 and all(isinstance(item, dict) for item in tracks)
            and sorted(item.get("kind", "") for item in tracks) == ["audio", "video"], "Two actual lifecycle tracks are required")
    for item in tracks:
        require(set(item) == {"id", "kind", "state"} and isinstance(item["id"], str) and TOKEN.fullmatch(item["id"])
                and item["state"] == track_state, "Actual permission lifecycle track identity/state differs")
    require(len({item["id"] for item in tracks}) == 2, "Audio and video lifecycle IDs must be distinct")
    return {item["kind"]: item["id"] for item in tracks}


def video(value, count):
    require(isinstance(value, list) and len(value) == count, "Real lifecycle camera frames are required")
    timestamps, observed = [], []
    color = {"primaries": "bt709", "transfer": "iec61966-2-1", "matrix": "bt709", "fullRange": True}
    for frame in value:
        require(isinstance(frame, dict) and set(frame) == {"codedWidth", "codedHeight", "displayWidth", "displayHeight",
                "timestamp", "duration", "format", "observedAt", "colorSpace"}
                and all(type(frame.get(key)) is int and frame[key] == expected
                for key, expected in (("codedWidth", 640), ("displayWidth", 640), ("codedHeight", 480), ("displayHeight", 480)))
                and frame.get("format") == "I420" and frame.get("colorSpace") == color,
                "Recovered camera frame is not the actual fixed SDR output")
        require(number(frame.get("timestamp")) and number(frame.get("duration"))
                and abs(frame["duration"] - 1000000 / 30) <= 1 and number(frame.get("observedAt")),
                "Actual recovered camera clocks are missing")
        timestamps.append(frame["timestamp"]); observed.append(frame["observedAt"])
    clock = check_public_clock(timestamps, 1000000, 30)
    require(all(right >= left for left, right in zip(observed, observed[1:]))
            and (count - 1) * 1000 / 30 * 0.65 <= observed[-1] - observed[0] <= (count - 1) * 1000 / 30 * 1.6 + 30,
            "Real recovered camera cadence or wall timing differs")
    return {"frames": count, "observed_span_ms": observed[-1] - observed[0], "public_clock": clock}


def check(value, native, document, entries, settings, gaps):
    result = operation(value, "permission_lifecycle", gaps)
    if result is None: return {"status": "not_verified"}
    require(isinstance(result, dict) and set(result) == {"before", "revoked", "restoreReady", "recovered", "permissionEvents"},
            "Actual permission revocation/recovery phases are required")
    fields = {"version", "method", "origin", "embeddingOrigin", "targetId", "frameId", "executionContextId",
              "nonce", "revokeReady", "restoreReady", "actions", "cleanupActions", "privateCleanup"}
    require(isinstance(native, dict) and set(native) == fields and type(native["version"]) is int and native["version"] == 1
            and native["method"] == "Browser.setPermission" and native["origin"] == document["origin"]
            and native["embeddingOrigin"] == "https://example.com" and native["targetId"] == document["targetId"]
            and native["frameId"] == document["frameId"] and native["executionContextId"] == document["executionContextId"]
            and type(native["executionContextId"]) is int
            and isinstance(native["nonce"], str) and re.fullmatch(r"[0-9a-f]{32}", native["nonce"])
            and native["cleanupActions"] == [] and native["privateCleanup"] is True,
            "Native permission commands must belong to the exact attested frame and private context")
    expected = [{"params": {"permission": {"name": name}, "setting": setting,
                 "origin": "https://example.com", "embeddedOrigin": document["origin"]}, "result": {}}
                for setting in ("denied", "granted") for name in ("camera", "microphone")]
    require(native["actions"] == expected, "Native permission withdrawal and restoration used another actual CDP pair")
    before = result["before"]
    require(isinstance(before, dict) and set(before) == {"audioFrames", "videoFrames", "settings", "state"}, "Actual live capture before revocation is missing")
    require(isinstance(before["settings"], dict) and set(before["settings"]) == {"audio", "video"}, "Live actual settings are missing")
    original_ids = state(before["state"], document["origin"], "granted", "live")
    require(native["revokeReady"] == before["state"], "Native revocation was not issued while these tracks were actually live")
    for kind in ("audio", "video"): settings(before["settings"].get(kind), kind, entries)
    coverage = {"before_audio": check_encoded_audio(before["audioFrames"], 8, signal=False),
                "before_video": video(before["videoFrames"], 2), "physical_hotplug": "not_tested"}
    revoked = operation(result["revoked"], "permission_revoked", gaps)
    recovered = operation(result["recovered"], "permission_recovered", gaps)
    if revoked is None or recovered is None: return coverage
    require(isinstance(revoked, dict) and set(revoked) == {"state", "audioEOF", "videoEOF", "deniedCapture", "ended"},
            "Actual revoked capture requires natural EOF and denied getUserMedia")
    require(state(revoked["state"], document["origin"], "denied", "ended") == original_ids
            and native["restoreReady"] == result["restoreReady"] == revoked["state"],
            "Permission restoration was issued before this original stream actually ended")
    for field, maximum in (("audioEOF", 32), ("videoEOF", 4)):
        item = revoked[field]
        require(isinstance(item, dict) and set(item) == {"readableDone", "drainedFrames"} and item["readableDone"] is True
                and type(item["drainedFrames"]) is int and 0 <= item["drainedFrames"] < maximum,
                "Revoked native track did not reach natural bounded EOF")
    denied = revoked["deniedCapture"]
    require(isinstance(denied, dict) and denied.get("status") == "rejected"
            and isinstance(denied.get("error"), dict) and denied["error"].get("name") == "NotAllowedError",
            "Native denied permission still allowed getUserMedia")
    ended = revoked["ended"]
    require(isinstance(ended, list) and len(ended) == 2 and all(isinstance(item, dict) for item in ended)
            and sorted(item.get("kind", "") for item in ended) == ["audio", "video"], "Both actual native ended events are required")
    first = max(before["audioFrames"]["frames"][-1]["observedAt"], before["videoFrames"][-1]["observedAt"])
    for item in ended:
        require(set(item) == {"id", "kind", "state", "trusted", "observedAt"}
                and item["id"] == original_ids[item["kind"]] and item["state"] == "ended" and item["trusted"] is True
                and number(item["observedAt"]) and item["observedAt"] >= first,
                "Manual stop or synthetic events cannot prove native permission revocation")
    require(isinstance(recovered, dict) and set(recovered) == {"audioFrames", "videoFrames", "settings", "state"},
            "New actual capture after permission recovery is missing")
    require(isinstance(recovered["settings"], dict) and set(recovered["settings"]) == {"audio", "video"}, "Recovered actual settings are missing")
    recovered_ids = state(recovered["state"], document["origin"], "granted", "live")
    require(not set(recovered_ids.values()) & set(original_ids.values()), "An ended track cannot be reused as recovered capture")
    for kind in ("audio", "video"): settings(recovered["settings"].get(kind), kind, entries)
    coverage.update(recovered_audio=check_encoded_audio(recovered["audioFrames"], 64),
                    recovered_video=video(recovered["videoFrames"], 4), natural_eof="executed", trusted_ended_events=2)
    events = result["permissionEvents"]
    require(isinstance(events, list) and len(events) == 4 and all(isinstance(item, dict) for item in events),
            "Actual denied/granted PermissionStatus change events are required")
    for name in ("camera", "microphone"):
        actual = [item for item in events if item.get("permission") == name]
        require([item.get("state") for item in actual] == ["denied", "granted"], "PermissionStatus transition order differs")
        for item in actual:
            require(set(item) == {"permission", "state", "trusted", "observedAt"} and item["trusted"] is True
                    and number(item["observedAt"]) and item["observedAt"] >= first,
                    "Synthetic permission events cannot prove actual browser changes")
        require(actual[0]["observedAt"] <= actual[1]["observedAt"], "Permission events reversed their real clock")
    last_ended = max(item["observedAt"] for item in ended)
    grant_times = [item["observedAt"] for item in events if item["state"] == "granted"]
    recovered_first = min(recovered["audioFrames"]["frames"][0]["observedAt"], recovered["videoFrames"][0]["observedAt"])
    require(min(grant_times) >= last_ended and recovered_first >= max(grant_times),
            "Cached pre-revocation frames cannot prove actual capture recovery")
    return {**coverage, "status": "executed", "permission_changes": 4,
            "driver_and_physical_unplug": "not_tested"}
