"""Synthetic standard F16 records exercise validators, not browser capture."""

import struct

from .validate_hdr import CARRIER_SOURCE, FRAME_SOURCE, NULL_FORMAT_ERROR


def half_canvas(raw, width, height, source=FRAME_SOURCE):
    return {"status": "fulfilled", "value": {"source": source, "width": width, "height": height,
        "attributes": {"alpha": True, "colorSpace": "display-p3", "colorType": "float16",
                       "desynchronized": False, "toneMapping": {"mode": "standard"}, "willReadFrequently": False},
        "colorSpace": "display-p3", "pixelFormat": "rgba-float16", "type": "Float16Array", "bytes": list(raw)}}


def carrier(seed, projected):
    raw = projected([(1, 1, 1, 1)] * 128, 16, seed, True)
    result = half_canvas(raw, 16, 8, CARRIER_SOURCE)
    source = list(struct.pack("<512e", *([1] * 512)))
    result["value"]["input"] = {"width": 16, "height": 8, "colorSpace": "display-p3", "pixelFormat": "rgba-float16",
                                "type": "Float16Array", "before": source, "after": list(source)}
    return result


def native_rejected():
    return {"status": "rejected", "error": {"name": "NotSupportedError",
            "message": "Failed to execute 'allocationSize' on 'VideoFrame': " + NULL_FORMAT_ERROR}}
