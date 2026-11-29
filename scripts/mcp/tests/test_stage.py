import base64
import hashlib
import io
import json
from pathlib import Path
import struct
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch
from urllib.request import Request
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import stage
import vendor


def tar(path, files):
    with tarfile.open(path, "w:gz") as archive:
        for name, content in files.items():
            member = tarfile.TarInfo(name)
            member.size = len(content)
            archive.addfile(member, io.BytesIO(content))


class StageTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.cache = self.root / "cache"
        self.cache.mkdir()
        self.runtime = self.root / "runtime"
        self.runtime.mkdir()
        for name in stage.RUNTIME_MODULES:
            (self.runtime / name).write_text("export {};\n")
        node = struct.pack("<II", 0xFEEDFACF, 0x0100000C) + bytes(56)
        pe = bytearray(70)
        pe[:2] = b"MZ"
        struct.pack_into("<I", pe, 60, 64)
        pe[64:] = b"PE\0\0\x64\x86"
        tar(self.cache / "node-mac.tgz", {"node/bin/node": node,
            "node/LICENSE": b"Permission is hereby granted, free of charge\n"})
        with zipfile.ZipFile(self.cache / "node-win.zip", "w") as archive:
            archive.writestr("node/node.exe", pe)
            archive.writestr("node/LICENSE", "Permission is hereby granted, free of charge\n")
        self.files = {
            "package/package.json": json.dumps({"name": "chrome-devtools-mcp", "version": "1.12.0",
                                               "license": "Apache-2.0"}).encode(),
            "package/LICENSE": b"Apache License\nVersion 2.0\n",
            "package/build/src/index.js": b"export {};\n",
            "package/build/src/third_party/THIRD_PARTY_NOTICES": b"Fixture notices\n",
        }
        self.package = self.cache / "package.tgz"
        tar(self.package, self.files)
        self.lock = {"v": 1, "node_version": "22.23.4", "node": {}, "package": {
            "name": "chrome-devtools-mcp", "version": "1.12.0", "license": "Apache-2.0",
            "url": "https://registry.npmjs.org/package.tgz", "sha256": vendor.digest(self.package),
            "integrity": "sha512-" + base64.b64encode(hashlib.sha512(self.package.read_bytes()).digest()).decode(),
            "file_count": len(self.files), "unpacked_size": sum(map(len, self.files.values())),
        }}
        for platform, file, program in [("macos-arm64", "node-mac.tgz", "bin/node"),
                                        ("windows-x64", "node-win.zip", "node.exe")]:
            self.lock["node"][platform] = {"url": "https://nodejs.org/" + file,
                "sha256": vendor.digest(self.cache / file), "root": "node", "program": program}
        patcher = patch.object(stage, "load_lock", return_value=self.lock)
        patcher.start()
        self.addCleanup(patcher.stop)
        patcher = patch.object(stage, "RUNTIME", self.runtime)
        patcher.start()
        self.addCleanup(patcher.stop)

    def make(self, platform="macos-arm64", name="output"):
        target = self.root / name
        stage.stage(platform, target, self.cache, offline=True)
        return target

    def test_missing_local_service_adapter_is_rejected_even_with_updated_inventory(self):
        target = self.make()
        (target / "cm-local-services.mjs").unlink()
        manifest = json.loads((target / "manifest.json").read_text())
        manifest["files"] = stage.inventory(target)
        stage.write_manifest(target, manifest)
        with self.assertRaisesRegex(ValueError, "misses a required"):
            stage.verify(target)

    def test_both_platforms_stage_without_npm_and_keep_licenses(self):
        for platform, program in [("macos-arm64", "node"), ("windows-x64", "node.exe")]:
            with self.subTest(platform=platform):
                target = self.make(platform, platform)
                manifest = stage.verify(target)
                self.assertEqual(manifest["node_version"], "22.23.4")
                self.assertEqual(manifest["package_version"], "1.12.0")
                self.assertTrue((target / program).is_file())
                self.assertTrue((target / "LICENSE.node.txt").is_file())
                self.assertFalse((target / "npm").exists())
                self.assertEqual(len(manifest["files"]), len(stage.RUNTIME_MODULES) + 6)

    def test_stages_are_identical_and_only_verified_owned_stages_are_replaced(self):
        first, second = self.make(name="first"), self.make(name="second")
        self.assertEqual((first / "manifest.json").read_bytes(), (second / "manifest.json").read_bytes())
        (self.runtime / "cm-entry.mjs").write_text("export const changed = true;\n")
        self.make(name="first")
        self.assertIn("changed", (first / "cm-entry.mjs").read_text())
        extra = first / "personal.txt"
        extra.write_text("must remain")
        with self.assertRaisesRegex(ValueError, "inventory differs"):
            self.make(name="first")
        self.assertEqual(extra.read_text(), "must remain")

    def test_bad_cached_archive_is_not_replaced_or_extracted(self):
        self.package.write_bytes(b"corrupt cache")
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            self.make()
        self.assertEqual(self.package.read_bytes(), b"corrupt cache")
        self.assertFalse((self.root / "output").exists())

    def test_links_traversal_and_case_collisions_are_rejected(self):
        for member in ["package/../escape", "package/C:stream", "package/CON.txt"]:
            archive = self.root / "bad.tgz"
            tar(archive, {member: b"untrusted"})
            with self.assertRaises(ValueError):
                vendor.extract_package(archive, self.root / "untrusted", self.lock["package"])
        archive = self.root / "links.tgz"
        with tarfile.open(archive, "w:gz") as output:
            member = tarfile.TarInfo("package/link")
            member.type, member.linkname = tarfile.SYMTYPE, "/outside"
            output.addfile(member)
        with self.assertRaises(ValueError):
            vendor.extract_package(archive, self.root / "untrusted", self.lock["package"])
        archive = self.root / "case.tgz"
        tar(archive, {"package/LICENSE": b"first", "package/license": b"second"})
        with self.assertRaisesRegex(ValueError, "duplicate"):
            vendor.extract_package(archive, self.root / "case", self.lock["package"])

    def test_inventory_and_non_node_signature_drift_fail_closed(self):
        target = self.make()
        with (target / "node").open("ab") as file:
            file.write(b"signature fixture")
        with self.assertRaisesRegex(ValueError, "inventory differs"):
            stage.verify(target)
        stage.verify(target, signed_node=True)
        (target / "package/LICENSE").write_text("modified")
        with self.assertRaisesRegex(ValueError, "other than Node"):
            stage.verify(target, signed_node=True)

    def test_dependency_or_license_drift_fails_before_publication(self):
        for field, value in [("dependencies", {"unlocked": "latest"}), ("license", "different")]:
            with self.subTest(field=field):
                target = self.make(name=field)
                package = target / "package/package.json"
                document = json.loads(package.read_text())
                document[field] = value
                package.write_text(json.dumps(document))
                with self.assertRaisesRegex(ValueError, "dependency drift"):
                    stage.licenses(target, self.lock)

    def test_wrong_binary_architecture_and_nonofficial_urls_are_rejected(self):
        target = self.make()
        with self.assertRaises(ValueError):
            vendor.architecture(target / "node", "windows-x64")
        for url in ["http://nodejs.org/node", "https://example.invalid/node", "https://nodejs.org:8443/node",
                    "https://nodejs.org/node?secret=x"]:
            with self.assertRaises(ValueError):
                vendor.upstream(url)
        with self.assertRaises(ValueError):
            vendor.OfficialRedirects().redirect_request(Request("https://nodejs.org/node"),
                                                       None, 302, "Found", {}, "https://example.invalid/node")


if __name__ == "__main__":
    unittest.main()
