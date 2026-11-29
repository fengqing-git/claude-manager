from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from image_draft_probe import DraftTerminal


class ImageDraftTests(unittest.TestCase):
    def terminal(self):
        terminal = DraftTerminal.__new__(DraftTerminal)
        terminal.master = 123
        terminal.process = SimpleNamespace(pid=456, poll=Mock(return_value=None), wait=Mock())
        terminal.read = Mock(return_value=b"")
        terminal.write = Mock()
        return terminal

    def test_hangup_signals_only_the_owned_group_and_never_clears_the_draft(self):
        import signal
        terminal = self.terminal()
        with patch("image_draft_probe.os.getpgid", return_value=456), patch("image_draft_probe.os.killpg") as kill, \
                patch("image_draft_probe.os.close") as close:
            terminal.hangup()
            terminal.close()
        kill.assert_called_once_with(456, signal.SIGHUP)
        close.assert_called_once_with(123)
        terminal.write.assert_not_called()

    def test_changed_group_is_never_signalled(self):
        terminal = self.terminal()
        with patch("image_draft_probe.os.getpgid", return_value=999), patch("image_draft_probe.os.killpg") as kill:
            with self.assertRaises(RuntimeError):
                terminal.hangup()
        kill.assert_not_called()


if __name__ == "__main__":
    unittest.main()
