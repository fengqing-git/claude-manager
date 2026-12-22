"""Windows update patches: unpacking a release from its setup program and building a patch's setup
program (patch_package.py), and the patch mode of installer.nsi."""
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
SPEC = importlib.util.spec_from_file_location("patch_package", HERE / "patch_package.py")
PATCH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PATCH)
PACKAGE = PATCH.package
SCRIPT = HERE / "installer.nsi"
TOOLS = all(shutil.which(tool) for tool in ("makensis", PATCH.SEVEN_ZIP)) and Path(PATCH.OPENSSL).is_file()


def program(marker):
    """The smallest file package.pe() takes for an x86-64 Windows program."""
    head = bytearray(b"MZ" + bytes(62))
    struct.pack_into("<I", head, 60, 64)
    return bytes(head) + b"PE\0\0" + struct.pack("<H", 0x8664) + marker


class PatchModeScript(unittest.TestCase):
    """installer.nsi's patch mode, as text."""

    def section(self):
        """The real Main section, not the test build's."""
        script = SCRIPT.read_text(encoding="utf-8")
        return script[script.index('!else\nSection "Claude Manager" Main'):script.index('Section "Uninstall"')]

    def macro(self, name):
        script = SCRIPT.read_text(encoding="utf-8")
        body = script[script.index(f"!macro {name}\n"):]
        return body[:body.index("!macroend")]

    def test_the_patch_is_staged_and_checked_before_the_app_is_waited_for(self):
        main = self.section()
        patched = main[main.index("!ifdef PATCH_FROM\n  !insertmacro PatchStage"):]
        self.assertLess(patched.index("PatchStage"), patched.index("WaitForApp"))
        self.assertLess(main.index('--verify-installed-control "$ExistingInstallDir"'),
                        main.index("!insertmacro PatchStage"))
        self.assertLess(main.index("!insertmacro PatchStage"), main.index('"$(StepStop)"'))
        # The full setup program still waits first.
        self.assertLess(main.index("!ifndef PATCH_FROM\n  !insertmacro WaitForApp"), main.index("$(StepPrepare)"))

    def test_patch_failures_before_anything_changes_are_the_patchs_own(self):
        stage = self.macro("PatchStage")
        self.assertIn('ReadRegStr $0 HKLM "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ClaudeManager" '
                      '"DisplayVersion"', stage)
        self.assertIn('${If} $0 != "${PATCH_FROM}"', stage)
        self.assertEqual(stage.count('!insertmacro Fail patch "$(PatchFailed)"'), 3)
        self.assertIn('"$PLUGINSDIR\\cm-patch.exe" stage ${PATCH_ARGS}', stage)
        # The app reads this record before it quits.
        self.assertLess(stage.index("StrCpy $FailStage staged"), stage.index("!insertmacro Status running"))

    def test_the_swap_puts_control_files_last_and_reports_what_changed(self):
        swap = self.macro("PatchSwap")
        self.assertIn("--last ${PATCH_LAST}", swap)
        restored = swap[swap.index("${ElseIf} $0 == 1"):swap.index("${ElseIf} $0 != 0")]
        self.assertIn("StrCpy $Changed 0", restored)
        self.assertIn("SetRebootFlag true", swap[:swap.index("${ElseIf} $0 == 1")])
        main = self.section()
        self.assertLess(main.index("StrCpy $Changed 1"), main.index("!insertmacro PatchSwap"))

    def test_a_stopped_update_discards_what_was_staged(self):
        script = SCRIPT.read_text(encoding="utf-8")
        fail = script[script.index("Function Fail\n"):]
        fail = fail[:fail.index("FunctionEnd")]
        self.assertLess(fail.index('"$PLUGINSDIR\\cm-patch.exe" discard ${PATCH_ARGS}'), fail.index("Call RestoreService"))

    def test_a_patch_only_updates_from_the_app(self):
        script = SCRIPT.read_text(encoding="utf-8")
        init = script[script.index("Function .onInit"):]
        init = init[:init.index("FunctionEnd")]
        refusal = init[init.index("!ifdef PATCH_FROM"):]
        self.assertIn("${If} $UpdateMode != 1", refusal)
        self.assertIn('MessageBox MB_ICONSTOP "$(PatchOnlyUpdates)" /SD IDOK', refusal)
        self.assertGreater(init.index("!ifdef PATCH_FROM"), init.index('"InstallLocation"'))

    def test_the_patch_arguments_name_this_attempt_and_folder(self):
        script = SCRIPT.read_text(encoding="utf-8")
        line = next(line for line in script.splitlines() if line.startswith("!define PATCH_ARGS"))
        for part in ["--platform windows-x64", "--from ${PATCH_FROM}", "--to ${APP_VERSION}",
                     '--patch "$PLUGINSDIR\\update.cmpatch"', '--dir "$INSTDIR"', "--tag $Attempt"]:
            self.assertIn(part, line)


    def test_a_test_build_touches_only_its_folder(self):
        script = SCRIPT.read_text(encoding="utf-8")
        test = script[script.index("!ifdef PATCH_TEST_ROOT\nSection"):]
        test = test[:test.index("SectionEnd")]
        for forbidden in ["WriteReg", "DeleteReg", "CreateShortcut", "sc.exe", "cm.exe", "install-runtime",
                          "--uninstall", "dism", "$ExistingInstallDir\\"]:
            self.assertNotIn(forbidden, test)
        self.assertIn("!insertmacro PatchStage", test)
        self.assertIn("!insertmacro PatchSwap", test)
        hypervisor = script.index('Section "Windows Hypervisor Platform')
        self.assertEqual(script.rindex("!ifndef PATCH_TEST_ROOT", 0, hypervisor), hypervisor - len("!ifndef PATCH_TEST_ROOT\n"))
        init = script[script.index("Function .onInit"):]
        self.assertIn('StrCpy $INSTDIR "${PATCH_TEST_ROOT}"', init[:init.index("FunctionEnd")])

    def test_only_a_file_named_as_a_test_is_a_test_build(self):
        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaises(SystemExit):
                PATCH.build(Path(temporary), "0.0.1", "0.0.2", Path(temporary) / "p", Path(temporary) / "t",
                            Path(temporary) / "Claude-Manager-0.0.2-windows-x64-from-0.0.1-patch.exe",
                            test_root="C:\\scratch")


