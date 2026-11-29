"""Offline checks for archive traversal, link rejection and reuse integrity."""

from __future__ import annotations

import io
from pathlib import Path
import stat
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from copy_owned import artifact_path
from portable_sdk import archive_members, extract, verify_extracted
from space_guard import SpacePolicy


class ArchiveSafetyTests(unittest.TestCase):
    def archive(self, names):
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w") as output:
            for name in names:
                output.writestr(name, b"SDK bytes")
        data.seek(0)
        return zipfile.ZipFile(data)

    def test_rejects_windows_traversal_and_devices(self):
        names = ["../outside", "/absolute", "C:/drive", "a\\escape", "a//b", "a/./b",
                 "CON.txt", "dir/NUL", "lpt9.dat", "COM¹.txt", "LPT².dat", "a:stream", "file. ", "a\nname",
                 "a?name", "a./name", "a//"]
        for name in names:
            with self.subTest(name=name), self.archive([name]) as archive:
                with self.assertRaises(ValueError):
                    list(archive_members(archive))

    def test_rejects_embedded_nul_before_zipfile_truncation(self):
        with self.archive(["aXhidden"]) as archive:
            raw = archive.fp.getvalue().replace(b"aXhidden", b"a\x00hidden")
        with zipfile.ZipFile(io.BytesIO(raw)) as archive:
            with self.assertRaises(ValueError):
                list(archive_members(archive))

    def test_rejects_case_insensitive_collision(self):
        with self.archive(["Include/a.h", "include/A.h"]) as archive:
            with self.assertRaises(ValueError):
                list(archive_members(archive))

    def test_rejects_symlink_and_reparse_entries(self):
        for mode, attributes in [(stat.S_IFLNK, 0), (stat.S_IFREG, 0x400), (stat.S_IFIFO, 0)]:
            entry = zipfile.ZipInfo("item")
            entry.external_attr = (mode << 16) | attributes
            with self.archive([entry]) as archive:
                with self.assertRaises(ValueError):
                    list(archive_members(archive))

    def test_checks_advertised_expansion_before_reading(self):
        with self.archive(["safe"]) as archive:
            archive.infolist()[0].file_size = 512 * 1024 ** 2 + 1
            with self.assertRaises(ValueError):
                list(archive_members(archive))

    def test_accepts_expected_sdk_directory_and_files(self):
        with self.archive(["c/", "c/Include/10.0.28000.0/um/Windows.h"]) as archive:
            self.assertEqual(len(list(archive_members(archive))), 2)

    def test_reuse_rejects_changed_bytes_and_extra_files(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            archive = root / "sdk.zip"
            with zipfile.ZipFile(archive, "w") as output:
                output.writestr("c/Include/sdk.h", b"original")
            selected = root / "extracted"
            with patch("portable_sdk.require_space"):
                extract(archive, selected, root, SpacePolicy())
            self.assertTrue(verify_extracted(archive, selected)["reverified_from_package"])
            header = selected / "c/Include/sdk.h"
            header.write_bytes(b"modified")
            with self.assertRaises(ValueError):
                verify_extracted(archive, selected)
            header.write_bytes(b"original")
            (selected / "extra").write_bytes(b"extra")
            with self.assertRaises(ValueError):
                verify_extracted(archive, selected)

    def test_reuse_rejects_linked_directories(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            archive = root / "sdk.zip"
            with zipfile.ZipFile(archive, "w") as output:
                output.writestr("safe", b"content")
            selected = root / "extracted"
            selected.mkdir()
            (selected / "safe").write_bytes(b"content")
            (selected / "linked").symlink_to(root, target_is_directory=True)
            with self.assertRaises(ValueError):
                verify_extracted(archive, selected)

    def test_upload_paths_refuse_aliases_and_devices(self):
        for name in ["../a", "C:/a", "//server/a", "a/./b", "a//b", "NUL.txt", "a:stream"]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                artifact_path(name)
        self.assertEqual(str(artifact_path("debugger-source/x64 sdk.msi")), "debugger-source\\x64 sdk.msi")


if __name__ == "__main__":
    unittest.main()
