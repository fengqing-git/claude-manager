import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("windows_package", Path(__file__).with_name("package.py"))
PACKAGE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PACKAGE)


# The flags of the core Windows 0.1.35–0.1.38 shipped (manifest 56c96769…).
PRODUCTION_CORE = {"version": 1, "platform": "windows-x64", "fingerprint_algorithm": 2, "spawn_broker": 0,
                   "network_ipc": 1, "devtools_ipc": 1, "profile_crypto": 1, "profile_rekey": 1,
                   "gate_build": False, "local_services_gate": 1, "lan_access": 1}


def core_without(*names):
    return {name: value for name, value in PRODUCTION_CORE.items() if name not in names}


class BrowserPackageContract(unittest.TestCase):
    def core(self, root, metadata):
        core = root / "core"
        core.mkdir(exist_ok=True)
        (core / "chrome.exe").write_bytes(b"fixture")
        (core / "cm-browser-manifest.json").write_text(json.dumps(metadata))
        return core

    def test_old_core_is_rejected_before_the_existing_stage_is_changed(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            stage = root / "stage"
            (stage / "browser").mkdir(parents=True)
            preserved = stage / "browser/preserved"
            preserved.write_text("previous candidate")
            refused = [{"version": 1, "platform": "windows-x64", "gate_build": False, "devtools_ipc": 1,
                        "fingerprint_algorithm": 2},
                       {**PRODUCTION_CORE, "gate_build": True}, {**PRODUCTION_CORE, "platform": "macos-arm64"},
                       {**PRODUCTION_CORE, "fingerprint_algorithm": 1},
                       {**PRODUCTION_CORE, "fingerprint_algorithm": True}]
            for name in PACKAGE.BROWSER_FEATURES:
                refused += [core_without(name), {**PRODUCTION_CORE, name: 0}, {**PRODUCTION_CORE, name: True}]
            for metadata in refused:
                core = self.core(root, metadata)
                with self.assertRaises(ValueError):
                    PACKAGE.stage_browser(stage, core)
                self.assertEqual(preserved.read_text(), "previous candidate")

    def test_the_refusal_names_the_folder_and_what_the_core_lacks(self):
        with tempfile.TemporaryDirectory() as temporary:
            # The core of 2026-11-16 (manifest 9dc6ed40…) has every flag but lan_access.
            core = self.core(Path(temporary), core_without("lan_access"))
            with self.assertRaises(ValueError) as refused:
                PACKAGE.checked_browser_core(core)
            self.assertIn(str(core.resolve()), str(refused.exception))
            self.assertIn("without lan_access;", str(refused.exception))
            core = self.core(Path(temporary), core_without("local_services_gate", "lan_access"))
            with self.assertRaises(ValueError) as refused:
                PACKAGE.checked_browser_core(core)
            self.assertIn("without local_services_gate, lan_access;", str(refused.exception))

    def test_only_the_new_production_contract_is_accepted(self):
        with tempfile.TemporaryDirectory() as temporary:
            core = self.core(Path(temporary), PRODUCTION_CORE)
            self.assertEqual(PACKAGE.checked_browser_core(core), core.resolve())


class FirmwarePackageContract(unittest.TestCase):
    def fixture(self, root, code=b"patched firmware", notices=b"notices"):
        build, stage = root / "build", root / "stage"
        build.mkdir()
        (stage / "linux/qemu/share").mkdir(parents=True)
        (stage / PACKAGE.LINUX_FIRMWARE).write_bytes(b"stock firmware")
        (build / "edk2-x86_64-code.fd").write_bytes(code)
        (build / "edk2-x86_64-code.fd.licenses.txt").write_bytes(notices)
        lock = root / "firmware-lock.json"
        lock.write_text(json.dumps({
            "edk2-x86_64-code.fd": {"sha256": PACKAGE.digest(build / "edk2-x86_64-code.fd")},
            "edk2-x86_64-code.fd.licenses.txt": {"sha256": PACKAGE.digest(build / "edk2-x86_64-code.fd.licenses.txt")},
        }))
        return build, stage, lock

    def test_the_locked_build_replaces_the_stock_firmware_with_its_notices(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            PACKAGE.stage_firmware(stage, build, lock)
            self.assertEqual((stage / PACKAGE.LINUX_FIRMWARE).read_bytes(), b"patched firmware")
            self.assertEqual((stage / PACKAGE.FIRMWARE_NOTICES).read_bytes(), b"notices")

    def test_a_missing_or_different_build_leaves_the_stage_alone(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            (build / "edk2-x86_64-code.fd").write_bytes(b"something else")
            with self.assertRaises(ValueError):
                PACKAGE.stage_firmware(stage, build, lock)
            (build / "edk2-x86_64-code.fd").unlink()
            with self.assertRaises(ValueError):
                PACKAGE.stage_firmware(stage, build, lock)
            self.assertEqual((stage / PACKAGE.LINUX_FIRMWARE).read_bytes(), b"stock firmware")
            self.assertFalse((stage / PACKAGE.FIRMWARE_NOTICES).exists())



class QemuPackageContract(unittest.TestCase):
    PE = b"MZ" + bytes(58) + (64).to_bytes(4, "little") + b"PE\0\0" + (0x8664).to_bytes(2, "little")

    def fixture(self, root, version="11.1.0"):
        build, stage = root / "qemu-windows" / version, root / "stage"
        (build / "licenses/patches").mkdir(parents=True)
        (build / "qemu-system-x86_64.exe").write_bytes(self.PE + b"patched")
        (build / "licenses/SOURCE.txt").write_text("QEMU 11.1.0 modified by patches/")
        (build / "licenses/patches/0001-windows-discard-guest-ram.patch").write_text("patch")
        (build / ".complete").write_text("stamp")
        (stage / "linux/qemu").mkdir(parents=True)
        (stage / PACKAGE.STOCK_QEMU).write_bytes(self.PE + b"stock")
        (stage / "linux/qemu/libglib-2.0-0.dll").write_bytes(b"stock library")
        (stage / "linux/qemu/COPYING").write_text("stock license")
        (stage / PACKAGE.LINUX_ASSETS).write_text(json.dumps(
            {"version": 1, "qemu": PACKAGE.STOCK_QEMU, "packages": ["linux/packages/a.deb"]}))
        lock = root / "qemu-source-lock.json"
        lock.write_text(json.dumps({"version": "11.1.0"}))
        return build, stage, lock

    def test_the_built_program_replaces_the_stock_one_with_its_notices(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            PACKAGE.stage_qemu(stage, build, lock)
            self.assertEqual((stage / PACKAGE.LINUX_QEMU).read_bytes(), self.PE + b"patched")
            self.assertFalse((stage / PACKAGE.STOCK_QEMU).exists(), "the stock program goes")
            self.assertEqual(json.loads((stage / PACKAGE.LINUX_ASSETS).read_text()),
                             {"version": 1, "qemu": PACKAGE.LINUX_QEMU, "packages": ["linux/packages/a.deb"]})
            self.assertTrue((stage / PACKAGE.QEMU_SOURCE_NOTICE).is_file())
            self.assertTrue((stage / PACKAGE.QEMU_NOTICES / "patches/0001-windows-discard-guest-ram.patch").is_file())
            self.assertFalse((stage / "linux/qemu/libglib-2.0-0.dll").exists(), "the stock DLLs go")
            self.assertEqual((stage / "linux/qemu/COPYING").read_text(), "stock license")
            self.assertEqual(PACKAGE.role(PACKAGE.LINUX_QEMU, stage / PACKAGE.LINUX_QEMU), "linux_qemu")
            notice = PACKAGE.QEMU_SOURCE_NOTICE
            self.assertEqual(PACKAGE.role(notice, stage / notice), "data")

    def test_the_program_ships_under_claude_managers_name(self):
        # Activity Monitor cuts a name at 16 characters; Windows lists it whole.
        self.assertEqual(PACKAGE.LINUX_QEMU, "linux/qemu/cm-sandbox.exe")
        self.assertLessEqual(len(Path(PACKAGE.LINUX_QEMU).stem), 16)

    def test_a_stage_an_earlier_run_changed_is_staged_again(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            PACKAGE.stage_qemu(stage, build, lock)
            (build / "qemu-system-x86_64.exe").write_bytes(self.PE + b"rebuilt")
            PACKAGE.stage_qemu(stage, build, lock)
            self.assertEqual((stage / PACKAGE.LINUX_QEMU).read_bytes(), self.PE + b"rebuilt")
            self.assertEqual(json.loads((stage / PACKAGE.LINUX_ASSETS).read_text())["qemu"], PACKAGE.LINUX_QEMU)

    def test_assets_naming_another_program_leave_the_stage_alone(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            (stage / PACKAGE.LINUX_ASSETS).write_text(json.dumps({"version": 1, "qemu": "linux/other.exe"}))
            with self.assertRaises(ValueError):
                PACKAGE.stage_qemu(stage, build, lock)
            self.assertEqual((stage / PACKAGE.STOCK_QEMU).read_bytes(), self.PE + b"stock")
            self.assertFalse((stage / PACKAGE.LINUX_QEMU).exists())

    def test_the_stock_program_never_ships(self):
        def member(path, role):
            return {"path": path, "size": 1, "sha256": "0" * 64, "role": role}
        manifest = {"version": 1, "platform": "windows-x86_64", "build_id": "cm-windows-test",
                    "data_directory": "dev.zoe.claude-manager",
                    "files": [member("cm-runtime-service.exe", "service"),
                              member(PACKAGE.LINUX_QEMU, "linux_qemu"),
                              member(PACKAGE.LINUX_FIRMWARE, "linux_firmware")],
                    "linux": {"qemu": PACKAGE.LINUX_QEMU, "firmware_code": PACKAGE.LINUX_FIRMWARE}}
        PACKAGE.validate_manifest(manifest)
        manifest["files"].append(member(PACKAGE.STOCK_QEMU.upper(), "library"))
        with self.assertRaises(ValueError):
            PACKAGE.validate_manifest(manifest)

    def test_an_unfinished_build_or_another_release_leaves_the_stage_alone(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            (build / ".complete").unlink()
            with self.assertRaises(ValueError):
                PACKAGE.stage_qemu(stage, build, lock)
            (build / ".complete").write_text("stamp")
            lock.write_text(json.dumps({"version": "11.2.0"}))
            with self.assertRaises(ValueError):
                PACKAGE.stage_qemu(stage, build, lock)
            self.assertEqual((stage / PACKAGE.STOCK_QEMU).read_bytes(), self.PE + b"stock")
            self.assertFalse((stage / PACKAGE.LINUX_QEMU).exists())
            self.assertEqual(json.loads((stage / PACKAGE.LINUX_ASSETS).read_text())["qemu"], PACKAGE.STOCK_QEMU)
            self.assertTrue((stage / "linux/qemu/libglib-2.0-0.dll").exists())
            self.assertFalse((stage / PACKAGE.QEMU_NOTICES).exists())

    def test_a_build_without_its_patches_is_refused(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            (build / "licenses/patches/0001-windows-discard-guest-ram.patch").unlink()
            with self.assertRaises(ValueError):
                PACKAGE.stage_qemu(stage, build, lock)
            self.assertEqual((stage / PACKAGE.STOCK_QEMU).read_bytes(), self.PE + b"stock")

    def test_updates_and_uninstalls_remove_the_stock_dlls_older_releases_left(self):
        script = Path(__file__).with_name("installer.nsi").read_text()
        self.assertEqual(script.count('Delete "$INSTDIR\\linux\\qemu\\*.dll"'), 2)

    def test_installs_prune_after_the_swap_and_uninstalls_remove_the_release_folders(self):
        script = Path(__file__).with_name("installer.nsi").read_text()
        install = script[script.index('!else\nSection "Claude Manager" Main'):script.index('Section "Uninstall"')]
        prune = install.index('--prune-install "$INSTDIR"')
        self.assertLess(install.index('!include "${PAYLOAD}"'), prune)
        self.assertLess(install.index("!insertmacro Fail swap"), prune)
        self.assertLess(prune, install.index("install-runtime.ps1"))
        uninstall = script[script.index('Section "Uninstall"'):]
        removal = uninstall.index('--remove-release-folders "$INSTDIR"')
        self.assertLess(uninstall.index("WaitForProxyCores"), removal)
        self.assertLess(removal, uninstall.index('!include "${REMOVE_PAYLOAD}"'))

    def test_only_uninstalls_remove_the_linux_helper_accounts_once_the_service_is_gone(self):
        script = Path(__file__).with_name("installer.nsi").read_text()
        install = script[script.index('!else\nSection "Claude Manager" Main'):script.index('Section "Uninstall"')]
        self.assertNotIn("--remove-linux-helpers", install)
        uninstall = script[script.index('Section "Uninstall"'):]
        helpers = uninstall.index('"$INSTDIR\\cm-runtime-service.exe" --remove-linux-helpers')
        self.assertLess(uninstall.index('"$INSTDIR\\cm-runtime-service.exe" --uninstall\''), helpers)
        self.assertLess(helpers, uninstall.index('--remove-release-folders "$INSTDIR"'))
        self.assertIn("$(HelperRemoveFailed)", uninstall[helpers:uninstall.index("WaitForProxyCores")])

    def test_release_packages_never_carry_the_helper_test_switch(self):
        release = (PACKAGE.ROOT / "release.sh").read_text()
        self.assertNotIn("helper-test", release)
        self.assertNotIn("--all-features", release)
        installer = Path(__file__).with_name("installer.nsi").read_text()
        self.assertNotIn("--test-force-helper", installer)
        source = (PACKAGE.ROOT / "crates/cm-runtime-service/src/helper_test.rs").read_text()
        self.assertIn(f'MARKER: &str = "{PACKAGE.HELPER_TEST_MARKER.decode()}"', source)
        cargo = (PACKAGE.ROOT / "crates/cm-runtime-service/Cargo.toml").read_text()
        self.assertNotRegex(cargo, r"default\s*=\s*\[[^\]]*helper-test")
        with tempfile.TemporaryDirectory() as temporary:
            plain = Path(temporary) / "cm-runtime-service.exe"
            plain.write_bytes(self.PE + b"release")
            PACKAGE.refuse_helper_test_build(plain, False, "cm-windows-0.1.39")
            built = Path(temporary) / "test.exe"
            built.write_bytes(self.PE + b"\0" + PACKAGE.HELPER_TEST_MARKER + b"\0")
            with self.assertRaises(ValueError):
                PACKAGE.refuse_helper_test_build(built, False, "cm-windows-0.1.39-helper-test")
            with self.assertRaises(ValueError):
                PACKAGE.refuse_helper_test_build(built, True, "cm-windows-0.1.39")
            PACKAGE.refuse_helper_test_build(built, True, "cm-windows-0.1.39-helper-test")

    def test_the_build_matches_the_stock_release(self):
        build = json.loads(PACKAGE.QEMU_BUILD_LOCK.read_text())["qemu"]["version"]
        self.assertEqual(build, json.loads(PACKAGE.QEMU_STOCK_LOCK.read_text())["version"])


class XrayPackageContract(unittest.TestCase):
    PE = b"MZ" + bytes(58) + (64).to_bytes(4, "little") + b"PE\0\0" + (0x8664).to_bytes(2, "little")

    def fixture(self, root):
        build, stage = root / "build", root / "stage"
        (build / "licenses").mkdir(parents=True)
        stage.mkdir()
        (build / "xray-windows-amd64.exe").write_bytes(self.PE)
        (build / "licenses/LICENSE").write_text("Mozilla Public License Version 2.0")
        (build / "licenses/SOURCE.txt").write_text("https://github.com/XTLS/Xray-core/releases/tag/v26.11.9")
        (build / "licenses/THIRD-PARTY-NOTICES.txt").write_text("notices")
        lock = root / "xray-lock.json"
        lock.write_text(json.dumps({"outputs": {"windows-amd64": {
            "file": "xray-windows-amd64.exe", "sha256": PACKAGE.digest(build / "xray-windows-amd64.exe")}}}))
        return build, stage, lock

    def test_the_locked_build_lands_next_to_the_daemon_with_its_licenses(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            PACKAGE.stage_xray(stage, build, lock)
            self.assertEqual((stage / PACKAGE.XRAY).read_bytes(), self.PE)
            for name in PACKAGE.XRAY_LICENSE_FILES:
                self.assertTrue((stage / PACKAGE.XRAY_LICENSES / name).is_file())

    def test_a_missing_or_different_build_leaves_the_stage_alone(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            (build / "xray-windows-amd64.exe").write_bytes(self.PE + b"changed")
            with self.assertRaises(ValueError):
                PACKAGE.stage_xray(stage, build, lock)
            (build / "xray-windows-amd64.exe").unlink()
            with self.assertRaises(ValueError):
                PACKAGE.stage_xray(stage, build, lock)
            self.assertEqual(list(stage.iterdir()), [])

    def test_incomplete_licenses_are_refused(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            (build / "licenses/SOURCE.txt").unlink()
            with self.assertRaises(ValueError):
                PACKAGE.stage_xray(stage, build, lock)
            self.assertEqual(list(stage.iterdir()), [])

    def test_xray_gets_no_service_privilege(self):
        stage = Path("stage")
        self.assertEqual(PACKAGE.role("xray.exe", stage / "xray.exe"), "data")
        self.assertEqual(PACKAGE.role("xray-core/licenses/LICENSE", stage / "xray-core/licenses/LICENSE"), "data")
        self.assertEqual(PACKAGE.role("cm-daemon.exe", stage / "cm-daemon.exe"), "client")

    def test_the_license_page_shows_xray_after_qemu(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage, lock = self.fixture(Path(temporary))
            PACKAGE.stage_xray(stage, build, lock)
            (stage / PACKAGE.QEMU_NOTICES).mkdir(parents=True)
            (stage / PACKAGE.QEMU_LICENSE).write_text("QEMU GPL v2")
            (stage / PACKAGE.QEMU_SOURCE_NOTICE).write_text("QEMU 11.1.0 modified by patches/")
            page = PACKAGE.license_page(stage)
            order = [page.index(text) for text in ("Apache License, Version 2.0",
                                                   "QEMU 11.1.0 modified by patches/", "QEMU GPL v2",
                                                   "https://github.com/XTLS/Xray-core/",
                                                   "Mozilla Public License Version 2.0")]
            self.assertEqual(order, sorted(order))
            self.assertTrue(page.startswith("Claude Manager\n\n"))
            self.assertNotIn("test build", page)


class PluginHostPackageContract(unittest.TestCase):
    @staticmethod
    def program(machine=0x8664):
        return b"MZ" + bytes(58) + (64).to_bytes(4, "little") + b"PE\0\0" + machine.to_bytes(2, "little")

    def test_the_host_is_beside_the_daemon_with_no_service_privilege(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "stage").mkdir()
            (root / "cm-plugin-host.exe").write_bytes(self.program())
            PACKAGE.stage_plugin_host(root / "stage", root / "cm-plugin-host.exe")
            staged = "cm-plugin-host.exe"
            self.assertEqual((root / "stage" / staged).read_bytes(), self.program())
            self.assertEqual([path.name for path in (root / "stage").iterdir()], [staged])
            self.assertEqual(PACKAGE.role(staged, root / "stage" / staged), "data")
            self.assertNotIn(staged, PACKAGE.CONTROL_FILES)

    def test_another_architecture_or_a_missing_build_leaves_the_stage_alone(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "stage").mkdir()
            with self.assertRaises(ValueError):
                PACKAGE.stage_plugin_host(root / "stage", root / "cm-plugin-host.exe")
            (root / "cm-plugin-host.exe").write_bytes(self.program(0xAA64))
            with self.assertRaises(ValueError):
                PACKAGE.stage_plugin_host(root / "stage", root / "cm-plugin-host.exe")
            self.assertEqual(list((root / "stage").iterdir()), [])

    def test_installation_opens_only_the_program_to_app_containers(self):
        acl = (Path(__file__).parent / "install-acl.ps1").read_text()
        runtime = (Path(__file__).parent / "install-runtime.ps1").read_text()
        grant = acl[acl.index("function Grant-PluginHostSandboxRead"):]
        grant = grant[:grant.index("\n}\n")]
        self.assertIn("Join-Path $Root 'cm-plugin-host.exe'", grant)
        self.assertIn("'*S-1-15-2-1:(RX)'", grant)
        self.assertNotIn("(OI)", grant)
        self.assertNotIn("/T", grant)
        self.assertIn("Grant-PluginHostSandboxRead $root", runtime)


class PluginBuilderPackageContract(unittest.TestCase):
    def test_cm_plugin_is_beside_the_daemon_with_no_service_privilege(self):
        self.assertIn("cm-plugin", PACKAGE.PROGRAMS)
        self.assertEqual(PACKAGE.role("cm-plugin.exe", Path("cm-plugin.exe")), "data")
        self.assertNotIn("cm-plugin.exe", PACKAGE.CONTROL_FILES)

    def test_no_sandbox_is_opened_to_it(self):
        for script in ("install-acl.ps1", "install-runtime.ps1"):
            self.assertNotIn("cm-plugin.exe", (Path(__file__).parent / script).read_text(), script)


class DesktopDisplayPackageContract(unittest.TestCase):
    ELF = b"\x7fELF\x02\x01\x01" + bytes(11) + (62).to_bytes(2, "little") + b"display"

    def fixture(self, root, program=ELF):
        stage = root / "stage"
        (stage / "linux").mkdir(parents=True)
        (stage / PACKAGE.LINUX_ASSETS).write_text(json.dumps({"version": 1, "helper": "linux/helper"}))
        build = root / "cm-desktop-display"
        build.write_bytes(program)
        return build, stage

    def test_the_program_is_named_in_the_linux_assets_as_plain_data(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage = self.fixture(Path(temporary))
            PACKAGE.stage_desktop_display(stage, build)
            self.assertEqual((stage / PACKAGE.LINUX_DESKTOP).read_bytes(), self.ELF)
            assets = json.loads((stage / PACKAGE.LINUX_ASSETS).read_text())
            self.assertEqual(assets, {"version": 1, "helper": "linux/helper",
                                      "desktop_display": PACKAGE.LINUX_DESKTOP})
            self.assertEqual(PACKAGE.role(PACKAGE.LINUX_DESKTOP, stage / PACKAGE.LINUX_DESKTOP), "data")

    def test_another_architecture_or_a_missing_build_leaves_the_stage_alone(self):
        for program in [b"\x7fELF\x02\x01\x01" + bytes(11) + (183).to_bytes(2, "little"), b"MZ" + bytes(30)]:
            with tempfile.TemporaryDirectory() as temporary:
                build, stage = self.fixture(Path(temporary), program)
                with self.assertRaises(ValueError):
                    PACKAGE.stage_desktop_display(stage, build)
                build.unlink()
                with self.assertRaises(ValueError):
                    PACKAGE.stage_desktop_display(stage, build)
                self.assertFalse((stage / PACKAGE.LINUX_DESKTOP).exists())
                self.assertNotIn("desktop_display", (stage / PACKAGE.LINUX_ASSETS).read_text())


class GuestBridgePackageContract(unittest.TestCase):
    ELF = b"\x7fELF\x02\x01\x01" + bytes(11) + (62).to_bytes(2, "little") + b"bridge"

    def fixture(self, root, program=ELF):
        stage = root / "stage"
        (stage / "linux").mkdir(parents=True)
        (stage / PACKAGE.LINUX_ASSETS).write_text(json.dumps({"version": 1, "helper": PACKAGE.LINUX_BRIDGE}))
        # What a reviewed stage carried from an older build.
        (stage / PACKAGE.LINUX_BRIDGE).write_bytes(b"\x7fELF stale bridge")
        build = root / "cm-guest-bridge"
        build.write_bytes(program)
        return build, stage

    def test_every_build_ships_the_bridge_of_this_source(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage = self.fixture(Path(temporary))
            PACKAGE.stage_guest_bridge(stage, build)
            self.assertEqual((stage / PACKAGE.LINUX_BRIDGE).read_bytes(), self.ELF)
            assets = json.loads((stage / PACKAGE.LINUX_ASSETS).read_text())
            self.assertEqual(assets, {"version": 1, "helper": PACKAGE.LINUX_BRIDGE})

    def test_a_link_in_the_stage_is_replaced_not_written_through(self):
        with tempfile.TemporaryDirectory() as temporary:
            build, stage = self.fixture(Path(temporary))
            elsewhere = Path(temporary) / "elsewhere"
            elsewhere.write_bytes(b"untouched")
            (stage / PACKAGE.LINUX_BRIDGE).unlink()
            (stage / PACKAGE.LINUX_BRIDGE).symlink_to(elsewhere)
            PACKAGE.stage_guest_bridge(stage, build)
            self.assertFalse((stage / PACKAGE.LINUX_BRIDGE).is_symlink())
            self.assertEqual(elsewhere.read_bytes(), b"untouched")

    def test_a_wrong_build_stops_the_package(self):
        for program in [b"\x7fELF\x02\x01\x01" + bytes(11) + (183).to_bytes(2, "little"), b"MZ" + bytes(30)]:
            with tempfile.TemporaryDirectory() as temporary:
                build, stage = self.fixture(Path(temporary), program)
                with self.assertRaises(ValueError):
                    PACKAGE.stage_guest_bridge(stage, build)

    def test_signing_refuses_a_stage_whose_programs_are_not_the_ones_built(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            build, stage = self.fixture(root)
            display = root / "cm-desktop-display"
            display.write_bytes(DesktopDisplayPackageContract.ELF)
            built = {PACKAGE.LINUX_BRIDGE: build, PACKAGE.LINUX_DESKTOP: display}
            with self.assertRaises(ValueError):
                PACKAGE.check_linux_programs(stage, built)
            PACKAGE.stage_desktop_display(stage, display)
            PACKAGE.stage_guest_bridge(stage, build)
            with self.assertRaises(ValueError, msg="no earlier bridges named yet"):
                PACKAGE.check_linux_programs(stage, built)
            PACKAGE.stage_previous_bridges(stage, build)
            PACKAGE.check_linux_programs(stage, built)
            (stage / PACKAGE.LINUX_BRIDGE).write_bytes(b"\x7fELF stale bridge")
            with self.assertRaises(ValueError):
                PACKAGE.check_linux_programs(stage, built)

    def test_linux_programs_keep_no_trace_of_where_they_were_built(self):
        flags = PACKAGE.reproducible_rustflags(Path("/Volumes/Data/tree"), Path("/Users/someone/.cargo"),
                                               Path("/Users/someone/.rustup/toolchains/1.99.0"), "c" * 40)
        self.assertEqual(flags, ["--remap-path-prefix=/Volumes/Data/tree=/cm",
                                 "--remap-path-prefix=/Users/someone/.cargo=/cargo",
                                 "--remap-path-prefix=/Users/someone/.rustup/toolchains/1.99.0=/rust",
                                 "--remap-path-prefix=/Users/someone/.rustup/toolchains/1.99.0/lib/rustlib/src/rust"
                                 "=/rustc/" + "c" * 40])
        source = (PACKAGE.ROOT / "scripts/windows/package.py").read_text()
        build = source[source.index("def linux_build("):source.index("def desktop_display_build(")]
        self.assertIn("shutil.rmtree(target", build)
        self.assertIn("linux_build_env(", build)

    def test_rust_flags_in_the_environment_cannot_replace_the_remapping(self):
        environ = {"PATH": "/usr/bin", "RUSTFLAGS": "-C debuginfo=2", "CARGO_ENCODED_RUSTFLAGS": "-g",
                   "CARGO_BUILD_RUSTFLAGS": "-g", "CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS": "-g"}
        env = PACKAGE.linux_build_env(Path("/scratch"), ["--remap-path-prefix=/a=/b", "--cfg", "x"], environ)
        self.assertEqual(env, {"PATH": "/usr/bin", "CARGO_TARGET_DIR": "/scratch",
                               "CARGO_ENCODED_RUSTFLAGS": "--remap-path-prefix=/a=/b\x1f--cfg\x1fx"})

    def test_a_program_that_names_a_folder_of_the_mac_is_refused(self):
        for leak in [b"/Users/someone/.rustup/toolchains/x/library/core/src/panic.rs", b"/Volumes/Data/tree/src/a.rs",
                     b"/opt/checkout/crates/x.rs"]:
            with tempfile.TemporaryDirectory() as temporary:
                build, stage = self.fixture(Path(temporary), self.ELF + leak)
                with self.assertRaises(ValueError):
                    PACKAGE.stage_guest_bridge(stage, build, ["/opt/checkout", "/Users/", "/Volumes/"])
                self.assertEqual((stage / PACKAGE.LINUX_BRIDGE).read_bytes(), b"\x7fELF stale bridge")
        with tempfile.TemporaryDirectory() as temporary:
            build, stage = self.fixture(Path(temporary), self.ELF + b"/rustc/" + b"c" * 40 + b"/library/x.rs")
            PACKAGE.stage_guest_bridge(stage, build, ["/opt/checkout", "/Users/", "/Volumes/"])
        self.assertIn(str(Path.home()), PACKAGE.build_folders())
        self.assertIn(str(PACKAGE.ROOT), PACKAGE.build_folders())

    def test_the_bridges_earlier_releases_shipped_are_signed_in_without_this_one(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            build, stage = self.fixture(root)
            listed = root / "released.json"
            earlier = "b" * 64
            listed.write_text(json.dumps({"bridges": [{"sha256": earlier}, {"sha256": PACKAGE.digest(build)}]}))
            self.assertEqual(PACKAGE.stage_previous_bridges(stage, build, listed), [earlier])
            assets = json.loads((stage / PACKAGE.LINUX_ASSETS).read_text())
            self.assertEqual(assets["previous_helpers"], [earlier])
            for bridges in [[{"sha256": "B" * 64}], [{"sha256": earlier}, {"sha256": earlier}],
                            [{"sha256": earlier[:62]}], [{"sha256": f"{i:064x}"} for i in range(65)]]:
                listed.write_text(json.dumps({"bridges": bridges}))
                with self.assertRaises(ValueError):
                    PACKAGE.released_bridges(listed)

    def test_the_repository_lists_the_bridge_releases_up_to_0_1_46_shipped(self):
        self.assertEqual(PACKAGE.released_bridges()[0],
                         "b87c38bb4192b79a1051b99995b73b2fe6aff3744d4d66725943e17c50a321c8")

    def test_release_packages_a_copy_of_the_reviewed_stage(self):
        release = (PACKAGE.ROOT / "release.sh").read_text()
        windows = release[release.index("build_windows() {"):]
        windows = windows[:windows.index("\n}\n")]
        self.assertIn('cp -cR "$windows_stage" "$assembly"', windows)
        self.assertIn('scripts/windows/package.py" "$assembly"', windows)
        self.assertNotIn('package.py" "$windows_stage"', windows)
        # A link in the reviewed stage would be copied as a link and could point anywhere.
        self.assertLess(windows.index('find "$windows_stage" -type l'), windows.index("cp -cR"))
        # Earlier releases' copies go once this one is packaged.
        self.assertLess(windows.index("python3 \"$root/scripts/windows/package.py\""),
                        windows.index("release-*/runtime-stage"))
        # Never the reviewed stage, wherever it is, nor what holds it or lies in it.
        self.assertIn('stage_real="$(cd "$windows_stage" && pwd -P)"', windows)

    def test_packaging_builds_the_bridge_from_source(self):
        source = (PACKAGE.ROOT / "scripts/windows/package.py").read_text()
        main = source[source.index("def main():"):]
        self.assertIn("guest_bridge_build()", main)
        self.assertLess(main.index("stage_guest_bridge("), main.index("check_linux_programs("))
        self.assertLess(main.index("check_linux_programs("), main.index("members = inventory(stage)"))


class GuestPackagesContract(unittest.TestCase):
    def fixture(self, root):
        stage = root / "stage"
        (stage / PACKAGE.GUEST_PACKAGES).mkdir(parents=True)
        packages = []
        for name in ["fuse3_1_amd64.deb", "sshfs_1_amd64.deb"]:
            path = stage / PACKAGE.GUEST_PACKAGES / name
            path.write_bytes(name.encode())
            packages.append({"file": name, "sha256": PACKAGE.digest(path)})
        lock = root / "lock.json"
        lock.write_text(json.dumps({"packages": packages}))
        (stage / PACKAGE.LINUX_ASSETS).write_text(json.dumps(
            {"packages": [f"{PACKAGE.GUEST_PACKAGES}/{package['file']}" for package in packages]}))
        return stage, lock

    def test_the_locked_packages_pass(self):
        with tempfile.TemporaryDirectory() as temporary:
            stage, lock = self.fixture(Path(temporary))
            PACKAGE.check_guest_packages(stage, lock)

    def test_an_older_extra_or_missing_package_stops_the_package(self):
        changes = [
            lambda stage: (stage / PACKAGE.GUEST_PACKAGES / "sshfs_1_amd64.deb").write_bytes(b"older"),
            lambda stage: (stage / PACKAGE.GUEST_PACKAGES / "old_0_amd64.deb").write_bytes(b"old"),
            lambda stage: (stage / PACKAGE.GUEST_PACKAGES / "fuse3_1_amd64.deb").unlink(),
        ]
        for change in changes:
            with tempfile.TemporaryDirectory() as temporary:
                stage, lock = self.fixture(Path(temporary))
                change(stage)
                with self.assertRaises(ValueError):
                    PACKAGE.check_guest_packages(stage, lock)

    def test_the_repository_stage_matches_the_lock_when_present(self):
        stage = PACKAGE.ROOT / "target/windows-runtime-stage"
        if not (stage / PACKAGE.GUEST_PACKAGES).is_dir():
            self.skipTest("no local runtime stage")
        PACKAGE.check_guest_packages(stage)


class InstallerPayloadContract(unittest.TestCase):
    FILES = ["browser/chrome.exe", "claude-manager.exe", "cm-daemon.exe", "cm-hostctl.exe", "cm-plugin.exe",
             "cm-runtime-service.exe", "cm.exe", "installer/install-runtime.ps1", "xray.exe"]
    ROLES = {"claude-manager.exe": "client", "cm.exe": "client", "cm-daemon.exe": "client",
             "cm-runtime-service.exe": "service"}

    def manifest(self):
        return {"files": [{"path": path, "role": self.ROLES.get(path, "data")} for path in self.FILES]}

    def test_control_files_are_staged_last_and_swapped_together(self):
        with tempfile.TemporaryDirectory() as temporary:
            stage, work = Path(temporary) / "stage", Path(temporary) / "work"
            work.mkdir()
            PACKAGE.write_includes(stage, self.manifest(), work)
            lines = (work / "payload.nsh").read_text().splitlines()
            plain = [line for line in lines if line.startswith("File ")]
            self.assertEqual(len(plain), len(self.FILES) - 4)
            for name in PACKAGE.CONTROL_FILES:
                self.assertFalse(any(line.endswith(f'/{name}"') for line in plain), name)
            first_control = lines.index(f'!insertmacro ControlNew "claude-manager.exe" "{stage / "claude-manager.exe"}"')
            self.assertGreater(first_control, max(lines.index(line) for line in plain))
            written = [index for index, line in enumerate(lines) if line == "!insertmacro PayloadWritten"]
            self.assertEqual(len(written), 2)
            self.assertLess(max(lines.index(line) for line in plain), written[0])
            self.assertLess(written[0], first_control)
            self.assertLess(written[1], lines.index('!insertmacro ControlSwap "claude-manager.exe"'))
            swaps = [line for line in lines if line.startswith("!insertmacro ControlSwap")]
            self.assertEqual(swaps, [f'!insertmacro ControlSwap "{name}"' for name in PACKAGE.CONTROL_FILES])
            undo = [line.strip() for line in lines if "ControlUndo" in line]
            self.assertEqual(undo, [f'!insertmacro ControlUndo "{name}"' for name in reversed(PACKAGE.CONTROL_FILES)])
            self.assertLess(lines.index("${If} $SwapFailed == 1"), lines.index("${Else}"))

    def test_uninstall_removes_what_an_interrupted_update_left(self):
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            PACKAGE.write_includes(Path(temporary) / "stage", self.manifest(), work)
            removal = (work / "remove.nsh").read_text().splitlines()
            for name in PACKAGE.CONTROL_FILES:
                self.assertIn(f'Delete "$INSTDIR\\{name}.cm-new"', removal)
                self.assertIn(f'Delete "$INSTDIR\\{name}.cm-old-*"', removal)
            self.assertTrue(all(line.startswith("Delete") for line in removal[:removal.index('RMDir "$INSTDIR\\installer"')]))

    def test_a_client_outside_the_control_set_is_refused(self):
        manifest = self.manifest()
        manifest["files"].append({"path": "extra-client.exe", "role": "client"})
        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaises(ValueError):
                PACKAGE.write_includes(Path(temporary), manifest, Path(temporary))


class InstallerTextContract(unittest.TestCase):
    LANGUAGES = ["${LANG_ENGLISH}", "${LANG_TRADCHINESE}", "${LANG_SIMPCHINESE}", "${LANG_JAPANESE}"]
    SCRIPT = Path(__file__).with_name("installer.nsi")
    TEXT = Path(__file__).with_name("installer-text.nsh")
    REFUSAL = PACKAGE.ROOT / "crates/cm-runtime-service/src/install_refusal.rs"

    def strings(self):
        found = {}
        for match in re.finditer(r'^LangString (\w+) (\$\{LANG_\w+\}) "(.*)"$', self.TEXT.read_text(encoding="utf-8"), re.M):
            found.setdefault(match[1], {})[match[2]] = match[3]
        return found

    def test_every_message_the_installer_shows_exists_in_all_four_languages(self):
        strings = self.strings()
        used = set(re.findall(r"\$\((\w+)\)", self.SCRIPT.read_text(encoding="utf-8")))
        for name in used | set(strings):
            self.assertEqual(sorted(strings.get(name, {})), sorted(self.LANGUAGES), name)
        for name, texts in strings.items():
            variables = {language: sorted(set(re.findall(r"\$(?!\\)(\w+)", text))) for language, text in texts.items()}
            self.assertEqual(len(set(map(tuple, variables.values()))), 1, f"{name} names different values: {variables}")

    def test_each_folder_refusal_has_its_own_message_naming_the_folder(self):
        source = self.REFUSAL.read_text()
        numbers = dict(re.findall(r"^    (\w+) = (\d+),$", source, re.M))
        names = dict(re.findall(r'Self::(\w+) => "(\w+)"', source))
        self.assertEqual(len(numbers), 16)
        self.assertEqual(set(numbers), set(names))
        script = self.SCRIPT.read_text(encoding="utf-8")
        function = script[script.index("Function FolderRefused"):]
        function = function[:function.index("FunctionEnd")]
        cases = re.findall(r'\$\{Case\} (\d+)\n      StrCpy \$R5 "\$\((\w+)\)"\n      StrCpy \$R6 (\w+)', function)
        self.assertEqual({int(number): name for number, _, name in cases},
                         {int(numbers[key]): names[key] for key in numbers})
        messages = [message for _, message, _ in cases]
        self.assertEqual(len(set(messages)), len(messages), "one message per reason")
        strings = self.strings()
        for message in messages + ["FolderUnsafe"]:
            for language, text in strings[message].items():
                self.assertTrue("$RefusedFolder" in text or "$INSTDIR" in text, f"{message} {language}")
        for message in ["SuggestDefault", "SuggestBoth"]:
            self.assertIn("$DefaultFolder", strings[message]["${LANG_ENGLISH}"])
        self.assertIn('StrCpy $FailDetail "$RefusedFolder reason=$R6 code=$FolderCode"', function)

    def test_the_refusal_code_is_kept_before_a_repair_is_offered(self):
        script = self.SCRIPT.read_text(encoding="utf-8")
        install = script[script.index('!else\nSection "Claude Manager" Main'):script.index('Section "Uninstall"')]
        prepare = install.index('--prepare-install "$INSTDIR"')
        self.assertLess(prepare, install.index("StrCpy $FolderCode $0"))
        self.assertLess(install.index("StrCpy $FolderCode $0"), install.index("Call OfferRepair"))
        offer = script[script.index("Function OfferRepair"):]
        offer = offer[:offer.index("FunctionEnd")]
        self.assertIn("Call FolderRefused", offer)
        self.assertNotIn("$(FolderUnsafe)", offer)


class InstallerPowerShellContract(unittest.TestCase):
    SCRIPT = Path(__file__).with_name("installer.nsi")

    def test_setup_and_uninstall_drop_an_inherited_module_path_before_anything_runs(self):
        # Started from PowerShell 7, Windows PowerShell would load PowerShell 7's modules.
        script = self.SCRIPT.read_text(encoding="utf-8")
        macro = script[script.index("!macro WithoutInheritedModulePath\n"):]
        macro = macro[:macro.index("!macroend")]
        self.assertIn("""System::Call 'kernel32::SetEnvironmentVariable(t "PSModulePath", p 0)'""", macro)
        for function in ["Function .onInit\n", "Function un.onInit\n"]:
            body = script[script.index(function) + len(function):]
            self.assertTrue(body.startswith("  !insertmacro WithoutInheritedModulePath\n"), function)

    def test_a_runtime_failure_names_the_log_only_when_this_run_wrote_it(self):
        script = self.SCRIPT.read_text(encoding="utf-8")
        install = script[script.index('!else\nSection "Claude Manager" Main'):script.index('Section "Uninstall"')]
        log_time = 'GetFileTime "$INSTDIR\\installer\\runtime-install.log"'
        run = install.index("install-runtime.ps1")
        self.assertLess(install.index(log_time), run)
        failure = install[run:install.index("StrCpy $ServiceRemoved 0", run)]
        self.assertIn(log_time, failure)
        written, missing = failure.split("${Else}")
        self.assertIn('StrCpy $FailDetail "$INSTDIR\\installer\\runtime-install.log"', written)
        self.assertIn("$(RuntimeFailed)", written)
        self.assertIn("$(RuntimeFailedNoLog)", missing)
        self.assertNotIn("runtime-install.log", missing)
        for language, text in InstallerTextContract().strings()["RuntimeFailedNoLog"].items():
            self.assertNotIn("runtime-install.log", text, language)


@unittest.skipUnless(shutil.which("makensis"), "makensis is not installed")
class InstallerCompiles(unittest.TestCase):
    """The real installer script, with a tiny stand-in payload."""

    def test_installer_script_compiles(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            stage, work = root / "stage", root / "work"
            work.mkdir()
            for path in InstallerPayloadContract.FILES + ["runtime-release.json", "runtime-release.sig"]:
                (stage / path).parent.mkdir(parents=True, exist_ok=True)
                (stage / path).write_bytes(b"stand-in")
            PACKAGE.write_includes(stage, InstallerPayloadContract().manifest(), work)
            (root / "license.txt").write_text("license")
            output = root / "setup.exe"
            command = ["makensis", "-V2", "-DOUTPUT=" + str(output), "-DAPP_VERSION=0.0.1",
                       "-DPAYLOAD=" + str(work / "payload.nsh"), "-DREMOVE_PAYLOAD=" + str(work / "remove.nsh"),
                       "-DLICENSE=" + str(root / "license.txt"),
                       "-DICON=" + str(PACKAGE.ROOT / "apps/desktop/src-tauri/icons/icon.ico"),
                       "-DBOOTSTRAP=" + str(stage / "cm-runtime-service.exe"),
                       "-DBOOTSTRAP_VC=" + str(stage / "cm.exe"),
                       str(PACKAGE.ROOT / "scripts/windows/installer.nsi")]
            result = subprocess.run(command, capture_output=True, text=True,
                                    env={**os.environ, "LC_ALL": "en_US.UTF-8"})
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(output.read_bytes()[:2], b"MZ")


if __name__ == "__main__":
    unittest.main()
