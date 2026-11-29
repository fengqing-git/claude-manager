"""Reject empty or identical missing-glyph boxes in real system-font readbacks."""

from __future__ import annotations

import re

CHARACTERS = ("繁", "瀏", "帳", "漢")
SHA256 = re.compile(r"[0-9a-f]{64}\Z")


def validate_glyphs(value):
    if not isinstance(value, dict) or value.get("font") != "40px system-ui":
        raise ValueError("Actual system-ui CJK glyph readbacks are required")
    rows = value.get("samples")
    if not isinstance(rows, list) or len(rows) != len(CHARACTERS):
        raise ValueError("Four actual system-ui CJK glyph samples are required")
    hashes = set()
    for expected, row in zip(CHARACTERS, rows):
        if (not isinstance(row, dict) or row.get("text") != expected
                or type(row.get("inkPixels")) is not int or not 32 < row["inkPixels"] <= 4096
                or not isinstance(row.get("pixels"), str) or SHA256.fullmatch(row["pixels"]) is None):
            raise ValueError("System-ui CJK glyphs must have bounded real pixel data")
        hashes.add(row["pixels"])
    if len(hashes) != len(CHARACTERS):
        raise ValueError("System-ui CJK glyphs collapsed to repeated missing-glyph boxes")
