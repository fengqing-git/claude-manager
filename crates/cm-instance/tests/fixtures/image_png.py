"""Synthetic PNG creation and bounded pixel fingerprints; no third-party dependencies."""

import hashlib
import struct
import zlib

SIDE = 32


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def create(nonce):
    colors = hashlib.sha256(nonce.encode("ascii")).digest()
    rows = bytearray()
    for y in range(SIDE):
        rows.append(0)
        for x in range(SIDE):
            offset = ((x + y) % 8) * 4
            rows.extend(colors[offset:offset + 3] + b"\xff")
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", SIDE, SIDE, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


def fingerprint(png):
    if len(png) > 8 * 1024 * 1024 or not png.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError("invalid fixture PNG")
    position = 8
    image = bytearray()
    channels = None
    ended = False
    while position + 12 <= len(png):
        size = struct.unpack(">I", png[position:position + 4])[0]
        kind = png[position + 4:position + 8]
        data = png[position + 8:position + 8 + size]
        if len(data) != size or position + size + 12 > len(png):
            raise ValueError("truncated PNG")
        crc = struct.unpack(">I", png[position + size + 8:position + size + 12])[0]
        if zlib.crc32(kind + data) != crc:
            raise ValueError("PNG CRC mismatch")
        if kind == b"IHDR":
            width, height, depth, color, compression, filtering, interlace = struct.unpack(">IIBBBBB", data)
            if (width, height, depth, compression, filtering, interlace) != (SIDE, SIDE, 8, 0, 0, 0) or color not in (2, 6):
                raise ValueError("unexpected fixture image dimensions or encoding")
            channels = 4 if color == 6 else 3
        elif kind == b"IDAT":
            image.extend(data)
        elif kind == b"IEND":
            ended = True
            break
        position += size + 12
    if channels is None or not ended:
        raise ValueError("missing fixture image data")
    expected = SIDE * (1 + SIDE * channels)
    inflater = zlib.decompressobj()
    raw = inflater.decompress(image, expected + 1)
    if len(raw) != expected or not inflater.eof or inflater.unconsumed_tail:
        raise ValueError("invalid PNG pixel length")
    previous = bytearray(SIDE * channels)
    pixels = bytearray()
    for y in range(SIDE):
        start = y * (1 + len(previous))
        method = raw[start]
        row = bytearray(raw[start + 1:start + 1 + len(previous)])
        for index in range(len(row)):
            left = row[index - channels] if index >= channels else 0
            above = previous[index]
            diagonal = previous[index - channels] if index >= channels else 0
            if method == 1:
                predictor = left
            elif method == 2:
                predictor = above
            elif method == 3:
                predictor = (left + above) // 2
            elif method == 4:
                estimate = left + above - diagonal
                predictor = min((left, above, diagonal), key=lambda value: abs(estimate - value))
            elif method == 0:
                predictor = 0
            else:
                raise ValueError("unsupported PNG filter")
            row[index] = (row[index] + predictor) & 255
        for x in range(SIDE):
            offset = x * channels
            pixels.extend(row[offset:offset + 3])
            pixels.append(row[offset + 3] if channels == 4 else 255)
        previous = row
    return {"bytes": len(png), "sha256": hashlib.sha256(png).hexdigest(), "rgbaSha256": hashlib.sha256(pixels).hexdigest()}
