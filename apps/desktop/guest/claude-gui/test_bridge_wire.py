"""Checks that what bridge.py writes for the app is always a line of UTF-8, whatever text the
plugin sent. Run: python3 -I test_bridge_wire.py

A text the plugin cut inside a character reaches the bridge as a lone surrogate, which UTF-8 cannot
carry: written as it came, it failed the line and dropped the rest of the plugin's batch.
"""

import io
import json
import os
import sys
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102

Bridge = PROGRAM["Bridge"]
wire_line = PROGRAM["wire_line"]

FACE = "\U0001f600"
# The plugin's JSON as JavaScript writes it: a cut face leaves its first half, escaped.
CUT_BATCH = b'[{"kind":"text","turn":"t1","block":"0","text":"ok \\ud83d"},{"kind":"cwd","cwd":"/home/u/app"}]'


class Stdout:
    """Stands in for the app's end of stdout: strict UTF-8, as a pipe in a UTF-8 locale."""

    def __init__(self):
        self.bytes = io.BytesIO()
        self.text = io.TextIOWrapper(self.bytes, encoding="utf-8", errors="strict", newline="\n")

    def write(self, text):
        return self.text.write(text)

    def flush(self):
        self.text.flush()

    def lines(self):
        self.text.flush()
        return [json.loads(line) for line in self.bytes.getvalue().decode("utf-8").splitlines()]


class WireLineTest(unittest.TestCase):
    def test_a_lone_surrogate_becomes_the_replacement_character(self):
        for half in ("\ud83d", "\ude00"):
            line = wire_line({"text": f"a{half}b"})
            self.assertEqual(json.loads(line), {"text": "a\ufffdb"})
            line.encode("utf-8")

    def test_whole_characters_pass_as_they_are(self):
        text = f"長文字 {FACE} café"
        self.assertEqual(json.loads(wire_line({"text": text})), {"text": text})

    def test_a_pair_the_plugin_escaped_comes_back_whole(self):
        decoded = json.loads(b'{"text":"\\ud83d\\ude00"}')
        self.assertEqual(json.loads(wire_line(decoded)), {"text": FACE})


class EmitTest(unittest.TestCase):
    def test_a_batch_with_a_cut_text_reaches_the_app_whole(self):
        bridge = Bridge("t" * 64)
        out = Stdout()
        with mock.patch.object(sys, "stdout", out):
            self.assertEqual(bridge.route("POST", "/events", json.loads(CUT_BATCH)), {"ok": True})
        self.assertEqual(
            out.lines(),
            [
                {"type": "event", "event": {"kind": "text", "turn": "t1", "block": "0", "text": "ok \ufffd"}},
                {"type": "event", "event": {"kind": "cwd", "cwd": "/home/u/app"}},
            ],
        )


if __name__ == "__main__":
    unittest.main()
