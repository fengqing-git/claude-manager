from pathlib import Path
import unittest
from unittest.mock import patch
from types import SimpleNamespace
from unittest.mock import Mock

from win_browser import Browser, network_broker


class RustBrowserSelectionTests(unittest.TestCase):
    def test_existing_fixture_selection_is_explicitly_separate(self):
        endpoint = object()
        with patch("win_browser.DiagnosticBroker") as fixture:
            self.assertIs(network_broker(Path("/owned"), endpoint, "a" * 32, port=41700), fixture.return_value)
        fixture.assert_called_once_with(endpoint, port=41700, tls=False)

    def test_real_rust_selection_never_constructs_the_python_fixture(self):
        root, endpoint, proxy = Path("/owned"), object(), object()
        with patch("win_rust_broker.RustBroker") as rust, patch("win_browser.DiagnosticBroker") as fixture:
            self.assertIs(network_broker(root, endpoint, "a" * 32, rust_proxy=proxy), rust.return_value)
        rust.assert_called_once_with(root, endpoint, "a" * 32, proxy)
        fixture.assert_not_called()

    def test_rust_failure_and_mixed_routes_are_refused_without_fallback(self):
        with patch("win_rust_broker.RustBroker", side_effect=OSError("owned fixture unavailable")), \
                patch("win_browser.DiagnosticBroker") as fixture:
            with self.assertRaises(OSError):
                network_broker(Path("/owned"), object(), "a" * 32, rust_proxy=object())
            for extra in ({"tls": True}, {"port": 41700}):
                with self.subTest(extra=extra), self.assertRaises(ValueError):
                    network_broker(Path("/owned"), object(), "a" * 32, rust_proxy=object(), **extra)
        fixture.assert_not_called()

    def test_broker_close_failure_keeps_partial_cleanup_evidence_and_still_raises(self):
        browser = Browser.__new__(Browser)
        browser.closed, browser.report = False, {}
        browser.send_control = Mock()
        browser.control, browser.client = SimpleNamespace(close=Mock()), SimpleNamespace(close=Mock())
        browser.core = SimpleNamespace(close=Mock(), report={"exit_code": 0, "remaining_job_processes": 0})
        browser.broker = SimpleNamespace(close=Mock(side_effect=RuntimeError("owned relay drain failed")),
                                        report={"production_cm_netstack_used": True, "stopped": False})
        with self.assertRaises(RuntimeError):
            browser.close()
        self.assertEqual(browser.report["broker"], browser.broker.report)
        self.assertEqual(browser.report["cleanup"], browser.core.report)
        self.assertTrue(browser.report["production_cm_netstack_used"])


if __name__ == "__main__":
    unittest.main()
