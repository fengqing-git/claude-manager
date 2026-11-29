"""Verify copied capture planes, the real reader clock, and native YUV-to-RGB output."""

import hashlib

from .media_audio import number
from .media_clock import check_public_clock
from .media_png import bytes_value, require


def copied_pixels(value):
    require(isinstance(value, dict) and value.get("source") == "VideoFrame.copyTo" and value.get("format") == "I420"
            and type(value.get("width")) is int and value["width"] == 640
            and type(value.get("height")) is int and value["height"] == 480
            and value.get("visibleRect") == {"x": 0, "y": 0, "width": 640, "height": 480}
            and all(type(item) is int for item in value.get("visibleRect", {}).values()),
            "Copied native capture planes have another actual format or visible extent")
    raw = bytes_value(value.get("bytes"), 460800)
    require(type(value.get("allocationSize")) is int and value["allocationSize"] == len(raw) == 460800,
            "Actual I420 allocation does not match the complete 640x480 three-plane storage")
    layouts = value.get("layouts")
    expected = ((0, 640), (307200, 320), (384000, 320))
    require(isinstance(layouts, list) and len(layouts) == 3 and all(isinstance(item, dict)
            and set(item) == {"offset", "stride"} and type(item["offset"]) is int and type(item["stride"]) is int
            and (item["offset"], item["stride"]) == target for item, target in zip(layouts, expected)),
            "Actual I420 copy offsets/strides alias, truncate, or exceed the capture plane bounds")
    plane_values = [len(set(raw[start:end])) for start, end in ((0, 307200), (307200, 384000), (384000, 460800))]
    require(plane_values[0] >= 4 and max(plane_values[1:]) >= 4,
            "Attested fake video planes contain no actual varying luma/chroma signal")
    samples = value.get("rgbSamples")
    require(isinstance(samples, dict) and samples.get("source") == "VideoFrame.copyTo"
            and samples.get("format") == "RGBA" and samples.get("colorSpace") == "srgb"
            and type(samples.get("allocationSize")) is int and samples["allocationSize"] == 1228800
            and samples.get("layout") == {"offset": 0, "stride": 2560}
            and all(type(item) is int for item in samples.get("layout", {}).values())
            and isinstance(samples.get("points"), list)
            and len(samples["points"]) == 16, "Same-frame native RGB conversion samples are missing")
    maximum_error, colors = 0, set()
    for index, item in enumerate(samples["points"]):
        x, y = (8, 32, 608, 632)[index % 4], (8, 32, 448, 472)[index // 4]
        require(isinstance(item, dict) and type(item.get("x")) is int and type(item.get("y")) is int
                and (item["x"], item["y"]) == (x, y), "Native RGB samples did not cover the four diagnostic corner grids")
        rgba = bytes_value(item.get("rgba"), 4)
        require(len(rgba) == 4 and rgba[3] == 255, "Actual native RGB conversion has invalid storage or alpha")
        luma = raw[y * 640 + x]
        u = raw[307200 + (y // 2) * 320 + x // 2] - 128
        v = raw[384000 + (y // 2) * 320 + x // 2] - 128
        expected_rgb = (luma + 1.5748 * v, luma - 0.187324 * u - 0.468124 * v, luma + 1.8556 * u)
        expected_rgb = tuple(round(max(0, min(255, channel))) for channel in expected_rgb)
        error = max(abs(actual - wanted) for actual, wanted in zip(rgba[:3], expected_rgb))
        # The public full-range BT709 matrix permits native fixed-point rounding.
        require(error <= 3, "Same-frame native RGB output disagrees with actual BT709 full-range I420 pixels")
        maximum_error = max(maximum_error, error); colors.add(rgba[:3])
    require(len(colors) >= 4, "Actual native RGB capture samples do not contain the diagnostic image signal")
    return {"status": "executed", "bytes": len(raw), "planes": 3, "plane_unique_values": plane_values,
            "pixel_sha256": hashlib.sha256(raw).hexdigest(), "rgb_points": 16, "maximum_rgb_rounding_error": maximum_error}


def check_video(value):
    require(isinstance(value, list) and len(value) == 8, "Eight actual adapted video frames are required")
    stamps, observed = [], []
    color = {"primaries": "bt709", "transfer": "iec61966-2-1", "matrix": "bt709", "fullRange": True}
    for index, frame in enumerate(value):
        require(isinstance(frame, dict) and all(type(frame.get(key)) is int and frame[key] == expected
                for key, expected in (("codedWidth", 640), ("displayWidth", 640), ("codedHeight", 480), ("displayHeight", 480)))
                and frame.get("format") == "I420" and frame.get("colorSpace") == color
                and isinstance(frame.get("colorSpace"), dict) and frame["colorSpace"].get("fullRange") is True,
                "Actual video storage, display dimensions, format or SDR color processing differ")
        require(number(frame.get("timestamp")) and number(frame.get("observedAt"))
                and (frame.get("duration") is None or number(frame["duration"]) and abs(frame["duration"] - 1000000 / 30) <= 1),
                "Actual video timestamps or durations are invalid")
        require(index == 0 or "pixels" not in frame, "Only the first copied video frame may carry bounded raw pixels")
        stamps.append(frame["timestamp"]); observed.append(frame["observedAt"])
    clock = check_public_clock(stamps, 1000000, 30)
    require(all(right >= left for left, right in zip(observed, observed[1:]))
            and 170 <= observed[-1] - observed[0] <= 295,
            "Native video metadata or real reader cadence does not demonstrate 20-to-30 Hz adaptation")
    return {"frames": 8, "observed_span_ms": observed[-1] - observed[0], "timestamp_cadence_hz": 30,
            "public_clock": clock,
            "copied_pixels": copied_pixels(value[0].get("pixels"))}
