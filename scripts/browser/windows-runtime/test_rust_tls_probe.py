from collections import deque
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "gate"))
from rust_tls_probe import close_browser, verified_document


class RustTlsEvidenceTests(unittest.TestCase):
    def browser(self):
        page = {"title": "Example Domain", "host": "example.com", "secure": True, "ready": True}
        return SimpleNamespace(wait_document=Mock(), visible_window=Mock(return_value={"visible": True}),
                               client=SimpleNamespace(evaluate=Mock(return_value=page)))

    def certificate(self, url):
        return {"url": url, "host": "example.com", "security_state": "secure", "tls_protocol": "TLS 1.3",
                "issuer": "Synthetic fixture", "valid_from": 0, "valid_to": 4_000_000_000}

    def test_current_document_requires_its_own_certificate_event(self):
        observations, browser = deque(), self.browser()
        def completed(_, __, url):
            observations.append(self.certificate(url))
            return {}
        with patch("rust_tls_probe.navigate", side_effect=completed):
            result = verified_document(browser, "target", "session", observations)
        self.assertIn("?cm_rust_gate=", result["tls"]["url"])
        self.assertTrue(result["window"]["visible"])

    def test_old_or_other_navigation_certificate_cannot_satisfy_recovery(self):
        for pending in (False, True):
            observations = deque([self.certificate("https://example.com/?previous=1")])
            def completed(*_):
                if pending:
                    observations.append(self.certificate("https://example.com/?other=1"))
                return {}
            with self.subTest(pending=pending), patch("rust_tls_probe.navigate", side_effect=completed):
                with self.assertRaises(RuntimeError):
                    verified_document(self.browser(), "target", "session", observations)

    def test_close_exception_preserves_round_report_and_is_not_a_pass(self):
        browser = SimpleNamespace(close=Mock(side_effect=RuntimeError("owned cleanup failed")),
                                  report={"cleanup": {"exit_code": None}, "production_cm_netstack_used": True})
        rounds = []
        with self.assertRaises(RuntimeError):
            close_browser(browser, rounds)
        self.assertEqual(rounds, [browser.report])


if __name__ == "__main__":
    unittest.main()
