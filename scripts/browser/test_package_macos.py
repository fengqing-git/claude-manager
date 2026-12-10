import base64
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import tempfile
import types
import unittest
from unittest import mock

import package_macos as package
from fingerprint.package_version import FINGERPRINT_READY


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name).resolve()
        self.source = self.root / "source"
        self.destination = (self.root / "target/browser-native-stage" / ("a"*32)
                            / "CM Browser Verification.app/Contents/Resources/browser")
        self.destination.mkdir(parents=True, mode=0o700)
        self.destination.chmod(0o700)
        self.source.mkdir()
        self.revision = "b"*40
        self.binary = (bytes.fromhex("cffaedfe") + b"source-1"
                       + package.PROFILE_CRYPTO_READY + FINGERPRINT_READY)
        control = self.source / "libchrome_dll.dylib"
        control.write_bytes(self.binary + package.DEVTOOLS_READY)
        control.chmod(0o755)
        for name in [package.MAIN, "sample.dylib", *[
                f"Chromium.app/Contents/Frameworks/Versions/1/Helpers/{helper}.app/Contents/MacOS/{helper}"
                for helper in ["Chromium Helper", "Chromium Helper (Renderer)", "Chromium Helper (GPU)"]]]:
            path = self.source / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(self.binary)
            path.chmod(0o755)
        app = self.source / "Chromium.app"
        (app / "Contents/Resources").mkdir()
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps({"CFBundleShortVersionString":"156.0.1.1"}))
        signature = self.source / package.SIGNATURE
        signature.parent.mkdir()
        signature.write_bytes(b"test-signature")
        (app / "Contents/Frameworks/Current").symlink_to("Versions/1", target_is_directory=True)
        (self.source / "args.gn").write_text('target_cpu = "arm64"\ntarget_os = "mac"\ndcheck_always_on = false\n'
                                             'cm_browser_gate_build = true\n')
        (self.source / "obj/base").mkdir(parents=True)
        (self.source / "obj/base/base.ninja").write_text("defines = -DNDEBUG -DNVALGRIND\n")
        shutil.copytree(app,self.destination/"Chromium.app",symlinks=True)
        shutil.copy2(self.source/"sample.dylib",self.destination/"sample.dylib")
        shutil.copy2(control,self.destination/control.name)
        self.addCleanup(mock.patch.stopall)
        mock.patch.object(package,"ROOT",self.root).start()
        mock.patch.object(package,"sign").start()
        mock.patch.object(package.subprocess,"run",return_value=types.SimpleNamespace(returncode=0)).start()
        mock.patch.object(package.shutil,"disk_usage",return_value=types.SimpleNamespace(free=100*1024**3)).start()
        self.old = package.finish(self.source,self.destination,"test signer",True,self.revision)
        self.receipt = self.destination.parent/"browser-receipt.json"
        package.write_new(self.receipt,self.old)
        self.old_manifest = (self.destination/package.MANIFEST).read_bytes()
        self.old_receipt = self.receipt.read_bytes()
        mock.patch.object(package,"signer_certificate",return_value="c"*64).start()
        self.verify = mock.patch.object(package,"verify_signer").start()
        self.copy = mock.patch.object(package,"clone_replace",
                                      side_effect=lambda source, destination, **_: shutil.copy2(source, destination)).start()

    def refresh(self, diagnostic=True):
        return package._stage(self.source,self.destination,"test signer",diagnostic,self.revision,True)

    def test_refresh_updates_only_owned_assets_and_keeps_small_history(self):
        (self.source/package.MAIN).write_bytes(self.binary+b"new")
        result=self.refresh()
        self.assertTrue(result["valid"] and result["refresh_owned_stage"])
        self.assertEqual(json.loads((self.destination / package.MANIFEST).read_bytes())["fingerprint_algorithm"], 2)
        self.assertEqual((self.destination/package.MAIN).read_bytes(),self.binary+b"new")
        self.assertFalse((self.destination/package.INCOMPLETE).exists())
        history=Path(result["history"])
        self.assertEqual(history.stat().st_mode & 0o777,0o600)
        saved=json.loads(history.read_text())
        self.assertEqual(saved["manifest_utf8"],self.old_manifest.decode())
        self.assertEqual(saved["receipt_utf8"],self.old_receipt.decode())
        self.assertLess(history.stat().st_size,20000)
        self.assertEqual(len(list(history.parent.iterdir())),1)
        self.assertEqual(json.loads(self.receipt.read_text())["status"],"complete")
        self.assertGreaterEqual(self.verify.call_count,4)

    def test_existing_diagnostic_can_become_production_only_with_source_setting(self):
        with self.assertRaises(ValueError): self.refresh(False)
        (self.source/"args.gn").write_text('target_cpu = "arm64"\ntarget_os = "mac"\ndcheck_always_on = false\n'
                                           'cm_browser_gate_build = false\n')
        result=self.refresh(False)
        self.assertFalse(result["gate_build"])
        self.assertFalse(json.loads((self.destination/package.MANIFEST).read_text())["gate_build"])
        self.copy.reset_mock()
        with self.assertRaises(ValueError): self.refresh(False)
        self.copy.assert_not_called()

    def test_cores_compiled_with_fatal_dchecks_are_refused(self):
        arguments = (self.source / "args.gn").read_text()
        (self.source / "args.gn").write_text(arguments.replace("dcheck_always_on = false\n", ""))
        with self.assertRaises(ValueError): self.refresh()
        (self.source / "args.gn").write_text(arguments)
        ninja = self.source / "obj/base/base.ninja"
        ninja.write_text("defines = -DDCHECK_ALWAYS_ON=1 -DNDEBUG\n")
        with self.assertRaises(ValueError): self.refresh()
        ninja.unlink()
        with self.assertRaises(ValueError): self.refresh()
        self.copy.assert_not_called()
        ninja.write_text("defines = -DNDEBUG\n")
        self.assertTrue(self.refresh()["valid"])

    def test_default_mode_still_refuses_every_existing_destination(self):
        with self.assertRaises(ValueError):
            package._stage(self.source,self.destination,"test signer",True,self.revision)
        self.assertEqual((self.destination/package.MANIFEST).read_bytes(),self.old_manifest)
        self.copy.assert_not_called()

    def test_only_the_built_control_module_can_advertise_devtools(self):
        self.assertEqual(json.loads(self.old_manifest)["devtools_ipc"], 1)
        module = self.source/"libchrome_dll.dylib"
        for payload in [self.binary, self.binary + package.DEVTOOLS_READY * 2]:
            module.write_bytes(payload)
            with self.assertRaises(ValueError): self.refresh()
            self.assertEqual((self.destination/package.MANIFEST).read_bytes(), self.old_manifest)
            self.assertEqual(self.receipt.read_bytes(), self.old_receipt)
            self.copy.assert_not_called()
        (self.source/"sample.dylib").write_bytes(self.binary + package.DEVTOOLS_READY)
        module.write_bytes(self.binary)
        with self.assertRaises(ValueError): self.refresh()

    def test_control_marker_across_read_boundary_is_detected_once(self):
        module = self.source/"libchrome_dll.dylib"
        module.write_bytes(self.binary + b"x" * (1024*1024-len(self.binary)-10) + package.DEVTOOLS_READY)
        package.require_devtools(self.source)

    def test_local_service_capability_matches_the_built_control_and_survives_refresh(self):
        self.assertEqual(json.loads(self.old_manifest).get("local_services_gate", 0), 0)
        module = self.source / "libchrome_dll.dylib"
        for marker, expected in [(package.DEVTOOLS_READY, 0), (package.LOCAL_SERVICES_READY, 1)]:
            for padding in [b"", b"x" * (1024*1024-len(self.binary)-len(marker)), b"x" * (1024*1024-12)]:
                module.write_bytes(self.binary + padding + marker)
                self.assertEqual(package.require_devtools(self.source), expected)
        result = self.refresh()
        self.assertEqual(result["local_services_gate"], 1)
        self.assertEqual(json.loads((self.destination / package.MANIFEST).read_text())["local_services_gate"], 1)
        self.assertEqual(package.require_devtools(self.destination), 1)

    def test_mixed_or_unknown_local_service_capabilities_refuse_before_refresh(self):
        module = self.source / "libchrome_dll.dylib"
        for markers in [package.LOCAL_SERVICES_READY * 2,
                        package.DEVTOOLS_READY + package.LOCAL_SERVICES_READY,
                        package.LOCAL_SERVICES_READY.replace(b'"local_services":1', b'"local_services":2')]:
            module.write_bytes(self.binary + markers)
            with self.assertRaises(ValueError): self.refresh()
            self.assertEqual((self.destination/package.MANIFEST).read_bytes(), self.old_manifest)
            self.copy.assert_not_called()

    def test_lan_access_follows_the_page_in_the_built_module_and_survives_refresh(self):
        self.assertNotIn("lan_access", json.loads(self.old_manifest))
        self.assertNotIn("lan_access", self.old)
        self.assertEqual(package.require_lan_access(self.source), 0)
        module = self.source / "libchrome_dll.dylib"
        prefix = self.binary + package.DEVTOOLS_READY
        page = package.LAN_ACCESS_PAGE
        for padding in [b"", b"x" * (1024*1024-len(prefix)-len(page)), b"x" * (1024*1024-len(prefix)-12)]:
            module.write_bytes(prefix + padding + page)
            self.assertEqual(package.require_lan_access(self.source), 1)
        result = self.refresh()
        self.assertEqual(result["lan_access"], 1)
        self.assertEqual(json.loads((self.destination / package.MANIFEST).read_text())["lan_access"], 1)
        self.assertEqual(package.require_lan_access(self.destination), 1)
        module.write_bytes(prefix)
        result = self.refresh()
        self.assertNotIn("lan_access", result)
        self.assertNotIn("lan_access", json.loads((self.destination / package.MANIFEST).read_text()))

    def test_repeated_lan_page_markers_refuse_before_refresh(self):
        module = self.source / "libchrome_dll.dylib"
        module.write_bytes(self.binary + package.DEVTOOLS_READY + package.LAN_ACCESS_PAGE * 2)
        with self.assertRaises(ValueError): self.refresh()
        self.assertEqual((self.destination/package.MANIFEST).read_bytes(), self.old_manifest)
        self.assertEqual(self.receipt.read_bytes(), self.old_receipt)
        self.copy.assert_not_called()

    def test_staged_lan_access_must_match_its_built_source(self):
        module = self.source / "libchrome_dll.dylib"
        module.write_bytes(self.binary + package.DEVTOOLS_READY + package.LAN_ACCESS_PAGE)
        with self.assertRaises(ValueError):
            package.finish(self.source, self.destination, "test signer", True, self.revision)
        self.assertEqual((self.destination/package.MANIFEST).read_bytes(), self.old_manifest)

    def test_refresh_refuses_foreign_paths_revisions_and_non_diagnostic_stages(self):
        for path in [self.root/"Applications/CM.app", self.destination.parent,
                     self.root/"target/browser-native-stage"/("A"*32)/"CM Browser Verification.app/Contents/Resources/browser"]:
            path.mkdir(parents=True,exist_ok=True)
            with self.subTest(path=path),self.assertRaises((ValueError,FileNotFoundError)):
                package.owned_stage(path)
        with self.assertRaises(ValueError):
            package.checked_manifest(self.destination,"d"*40)
        value=json.loads(self.old_manifest)
        value["gate_build"]=False
        (self.destination/package.MANIFEST).write_text(json.dumps(value))
        with self.assertRaises(ValueError): self.refresh()
        self.copy.assert_not_called()

    def test_added_files_and_changed_symlinks_are_preserved_and_block_refresh(self):
        foreign=self.destination/"user-note.txt"
        foreign.write_text("preserve me")
        with self.assertRaises(ValueError): self.refresh()
        self.assertEqual(foreign.read_text(),"preserve me")
        foreign.unlink()
        link=self.destination/"Chromium.app/Contents/Frameworks/Current"
        link.unlink()
        link.symlink_to("Versions",target_is_directory=True)
        with self.assertRaises(ValueError): self.refresh()
        self.assertEqual(os.readlink(link),"Versions")
        self.copy.assert_not_called()

    def test_signer_mismatch_never_updates_or_marks_the_stage(self):
        self.verify.side_effect=ValueError("different signer")
        with self.assertRaises(ValueError): self.refresh()
        self.copy.assert_not_called()
        self.assertFalse((self.destination/package.INCOMPLETE).exists())
        self.assertEqual(self.receipt.read_bytes(),self.old_receipt)

    def test_clone_failure_retains_history_partial_assets_and_invalid_receipt(self):
        calls=[]
        def clone(source,destination,**_):
            calls.append(destination)
            if len(calls)==2: raise OSError("copy failed")
            return shutil.copy2(source,destination)
        self.copy.side_effect=clone
        with self.assertRaises(OSError): self.refresh()
        self.assertTrue((self.destination/package.INCOMPLETE).exists())
        result=json.loads(self.receipt.read_text())
        self.assertFalse(result["valid"])
        self.assertEqual(result["status"],"failed_preserved")
        self.assertTrue(Path(result["history"]).is_file())
        self.assertEqual((self.destination/package.MANIFEST).read_bytes(),self.old_manifest)
        with self.assertRaises(ValueError): self.refresh()

    def test_signature_time_asset_change_is_rejected_before_clone(self):
        self.verify.side_effect=lambda *args: (self.destination/package.MAIN).write_bytes(b"changed")
        with self.assertRaises(ValueError): self.refresh()
        self.copy.assert_not_called()

    def test_refresh_space_is_one_file_plus_margin_while_fresh_requires_full_copy(self):
        assets=[*package.files(self.source/"Chromium.app"),self.source/"sample.dylib"]
        largest=max(path.stat().st_size for path in assets)
        free=package.RESERVE+largest+package.WORKSPACE
        with mock.patch.object(package.shutil,"disk_usage",return_value=types.SimpleNamespace(free=free)):
            package.require_refresh_space(self.destination,largest)
            with self.assertRaises(ValueError): package.require_staging_space(self.source,self.destination.parent)
        with mock.patch.object(package.shutil,"disk_usage",return_value=types.SimpleNamespace(free=free-1)):
            with self.assertRaises(ValueError): package.require_refresh_space(self.destination,largest)

    def test_low_space_refuses_before_history_or_asset_changes(self):
        with mock.patch.object(package.shutil,"disk_usage",return_value=types.SimpleNamespace(free=package.RESERVE)):
            with self.assertRaises(ValueError): self.refresh()
        self.copy.assert_not_called()
        self.assertFalse((self.destination/package.INCOMPLETE).exists())


