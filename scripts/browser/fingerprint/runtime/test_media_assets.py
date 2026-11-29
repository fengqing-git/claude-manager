"""Private sidecar ownership/bounds and syntax; no browser or hardware is started."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import tempfile
import types
import unittest
from unittest import mock

from . import media_assets as assets


class MediaAssetTests(unittest.TestCase):
    def fixture(self, root, data=None):
        data = data or (assets.PREFIX + "return {};}").encode()
        path = Path(root).resolve() / assets.MEDIA_FILE
        path.write_bytes(data); path.chmod(0o600)
        return {"virtual_media": True, "media_profile_version": 1, "modes": {"media": True},
                "media_source_sha256": hashlib.sha256(data).hexdigest(), "media_source_bytes": len(data)}

    def test_old_manifests_remain_readable_without_claiming_new_media(self):
        with tempfile.TemporaryDirectory() as root:
            self.assertIsNone(assets.read_media_asset(Path(root).resolve(), {"version": 1}))
            self.assertFalse(assets.selected({"version": 1}))
            self.assertEqual(assets.context_limit({"version": 1}), 64)
            self.fixture(root)
            with self.assertRaises(ValueError): assets.read_media_asset(Path(root).resolve(), {"version": 1})
        with self.assertRaises(ValueError): assets.selected({"virtual_media": False, "media_source_bytes": False})

    def test_selected_version_and_explicit_media_mode_are_required(self):
        for change in ({"media_profile_version": 2}, {"media_profile_version": True}, {"virtual_media": 1},
                       {"modes": {"media": False}}, {"modes": []}, {"virtual_media": False}):
            with tempfile.TemporaryDirectory() as root:
                value = {**self.fixture(root), **change}
                with self.subTest(change=change), self.assertRaises(ValueError): assets.read_media_asset(Path(root).resolve(), value)
        self.assertEqual(assets.context_limit({"virtual_media": True, "media_profile_version": 1, "modes": {"media": True}}), 85)

    def test_media_source_has_its_own_32768_byte_bound(self):
        for length in (32768, 32769):
            with tempfile.TemporaryDirectory() as root:
                data = (assets.PREFIX + "return {};}").encode()
                value = self.fixture(root, data + b" " * (length - len(data)))
                if length == 32768: self.assertEqual(len(assets.read_media_asset(Path(root).resolve(), value).encode()), length)
                else:
                    with self.assertRaises(ValueError): assets.read_media_asset(Path(root).resolve(), value)

    def test_missing_hash_mismatch_length_nul_and_bad_function_fail_closed(self):
        for failure in ("missing", "hash", "length", "nul", "prefix"):
            with tempfile.TemporaryDirectory() as root:
                value = self.fixture(root, b"wrong source" if failure == "prefix" else None)
                if failure == "missing": (Path(root).resolve() / assets.MEDIA_FILE).unlink()
                elif failure == "hash": value["media_source_sha256"] = "a" * 64
                elif failure == "length": value["media_source_bytes"] = 1
                elif failure == "nul": value = self.fixture_rewrite(root, (assets.PREFIX + "\0}").encode())
                with self.subTest(failure=failure), self.assertRaises(ValueError): assets.read_media_asset(Path(root).resolve(), value)

    def fixture_rewrite(self, root, data):
        (Path(root).resolve() / assets.MEDIA_FILE).unlink()
        return self.fixture(root, data)

    def test_link_public_and_unowned_sources_are_refused_without_chown(self):
        for failure in ("symlink", "hardlink", "permissions", "owner"):
            with tempfile.TemporaryDirectory() as root:
                value = self.fixture(root); path = Path(root).resolve() / assets.MEDIA_FILE
                if failure == "symlink": path.rename(Path(root).resolve() / "other"); path.symlink_to(Path(root).resolve() / "other")
                elif failure == "hardlink": os.link(path, Path(root).resolve() / "other")
                elif failure == "permissions": path.chmod(0o644)
                if failure == "owner":
                    original = os.fstat
                    def unowned(fd):
                        info = original(fd)
                        fields = {key: getattr(info, key) for key in ("st_mode", "st_nlink", "st_uid", "st_size")}
                        fields["st_uid"] += 1
                        return types.SimpleNamespace(**fields)
                    with mock.patch.object(assets.os, "fstat", unowned), self.assertRaises(ValueError):
                        assets.read_media_asset(Path(root).resolve(), value)
                else:
                    with self.subTest(failure=failure), self.assertRaises((ValueError, OSError)):
                        assets.read_media_asset(Path(root).resolve(), value)

    def test_writer_requires_opt_in_and_uses_private_compact_bounded_files(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root).resolve()
            with self.assertRaises(ValueError): assets.write_media_asset(root, {"media": False}, True)
            self.assertIsNone(assets.write_media_asset(root, {"media": False}, False)["media_profile_version"])
            manifest = assets.write_media_asset(root, {"media": True}, True); manifest["modes"] = {"media": True}
            self.assertEqual(stat.S_IMODE((root / assets.MEDIA_FILE).stat().st_mode), 0o600)
            self.assertIsNotNone(assets.read_media_asset(root, manifest))
            with self.assertRaises(FileExistsError): assets.write_media_asset(root, {"media": True}, True)
            name = "fingerprint-context-00000000-0000-0000-0000-000000000001-1-virtualMediaMain.json"
            data = {"samples": [0] * 200000}
            assets.save_observation(root, name, data)
            encoded = (root / name).read_bytes()
            self.assertEqual(json.loads(encoded), data)
            self.assertLess(len(encoded), assets.MEDIA_EVIDENCE_LIMIT)
            self.assertEqual(stat.S_IMODE((root / name).stat().st_mode), 0o600)
            with self.assertRaises(ValueError): assets.save_observation(root, "../outside", {})
            with self.assertRaises(ValueError): assets.save_observation(root, name + "x", {})
            oversized_name = name.replace("virtualMediaMain", "virtualMediaOop")
            with self.assertRaises(ValueError):
                assets.save_observation(root, oversized_name, {"oversize": "x" * assets.MEDIA_EVIDENCE_LIMIT})
            self.assertFalse((root / oversized_name).exists())

    def test_generated_standalone_media_source_is_syntax_valid_and_outside_inline_config(self):
        node = shutil.which("node")
        self.assertIsNotNone(node)
        source = assets.sample_source()
        self.assertTrue(source.startswith(assets.PREFIX))
        self.assertLessEqual(len(source.encode()), 32768)
        checked = subprocess.run([node, "--check"], input=source, text=True, capture_output=True, timeout=10)
        self.assertEqual(checked.returncode, 0, checked.stderr)
        self.assertNotIn("setBypassCSP", source)
        self.assertNotIn("claude.ai", source)

    def test_policy_observation_uses_the_browser_supported_api_without_inventing_allowance(self):
        node = shutil.which("node")
        self.assertIsNotNone(node)
        program = r"""const vm=require('vm'),fs=require('fs');
