"""Validate standard F16 Canvas output without inventing a VideoFrame copyTo format."""

import struct

from .validate_pixels import byte_array, compare, crop, decode, require

FRAME_SOURCE = "CanvasRenderingContext2D.drawImage(VideoFrame)"
CARRIER_SOURCE = "ImageData.putImageData.getImageData"
NULL_FORMAT_ERROR = "Operation is not supported when format is null."
FIELDS = {"source", "attributes", "width", "height", "colorSpace", "pixelFormat", "type", "bytes"}


def half_plane(value, width, height, source):
    require(isinstance(value, dict) and set(value) == FIELDS and value["source"] == source
            and type(value["width"]) is int and value["width"] == width
            and type(value["height"]) is int and value["height"] == height
            and value["colorSpace"] == "display-p3" and value["pixelFormat"] == "rgba-float16"
            and value["type"] == "Float16Array", "Actual standard HDR Canvas readback has different geometry, type or color space")
    attributes = value["attributes"]
    require(isinstance(attributes, dict) and set(attributes) == {"alpha", "colorSpace", "colorType",
                "desynchronized", "toneMapping", "willReadFrequently"}
            and attributes["alpha"] is True and attributes["colorSpace"] == "display-p3"
            and attributes["colorType"] == "float16" and attributes["desynchronized"] is False
            and attributes["willReadFrequently"] is False and attributes["toneMapping"] == {"mode": "standard"},
            "Standard HDR Canvas did not provide the requested actual F16 backing")
    raw = byte_array(value["bytes"], width * height * 8)
    pixels = decode(raw, 2)
    return {"raw": raw, "canonical": raw, "pixels": pixels, "size": 2, "format": "RGBAF16"}


def destination_carrier(value):
    require(isinstance(value, dict) and set(value) == FIELDS | {"input"}, "Actual HDR destination carrier is missing")
    source = value["input"]
    require(isinstance(source, dict) and set(source) == {"width", "height", "colorSpace", "pixelFormat", "type", "before", "after"}
            and type(source["width"]) is int and source["width"] == 16
            and type(source["height"]) is int and source["height"] == 8
            and source["colorSpace"] == "display-p3" and source["pixelFormat"] == "rgba-float16"
            and source["type"] == "Float16Array", "Actual F16 carrier input metadata differs")
    expected = struct.pack("<512e", *([1] * 512))
    require(byte_array(source["before"], 1024) == byte_array(source["after"], 1024) == expected,
            "HDR destination carrier input was changed or is not the known exact F16 signal")
    decoded = half_plane({key: item for key, item in value.items() if key != "input"}, 16, 8, CARRIER_SOURCE)
    bits = struct.unpack("<512H", decoded["raw"])
    require(all((bits[index] == 0x3c00 if index % 4 == 3 else bits[index] & ~1 == 0x3c00)
                for index in range(512)), "Actual HDR destination carrier changed beyond its RGB projection bit")
    return {**decoded, "bits": bits}


def standard_native_rejection(value):
    require(isinstance(value, dict) and set(value) == {"status", "error"} and value["status"] == "rejected"
            and isinstance(value["error"], dict) and set(value["error"]) == {"name", "message"}
            and value["error"]["name"] == "NotSupportedError" and isinstance(value["error"]["message"], str)
            and value["error"]["message"] == "Failed to execute 'allocationSize' on 'VideoFrame': " + NULL_FORMAT_ERROR,
            "Null-format F16 native copyTo was not rejected by the actual standard API")


def frame_output(value, expected, width, height, carrier):
    decoded = half_plane(value, width, height, FRAME_SOURCE)
    compare(decoded["pixels"], expected, half=True)
    bits = struct.unpack("<" + "H" * (len(decoded["raw"]) // 2), decoded["raw"])
    for index, pixel in enumerate(decoded["pixels"]):
        if pixel[3] == 0:
            continue
        for channel in range(3):
            component = bits[index * 4 + channel]
            if component & 0x7c00 not in {0, 0x7c00}:
                destination = ((index // width) * 16 + index % width) * 4 + channel
                require(component & 1 == carrier["bits"][destination] & 1,
                        "F16 Canvas readback lost the destination-local projection domain")
    require(any(pixel[0] > 1.5 and pixel[1] < -0.1 for pixel in decoded["pixels"]),
            "Standard F16 VideoFrame draw clamped the actual extended RGB signal")
    return decoded


def cropped_output(direct, current):
    wanted = crop(direct["pixels"], 16, 4, 2, 8, 4)
    expected = struct.unpack("<128H", b"".join(struct.pack("<4e", *pixel) for pixel in wanted))
    actual = struct.unpack("<128H", current["raw"])
    require(all((got == target if index % 4 == 3 else got & ~1 == target & ~1)
                for index, (got, target) in enumerate(zip(actual, expected))),
            "F16 Canvas crop changed source pixels beyond destination-local reprojection")
