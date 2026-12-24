"""Checks which `claude` gets the app's commands: never one that ended with its wait for them still
open, as after a restart under the same bridge. Run: python3 -I test_bridge_commands.py

The bridge itself is asked, each wait on a thread of its own, as its connections are.
"""

import os
import queue
import threading
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "scratch_repos.py"), encoding="utf-8") as source:
    exec(compile(source.read(), "scratch_repos.py", "exec"))  # noqa: S102

FILL = {"type": "fill_prompt", "requestId": "p-1", "text": "go on "}
MODES = {"type": "read_modes"}


class CommandsTest(unittest.TestCase):
    def setUp(self):
        self.bridge = PROGRAM["Bridge"]("7" * 64)
        self.bridge.emit = lambda message: None

    def hello(self):
        self.bridge.route("POST", "/hello", {"protocol": 1, "cli": "2.1.357"})

    def wait(self):
        """A plugin that asks for commands; what it gets comes into the queue returned."""
        got = queue.Queue()
        before = len(self.bridge.state._waiters)
        asks = threading.Thread(target=lambda: got.put(self.bridge.route("GET", "/commands", None)["commands"]), daemon=True)
        asks.start()
        until = time.monotonic() + 10
        while len(self.bridge.state._waiters) == before and time.monotonic() < until:
            time.sleep(0.001)
        return got

    def test_after_a_restart_the_new_plugin_gets_every_command_none_the_ended_ones_wait(self):
        self.hello()
        ended = self.wait()
        self.hello()
        self.assertEqual(ended.get(timeout=5), [])
        new = self.wait()
        self.bridge.queue_command(FILL)
        self.assertEqual(new.get(timeout=5), [FILL])

    def test_commands_that_come_before_the_new_plugin_asks_wait_for_it(self):
        self.hello()
        ended = self.wait()
        self.hello()
        for command in (MODES, FILL):
            self.bridge.queue_command(command)
        self.assertEqual(ended.get(timeout=5), [])
        self.assertEqual(self.wait_now(), [MODES, FILL])

    def test_a_plugin_that_says_hello_again_only_asks_once_more(self):
        self.hello()
        first = self.wait()
        self.hello()
        self.assertEqual(first.get(timeout=5), [])
        self.bridge.queue_command(MODES)
        self.assertEqual(self.wait_now(), [MODES])

    def wait_now(self):
        return self.bridge.route("GET", "/commands", None)["commands"]


if __name__ == "__main__":
    unittest.main()
