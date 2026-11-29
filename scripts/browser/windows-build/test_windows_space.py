"""Compare optimized logical accounting with an independent file-size sum."""

from __future__ import annotations

from pathlib import Path
import os
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from windows_space import directory_usage, is_internal_leaf_link


class WindowsSpaceTests(unittest.TestCase):
    def test_counts_nested_files_and_hardlinks_without_deduplicating(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            (root / "nested").mkdir()
            (root / "empty").write_bytes(b"")
            original = root / "nested/original"
            original.write_bytes(b"bytes" * 7)
            os.link(original, root / "alias")
            self.assertEqual(directory_usage(root), 70)

    def test_refuses_symlink_instead_of_underestimating(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            (root / "ordinary").write_bytes(b"owned")
            (root / "link").symlink_to(root / "ordinary")
            with self.assertRaises(ValueError):
                directory_usage(root)

    def test_counts_a_flushed_file_while_its_writer_remains_open(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            with (root / "active-writer").open("xb") as output:
                output.write(b"active bytes")
                output.flush()
                self.assertEqual(directory_usage(root), 12)

    def test_only_allows_leaf_symlink_targets_lexically_inside_the_owned_root(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            info = SimpleNamespace(st_reparse_tag=0xA000000C, st_file_attributes=0x400)
            link = root / "nested/link"
            with patch("windows_space.os.readlink", return_value="../file"):
                self.assertTrue(is_internal_leaf_link(link, info, root))
            with patch("windows_space.os.readlink", return_value="../../outside"):
                self.assertFalse(is_internal_leaf_link(link, info, root))
            info.st_file_attributes |= 0x10
            with patch("windows_space.os.readlink", return_value="../file"):
                self.assertFalse(is_internal_leaf_link(link, info, root))
            info.st_file_attributes = 0x400
            info.st_reparse_tag = 0xA0000003
            self.assertFalse(is_internal_leaf_link(link, info, root))


if __name__ == "__main__":
    unittest.main()
