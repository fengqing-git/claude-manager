"""Check analyser bytes, f32 conversion, real signal spectra and untouched canaries."""

import hashlib
import math
import struct

from .readback_canvas import byte_array, require

EPSILON = 2 ** -23


def f32(value):
    return struct.unpack("<f", struct.pack("<f", value))[0]


def float_array(value, length):
    data = byte_array(value)
    require(len(data) == length * 4, "Actual Audio float buffer size disagrees")
    return data, struct.unpack("<" + "f" * length, data)


def byte_value(value):
    return int(min(255, max(0, value)))


def verify_spectrum(times, frequencies):
    windowed = [f32(value * f32(0.42 - 0.5 * math.cos(2 * math.pi * index / 128)
                + 0.08 * math.cos(4 * math.pi * index / 128))) for index, value in enumerate(times)]
    scale = sum(abs(value) for value in windowed) / 128
    # Bound f32 window/FFT rounding and the private two-bit analysis projections.
    tolerance = 8 * 128 * EPSILON * scale + 4 * EPSILON * max(map(abs, times))
    for bin_index, db in enumerate(frequencies):
        real = sum(value * math.cos(2 * math.pi * bin_index * index / 128)
                   for index, value in enumerate(windowed)) / 128
        imaginary = sum(value * math.sin(2 * math.pi * bin_index * index / 128)
                        for index, value in enumerate(windowed)) / 128
        expected = math.hypot(real, imaginary)
        observed = 0 if db == -math.inf else 10 ** (db / 20)
        require(abs(observed - expected) <= tolerance + observed * 8 * EPSILON,
                "Audio spectrum disagrees with the independently windowed time-domain signal")


def analyse(value, realtime=False, silence=False):
    require(isinstance(value, dict) and set(value) == {"fftSize", "frequencyBinCount", "minDecibels",
            "maxDecibels", "smoothing", "first", "repeated"}
            and type(value["fftSize"]) is int and value["fftSize"] == 128
            and type(value["frequencyBinCount"]) is int and value["frequencyBinCount"] == 64
            and value["minDecibels"] == -100 and value["maxDecibels"] == -30
            and value["smoothing"] == 0, "Owned Audio analysis configuration changed")
    first, repeated = value["first"], value["repeated"]
    require(isinstance(first, dict) and set(first) == {"time", "byteTime", "frequency", "byteFrequency"}
            and repeated == first, "Suspended analyser readback was not stable")
    time_raw, times = float_array(first["time"], 133)
    frequency_raw, frequencies = float_array(first["frequency"], 69)
    byte_time, byte_frequency = byte_array(first["byteTime"]), byte_array(first["byteFrequency"])
    require(len(byte_time) == 133 and len(byte_frequency) == 69,
            "Actual Audio byte buffer size disagrees")
    require(times[-5:] == (12345,) * 5 and frequencies[-5:] == (12345,) * 5
            and byte_time[-5:] == b"\xa5" * 5 and byte_frequency[-5:] == b"\xa5" * 5,
            "Audio readback wrote outside its destination range")
    times, frequencies = times[:128], frequencies[:64]
    require(all(math.isfinite(item) and abs(item) <= 1 + 3 * EPSILON for item in times),
            "Owned Audio time-domain signal is invalid")
    require(all(item == -math.inf or math.isfinite(item) and item <= 0 for item in frequencies),
            "Owned Audio spectrum contains an invalid magnitude")
    for index, item in enumerate(times):
        require(byte_time[index] == byte_value(f32(128 * f32(item + 1))),
                "Audio float/byte time-domain samples disagree")
    for index, item in enumerate(frequencies):
        # Pinned LinearToDecibels returns float; both getters receive the same f32 dB.
        expected = 0 if item == -math.inf else byte_value(255 * (item + 100) * (1.0 / 70))
        require(byte_frequency[index] == expected, "Audio float/byte frequency samples disagree")
    if silence:
        require(all(item == 0 for item in times) and all(item == -math.inf for item in frequencies)
                and byte_time[:128] == b"\x80" * 128 and byte_frequency[:64] == bytes(64),
                "Actual zero-source Audio analysis changed silence semantics")
    elif realtime:
        require(all(abs(item - 0.125) <= 3 * 2 ** -26 for item in times),
                "Realtime constant source differs from the actual analysed signal")
        verify_spectrum(times, frequencies)
    else:
        require(max(map(abs, times)) >= 0.8 and 0.2 <= sum(item * item for item in times) / 128 <= 0.5,
                "Offline triangle source was silent or had an incorrect amplitude")
        require(max(range(64), key=lambda index: frequencies[index]) in {2, 3, 4},
                "Offline triangle source has an incorrect dominant frequency")
        verify_spectrum(times, frequencies)
    return {"time": hashlib.sha256(time_raw[:512]).hexdigest(),
            "frequency": hashlib.sha256(frequency_raw[:256]).hexdigest(),
            "byteTime": hashlib.sha256(byte_time[:128]).hexdigest(),
            "byteFrequency": hashlib.sha256(byte_frequency[:64]).hexdigest()}