class RetiredRoles(unittest.TestCase):
    def test_versions_compare_as_numbers(self):
        for version in ["0.1.9", "0.1.55", "0.1.62"]:
            self.assertIn("browser", PATCH.roles(version), version)
        for version in ["0.1.63", "0.1.100", "0.2.0", "1.0.0"]:
            self.assertNotIn("browser", PATCH.roles(version), version)


class FoldersASwapEmptied(unittest.TestCase):
    def test_only_empty_folders_of_the_release_go(self):
        with tempfile.TemporaryDirectory() as temporary:
            tree = Path(temporary)
            for folder in ["browser/locales", "browser/angledata", "mcp/package/src", "linux/qemu", "installer/old"]:
                (tree / folder).mkdir(parents=True)
            for left in ["linux/qemu/cm-sandbox.exe", "mcp/package/left.js"]:
                (tree / left).write_bytes(b"left")
            PATCH.prune(tree)
            self.assertEqual(sorted(path.relative_to(tree).as_posix() for path in tree.rglob("*")),
                             ["installer", "installer/old", "linux", "linux/qemu", "linux/qemu/cm-sandbox.exe",
                              "mcp", "mcp/package", "mcp/package/left.js"])


class UninstallClearsPatchLeftovers(unittest.TestCase):
    def test_files_outside_the_release_folders_lose_their_staged_and_old_copies(self):
        removal = PACKAGE.removal_include(["cm.exe", "xray.exe", "installer/install-runtime.ps1",
                                           "linux/qemu/cm-sandbox.exe", "runtime-release.json"]).splitlines()
        for name in ["cm.exe", "xray.exe", "installer\\install-runtime.ps1", "runtime-release.json"]:
            self.assertIn(f'Delete "$INSTDIR\\{name}.cm-patch-*"', removal)
            self.assertIn(f'Delete "$INSTDIR\\{name}.cm-old-*"', removal)
        self.assertFalse(any("cm-sandbox.exe.cm-" in line for line in removal))
        self.assertEqual(len(removal), len(set(removal)))


