"""Regression checks for the real system-ui CJK missing-glyph failure."""

from __future__ import annotations

import copy
import unittest

from .glyphs import CHARACTERS, validate_glyphs
from .validation import validate_rendering


def observation():
    return {"font": "40px system-ui", "samples": [
        {"text": text, "inkPixels": 400, "pixels": str(index) * 64}
        for index, text in enumerate(CHARACTERS)]}


class GlyphTests(unittest.TestCase):
    def test_real_different_character_images_are_required(self):
        validate_glyphs(observation())
        for changed in ("blank", "repeated", "wrong_character", "wrong_font"):
            value = observation()
            if changed == "blank":
                value["samples"][0]["inkPixels"] = 0
            elif changed == "repeated":
                value["samples"][1]["pixels"] = value["samples"][0]["pixels"]
            elif changed == "wrong_character":
                value["samples"][0]["text"] = "X"
            else:
                value["font"] = "40px Arial"
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                validate_glyphs(value)

    def test_new_readbacks_are_checked_without_rewriting_older_evidence(self):
        value = {"executed": True,
            "textMetrics": [{"finite": True, "positiveWidth": True} for _ in range(6)],
            "fontPolicy": {"optionalMeasurementsHash": "a" * 64},
            "speech": {"supported": False, "speakExecuted": False},
            "media": {"supported": False, "captureExecuted": False}}
        modes = {"fonts": True, "speech": False, "media": False}
        validate_rendering(value, modes, False)
        current = copy.deepcopy(value)
        current["systemCjkGlyphs"] = observation()
        validate_rendering(current, modes, False)
        current["systemCjkGlyphs"]["samples"][1]["pixels"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "missing-glyph"):
            validate_rendering(current, modes, False)
