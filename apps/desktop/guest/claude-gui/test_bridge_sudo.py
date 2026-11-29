"""Checks how bridge.py asks root to run the marketplace's script. Run: python3 -I test_bridge_sudo.py

Nothing is started here: the process the bridge would start is stood in for. The script itself
runs in test_bridge_marketplace.py.
"""

import os
import subprocess
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = ""
for part in ("history.py", "subagents.py", "branch.py", "gitrepo.py", "worktrees.py", "files.py", "notes.py", "mcpsources.py", "bridge.py"):
    with open(os.path.join(HERE, part), encoding="utf-8") as source:
        SOURCE += source.read() + "\n"
# The app sends these files as one program; its name keeps `main()` from starting here.
PROGRAM = {"__name__": "combined"}
exec(compile(SOURCE, "combined", "exec"), PROGRAM)  # noqa: S102

SUDO = PROGRAM["run_as_root"]
SCRIPT = PROGRAM["MARKETPLACE_SCRIPT"]


class Run:
    """A process as `subprocess.Popen` would hand it over."""

    def __init__(self, code):
        self.code = code
        self.kills = 0

    def wait(self, timeout):
        if self.code is None:
            raise subprocess.TimeoutExpired("sudo", timeout)
        return self.code

    def kill(self):
        self.kills += 1
        raise PermissionError("not root's")


class SudoTest(unittest.TestCase):
    def sudo(self, outcome):
        """What the bridge's own runner answers and starts, with nothing really started."""
        started = []

        def popen(command, **options):
            started.append((command, options))
            if isinstance(outcome, Exception):
                raise outcome
            return outcome

        with mock.patch.object(subprocess, "Popen", popen):
            answer = SUDO(["/stage", "/dest", "digest"])
        return answer, started

    def test_root_gets_the_one_script_and_the_paths_as_its_arguments(self):
        answer, started = self.sudo(Run(0))
        self.assertIs(answer, True)
        ((command, options),) = started
        self.assertEqual(command[:3], ["sudo", "-n", "timeout"])
        self.assertIs(command[command.index("-c") + 1], SCRIPT)
        self.assertEqual(command[command.index("-c") + 2 :], ["cm-marketplace", "/stage", "/dest", "digest"])
        quiet = subprocess.DEVNULL
        self.assertEqual(options, {"stdin": quiet, "stdout": quiet, "stderr": quiet})
        # Root's own limit, then its kill, both before the bridge stops waiting.
        self.assertEqual(command[3 : command.index("/bin/sh")], ["-k", "5", "20"])
        self.assertLess(5 + 20, PROGRAM["MARKETPLACE_TIMEOUT_S"])

    def test_no_sudo_or_a_refusal_is_a_no(self):
        for outcome in (FileNotFoundError("sudo"), Run(1), Run(124)):
            self.assertIs(self.sudo(outcome)[0], False)

    def test_a_sudo_that_cannot_be_ended_is_given_up_on(self):
        stuck = Run(None)
        self.assertIs(self.sudo(stuck)[0], False)
        self.assertEqual(stuck.kills, 1)


if __name__ == "__main__":
    unittest.main()
