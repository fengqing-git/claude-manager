"""Decode bounded packed pixels and independently evaluate color/alpha conversions."""

import hashlib
import math
import struct

FORMATS = {"RGBA": (1, (0, 1, 2, 3)), "BGRA": (1, (2, 1, 0, 3)),
           "RGBX": (1, (0, 1, 2, None)), "BGRX": (1, (2, 1, 0, None)),
           "RGBAF16": (2, (0, 1, 2, 3))}
SRGB_TO_P3 = ((0.82259287, 0.17753395, 0.00000000),
              (0.03319951, 0.96678350, 0.00000000),
              (0.01708535, 0.07239573, 0.91030148))
P3_TO_SRGB = ((1.22474527, -0.22490437, 0.00000000),
              (-0.04205797, 1.04208100, 0.00000000),
              (-0.01964227, -0.07865492, 1.09853719))


def require(value, message):
    if not value:
        raise ValueError(message)


def byte_array(value, size=None):
    require(isinstance(value, list) and 0 < len(value) <= 16384
            and all(type(item) is int and 0 <= item <= 255 for item in value)
            and (size is None or len(value) == size), "Actual packed pixel bytes are missing or invalid")
    return bytes(value)


def digest(value):
    return hashlib.sha256(value).hexdigest()


def decode(raw, size=1, order=(0, 1, 2, 3)):
    values = list(raw) if size == 1 else struct.unpack("<" + "e" * (len(raw) // 2), raw)
    require(len(values) % 4 == 0 and all(math.isfinite(item) for item in values), "Nonfinite or incomplete actual packed pixels")
    rows = []
    for offset in range(0, len(values), 4):
        rgba = tuple(values[offset + index] / (255 if size == 1 else 1) if index is not None else 1.0 for index in order)
        require(0 <= rgba[3] <= 1, "Actual packed pixel alpha is outside its legal range")
        rows.append(rgba)
    return rows


def packed(value, width, height, pixel_format):
    require(pixel_format in FORMATS, "The actual native packed format is not independently covered")
    size, order = FORMATS[pixel_format]
    expected = width * height * 4 * size
    require(isinstance(value, dict) and set(value) == {"allocationSize", "layouts", "bytes"}
            and type(value["allocationSize"]) is int and value["allocationSize"] == expected,
            "Actual native allocation does not match the copied pixel geometry")
    layout = value["layouts"]
    require(isinstance(layout, list) and len(layout) == 1 and isinstance(layout[0], dict)
            and set(layout[0]) == {"offset", "stride"} and type(layout[0]["offset"]) is int
            and type(layout[0]["stride"]) is int and layout[0] == {"offset": 0, "stride": width * 4 * size},
            "Actual packed pixel offset/stride is inconsistent with the returned bytes")
    raw = byte_array(value["bytes"], expected)
    pixels = decode(raw, size, order)
    canonical = b"".join(bytes(round(item * 255) for item in rgba) if size == 1
                         else struct.pack("<4e", *rgba) for rgba in pixels)
    return {"raw": raw, "pixels": pixels, "canonical": canonical, "size": size, "format": pixel_format}


def crop(pixels, source_width, x, y, width, height):
    require(type(source_width) is int and source_width > 0 and len(pixels) % source_width == 0
            and all(type(item) is int and item >= 0 for item in (x, y, width, height))
            and width > 0 and height > 0 and x + width <= source_width
            and y + height <= len(pixels) // source_width, "Pixel comparison crop exceeded the real source bounds")
    return [pixel for row in range(y, y + height) for pixel in
            pixels[row * source_width + x:row * source_width + x + width]]


def linear(value):
    sign = -1 if value < 0 else 1
    value = abs(value)
    return sign * (value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4)


def encoded(value):
    sign = -1 if value < 0 else 1
    value = abs(value)
    return sign * (value * 12.92 if value <= 0.0031308 else 1.055 * value ** (1 / 2.4) - 0.055)


def converted(pixels, source, target, clip=True):
    require(source in {"srgb", "display-p3"} and target in {"srgb", "display-p3"}, "Actual source/target color space is invalid")
    matrix = SRGB_TO_P3 if source == "srgb" else P3_TO_SRGB
    result = []
    for pixel in pixels:
        if pixel[3] == 0:
            result.append((0.0, 0.0, 0.0, 0.0)); continue
        channels = pixel[:3] if source == target else tuple(encoded(sum(weight * value for weight, value in
                   zip(row, map(linear, pixel[:3])))) for row in matrix)
        result.append(tuple(max(0, min(1, item)) if clip else item for item in channels) + (pixel[3],))
    return result


def compare(actual, expected, tolerance=3 / 255, half=False):
    require(len(actual) == len(expected), "Actual pixel storage does not match its source crop")
    for got, wanted in zip(actual, expected):
        require(got[3] == wanted[3] or not half and round(got[3] * 255) == round(wanted[3] * 255),
                "Canvas transfer changed actual alpha")
        if wanted[3] == 0:
            require(got == (0, 0, 0, 0), "Canvas transfer modified transparent pixel color")
            continue
        for actual_channel, expected_channel in zip(got[:3], wanted[:3]):
            allowance = tolerance if not half else max(2 ** -22, abs(expected_channel) / 1024 * 4)
            require(abs(actual_channel - expected_channel) * wanted[3] <= allowance * (wanted[3] if half else 1),
                    "Actual Canvas transfer colors disagree beyond native quantization")


def projection_matches(actual, reference):
    require(len(actual["pixels"]) == len(reference), "Projection reference crop does not match the native readback")
    bits = struct.unpack("<" + "H" * (len(actual["canonical"]) // 2), actual["canonical"]) if actual["size"] == 2 else None
    for index, (got, wanted) in enumerate(zip(actual["pixels"], reference)):
        alpha = round(wanted[3] * 255)
        if alpha == 0:
            continue
        for channel in range(3):
            mask = ((round(wanted[channel] * 255) * alpha + 127) // 255) & 1
            if bits is None:
                observed = ((round(got[channel] * 255) * round(got[3] * 255) + 127) // 255) & 1
                require(observed == mask, "Native Canvas color projection lost its original pixel coordinates or account domain")
            else:
                value = bits[index * 4 + channel]
                if value & 0x7c00 not in {0, 0x7c00}:
                    require(value & 1 == mask, "Native F16 Canvas transfer lost the account projection bit")


def drawing(alpha, color_space="srgb", extended=None):
    values = []
    for y in range(8):
        for x in range(16):
            a = (0, 0.25, 0.5, 0.75, 1)[(x + 2 * y) % 5] if alpha else 1
            rgb = ((29 + 17 * x + 3 * y) % 256, (71 + 7 * x + 13 * y) % 256, (131 + 11 * x + 5 * y) % 256)
            values.append(tuple(item / 255 for item in rgb) + (a,))
    result = converted(values, "srgb", color_space, clip=False)
    if extended is not None:
        for x, y, rgba in extended:
            result[y * 16 + x] = tuple(rgba)
    return result


def control_bytes():
    return bytes((index * 37 + 19) & 255 for index in range(8 * 4 * 4))


def native_alpha_roundtrip(raw):
    require(isinstance(raw, bytes) and 0 < len(raw) <= 16384 and len(raw) % 4 == 0,
            "Invalid unmarked native alpha conversion input")
    def f32(value):
        return struct.unpack("<f", struct.pack("<f", value))[0]
    # Match pinned Skia's normalized float32 reciprocal and nearest-even store.
    normalized = f32(1 / 255)
    output = bytearray()
    for offset in range(0, len(raw), 4):
        alpha = raw[offset + 3]
        reciprocal = f32(1 / f32(alpha * normalized)) if alpha else 0
        for channel in raw[offset:offset + 3]:
            premultiplied = (channel * alpha + 127) // 255
            straight = f32(f32(f32(premultiplied * normalized) * reciprocal) * 255)
            output.append(min(255, max(0, round(straight))))
        output.append(alpha)
    return bytes(output)
