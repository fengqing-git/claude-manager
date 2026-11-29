"""Offline rejection checks for selected Windows source archive paths."""

from __future__ import annotations

import unittest

from webrtc_extract import selected_name


class SelectedSourcePathTests(unittest.TestCase):
    def test_rejects_escaping_or_windows_aliased_names(self):
        for name in ("../escape", "/absolute", "C:/drive", "api\\escape", "api//file", ".git/config",
                     "audio/NUL", "CON.cc", "LPT¹.cc", "api/stream:secret", "api/name. ", "api/line\nname"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                selected_name(name)

    def test_preserves_normal_source_paths(self):
        self.assertEqual(selected_name("api/video/video_frame.h").as_posix(), "api/video/video_frame.h")


if __name__ == "__main__":
    unittest.main()
