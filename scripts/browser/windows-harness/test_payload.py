import io
import os
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch
from types import SimpleNamespace
import stat

from harness_context import usage

from harness_environment import child_environment
from rust_toolchain import selected_members
from source_unpack import allowed_source, rows, safe_name


class PayloadTests(unittest.TestCase):
    def test_target_meter_tolerates_cargo_removing_temporary_files(self):
        class Removed:
            def lstat(self):
                raise FileNotFoundError("Cargo removed its temporary output")
        class Present:
            def lstat(self):
                return SimpleNamespace(st_mode=stat.S_IFREG, st_size=7)
        with tempfile.TemporaryDirectory() as directory, patch("harness_context.ordinary"), \
                patch.object(Path, "rglob", return_value=iter([Removed(), Present()])):
            self.assertEqual(usage(Path(directory)), 7)

    def test_source_allowlist_excludes_profiles_secrets_and_unrelated_projects(self):
        for name in ("Cargo.toml", "spikes/browser/Cargo.lock", "spikes/browser/clippy.toml",
                     "spikes/browser/tests/config_windows.rs", "crates/cm-platform/src/windows/file_acl.rs"):
            self.assertTrue(allowed_source(name))
        for name in (".env", ".ssh/id_rsa", "profiles/account.json", "apps/desktop/src-tauri/Cargo.toml",
                     "crates/cm-platform/credentials.json", "spikes/browser/target/file.rs"):
            self.assertFalse(allowed_source(name))

    def test_windows_alias_device_ads_and_traversal_paths_are_refused(self):
        for name in ("../file.rs", "/file.rs", "a\\file.rs", "a//file.rs", "./file.rs", "a/CON.rs",
                     "a/NUL", "a/LPT1.txt", "a/COM¹.txt", "a/file.", "a/file ", "a/file:secret", "a/file\n.rs"):
            with self.subTest(name=name):
                self.assertFalse(safe_name(name))
        self.assertTrue(safe_name("vendor/windows-sys/src/Windows/mod.rs"))

    def test_case_alias_and_declared_source_totals_cannot_expand_the_copy(self):
        entry = {"path": "Cargo.toml", "bytes": 1, "sha256": "0" * 64, "role": "source"}
        for files, count, size in (([entry, {**entry, "path": "cargo.toml"}], 2, 2), ([entry], 1, 2)):
            manifest = {"owner": "claude-manager/windows-rust-harness-payload-v1", "files": files,
                        "file_count": count, "bytes": size}
            with self.assertRaises(ValueError):
                rows(manifest)

    def archive(self, directory, entries):
        archive = Path(directory) / "component.tar.xz"
        with tarfile.open(archive, "w:xz") as target:
            for name, kind in entries:
                item = tarfile.TarInfo(name)
                item.type = kind
                if kind == tarfile.REGTYPE:
                    item.size = 3
                    target.addfile(item, io.BytesIO(b"abc"))
                else:
                    item.linkname = "../../outside"
                    target.addfile(item)
        return archive

    def test_official_component_selection_never_includes_installers(self):
        prefix = "rustc-1.99.0-x86_64-pc-windows-msvc/"
        with tempfile.TemporaryDirectory() as directory:
            path = self.archive(directory, [(prefix + "install.sh", tarfile.REGTYPE),
                                            (prefix + "rustc/bin/rustc.exe", tarfile.REGTYPE)])
            self.assertEqual([row["path"] for row in selected_members(path, "rustc")], ["bin/rustc.exe"])

    def test_traversal_links_and_case_alias_in_tar_are_refused(self):
        prefix = "rustc-1.99.0-x86_64-pc-windows-msvc/"
        for entries in ([(prefix + "rustc/bin/../../outside", tarfile.REGTYPE)],
                        [(prefix + "rustc/bin/link", tarfile.SYMTYPE)],
                        [(prefix + "rustc/bin/A.exe", tarfile.REGTYPE), (prefix + "rustc/bin/a.exe", tarfile.REGTYPE)]):
            with self.subTest(entries=entries), tempfile.TemporaryDirectory() as directory:
                with self.assertRaises(ValueError):
                    selected_members(self.archive(directory, entries), "rustc")

    def test_child_environment_removes_inherited_execution_overrides(self):
        hostile = {"RUSTC_WRAPPER": "other-wrapper", "RUSTC_WORKSPACE_WRAPPER": "other-workspace-wrapper",
                   "RUSTFLAGS": "other-flags", "CARGO_ENCODED_RUSTFLAGS": "other-flags", "RUSTDOCFLAGS": "other-docflags",
                   "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER": "other-runner", "CARGO_PROFILE_DEV_OPT_LEVEL": "3",
                   "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER": "other-linker", "RUSTC_BOOTSTRAP": "1"}
        with patch.dict(os.environ, hostile, clear=True):
            environment = child_environment(Path("/owned/rust-task"))
            self.assertEqual(dict(os.environ), hostile)
        for key in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_ENCODED_RUSTFLAGS", "RUSTDOCFLAGS",
                    "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUNNER", "CARGO_PROFILE_DEV_OPT_LEVEL", "RUSTC_BOOTSTRAP"):
            self.assertNotIn(key, environment)
        self.assertTrue(environment["RUSTC"].endswith("rust/bin/rustc.exe"))
        self.assertTrue(environment["CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER"].endswith("/lld-link.exe"))


if __name__ == "__main__":
    unittest.main()
