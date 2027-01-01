"""Offline tests: `python3 -I -m unittest discover -s scripts/agy -p 'test_*.py'`."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pin  # noqa: E402


class Pin(unittest.TestCase):
    def test_the_release_of_the_app_is_read(self):
        release = pin.read()
        self.assertRegex(release.version, r"^\d+\.\d+\.\d+$")
        self.assertRegex(release.downloads, rf"^https://storage\.googleapis\.com/.*/{release.version}-\d+$")
        self.assertEqual({package.machine for package in release.packages}, {"aarch64", "x86_64"})
        for package in release.packages:
            self.assertGreater(release.unpacked, package.bytes)
        self.assertEqual(len({package.sha512 for package in release.packages}), 2)

    def test_a_file_written_another_way_stops_it(self):
        text = pin.RELEASE.read_text(encoding="utf-8")
        for old, new in (("const VERSION", "const RELEASE"), ("sha512", "sha256"), ("DOWNLOADS", "ADDRESS")):
            with self.subTest(old), self.assertRaises(SystemExit):
                pin.read(text.replace(old, new))


if __name__ == "__main__":
    unittest.main()
