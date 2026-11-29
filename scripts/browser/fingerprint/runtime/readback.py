"""Versioned raw readback checks; unverified HDR never becomes complete coverage."""

from .readback_audio import validate_audio
from .readback_canvas import require, validate_canvas


def validate_readback(value, document_realm):
    require(isinstance(value, dict) and set(value) == {"kind", "canvas", "hdrCanvas", "audio"}
            and value["kind"] == "cm-native-readback-v2",
            "The exact native readback v2 observation is required")
    return {"canvas": validate_canvas(value["canvas"], document_realm),
            "hdrCanvas": validate_canvas(value["hdrCanvas"], document_realm, hdr=True),
            "audio": validate_audio(value["audio"], document_realm)}


def identity_readback(value, document_realm):
    checked = validate_readback(value, document_realm)
    return {name: {"status": item["status"], "coverage": item["coverage"], "identities": item["identities"]}
            for name, item in checked.items()}
