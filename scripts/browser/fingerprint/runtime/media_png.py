"""Decode owned bounded capture PNG pixels independently of browser-reported dimensions."""

import base64
import binascii
import hashlib
import struct
import zlib


def require(value, reason):
    if not value:
        raise ValueError(reason)


def bytes_value(value, bound):
    require(isinstance(value, list) and 0 < len(value) <= bound
            and all(type(item) is int and 0 <= item <= 255 for item in value), "Invalid actual media byte buffer")
    return bytes(value)


def encoded_png_bytes(value):
    if isinstance(value, list):
        return bytes_value(value, 524288)
    require(isinstance(value, dict) and set(value) == {"encoding", "byteLength", "chunks"}
            and value["encoding"] == "base64", "Invalid capture PNG transport encoding")
    length, chunks = value["byteLength"], value["chunks"]
    require(type(length) is int and 0 < length <= 524288, "Capture PNG byte length exceeds its bound")
    encoded_length = ((length + 2) // 3) * 4
    require(isinstance(chunks, list) and len(chunks) == (encoded_length + 4095) // 4096,
            "Capture PNG chunk count differs from its byte length")
    for index, chunk in enumerate(chunks):
        require(isinstance(chunk, str) and len(chunk) == min(4096, encoded_length - index * 4096),
                "Capture PNG chunks are not canonical bounded base64")
    encoded = "".join(chunks)
    try:
        data = base64.b64decode(encoded, validate=True)
    except (binascii.Error, ValueError) as error:
        raise ValueError("Invalid capture PNG base64") from error
    require(len(data) == length and base64.b64encode(data).decode("ascii") == encoded,
            "Capture PNG base64 does not canonically roundtrip its byte length")
    return data


def decode_png(value, expected_bytes=None):
    data = encoded_png_bytes(value)
    require(expected_bytes is None or type(expected_bytes) is int and expected_bytes == len(data),
            "Decoded ImageCapture Blob size differs from its actual PNG")
    require(data.startswith(b"\x89PNG\r\n\x1a\n"), "Actual camera photo is not PNG")
    cursor, compressed, channels, ended = 8, bytearray(), None, False
    for _ in range(128):
        require(cursor + 12 <= len(data), "Truncated capture PNG")
        length, kind = int.from_bytes(data[cursor:cursor + 4], "big"), data[cursor + 4:cursor + 8]
        require(length <= 524288 and cursor + length + 12 <= len(data), "Capture PNG chunk exceeds its bound")
        body = data[cursor + 8:cursor + 8 + length]
        require(zlib.crc32(kind + body) == int.from_bytes(data[cursor + 8 + length:cursor + 12 + length], "big"),
                "Capture PNG CRC differs")
        if kind == b"IHDR":
            require(cursor == 8 and channels is None and length == 13, "Capture PNG header is invalid")
            width, height, depth, color, compression, filtering, interlace = struct.unpack(">IIBBBBB", body)
            require((width, height, depth, compression, filtering, interlace) == (640, 480, 8, 0, 0, 0)
                    and color in {2, 6}, "Decoded capture PNG is not 640x480 standard RGB/RGBA")
            channels = 3 if color == 2 else 4
        elif kind == b"IDAT":
            require(channels is not None and not ended, "Unbound capture PNG pixels")
            compressed.extend(body)
        elif kind == b"IEND":
            require(length == 0, "Invalid capture PNG end")
            ended = True
        elif kind[:1].isupper():
            require(kind == b"PLTE", "Unexpected critical capture PNG chunk")
        cursor += length + 12
        if ended:
            break
    require(ended and cursor == len(data) and compressed and channels, "Incomplete capture PNG")
    stride = 640 * channels
    expected = (stride + 1) * 480
    decoder = zlib.decompressobj()
    raw = decoder.decompress(bytes(compressed), expected + 1)
    require(len(raw) == expected and decoder.eof and not decoder.unused_data and not decoder.unconsumed_tail,
            "Capture PNG decompression or decoded storage size differs")
    prior, pixels = bytes(stride), bytearray()
    for row_index in range(480):
        mode = raw[row_index * (stride + 1)]
        row = bytearray(raw[row_index * (stride + 1) + 1:(row_index + 1) * (stride + 1)])
        require(mode <= 4, "Unknown capture PNG filter")
        for index in range(stride):
            left, up, diagonal = (row[index - channels] if index >= channels else 0,
                                  prior[index], prior[index - channels] if index >= channels else 0)
            predictor = 0
            if mode == 1: predictor = left
            elif mode == 2: predictor = up
            elif mode == 3: predictor = (left + up) // 2
            elif mode == 4:
                estimate = left + up - diagonal
                predictor = min((left, up, diagonal), key=lambda item: abs(estimate - item))
            row[index] = (row[index] + predictor) & 255
        pixels.extend(row)
        prior = row
    colors = {bytes(pixels[index:index + 3]) for index in range(0, len(pixels), channels)}
    require(len(colors) >= 4, "Attested fake camera produced no actual varying image signal")
    if channels == 4:
        require(all(value == 255 for value in pixels[3::4]), "Opaque camera capture unexpectedly changed alpha")
    return {"width": 640, "height": 480, "channels": channels,
            "encoded_sha256": hashlib.sha256(data).hexdigest(), "pixel_sha256": hashlib.sha256(pixels).hexdigest()}
