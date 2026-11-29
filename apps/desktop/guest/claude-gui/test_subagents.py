"""Checks subagents.py on session files shaped like CLI 2.1.317's. Run: python3 -I test_subagents.py"""

import json
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
for part in ("history.py", "subagents.py"):
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        exec(compile(source.read(), part, "exec"))  # noqa: S102

KEY = "11111111-2222-4333-8444-555555555555"
AGENT = "ab130b84c66fb19d3"


def record(kind, uuid, parent, content, **extra):
    return {"type": kind, "uuid": uuid, "parentUuid": parent, "message": {"role": kind, "content": content}, **extra}


def reply(uuid, model, effort=None, **extra):
    row = record("assistant", uuid, None, [{"type": "text", "text": "ok"}], isSidechain=True, **extra)
    row["message"]["model"] = model
    if effort is not None:
        row["effort"] = effort
    return row


class SubagentRunTest(unittest.TestCase):
    def setUp(self):
        handle = tempfile.TemporaryDirectory()
        self.addCleanup(handle.cleanup)
        self.folder = handle.name

    def write_lines(self, path, rows, raw=b""):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as file:
            for row in rows:
                file.write(json.dumps(row).encode() + b"\n")
            file.write(raw)

    def write_session(self, tool="Agent", result=None):
        call = {"type": "tool_use", "id": "toolu_1", "name": tool, "input": {"description": "look"}}
        answer = {"type": "tool_result", "tool_use_id": "toolu_1", "content": "Async agent launched"}
        rows = [
            record("user", "u1", None, "go"),
            record("assistant", "a1", "u1", [call]),
            record("user", "u2", "a1", [answer], toolUseResult=result or {"agentId": AGENT, "isAsync": True}),
        ]
        self.write_lines(os.path.join(self.folder, f"{KEY}.jsonl"), rows)

    def agent_file(self, agent=AGENT):
        return os.path.join(self.folder, KEY, "subagents", f"agent-{agent}.jsonl")

    def call(self):
        items, _ = read_session(self.folder, KEY)
        return next(item for item in items if item["k"] == "tool")

    def test_a_subagent_brings_what_its_latest_request_ran_on(self):
        self.write_session()
        self.write_lines(
            self.agent_file(),
            [
                record("user", "s1", None, "look", isSidechain=True),
                reply("s2", "claude-sonnet-5-5", "high"),
                reply("s3", "claude-opus-5-5", "xhigh"),
                # Made up by the CLI after an error: no model ran it.
                reply("s4", "<synthetic>"),
                reply("s5", "claude-haiku-5-5", "low", isApiErrorMessage=True),
            ],
        )
        tool = self.call()
        self.assertEqual((tool["agentModel"], tool["agentEffort"]), ("claude-opus-5-5", "xhigh"))

    def test_an_effort_never_written_down_stays_unsaid(self):
        self.write_session()
        self.write_lines(self.agent_file(), [reply("s1", "claude-haiku-5-5")])
        tool = self.call()
        self.assertEqual(tool["agentModel"], "claude-haiku-5-5")
        self.assertNotIn("agentEffort", tool)

    def test_nothing_is_said_without_a_file_that_names_a_model(self):
        self.write_session()
        self.assertNotIn("agentModel", self.call())
        self.write_lines(self.agent_file(), [record("user", "s1", None, "look")], raw=b"not json\n")
        self.assertNotIn("agentModel", self.call())

    def test_only_calls_that_start_a_subagent_are_looked_up(self):
        self.write_session(tool="Bash")
        self.write_lines(self.agent_file(), [reply("s1", "claude-opus-5-5")])
        self.assertNotIn("agentModel", self.call())

    def test_refuses_an_agent_id_that_could_leave_the_folder(self):
        for bad in ("../x", "a/b", "", "x" * 65, ".", "a\n"):
            self.assertIsNone(started_agent({"toolUseResult": {"agentId": bad}}), bad)
            with self.assertRaises(ValueError):
                open_agent_session(self.folder, KEY, bad)
        self.assertIsNone(started_agent({"toolUseResult": "Done"}))

    def test_refuses_links_on_the_way_to_the_file(self):
        self.write_session()
        elsewhere = os.path.join(self.folder, "elsewhere")
        self.write_lines(os.path.join(elsewhere, f"agent-{AGENT}.jsonl"), [reply("s1", "claude-opus-5-5")])
        os.makedirs(os.path.join(self.folder, KEY))
        os.symlink(elsewhere, os.path.join(self.folder, KEY, "subagents"))
        self.assertNotIn("agentModel", self.call())
        os.remove(os.path.join(self.folder, KEY, "subagents"))
        target = os.path.join(elsewhere, f"agent-{AGENT}.jsonl")
        os.makedirs(os.path.join(self.folder, KEY, "subagents"))
        os.symlink(target, self.agent_file())
        self.assertNotIn("agentModel", self.call())

    def test_a_long_file_is_read_from_its_end_only(self):
        self.write_session()
        filler = reply("s0", "claude-sonnet-5-5", "low")
        filler["message"]["content"] = [{"type": "text", "text": "z" * AGENT_TAIL_SCAN}]
        self.write_lines(self.agent_file(), [filler, reply("s1", "claude-opus-5-5", "max")])
        tool = self.call()
        self.assertEqual((tool["agentModel"], tool["agentEffort"]), ("claude-opus-5-5", "max"))
        self.write_lines(self.agent_file(), [reply("s1", "claude-opus-5-5", "max"), filler])
        self.assertNotIn("agentModel", self.call())

    def test_long_and_odd_values_are_cut_and_cleaned(self):
        self.write_session()
        self.write_lines(self.agent_file(), [reply("s1", "claude-\x1bopus" + "9" * 400, "x\nhigh" + "h" * 99)])
        tool = self.call()
        self.assertEqual(tool["agentModel"], ("claude-opus" + "9" * 400)[:MAX_MODEL])
        self.assertEqual(tool["agentEffort"], ("x high" + "h" * 99)[:MAX_EFFORT])

    def test_stops_looking_after_its_limit_newest_first(self):
        calls, rows = [], [record("user", "u0", None, "go")]
        for index in range(MAX_AGENT_RUNS + 2):
            agent = f"a{index}"
            call = {"type": "tool_use", "id": f"t{index}", "name": "Agent", "input": {}}
            answer = {"type": "tool_result", "tool_use_id": f"t{index}", "content": "ok"}
            rows.append(record("assistant", f"c{index}", f"r{index - 1}" if index else "u0", [call]))
            rows.append(record("user", f"r{index}", f"c{index}", [answer], toolUseResult={"agentId": agent}))
            self.write_lines(self.agent_file(agent), [reply("s", "claude-opus-5-5")])
            calls.append(f"t{index}")
        self.write_lines(os.path.join(self.folder, f"{KEY}.jsonl"), rows)
        items, _ = read_session(self.folder, KEY)
        named = [item["id"] for item in items if "agentModel" in item]
        self.assertEqual(named, calls[2:])


if __name__ == "__main__":
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(SubagentRunTest)
    result = unittest.TextTestRunner(verbosity=0).run(suite)
    sys.exit(0 if result.wasSuccessful() else 1)
