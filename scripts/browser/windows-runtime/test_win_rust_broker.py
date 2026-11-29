import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from win_rust_broker import RustBroker, capture, command, configuration, managed_root

ROOT = PureWindowsPath("D:/cm-browser-runtime-gate/" + "a" * 32)


def staged(root):
    (root / "broker").mkdir()
    rows = []
    for name in ("win-rust-launch.exe", "cm-browser-gate-harness.exe"):
        data = name.encode()
        path = root / "broker" / name
        path.write_bytes(data)
        identity = path.stat().st_ino
        rows.append({"path": name, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(),
                     "source_file_id": identity + 1, "copy_file_id": identity})
    manifest = {"kind": "physical_windows_gate_rust_stage_v1", "run_id": root.name, "platform": "windows-x64",
                "source_acl_modified": False, "source_payload_sha256": "c" * 64, "files": rows}
    (root / "broker/broker-stage.json").write_text(json.dumps(manifest))
    return manifest


class WindowsRustBrokerTests(unittest.TestCase):
    def test_managed_scope_rejects_existing_apps_aliases_and_traversal(self):
        self.assertEqual(managed_root(ROOT), ROOT)
        for value in ("C:/Windows", "D:/cm-browser-runtime-gate/" + "A" * 32,
                      str(ROOT / "core"), str(ROOT) + "\\..\\" + "a" * 32,
                      "\\\\server\\share\\" + "a" * 32, "\\\\?\\" + str(ROOT)):
            with self.subTest(value=value), self.assertRaises(ValueError):
                managed_root(value)

    def test_proxy_configuration_is_bounded_and_has_no_system_resolution(self):
        proxy = SimpleNamespace(port=12345, username=b"fixture", password=b"temporary")
        value = configuration("a" * 32, proxy)
        self.assertEqual(value["proxy"]["address"], "127.0.0.1:12345")
        self.assertEqual(value["dns_resolvers"], ["8.8.8.8"])
        for bad in (SimpleNamespace(port=True, username=b"a", password=b"b"),
                    SimpleNamespace(port=65536, username=b"a", password=b"b"),
                    SimpleNamespace(port=1234, username=b"a", password=b"b\n"),
                    SimpleNamespace(port=1234, username=b"a", password=b"b" * 256)):
            with self.assertRaises(ValueError):
                configuration("a" * 32, bad)

    def test_configuration_cannot_be_redirected_to_an_existing_account_file(self):
        identity = {"files": {"cm-browser-gate-harness.exe": {
            "sha256": "b" * 64, "bytes": 4096, "copy_file_id": 123}}}
        settings = {"sha256": "c" * 64, "bytes": 256}
        path = ROOT / "state" / ("rust-broker-" + "d" * 32) / "config.json"
        arguments = command(ROOT, path, identity, settings)
        self.assertEqual(arguments[0], str(ROOT / "broker/win-rust-launch.exe"))
        self.assertEqual(arguments[1], str(path))
        self.assertEqual(arguments[-2:], ["c" * 64, "256"])
        for bad in (ROOT / "state/config.json", ROOT / "state/rust-broker-old/config.json",
                    ROOT / "state" / ("rust-broker-" + "d" * 32) / "other.json",
                    PureWindowsPath("C:/Users/User/config.json")):
            with self.assertRaises(ValueError):
                command(ROOT, bad, identity, settings)

    def test_identity_accepts_physical_copies_and_detects_changed_executable(self):
        with TemporaryDirectory() as temporary, patch("win_rust_broker.managed_root", return_value=ROOT):
            root = Path(temporary).resolve()
            staged(root)
            before = capture(root)
            self.assertEqual(capture(root), before)
            (root / "broker/cm-browser-gate-harness.exe").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                capture(root)

    def test_identity_refuses_hardlinked_runtime_and_unlisted_files(self):
        for mode in ("hardlink", "extra", "symlink"):
            with self.subTest(mode=mode), TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                staged(root)
                binary = root / "broker/cm-browser-gate-harness.exe"
                if mode == "hardlink":
                    os.link(binary, root / "alias.exe")
                elif mode == "extra":
                    (root / "broker/extra.dll").write_bytes(b"unlisted")
                else:
                    other = root / "other.exe"
                    binary.rename(other)
                    binary.symlink_to(other)
                with patch("win_rust_broker.managed_root", return_value=ROOT), self.assertRaises(ValueError):
                    capture(root)

    def test_failed_stage_verification_closes_only_its_private_endpoint(self):
        endpoint = SimpleNamespace(closed=False)
        endpoint.close = lambda: setattr(endpoint, "closed", True)
        proxy = SimpleNamespace(port=1234, username=b"fixture", password=b"temporary")
        broker = RustBroker(ROOT, endpoint, "a" * 32, proxy)
        with patch("win_rust_broker.capture", side_effect=ValueError("Unverified stage")):
            with self.assertRaises(ValueError):
                broker.__enter__()
        self.assertTrue(endpoint.closed)
        self.assertTrue(broker.report["stopped"])
        self.assertFalse(broker.report["rust_cli_launched"])
        self.assertFalse(broker.report["production_cm_netstack_used"])
        self.assertIsNone(broker.settings)
        broker.close()


if __name__ == "__main__":
    unittest.main()