class ResignTests(unittest.TestCase):
    """A staged production core signed anew by another certificate (package_macos.resign)."""

    def setUp(self):
        base = PackageTests()
        base.setUp()
        self.addCleanup(base.doCleanups)
        self.base = base
        self.stage = base.root / "production"
        self.stage.mkdir(mode=0o700)
        shutil.copytree(base.source / "Chromium.app", self.stage / "Chromium.app", symlinks=True)
        for library in base.source.glob("*.dylib"):
            shutil.copy2(library, self.stage / library.name)
        package.finish(base.source, self.stage, "old signer", False, base.revision)
        self.old_manifest = (self.stage / package.MANIFEST).read_bytes()
        self.signed = []
        package.sign.side_effect = self.sign
        package.subprocess.run.side_effect = self.run_tool
        self.destination = base.root / "resigned"

    def sign(self, path, identity, entitlements=None):
        self.signed.append((str(path.relative_to(self.destination)) if path.is_relative_to(self.destination)
                            else str(path), identity, entitlements))
        if path.is_file():
            path.write_bytes(path.read_bytes() + b"-signed-by-" + identity.encode())

    def run_tool(self, command, **_):
        if command[0] == "/usr/bin/ditto":
            shutil.copytree(command[2], command[3], symlinks=True)
        elif command[0] == "/bin/cp":
            shutil.copy2(command[2], command[3])
        return types.SimpleNamespace(returncode=0)

    def test_copy_is_signed_inside_out_with_upstream_entitlements_and_a_new_inventory(self):
        report = package.resign(self.stage, self.destination, "new signer")
        manifest = json.loads((self.destination / package.MANIFEST).read_bytes())
        package.check_inventory(self.destination, manifest)
        self.assertEqual(report["resigned_from"], hashlib.sha256(self.old_manifest).hexdigest())
        self.assertEqual(report["signer_sha256"], "c"*64)
        self.assertEqual((self.stage / package.MANIFEST).read_bytes(), self.old_manifest)
        self.assertTrue(all(identity == "new signer" for _, identity, _ in self.signed))
        bundles = {name.rsplit("/", 1)[-1]: entitlements for name, _, entitlements in self.signed
                   if name.endswith(".app")}
        self.assertEqual(bundles, {"Chromium Helper.app": None, "Chromium Helper (Renderer).app": "chromium-jit",
                                   "Chromium Helper (GPU).app": "chromium-jit", "Chromium.app": "chromium"})
        self.assertEqual(self.signed[-1][0], "Chromium.app")
        checked = {Path(call.args[0]).name for call in self.base.verify.call_args_list}
        self.assertIn("sample.dylib", checked)
        self.assertIn("Chromium Helper (Renderer)", checked)
        self.assertTrue(all(call.args[1] == "c"*64 for call in self.base.verify.call_args_list))
        self.assertEqual(json.loads((self.base.root / "resigned-receipt.json").read_text())["manifest_sha256"],
                         report["manifest_sha256"])

    def test_a_stage_that_differs_from_its_manifest_is_refused_before_copying(self):
        (self.stage / "sample.dylib").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            package.resign(self.stage, self.destination, "new signer")
        self.assertFalse(self.destination.exists())
        self.assertEqual(self.signed, [])

    def test_only_a_production_core_into_a_new_folder(self):
        self.destination.mkdir()
        with self.assertRaises(ValueError):
            package.resign(self.stage, self.destination, "new signer")
        self.destination.rmdir()
        with self.assertRaises(ValueError):
            package.resign(self.base.destination, self.destination, "new signer")
        self.assertEqual(self.signed, [])


