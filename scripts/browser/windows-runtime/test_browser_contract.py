from pathlib import Path
from types import SimpleNamespace
import unittest

from win_browser import command_line, validate_configuration


class BrowserContractTests(unittest.TestCase):
    def test_native_launch_only_exposes_profile_and_private_handles(self):
        handles = [SimpleNamespace(handle=value) for value in (101, 102, 103, 104)]
        command = command_line(Path("/owned test/profile"), handles)
        self.assertIn("--remote-debugging-io-pipes=101,102", command)
        self.assertIn("--cm-browser-control-handle=103", command)
        self.assertNotIn("seed", command)
        self.assertNotIn("remote-debugging-port", command)
        self.assertNotIn("no-sandbox", command)
        for values in ((0, 2, 3, 4), (True, 2, 3, 4), (1, 1, 3, 4), (1, 2, 3, 2**32)):
            with self.subTest(values=values), self.assertRaises(ValueError):
                command_line(Path("/owned/profile"), [SimpleNamespace(handle=value) for value in values])

    def test_exact_private_configuration_rejects_ambiguous_or_credential_urls(self):
        valid = {"v": 1, "op": "configure", "account": "1" * 32, "name": "Dedicated gate account",
                 "color": "#9565D8", "algorithm": 1, "seed": "2" * 64, "url": "https://example.com/",
                 "language": "en-US", "timezone": "UTC", "geo_latitude": None,
                 "geo_longitude": None, "geo_accuracy": None}
        validate_configuration(valid)
        validate_configuration({**valid, "algorithm": 2})
        for change in ({"v": True}, {"algorithm": True}, {"algorithm": 0}, {"algorithm": 3},
                       {"seed": "2" * 63}, {"extra": 1},
                       {"name": "unsafe\nvalue"}, {"url": "https://user:password@example.com/"},
                       {"url": "file:///C:/Windows/"}, {"url": "https://example.com/ bad"},
                       {"language": "zh_TW.UTF-8"}, {"timezone": "UTC\nunsafe"},
                       {"geo_latitude": 91}, {"geo_latitude": float("nan")}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                validate_configuration({**valid, **change})


if __name__ == "__main__":
    unittest.main()
