"""Exact fixture alpha conversions used by the pinned Skia scalar/NEON paths."""

import struct


def rounded(value, size):
    code = "e" if size == 2 else "f"
    return struct.unpack("<" + code, struct.pack("<" + code, value))[0]


def half_values(value):
    value = rounded(value, 4)
    nearest = rounded(value, 2)
    bits = struct.unpack("<H", struct.pack("<e", nearest))[0]
    truncated = struct.unpack("<e", struct.pack("<H", bits - int(nearest > value)))[0]
    return {nearest, truncated}


def fixture_byte(x, y, inserted=False):
    if x < 2:
        return 0
    return 255 if inserted and y == 3 and x >= 8 else (64, 128, 191, 255)[(x + y) % 4]


def expected_alphas(x, y, backing, output_size, inserted=False):
    value = fixture_byte(x, y, inserted)
    storage = {rounded(value / 255, 4)} if backing == "unorm8" else half_values(value / 255)
    if output_size == 1:
        return {int(item * 255 + 0.5) for item in storage}
    if output_size == 4:
        return {rounded(item, 4) for item in storage}
    return {item for member in storage for item in half_values(member)}


def unorm(value, maximum):
    return round(rounded(rounded(value, 4) * maximum, 4))


def bitmap_half_values(png_value, source_mask):
    value = unorm(png_value, 255) / 255
    result = set()
    for native in half_values(value):
        bits = struct.unpack("<H", struct.pack("<e", native))[0]
        if bits & 0x7c00 not in {0, 0x7c00}:
            bits = (bits & ~1) | source_mask
        result.add(struct.unpack("<e", struct.pack("<H", bits))[0])
    return result