class SigningOptionTests(unittest.TestCase):
    def test_named_identities_sign_hardened_and_timestamped(self):
        with mock.patch.object(package.subprocess, "run") as run:
            package.sign(Path("/x/Helper.app"), "Developer ID Application: T (6ZFGXDJSXR)", "chromium-jit")
            package.sign(Path("/x/lib.dylib"), "-")
        named, ad_hoc = (call.args[0] for call in run.call_args_list)
        self.assertEqual(named[:4], ["/usr/bin/codesign", "--force", "--sign", "Developer ID Application: T (6ZFGXDJSXR)"])
        self.assertIn("runtime", named)
        self.assertIn("--timestamp", named)
        self.assertEqual(named[named.index("--entitlements") + 1], str(package.ENTITLEMENTS / "chromium-jit.entitlements"))
        self.assertIn("--timestamp=none", ad_hoc)
        self.assertNotIn("runtime", ad_hoc)
        self.assertNotIn("--entitlements", ad_hoc)

    def test_a_missing_timestamp_is_tried_again_and_ad_hoc_is_not(self):
        failure = package.subprocess.CalledProcessError(1, "codesign")
        with mock.patch.object(package.subprocess, "run", side_effect=[failure, failure, None]) as run, \
                mock.patch.object(package.time, "sleep") as sleep:
            package.sign(Path("/x/lib.dylib"), "Developer ID Application: T (6ZFGXDJSXR)")
        self.assertEqual(run.call_count, 3)
        self.assertEqual([call.args[0] for call in sleep.call_args_list], [2, 4])
        with mock.patch.object(package.subprocess, "run", side_effect=[failure] * 3), \
                mock.patch.object(package.time, "sleep"):
            with self.assertRaises(package.subprocess.CalledProcessError):
                package.sign(Path("/x/lib.dylib"), "Developer ID Application: T (6ZFGXDJSXR)")
        with mock.patch.object(package.subprocess, "run", side_effect=[failure]) as run:
            with self.assertRaises(package.subprocess.CalledProcessError):
                package.sign(Path("/x/lib.dylib"), "-")
        self.assertEqual(run.call_count, 1)

    def test_entitlements_follow_upstream_chrome(self):
        helpers = Path("Chromium.app/Contents/Frameworks/F.framework/Versions/1/Helpers")
        expected = {"Chromium Helper (Renderer).app": "chromium-jit", "Chromium Helper (GPU).app": "chromium-jit",
                    "Chromium Helper (Aperitif Renderer).app": "chromium-jit",
                    "Chromium Helper (Aperitif GPU).app": "chromium-jit", "Chromium Helper.app": None,
                    "Chromium Helper (Alerts).app": None, "Chromium Helper (Aperitif).app": None,
                    "Chromium Helper (Aperitif Alerts).app": None, "app_mode_loader": None}
        for name, entitlements in expected.items():
            self.assertEqual(package.entitlements_for(helpers / name), entitlements, name)
        self.assertEqual(package.entitlements_for(Path("browser/Chromium.app")), "chromium")
        self.assertIsNone(package.entitlements_for(Path("Chromium.app/Contents/Frameworks/F.framework")))
        granted = {name: plistlib.loads((package.ENTITLEMENTS / f"{name}.entitlements").read_bytes())
                   for name in ("chromium", "chromium-jit")}
        self.assertEqual(granted, {"chromium": {"com.apple.security.device.audio-input": True,
                                                "com.apple.security.device.camera": True},
                                   "chromium-jit": {"com.apple.security.cs.allow-jit": True}})


