"""Offline metadata checks exclude similarly named debugger redistributables."""

from __future__ import annotations

import copy
import unittest
from unittest.mock import patch

from sdk_debuggers import CABINET, FILES, selected_files


class DebuggerSelectionTests(unittest.TestCase):
    def metadata(self):
        files = [[token, value[0], str(value[1]), "10.0.28000.2270", str(value[2]), "component"]
                 for token, value in FILES.items()]
        return [files, [["1", "487", "#" + CABINET]], [["component", "x64"]],
                [["root", "", "SourceDir"], ["debuggers", "root", "Debuggers"], ["x64", "debuggers", "x64"]]]

    def test_selects_the_exact_x64_sdk_components(self):
        with patch("sdk_debuggers.query", side_effect=self.metadata()):
            self.assertEqual(len(selected_files("unused")), 3)

    def test_rejects_different_version_size_or_cabinet(self):
        for field, value in [(2, "1"), (3, "10.0.26100.0"), (4, "1")]:
            metadata = self.metadata()
            metadata[0][0][field] = value
            with self.subTest(field=field), patch("sdk_debuggers.query", side_effect=metadata):
                with self.assertRaises(ValueError):
                    selected_files("unused")
        metadata = self.metadata()
        metadata[1][0][2] = "#other.cab"
        with patch("sdk_debuggers.query", side_effect=metadata), self.assertRaises(ValueError):
            selected_files("unused")

    def test_rejects_srcsrv_duplicate_and_directory_cycle(self):
        for directories in [
            [["root", "", "SourceDir"], ["debuggers", "root", "Debuggers"], ["x64", "debuggers", "srcsrv"]],
            [["root", "x64", "SourceDir"], ["debuggers", "root", "Debuggers"], ["x64", "debuggers", "x64"]],
        ]:
            metadata = self.metadata()
            metadata[3] = copy.deepcopy(directories)
            with patch("sdk_debuggers.query", side_effect=metadata), self.assertRaises(ValueError):
                selected_files("unused")


if __name__ == "__main__":
    unittest.main()
