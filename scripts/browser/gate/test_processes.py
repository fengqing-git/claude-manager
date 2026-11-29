from pathlib import Path
import unittest
from unittest.mock import patch

from processes import ProcessTracker


def process(pid, group, started="original", executable="/fixture/Chromium"):
    return {"pid": pid, "parent": 1, "group": group, "started": started, "executable": executable}


class ProcessTrackerTests(unittest.TestCase):
    def test_waits_for_owned_helper_natural_exit_without_signalling(self):
        user = process(10, 10)
        helper = process(20, 30)
        with patch("processes.inventory", side_effect=[{10: user}, {10: user, 20: helper}, {10: user}]):
            with patch("processes.time.sleep") as pause:
                tracker = ProcessTracker(Path("/fixture/App.app/Contents/MacOS/Chromium"), Path("/fixture/profile"))
                remaining, missing = tracker.drain(30, timeout=15)
        self.assertEqual((remaining, missing), ([], []))
        pause.assert_called_once()

    def test_deadline_preserves_live_owned_helper_as_failure(self):
        user = process(10, 10)
        helper = process(20, 30)
        with patch("processes.inventory", side_effect=[{10: user}, {10: user, 20: helper}]):
            with patch("processes.time.monotonic", side_effect=[0, 16, 16]):
                tracker = ProcessTracker(Path("/fixture/App.app/Contents/MacOS/Chromium"), Path("/fixture/profile"))
                remaining, missing = tracker.drain(30, timeout=15)
        self.assertEqual((remaining, missing), ([20], []))

    def test_reused_pid_does_not_inherit_previous_process_ownership(self):
        user = process(10, 10)
        helper = process(20, 30)
        reused = process(20, 55, started="later", executable="/bin/unrelated-fixture")
        with patch("processes.inventory", side_effect=[{10: user}, {10: user, 20: helper}, {10: user, 20: reused}]):
            tracker = ProcessTracker(Path("/fixture/App.app/Contents/MacOS/Chromium"), Path("/fixture/profile"))
            tracker.observe(30, known={20})
            remaining, missing = tracker.drain(30, known={20}, timeout=15)
        self.assertEqual((remaining, missing), ([], []))

    def test_preexisting_browser_disappearance_remains_unresolved(self):
        user = process(10, 10)
        with patch("processes.inventory", side_effect=[{10: user}, {}]):
            tracker = ProcessTracker(Path("/fixture/App.app/Contents/MacOS/Chromium"), Path("/fixture/profile"))
            remaining, missing = tracker.drain(30, timeout=15)
        self.assertEqual((remaining, missing), ([], [10]))


if __name__ == "__main__":
    unittest.main()