const source=JSON.parse(fs.readFileSync(0,'utf8'));
(async()=>{const output={};for(const mode of ['modern','legacy','none']){
const document={};if(mode==='modern')document.permissionsPolicy={allowsFeature:n=>n==='camera'};
if(mode==='legacy')document.featurePolicy={allowsFeature:n=>n==='microphone'};
const window={};window.top=window;
const context={document,window,location:{origin:'https://example.com'},origin:'https://example.com',
isSecureContext:true,navigator:{mediaDevices:{},permissions:{query:async()=>({state:'granted'})},
userActivation:{hasBeenActive:true}}};
const result=await vm.runInNewContext('('+source+')',context)({fakeMediaAttested:true});
output[mode]={policy:result.realm.policy,source:result.realm.policySource};}
process.stdout.write(JSON.stringify(output));})().catch(e=>{console.error(e);process.exitCode=1});"""
        completed = subprocess.run([node, "-e", program], input=json.dumps(assets.sample_source()),
                                   text=True, capture_output=True, timeout=10)
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(json.loads(completed.stdout), {
            "modern": {"policy": {"camera": True, "microphone": False}, "source": "permissionsPolicy"},
            "legacy": {"policy": {"camera": False, "microphone": True}, "source": "featurePolicy"},
            "none": {"policy": {"camera": False, "microphone": False}, "source": "unavailable"},
        })


if __name__ == "__main__":
    unittest.main()
