"""Check actual AudioData clock, PCM storage, and the native diagnostic 400 Hz beep."""

import math
import base64
import statistics
import struct

from .media_clock import check_public_clock
from .media_png import bytes_value, require


def number(value):
    return type(value) in {int, float} and math.isfinite(value)


def check_audio(value):
    require(isinstance(value, dict) and value.get("source") == "AudioData.from.MediaStreamTrackProcessor",
            "Capture rate requires actual track AudioData, not an AudioContext declaration")
    frames = value.get("frames")
    require(isinstance(frames, list) and len(frames) == 96, "Actual 96-block microphone capture is required")
    samples, timestamps, observed = [], [], []
    for frame in frames:
        require(isinstance(frame, dict) and frame.get("sampleRate") == 48000
                and type(frame["sampleRate"]) is int and frame.get("numberOfChannels") == 1
                and type(frame["numberOfChannels"]) is int and frame.get("numberOfFrames") == 480
                and type(frame["numberOfFrames"]) is int and frame.get("format") in {"f32", "f32-planar"},
                "Native microphone AudioData format or 480-frame output block differs")
        require(number(frame.get("timestamp")) and number(frame.get("duration"))
                and abs(frame["duration"] - 10000) <= 1 and number(frame.get("observedAt")),
                "Actual microphone clock or observation times are missing")
        raw = bytes_value(frame.get("samples"), 1920)
        require(len(raw) == 1920, "PCM bytes do not match 480 actual mono f32 samples")
        values = struct.unpack("<480f", raw)
        require(all(math.isfinite(item) and abs(item) <= 2 for item in values), "Nonfinite or excessive actual PCM")
        samples.extend(values); timestamps.append(frame["timestamp"]); observed.append(frame["observedAt"])
    clock = check_public_clock(timestamps, 10000)
    require(all(right >= left for left, right in zip(observed, observed[1:]))
            and 700 <= observed[-1] - observed[0] <= 1400,
            "Actual microphone reader timing does not cover a real capture interval")
    active = [index for index, value in enumerate(samples) if abs(value) > 0.1]
    require(len(active) >= 200 and sum(abs(value) < 0.01 for value in samples) > len(samples) // 2,
            "Native fake microphone beep or silent intervals did not actually execute")
    groups = []
    for index in active:
        if not groups or index - groups[-1][-1] > 480:
            groups.append([])
        groups[-1].append(index)
    complete, frequencies = [], []
    for group in groups:
        if len(group) < 200:
            continue
        start, end = max(0, group[0] - 1), min(len(samples), group[-1] + 2)
        require(350 <= end - start <= 1700, "Native diagnostic beep duration differs from a 20 ms burst")
        segment = samples[start:end]
        threshold = (min(segment) + max(segment)) / 2
        edges = [index for index in range(1, len(segment)) if segment[index - 1] <= threshold < segment[index]]
        intervals = [right - left for left, right in zip(edges, edges[1:]) if right - left >= 40]
        require(len(intervals) >= 3, "Actual microphone waveform contains no independently measurable tone")
        frequency = 48000 / statistics.median(intervals)
        require(395 <= frequency <= 405, "PCM waveform disagrees with the real 400 Hz native fake source clock")
        frequencies.append(frequency); complete.append(start)
    require(complete and len(groups) <= 3, "Actual diagnostic beep bursts are missing or excessive")
    if len(complete) >= 2:
        require(all(0.42 <= (right - left) / 48000 <= 0.58 for left, right in zip(complete, complete[1:])),
                "Native fake microphone beep cadence differs from 500 ms")
    return {"status": "executed", "frames": 96, "actual_pcm_samples": len(samples),
            "sample_clock_hz": 48000, "observed_span_ms": observed[-1] - observed[0],
            "public_clock": clock,
            "tone_frequencies_hz": frequencies, "tone_bursts": len(complete)}


def check_encoded_audio(value, count, signal=True):
    require(isinstance(value, dict) and set(value) == {"source", "frames"}
            and value["source"] == "AudioData.from.MediaStreamTrackProcessor"
            and type(count) is int and count in {8, 64}, "Actual bounded native AudioData is required")
    frames = value["frames"]
    require(isinstance(frames, list) and len(frames) == count, "Actual processed/recovered PCM block count differs")
    samples, clocks, observed = [], [], []
    fields = {"sampleRate", "numberOfChannels", "numberOfFrames", "timestamp", "duration", "format", "observedAt", "pcmBase64"}
    for frame in frames:
        require(isinstance(frame, dict) and set(frame) == fields
                and all(type(frame[key]) is int and frame[key] == expected for key, expected in
                        (("sampleRate", 48000), ("numberOfChannels", 1), ("numberOfFrames", 480)))
                and frame["format"] in {"f32", "f32-planar"}, "Processed AudioData format is not real 48000 mono/480")
        require(number(frame["timestamp"]) and number(frame["duration"]) and abs(frame["duration"] - 10000) <= 1
                and number(frame["observedAt"]), "Processed PCM clock fields are missing")
        encoded = frame["pcmBase64"]
        require(isinstance(encoded, str) and len(encoded) == 2560, "Bounded raw f32 capture bytes are required")
        try: raw = base64.b64decode(encoded, validate=True)
        except (ValueError, UnicodeError) as error: raise ValueError("Malformed raw PCM encoding") from error
        require(len(raw) == 1920 and base64.b64encode(raw).decode() == encoded, "Raw PCM encoding is not canonical")
        values = struct.unpack("<480f", raw)
        require(all(math.isfinite(item) and abs(item) <= 2 for item in values), "Nonfinite or excessive processed PCM")
        samples.extend(values); clocks.append(frame["timestamp"]); observed.append(frame["observedAt"])
    clock = check_public_clock(clocks, 10000)
    span = observed[-1] - observed[0]
    require(all(right >= left for left, right in zip(observed, observed[1:]))
            and (count - 1) * 10 * 0.65 <= span <= (count - 1) * 16 + 30,
            "Processed/recovered PCM lacks an actual 48000 Hz sample and wall clock")
    energy = sum(value * value for value in samples)
    active = sum(abs(value) > 1e-7 for value in samples)
    require(not signal or active >= 32 and energy > 1e-10, "Processed/recovered native microphone output is silent")
    return {"status": "executed", "frames": count, "actual_pcm_samples": len(samples),
            "sample_clock_hz": 48000, "observed_span_ms": span,
            "maximum_clock_drift_us": clock["maximum_offset_from_first_us"], "public_clock": clock,
            "nonzero_samples": active, "rms": math.sqrt(energy / len(samples))}
