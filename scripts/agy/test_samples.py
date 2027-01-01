"""Offline tests of the samples and of comparing two: `python3 -I -m unittest discover -s scripts/agy -p 'test_*.py'`."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import samples  # noqa: E402

ONE, TWO = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b", "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b"


def recording(*entries):
    return "".join(json.dumps({"ms": 12, "client": "a", "from": side, "message": message}) + "\n" for side, message in entries)


def update(**fields):
    return "server", {"method": "session/update", "params": {"sessionId": ONE, "update": fields}}


class Samples(unittest.TestCase):
    def test_what_differs_from_run_to_run_is_gone(self):
        text = recording(
            ("client", {"id": 1, "method": "session/list", "params": {}}),
            ("server", {"id": 1, "result": {"sessions": [
                {"sessionId": TWO, "updatedAt": "2026-12-31T02:33:32Z"}, {"sessionId": ONE, "updatedAt": "2026-12-31T02:33:33.123Z"}]}}),
            update(sessionUpdate="tool_call", toolCallId="c1798684459491840174", title=f"see 127.0.0.1:43211 and {TWO}"))
        first, second, third = map(json.loads, samples.sample(text).splitlines())
        self.assertEqual((first["ms"], first["message"]["method"]), (0, "session/list"))
        self.assertEqual(second["message"]["result"]["sessions"], [
            {"sessionId": f"00000000-0000-4000-8000-{number:012}", "updatedAt": "2026-01-01T00:00:00Z"} for number in (1, 2)])
        said = third["message"]["params"]["update"]
        self.assertEqual(said["toolCallId"], "call-1")
        self.assertEqual(said["title"], "see 127.0.0.1:8099 and 00000000-0000-4000-8000-000000000001")
        self.assertEqual(third["message"]["params"]["sessionId"], "00000000-0000-4000-8000-000000000002")

    def test_two_releases_are_compared_by_the_form_of_what_they_say(self):
        ask = ("client", {"id": 1, "method": "session/new", "params": {"cwd": "/a"}})
        old = recording(ask, ("server", {"id": 1, "result": {"sessionId": ONE, "gone": 1}}),
                        update(sessionUpdate="tool_call", status="pending", title="one"))
        new = recording(ask, ("server", {"id": 1, "result": {"sessionId": TWO}}),
                        update(sessionUpdate="tool_call", status="waiting", title="two", extra=[{"a": None}]))
        with tempfile.TemporaryDirectory() as folder:
            paths = {}
            for name, text in (("old", old), ("new", new)):
                paths[name] = Path(folder, name)
                paths[name].write_text(text, encoding="utf-8")
            gone, fresh = samples.compare({"scene": paths["old"]}, {"scene": paths["new"], "none": Path(folder, "none")})
            self.assertEqual(samples.compare({"x": paths["old"]}, {"y": paths["old"]}), ({}, {}))
        self.assertEqual(gone, {
            "session/new -> .gone: int": ["scene"], "session/update[tool_call] .status: pending": ["scene"]})
        self.assertEqual(fresh, {
            "session/update[tool_call] .extra[].a: NoneType": ["scene"], "session/update[tool_call] .status: waiting": ["scene"]})

    def test_an_error_is_another_form_than_an_answer(self):
        ask = ("client", {"id": 1, "method": "session/load", "params": {}})
        self.assertEqual(samples.forms(recording(ask, ("server", {"id": 1, "error": {"code": -32002, "message": "x"}}))),
                         {"session/load !! .code: -32002", "session/load !! .message: str"})


if __name__ == "__main__":
    unittest.main()