@unittest.skipUnless(TOOLS, "makensis, 7-Zip or OpenSSL is not installed")
class PatchPackageRoundTrip(unittest.TestCase):
    """A stand-in release signed with a throwaway key: its full setup program, unpacked again, and a
    patch's setup program built from it."""

    FILES = {"claude-manager.exe": "client", "cm.exe": "client", "cm-daemon.exe": "client",
             "cm-runtime-service.exe": "service", "cm-hostctl.exe": "data", "cm-plugin.exe": "data",
             "xray.exe": "data",
             "installer/install-runtime.ps1": "data", "linux/assets.json": "data",
             "linux/cm-guest-bridge": "data", "linux/qemu/cm-sandbox.exe": "linux_qemu",
             "linux/qemu/share/edk2-x86_64-code.fd": "linux_firmware"}

    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root)
        self.key = self.root / "release.pem"
        subprocess.run([PATCH.OPENSSL, "genpkey", "-algorithm", "ed25519", "-out", str(self.key)], check=True)
        der = subprocess.check_output([PATCH.OPENSSL, "pkey", "-in", str(self.key), "-pubout", "-outform", "DER"])
        self.public = self.root / "release-public-key.bin"
        self.public.write_bytes(der[12:])

    def stage(self, version):
        stage = self.root / f"stage-{version}"
        members = []
        for path, role in sorted(self.FILES.items()):
            (stage / path).parent.mkdir(parents=True, exist_ok=True)
            contents = program(f"{path} {version}".encode()) if path.endswith(".exe") else f"{path}\n".encode()
            (stage / path).write_bytes(contents)
            members.append({"path": path, "role": role, "size": len(contents),
                            "sha256": PACKAGE.digest(stage / path)})
        manifest = {"version": 1, "platform": "windows-x86_64", "build_id": f"cm-windows-{version}",
                    "data_directory": "dev.zoe.claude-manager", "files": members,
                    "linux": {"qemu": PACKAGE.LINUX_QEMU, "firmware_code": PACKAGE.LINUX_FIRMWARE}}
        PACKAGE.validate_manifest(manifest, PACKAGE.ROLES | PACKAGE.RETIRED_ROLES)
        inventory = stage / "runtime-release.json"
        inventory.write_bytes((json.dumps(manifest, sort_keys=True, separators=(",", ":")) + "\n").encode())
        subprocess.run([PATCH.OPENSSL, "pkeyutl", "-sign", "-rawin", "-inkey", str(self.key), "-in", str(inventory),
                        "-out", str(stage / "runtime-release.sig")], check=True)
        return stage, manifest

    def full_setup(self, version):
        stage, manifest = self.stage(version)
        work = self.root / f"work-{version}"
        work.mkdir()
        PACKAGE.write_includes(stage, manifest, work)
        (work / "license.txt").write_text("license")
        output = self.root / f"setup-{version}.exe"
        subprocess.run(["makensis", "-V2", "-DOUTPUT=" + str(output), "-DAPP_VERSION=" + version,
                        "-DPAYLOAD=" + str(work / "payload.nsh"), "-DREMOVE_PAYLOAD=" + str(work / "remove.nsh"),
                        "-DLICENSE=" + str(work / "license.txt"),
                        "-DICON=" + str(PACKAGE.ROOT / "apps/desktop/src-tauri/icons/icon.ico"),
                        "-DBOOTSTRAP=" + str(stage / "cm-runtime-service.exe"),
                        "-DBOOTSTRAP_VC=" + str(stage / "cm.exe"), str(SCRIPT)],
                       check=True, capture_output=True, env={**os.environ, "LC_ALL": "en_US.UTF-8"})
        return output

    def test_a_release_unpacks_to_its_signed_files_and_a_patch_setup_carries_what_it_was_given(self):
        setup = self.full_setup("0.0.2")
        tree = self.root / "unpacked"
        PATCH.unpack(setup, tree, "0.0.2", self.public)
        files = sorted(path.relative_to(tree).as_posix() for path in tree.rglob("*") if path.is_file())
        self.assertEqual(files, sorted([*self.FILES, "runtime-release.json", "runtime-release.sig"]))
        self.assertTrue(all(path.stat().st_mode & 0o777 == 0o644 for path in tree.rglob("*") if path.is_file()))
        patch, tool = self.root / "update.cmpatch", self.root / "cm-patch.exe"
        patch.write_bytes(b"a stand-in patch")
        tool.write_bytes(program(b"cm-patch"))
        output = self.root / "out" / "patch.exe"
        PATCH.build(tree, "0.0.1", "0.0.2", patch, tool, output, self.public)
        self.assertEqual(output.read_bytes()[:2], b"MZ")
        listing = subprocess.run([PATCH.SEVEN_ZIP, "l", "-ba", "-slt", str(output)], check=True,
                                 capture_output=True, text=True).stdout
        carried = sorted(re.findall(r"^Path = (.*)$", listing, re.M))
        # Nothing of the release itself: only what the patch's setup program needs.
        self.assertEqual(sorted(name for name in carried if not name.startswith("$PLUGINSDIR/")), ["Uninstall.exe"])
        for name in PATCH.CARRIED.values():
            self.assertIn(f"$PLUGINSDIR/{name}", carried)
        self.assertNotIn("$PLUGINSDIR/vc_redist.x64.exe", carried)

    def test_another_version_or_a_changed_file_is_refused(self):
        setup = self.full_setup("0.0.2")
        with self.assertRaises(SystemExit):
            PATCH.unpack(setup, self.root / "wrong-version", "0.0.3", self.public)
        tree = self.root / "unpacked"
        PATCH.unpack(setup, tree, "0.0.2", self.public)
        (tree / "xray.exe").write_bytes(program(b"changed"))
        with self.assertRaises(SystemExit):
            PATCH.verify(tree, "0.0.2", self.public)
        (tree / "xray.exe").unlink()
        with self.assertRaises(SystemExit):
            PATCH.verify(tree, "0.0.2", self.public)
        other = self.root / "other.bin"
        other.write_bytes(os.urandom(32))
        PATCH.unpack(setup, self.root / "other-key", "0.0.2", self.public)
        with self.assertRaises(SystemExit):
            PATCH.verify(self.root / "other-key", "0.0.2", other)

    def test_the_browser_core_of_an_older_release_is_still_read_and_a_new_one_is_refused(self):
        self.FILES = {**self.FILES, "browser/chrome.exe": "browser"}
        tree = self.root / "older"
        PATCH.unpack(self.full_setup("0.1.62"), tree, "0.1.62", self.public)
        self.assertTrue((tree / "browser/chrome.exe").is_file())
        with self.assertRaisesRegex(ValueError, "role"):
            PATCH.unpack(self.full_setup("0.1.63"), self.root / "newer", "0.1.63", self.public)
        with self.assertRaisesRegex(ValueError, "role"):
            PACKAGE.validate_manifest(json.loads((tree / "runtime-release.json").read_bytes()))

    def test_a_folder_that_is_not_empty_is_left_alone(self):
        setup = self.full_setup("0.0.2")
        folder = self.root / "busy"
        folder.mkdir()
        (folder / "mine.txt").write_text("keep")
        with self.assertRaises(SystemExit):
            PATCH.unpack(setup, folder, "0.0.2", self.public)
        self.assertEqual([path.name for path in folder.iterdir()], ["mine.txt"])


if __name__ == "__main__":
    unittest.main()
