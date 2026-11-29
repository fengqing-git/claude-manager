"""Keep runtime observations separate from the still-unpassed product gate."""

import hashlib
import json
from pathlib import Path
import sqlite3


class ProbeMismatch(ValueError):
    def __init__(self, message, summary):
        super().__init__(message)
        self.summary = summary


def byte_digest(value):
    if not isinstance(value, list) or not value or len(value) > 65536:
        raise ValueError("Invalid native pixel sample size")
    if any(type(item) is not int or not 0 <= item <= 255 for item in value):
        raise ValueError("Invalid native pixel sample")
    return hashlib.sha256(bytes(value)).hexdigest()


def summarize_probe(probe):
    result = {}
    for realm in ("main", "frame", "worker", "shared", "service"):
        sample = probe[realm]
        pixels = sample["pixels"]
        if len(pixels) != 128 * 64 * 4 or pixels != sample["repeated"]:
            raise ValueError("Canvas readback changed within one page")
        if pixels != sample["decoded"]:
            raise ValueError("Encoded and decoded native Canvas samples differ")
        crop = []
        for row in range(32, 48):
            crop.extend(pixels[(row * 128 + 8) * 4:(row * 128 + 40) * 4])
        if crop != sample["crop"]:
            raise ValueError("Canvas crop does not match its source coordinates")
        audio = sample["audio"]
        if audio is not None and (
            not isinstance(audio, list) or len(audio) != 2048 or
            any(type(value) is not int or not 0 <= value <= 0xffffffff for value in audio)
        ):
            raise ValueError("Invalid offline audio sample")
        audio_bytes = None if audio is None else b"".join(
            value.to_bytes(4, "little") for value in audio)
        result[realm] = {
            "canvas_sha256": byte_digest(pixels),
            "text_canvas_sha256": byte_digest(sample["textPixels"]),
            "png_sha256": byte_digest(sample["encoded"]),
            "audio_sha256": None if audio_bytes is None else hashlib.sha256(audio_bytes).hexdigest(),
            "readback_stable": True, "encoding_consistent": True, "crop_consistent": True,
        }
    if result["main"] != result["frame"]:
        raise ProbeMismatch("Main page and iframe fingerprints differ", result)
    for realm in ("worker", "shared", "service"):
        if result["main"]["canvas_sha256"] != result[realm]["canvas_sha256"]:
            raise ProbeMismatch("Page and " + realm + " Canvas fingerprints differ", result)
    return result


def history_urls(profile: Path, origin: str):
    history = profile / "Default/History"
    if not history.is_file() or history.is_symlink():
        raise ValueError("Dedicated browser history is missing")
    with sqlite3.connect(history.as_uri() + "?mode=ro&immutable=1", uri=True) as connection:
        rows = connection.execute("SELECT url FROM urls WHERE url LIKE ?", (origin + "/gate/%",))
        return sorted(row[0] for row in rows)


def aggregate_digest(probe):
    return hashlib.sha256(json.dumps(probe, sort_keys=True).encode()).hexdigest()
