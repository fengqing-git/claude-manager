"""Check actual software-processing requests and raw PCM without claiming echo efficacy."""

from .media_audio import check_encoded_audio
from .media_png import require


def check(value, entries, echo_capabilities, settings, fulfilled, gaps):
    if value is None:
        gaps.append("processed_audio:not_verified")
        return {"status": "not_verified"}
    require(isinstance(value, dict) and set(value) == {"enabled", "remoteOnly"}, "Exact processing modes are required")
    coverage = {"echo_effectiveness": "not_verified_without_echo_reference"}
    for label, echo in (("enabled", True), ("remoteOnly", "remote-only")):
        item = value[label]
        if label == "remoteOnly" and "remote-only" not in echo_capabilities:
            require(item == {"status": "not_supported"}, "An unavailable true AEC mode must not be claimed")
            coverage[label] = {"status": "not_offered_by_native_capability"}
            continue
        result = fulfilled(item, "processed_audio." + label, gaps)
        if result is None: continue
        require(isinstance(result, dict) and set(result) == {"settings", "constraints", "audioFrames", "stop"},
                "Actual processed track settings, constraints, PCM, and stop proof are required")
        settings(result["settings"], "audio", entries, processing=echo)
        expected = {"sampleRate": 48000, "channelCount": 1, "deviceId": entries["audioinput"]["deviceId"],
                    "echoCancellation": echo, "autoGainControl": True, "noiseSuppression": True}
        require(isinstance(result["constraints"], dict) and set(result["constraints"]) == set(expected),
                "Actual processed getConstraints omitted the requested exact controls")
        for field, wanted in expected.items():
            item = result["constraints"][field]
            require(isinstance(item, dict) and set(item) == {"exact"} and item["exact"] == wanted
                    and type(item["exact"]) is type(wanted), "Actual processing constraints differ from the request")
        stopped = result["stop"]
        require(isinstance(stopped, dict) and set(stopped) == {"trackState", "readableDone", "drainedFrames"}
                and stopped["trackState"] == "ended" and stopped["readableDone"] is True
                and type(stopped["drainedFrames"]) is int and 0 <= stopped["drainedFrames"] < 32,
                "Processed microphone did not actually stop and reach EOF")
        coverage[label] = check_encoded_audio(result["audioFrames"], 64)
    return coverage
