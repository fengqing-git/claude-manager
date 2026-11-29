"""Package only the browser's own runtime files."""

import unittest
import tempfile
from pathlib import Path

from core_package import (DEVTOOLS_READY, LAN_ACCESS_PAGE, LOCAL_SERVICES_READY,
                          PROFILE_CRYPTO_READY, require_devtools, require_lan_access,
                          require_profile_crypto, selected)


def select(entries, directories=None):
    directories = directories or {}
    return selected(entries, lambda name: name.rstrip("/") in directories, lambda name: directories[name.rstrip("/")])


class CorePackageTests(unittest.TestCase):
    def test_only_current_control_image_can_advertise_devtools(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            module = root / "chrome.dll"
            (root / "cm_browser_bootstrap_unittests.exe").write_bytes(b"MZ" + DEVTOOLS_READY)
            for payload in [b"MZlegacy", b"MZ" + DEVTOOLS_READY * 2,
                            b"not an image" + DEVTOOLS_READY]:
                module.write_bytes(payload)
                with self.assertRaises(ValueError):
                    require_devtools(root)
            module.write_bytes(b"MZ" + b"x" * (1024*1024-10) + DEVTOOLS_READY)
            require_devtools(root)

    def test_keeps_runtime_files_and_expands_folders(self):
        files = select(["./chrome.exe", "./chrome.dll", "./icudtl.dat", "./locales/"],
                       {"locales": ["locales/en-US.pak", "locales/zh-TW.pak"]})
        self.assertEqual(files, ["chrome.dll", "chrome.exe", "icudtl.dat", "locales/en-US.pak", "locales/zh-TW.pak"])

    def test_local_services_requires_one_matching_current_control_capability(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            module = root / "chrome.dll"
            for marker, expected in [(DEVTOOLS_READY, 0), (LOCAL_SERVICES_READY, 1)]:
                for padding in [b"", b"x" * (1024*1024-2-len(marker)), b"x" * (1024*1024-12)]:
                    module.write_bytes(b"MZ" + padding + marker)
                    self.assertEqual(require_devtools(root), expected)
            for markers in [LOCAL_SERVICES_READY * 2, DEVTOOLS_READY + LOCAL_SERVICES_READY,
                            LOCAL_SERVICES_READY.replace(b'"local_services":1', b'"local_services":2')]:
                module.write_bytes(b"MZ" + markers)
                with self.assertRaises(ValueError):
                    require_devtools(root)

    def test_lan_access_is_one_page_marker_in_the_current_image(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            module = root / "chrome.dll"
            module.write_bytes(b"MZ" + DEVTOOLS_READY)
            self.assertEqual(require_lan_access(root), 0)
            (root / "cm_browser_bootstrap_unittests.exe").write_bytes(b"MZ" + LAN_ACCESS_PAGE)
            self.assertEqual(require_lan_access(root), 0)
            for padding in [b"", b"x" * (1024*1024-2-len(LAN_ACCESS_PAGE)), b"x" * (1024*1024-12)]:
                module.write_bytes(b"MZ" + padding + LAN_ACCESS_PAGE)
                self.assertEqual(require_lan_access(root), 1)
            for payload in [b"MZ" + LAN_ACCESS_PAGE * 2, b"not an image" + LAN_ACCESS_PAGE]:
                module.write_bytes(payload)
                with self.assertRaises(ValueError):
                    require_lan_access(root)

    def test_account_keys_require_exactly_one_real_handshake(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            module = root / "chrome.dll"
            for payload in [b"MZlegacy", b"MZ" + PROFILE_CRYPTO_READY * 2,
                            b"not an image" + PROFILE_CRYPTO_READY,
                            b"MZ" + PROFILE_CRYPTO_READY.replace(b'"profile_rekey":1', b'"profile_rekey":0')]:
                module.write_bytes(payload)
                with self.assertRaises(ValueError):
                    require_profile_crypto(root)
            for padding in [b"", b"x" * (1024*1024-2-len(PROFILE_CRYPTO_READY)), b"x" * (1024*1024-20)]:
                module.write_bytes(b"MZ" + padding + PROFILE_CRYPTO_READY)
                require_profile_crypto(root)

    def test_drops_build_leftovers_and_outside_paths(self):
        files = select(["./chrome.exe", "./chrome.dll", "./chrome.dll.pdb", "./chrome.dll.lib", "./initialexe/chrome.exe",
                        "gen/a.json", "obj/b.res", "../../third_party/test/data.bin", "C:/outside.dll"])
        self.assertEqual(files, ["chrome.dll", "chrome.exe"])

    def test_keeps_only_the_browser_program(self):
        files = select(["./chrome.exe", "./chrome.dll", "./chrome_proxy.exe", "./elevation_service.exe", "other.EXE",
                        "./notification_helper.exe", "./pyproto/google/x.py"])
        self.assertEqual(files, ["chrome.dll", "chrome.exe"])

    def test_rejects_embedded_traversal_and_case_collisions(self):
        for unsafe in ("data/../../outside.dll", "data/x:stream.dll", "data/line\nbreak.dll"):
            with self.subTest(unsafe=unsafe), self.assertRaises(ValueError):
                select(["chrome.exe", "chrome.dll", unsafe])
        with self.assertRaises(ValueError):
            select(["chrome.exe", "chrome.dll", "Chrome.dll"])

    def test_refuses_a_list_without_the_browser(self):
        with self.assertRaises(ValueError):
            select(["./base.dll"])


if __name__ == "__main__":
    unittest.main()