class SignerTests(unittest.TestCase):
    def test_exact_named_identity_selects_its_public_certificate(self):
        certificate=b"public certificate fixture"
        fingerprint=hashlib.sha1(certificate).hexdigest().upper()
        listing=f'  1) {fingerprint} "test signer"\n'
        pem=b"-----BEGIN CERTIFICATE-----\n"+base64.b64encode(certificate)+b"\n-----END CERTIFICATE-----\n"
        with mock.patch.object(package.subprocess,"check_output",side_effect=[listing.encode(),pem]):
            self.assertEqual(package.signer_certificate("test signer"),hashlib.sha256(certificate).hexdigest())
        with self.assertRaises(ValueError): package.signer_certificate("-")

    def test_ambiguous_identity_cannot_refresh(self):
        listing=b'1) '+b'A'*40+b' "same"\n2) '+b'B'*40+b' "same"\n'
        with mock.patch.object(package.subprocess,"check_output",return_value=listing):
            with self.assertRaises(ValueError): package.signer_certificate("same")


class CloneTests(unittest.TestCase):
    def test_clones_to_a_new_sibling_before_atomic_replacement(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            source, target=root/"source",root/"target"
            source.write_bytes(b"new bytes")
            target.write_bytes(b"old bytes")
            original_inode=target.stat().st_ino
            cloned=[]
            def clone(from_path,to_path,flags):
                destination=Path(os.fsdecode(to_path))
                self.assertEqual(destination.parent,target.parent)
                self.assertNotEqual(destination,target)
                self.assertFalse(destination.exists())
                with destination.open("xb") as file:
                    file.write(Path(os.fsdecode(from_path)).read_bytes())
                cloned.append(destination)
                return 0
            function=mock.Mock(side_effect=clone)
            library=types.SimpleNamespace(clonefile=function)
            with mock.patch.object(package.ctypes,"CDLL",return_value=library), \
                 mock.patch.object(package,"require_refresh_space") as check, \
                 mock.patch.object(package,"require_reserve"):
                package.clone_replace(source,target)
            check.assert_called_once_with(target.parent,len(b"new bytes"),package.RESERVE)
            self.assertEqual(target.read_bytes(),b"new bytes")
            self.assertNotEqual(target.stat().st_ino,original_inode)
            self.assertFalse(cloned[0].exists())

    def test_bad_clone_preserves_the_original_and_failed_temporary_file(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            source, target=root/"source",root/"target"
            source.write_bytes(b"new bytes")
            target.write_bytes(b"old bytes")
            def clone(_source,destination,_flags):
                Path(os.fsdecode(destination)).write_bytes(b"bad clone")
                return 0
            with mock.patch.object(package.ctypes,"CDLL",return_value=types.SimpleNamespace(clonefile=mock.Mock(side_effect=clone))), \
                 mock.patch.object(package,"require_refresh_space"):
                with self.assertRaises(ValueError): package.clone_replace(source,target)
            self.assertEqual(target.read_bytes(),b"old bytes")
            self.assertEqual(len(list(root.glob(".cm-refresh-*"))),1)


if __name__ == "__main__":
    unittest.main()