def validate_audio(value, document_realm):
    require(isinstance(value, dict) and set(value) == {"kind", "offline", "realtime"}
            and value["kind"] == "cm-audio-readback-v2", "Explicit Audio readback v2 evidence is required")
    identities, shared, coverage = {}, {}, {}
    for kind in ("offline", "realtime"):
        item = value[kind]
        require(isinstance(item, dict), "Missing actual Audio realm observation")
        if not document_realm:
            require(item == {"status": "not_exposed"}, "Worker Audio exposure was not correctly distinguished")
            coverage[kind] = "not_exposed_in_worker"
            continue
        require(item.get("status") == "executed" and "error" not in item and "cleanupError" not in item,
                "Requested real Audio analysis did not execute and clean up")
        require(item.get("sampleRate") == 44100, "Owned Audio sample rate changed")
        if kind == "realtime":
            require(set(item) == {"status", "state", "source", "framesAdvanced", "sampleRate", "analysis", "silenceAnalysis"}
                    and item["state"] == "suspended" and item["framesAdvanced"] is True
                    and item["source"] == "constant-0.125-muted-after-analyser",
                    "Realtime analysis needs frame advancement, native suspension and silence coverage")
            analyse(item["silenceAnalysis"], silence=True)
            coverage["realtime.silence"] = "exact_zero_negative_infinity_native_bytes_and_canaries"
        else:
            require(set(item) == {"status", "sampleRate", "length", "analysis", "rendered"},
                    "Incomplete offline Audio observation")
        result = analyse(item.get("analysis"), realtime=kind == "realtime")
        for domain in ("time", "frequency"):
            identities[kind + "." + domain] = result[domain]
        for domain in ("byteTime", "byteFrequency"):
            shared[kind + "." + domain] = result[domain]
        if kind == "offline":
            rendered = item["rendered"]
            require(isinstance(rendered, dict) and set(rendered) == {"sha256", "prefix", "channelCopy"}
                    and type(item["length"]) is int and item["length"] == 4096
                    and isinstance(rendered["sha256"], str) and len(rendered["sha256"]) == 64
                    and all(c in "0123456789abcdef" for c in rendered["sha256"]),
                    "Actual offline AudioBuffer hash is missing")
            prefix, samples = float_array(rendered["prefix"], 128)
            require(prefix == byte_array(rendered["channelCopy"]),
                    "AudioBuffer getChannelData/copyFromChannel disagree")
            require(all(math.isfinite(sample) and abs(sample) <= 0.125 + 3 * 2 ** -26 for sample in samples)
                    and sum(sample * sample for sample in samples) / 128 >= 0.0005,
                    "Owned offline rendering has an invalid muted-gain signal")
            identities["offline.rendered"] = rendered["sha256"]
            coverage["offline.rendered_hash"] = "observed_digest_prefix_and_channel_copy_checked"
        coverage[kind] = "raw_signal_spectrum_conversions_and_canaries_checked"
    return {"status": "executed" if document_realm else "not_exposed_in_worker",
            "coverage": coverage, "identities": identities, "quantized_shared_values": shared}
