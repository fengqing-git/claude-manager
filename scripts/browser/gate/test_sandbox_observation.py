from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from browser import Browser
from cdp import ProtocolError


class SandboxObservationTests(unittest.TestCase):
    def browser(self):
        browser = Browser.__new__(Browser)
        browser.process = SimpleNamespace(pid=30)
        browser.owned_pids = set()
        browser.before = set()
        browser.tracker = Mock()
        browser.client = Mock()
        browser.client.call.return_value = {"processInfo": [
            {"id": 20, "type": "renderer"}, {"id": 21, "type": "GPU"}]}
        return browser

    def test_waits_until_every_renderer_and_gpu_has_entered_native_sandbox(self):
        browser = self.browser()
        library = Mock()
        library.sandbox_check.side_effect = [0, 1, 1, 1]
        with patch("browser.ctypes.CDLL", return_value=library), patch("browser.group_members", return_value=set()):
            with patch("browser.time.sleep") as pause:
                rows = browser.sandbox_observation()
        self.assertTrue(all(row["sandbox_check"] == 1 for row in rows))
        self.assertEqual(browser.client.call.call_count, 2)
        pause.assert_called_once()
        browser.tracker.observe.assert_called_once_with(30, {20, 21})

    def test_renderer_that_stays_unsandboxed_causes_failure(self):
        browser = self.browser()
        library = Mock()
        library.sandbox_check.side_effect = [0, 1]
        with patch("browser.ctypes.CDLL", return_value=library), patch("browser.group_members", return_value=set()):
            with patch("browser.time.monotonic", side_effect=[0, 16]):
                with self.assertRaises(ProtocolError):
                    browser.sandbox_observation()
        browser.tracker.observe.assert_not_called()


if __name__ == "__main__":
    unittest.main()
