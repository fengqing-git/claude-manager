"""Small offline file-import fixtures, not Chromium build or runtime acceptance."""

import ast
import base64
import copy
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))
import import_official_webrtc as importer
import official_archive as archive
import prepare
import prepare_support as support
from space_guard import SpacePolicy


class OfficialArchiveTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="cm-official-import-")
        self.repo = Path(self.temporary.name).resolve() / "repository"
        self.repo.mkdir()
        self.root, self.work = support.checkout_paths(self.repo, "macos-arm64")
        self.lock, self.lock_hash = support.load_lock(HERE / "source-lock.json")
        support.initialize(self.root, self.work, "macos-arm64", self.lock_hash)
        self.source = self.work / "src"
        self.source.mkdir()
        self.environment = support.child_environment(self.root, self.work / "depot_tools")
        self.git = shutil.which("git")
        for name, payload in {"DEPS": b"fixture dependencies\n", "chrome/VERSION": b"fixture version\n"}.items():
            destination = self.source / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(payload)
        self.command("init", "--quiet")
        self.command("add", "DEPS", "chrome/VERSION")
        self.command("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--quiet", "-m", "fixture")
        revision = self.command("rev-parse", "HEAD").strip()
        (self.source / ".git/shallow").write_text(revision + "\n")
        self.command("remote", "add", "origin", support.CHROMIUM)
        self.lock = copy.deepcopy(self.lock)
        self.lock["platforms"]["macos-arm64"]["revision"] = revision
        self.rule, _ = archive.rule_for(support.load_lock(HERE / "source-lock.json")[0], "macos-arm64")
        self.rule = copy.deepcopy(self.rule)
        self.rule["source_revision"] = revision
        self.rule["source_controls"] = {
            name: hashlib.sha256((self.source / name).read_bytes()).hexdigest()
            for name in ("DEPS", "chrome/VERSION")
        }
        folder = self.root / "source-archives"
        folder.mkdir()
        self.archive = folder / self.rule["archive"]["filename"]
        payload = b"small immutable archive fixture\n"
        self.archive.write_bytes(payload)
        self.rule["archive"].update(bytes=len(payload), sha256=hashlib.sha256(payload).hexdigest(),
                                    md5_base64=base64.b64encode(hashlib.md5(payload).digest()).decode())
        download = dict(self.rule["archive"], version=self.rule["chromium_version"], git_revision_expected=revision)
        self.archive.with_suffix(self.archive.suffix + ".json").write_text(json.dumps(download))
        self.stage = self.work / "official-webrtc-import-fixture"
        self.tree = self.stage / "webrtc"
        self.tree.mkdir(parents=True)
        files = []
        for name, payload, executable in (("api/data.txt", b"data\n", False), ("tools/run.py", b"print('fixture')\n", True)):
            file = self.tree / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(payload)
            file.chmod(0o700 if executable else 0o600)
            files.append({"path": name, "bytes": len(payload), "executable": executable, "sha256": hashlib.sha256(payload).hexdigest()})
        digest = hashlib.sha256(json.dumps(files, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
        self.rule["selected_tree"] = {"files": len(files), "bytes": sum(entry["bytes"] for entry in files), "sha256": digest}
        self.manifest = {
            "files": files, "tree_sha256": digest, "webrtc_files": len(files), "webrtc_bytes": self.rule["selected_tree"]["bytes"],
            "source_archive_sha256": self.rule["archive"]["sha256"], "source_archive_url": self.rule["archive"]["url"],
            "source_archive_generation": self.rule["archive"]["generation"], "expected_webrtc_git_revision": self.rule["expected_git_revision"],
            "controls": self.rule["source_controls"], "git_revision_verified": False, "build_status": "not_run", "runtime_gate": "not_run",
        }
        self.receipt = self.stage / "receipt.json"
        self.receipt.write_text(json.dumps(self.manifest))
        self.target = self.work / archive.DEPENDENCY
        (self.target / ".git").mkdir(parents=True)
        (self.target / ".git/evidence").write_bytes(b"failed checkout evidence")
        (self.work / ".gclient").write_bytes(prepare.configuration(self.lock, "macos-arm64"))
        self.patches = [patch.object(archive, "rule_for", return_value=(self.rule, "a" * 64)),
                        patch.object(importer, "rule_for", return_value=(self.rule, "a" * 64)),
                        patch.object(importer, "require_space", return_value={})]
        for item in self.patches:
            item.start()

    def tearDown(self):
        for item in reversed(self.patches):
            item.stop()
        self.temporary.cleanup()

    def command(self, *arguments):
        return subprocess.check_output([self.git, *arguments], cwd=self.source, env=self.environment, text=True)

    def test_verifies_small_archive_manifest_controls_and_actual_files(self):
        archive.verify_archive(self.root, self.rule)
        manifest = archive.load_manifest(self.receipt, self.rule)
        archive.verify_controls(self.source, manifest, self.rule, self.git, self.environment)
        archive.verify_tree(self.tree, manifest, self.rule)
        self.assertFalse(manifest["git_revision_verified"])

    def test_same_size_archive_tampering_is_rejected(self):
        self.archive.write_bytes(b"x" * self.archive.stat().st_size)
        with self.assertRaises(support.PreparationError):
            archive.verify_archive(self.root, self.rule)

    def test_changed_or_unexpected_tree_files_are_rejected(self):
        (self.tree / "api/data.txt").write_bytes(b"evil\n")
        with self.assertRaises(support.PreparationError):
            archive.verify_tree(self.tree, self.manifest, self.rule)
        (self.tree / "api/data.txt").write_bytes(b"data\n")
        (self.tree / "extra").write_bytes(b"extra")
        with self.assertRaises(support.PreparationError):
            archive.verify_tree(self.tree, self.manifest, self.rule)

    def test_selected_symlinks_hardlinks_and_traversal_are_rejected(self):
        for value in ("../escape", "/absolute", "a/../b", "a\\b", ".git/config"):
            with self.assertRaises(support.PreparationError):
                archive.relative_path(value)
        file = self.tree / "api/data.txt"
        other = self.stage / "outside"
        file.rename(other)
        file.symlink_to(other)
        with self.assertRaises(support.PreparationError):
            archive.verify_tree(self.tree, self.manifest, self.rule)
        file.unlink()
        os.link(other, file)
        with self.assertRaises(support.PreparationError):
            archive.verify_tree(self.tree, self.manifest, self.rule)

    def test_generic_dependency_skip_without_import_proof_is_rejected(self):
        config = prepare.configuration(self.lock, "macos-arm64").replace(b"'custom_deps': {}", b"'custom_deps': {'src/third_party/webrtc': None}")
        (self.work / ".gclient").write_bytes(config)
        with self.assertRaises(support.PreparationError):
            prepare.inspect_checkout(self.work, self.lock, "macos-arm64", self.git, self.environment)
        self.assertTrue((self.target / ".git/evidence").is_file())

    def test_import_preserves_failed_git_and_enables_only_the_verified_leaf(self):
        before = self.target.stat()
        result = importer.import_stage(self.root, self.work, self.stage, self.lock, self.lock_hash,
                                       "macos-arm64", self.git, self.environment, SpacePolicy())
        self.assertFalse(result["git_revision_verified"])
        self.assertEqual(result["runtime_gate"], "not_run")
        receipt = support.read_json(self.work / archive.IMPORT_RECEIPT)
        backup = self.work / receipt["preserved_path"]
        self.assertEqual(backup.stat().st_ino, before.st_ino)
        self.assertEqual((backup / ".git/evidence").read_bytes(), b"failed checkout evidence")
        self.assertFalse((self.target / ".git").exists())
        self.assertEqual((self.target / "api/data.txt").read_bytes(), b"data\n")
        first = (self.work / ".gclient").read_text().splitlines()[0].removeprefix("solutions = ")
        self.assertEqual(ast.literal_eval(first)[0]["custom_deps"], {archive.DEPENDENCY: None})
        self.assertEqual(result, prepare.inspect_checkout(self.work, self.lock, "macos-arm64", self.git, self.environment))

    def test_leaf_with_existing_source_files_is_never_moved(self):
        (self.target / "keep.txt").write_bytes(b"keep")
        with self.assertRaises(support.PreparationError):
            importer.import_stage(self.root, self.work, self.stage, self.lock, self.lock_hash,
                                  "macos-arm64", self.git, self.environment, SpacePolicy())
        self.assertEqual((self.target / "keep.txt").read_bytes(), b"keep")
        self.assertTrue((self.tree / "api/data.txt").exists())
        self.assertFalse((self.work / archive.IMPORT_RECEIPT).exists())

    def test_receipt_cannot_claim_git_or_runtime_verification(self):
        self.manifest["git_revision_verified"] = True
        self.receipt.write_text(json.dumps(self.manifest))
        with self.assertRaises(support.PreparationError):
            archive.load_manifest(self.receipt, self.rule)


if __name__ == "__main__":
    unittest.main()
