import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "build"))
from export_bundle import native_source_path


class NativeSourcePaths(unittest.TestCase):
    def test_local_service_net_paths_and_existing_capture_paths_are_allowed(self):
        for value in ["net/base/cm_local_service_policy.cc", "net/url_request/url_request.h",
                      "chrome/browser/cm_browser_control.cc", "media/base/audio_parameters.h"]:
            self.assertEqual(native_source_path(value), value)

    def test_foreign_roots_traversal_and_noncanonical_paths_are_rejected(self):
        for value in ["", ".", "/net/a.cc", "net/../outside", "net//a.cc", "net/./a.cc",
                      "net\\a.cc", "net/a\n.cc", "net/a\x7f.cc", "net/a:stream.cc",
                      "outside/a.cc", "media/unknown.h", None]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                native_source_path(value)


if __name__ == "__main__":
    unittest.main()
