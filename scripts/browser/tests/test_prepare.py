"""Offline preparation safety contracts; these never run browser acceptance."""

import copy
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
import prepare
import prepare_support as support
import space_guard as guard


class PreparationTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="cm-browser-prepare-")
        self.repo = Path(self.temporary.name).resolve() / "repository"
        self.repo.mkdir()
        self.lock, self.digest = support.load_lock(HERE / "source-lock.json")
        self.policy = guard.SpacePolicy()

    def tearDown(self):
        self.temporary.cleanup()

    def write_lock(self, value):
        file = Path(self.temporary.name) / "fixture-lock.json"
        file.write_text(json.dumps(value), encoding="utf-8")
        return file

    def report(self):
        with patch.object(prepare, "current_platform", return_value="macos-arm64"):
            return prepare.preflight(self.repo, "macos-arm64", None, self.lock, self.digest, self.policy)

    def test_source_lock_has_verified_stable_commits(self):
        self.assertEqual(self.lock["platforms"]["macos-arm64"]["revision"], "5ff9b21a37fbc784561076fb23670ae4694bb605")
        self.assertEqual(self.lock["platforms"]["windows-x64"]["revision"], "5ff9b21a37fbc784561076fb23670ae4694bb605")
        self.assertEqual(self.lock["depot_tools"]["revision"], "b86fc981b72ab966f8260f73b4eca600b3b12677")

    def test_rejects_non_official_repositories(self):
        for field in ("chromium", "depot"):
            value = copy.deepcopy(self.lock)
            if field == "chromium":
                value["chromium_repository"] = "https://example.invalid/chromium.git"
            else:
                value["depot_tools"]["repository"] = "file:///tmp/source"
            with self.assertRaises(support.PreparationError):
                support.load_lock(self.write_lock(value))

    def test_rejects_symbolic_revisions_and_mismatched_architectures(self):
        for replacement in ({"revision": "main"}, {"target_cpu": "x64"}, {"version": "156;command"}):
            value = copy.deepcopy(self.lock)
            value["platforms"]["macos-arm64"].update(replacement)
            with self.assertRaises(support.PreparationError):
                support.load_lock(self.write_lock(value))

    def test_rejects_invalid_lock_shapes(self):
        for value in ([], None, dict(self.lock, depot_tools=[]), dict(self.lock, platforms=[])):
            with self.assertRaises(support.PreparationError):
                support.load_lock(self.write_lock(value))

    def test_work_directory_cannot_escape_budget_root(self):
        for path in (self.repo, self.repo / "target" / "browser-engine" / ".." / "escape", self.repo / "target" / "browser-engine"):
            with self.assertRaises(support.PreparationError):
                support.checkout_paths(self.repo, "macos-arm64", path)

    def test_both_platforms_support_named_managed_directories(self):
        for platform in ("macos-arm64", "windows-x64"):
            expected = self.repo / "target" / "browser-engine" / (platform + "-attempt2")
            root, work = support.checkout_paths(self.repo, platform, expected)
            self.assertEqual(work, expected)
            self.assertEqual(work.parent, root)

    def test_rejects_symlink_budget_root_without_touching_target(self):
        target = self.repo / "target"
        target.mkdir()
        outside = Path(self.temporary.name) / "outside"
        outside.mkdir()
        try:
            (target / "browser-engine").symlink_to(outside, target_is_directory=True)
        except OSError:
            self.skipTest("Creating a test symlink is unavailable")
        with self.assertRaises(support.PreparationError):
            support.checkout_paths(self.repo, "macos-arm64")
        self.assertEqual(list(outside.iterdir()), [])

    def test_foreign_nonempty_directory_is_preserved(self):
        root, work = support.checkout_paths(self.repo, "macos-arm64")
        root.mkdir(parents=True)
        foreign = root / "unrelated.txt"
        foreign.write_text("preserve", encoding="utf-8")
        with self.assertRaises(support.PreparationError):
            support.initialize(root, work, "macos-arm64", self.digest)
        self.assertEqual(foreign.read_text(encoding="utf-8"), "preserve")
        self.assertFalse(work.exists())

    def test_different_lock_or_platform_cannot_claim_managed_checkout(self):
        root, work = support.checkout_paths(self.repo, "macos-arm64")
        support.initialize(root, work, "macos-arm64", self.digest)
        before = (work / support.MARKER).read_bytes()
        for platform, digest in (("windows-x64", self.digest), ("macos-arm64", "0" * 64)):
            with self.assertRaises(support.PreparationError):
                support.initialize(root, work, platform, digest)
        self.assertEqual((work / support.MARKER).read_bytes(), before)

    def test_existing_preparation_lock_is_not_removed(self):
        root, work = support.checkout_paths(self.repo, "macos-arm64")
        support.initialize(root, work, "macos-arm64", self.digest)
        lock_file = root / ".prepare.lock"
        lock_file.write_text("foreign-operation\n", encoding="ascii")
        with self.assertRaises(support.PreparationError):
            with support.preparation_lock(root):
                self.fail("Conflicting preparations must not run")
        self.assertEqual(lock_file.read_text(encoding="ascii"), "foreign-operation\n")

    def test_child_environment_is_local_and_does_not_change_parent(self):
        before = dict(os.environ)
        root, work = support.checkout_paths(self.repo, "macos-arm64")
        with patch.dict(os.environ, {"GIT_DIR": "/foreign", "GIT_CACHE_PATH": "/foreign-cache", "GCLIENT_FILE": "/foreign-config"}):
            environment = support.child_environment(root, work / "depot_tools")
            for key in ("GIT_DIR", "GIT_CACHE_PATH", "GCLIENT_FILE"):
                self.assertNotIn(key, environment)
            self.assertEqual(environment["DEPOT_TOOLS_UPDATE"], "0")
            self.assertEqual(environment["DEPOT_TOOLS_METRICS"], "0")
            for key in ("CIPD_CACHE_DIR", "VPYTHON_VIRTUALENV_ROOT", "TMPDIR"):
                Path(environment[key]).relative_to(root)
            self.assertEqual(environment.get("HOME"), os.environ.get("HOME"))
        self.assertEqual(dict(os.environ), before)

    def test_sync_is_shallow_pinned_and_does_not_run_hooks_or_reset(self):
        command = prepare.sync_command(Path("depot"), self.lock["platforms"]["macos-arm64"]["revision"])
        self.assertIn("--nohooks", command)
        self.assertIn("--no-history", command)
        self.assertIn("src@5ff9b21a37fbc784561076fb23670ae4694bb605", command)
        self.assertNotIn("--reset", command)
        self.assertNotIn("--delete_unversioned_trees", command)
        self.assertTrue(prepare.sync_command(Path("depot"), "0" * 40, windows=True)[0].endswith("gclient.bat"))

    def test_read_only_preflight_does_not_create_work_directory(self):
        report = self.report()
        self.assertFalse((self.repo / "target").exists())
        self.assertEqual(report["runtime_gate"]["status"], "not_run")
        self.assertFalse(report["space"]["completion_guaranteed"])

    def test_wrong_host_is_only_a_preflight_and_cannot_execute(self):
        with patch.object(prepare, "current_platform", return_value="macos-arm64"):
            report = prepare.preflight(self.repo, "windows-x64", None, self.lock, self.digest, self.policy)
        self.assertFalse(report["can_prepare"])
        with self.assertRaises(support.PreparationError):
            prepare.execute(report, self.lock, self.digest, self.policy, "depot")
        self.assertFalse((self.repo / "target").exists())

    def test_no_hook_configuration_limits_cache_to_managed_checkout(self):
        config = prepare.configuration(self.lock, "macos-arm64").decode()
        namespace = {}
        exec(compile(config, "fixture-gclient", "exec"), {}, namespace)
        self.assertEqual(namespace["solutions"][0]["url"], support.CHROMIUM)
        self.assertFalse(namespace["solutions"][0]["managed"])
        self.assertIsNone(namespace["cache_dir"])

    def test_stage_failure_records_error_without_claiming_build_or_runtime(self):
        report = self.report()
        with patch.object(prepare, "guarded_run", side_effect=RuntimeError("fixture disk guard stop")):
            with self.assertRaisesRegex(RuntimeError, "fixture disk guard stop"):
                prepare.execute(report, self.lock, self.digest, self.policy, "depot")
        receipt = support.read_json(Path(report["work_directory"]) / prepare.RECEIPT)
        self.assertEqual(receipt["stages"]["depot"]["status"], "failed")
        self.assertEqual(receipt["build_status"], "not_run")
        self.assertEqual(receipt["runtime_gate"]["status"], "not_run")

    def test_completed_source_receipt_still_does_not_claim_runtime(self):
        report = self.report()
        root, work = support.checkout_paths(self.repo, "macos-arm64")
        support.initialize(root, work, "macos-arm64", self.digest)
        prepare.update_receipt(work, report, "source", "complete")
        receipt = support.read_json(work / prepare.RECEIPT)
        self.assertEqual(receipt["stages"]["source"]["status"], "complete")
        self.assertEqual(receipt["runtime_gate"]["status"], "not_run")
        self.assertEqual(receipt["build_status"], "not_run")


class SpaceGuardTests(unittest.TestCase):
    @unittest.skipIf(os.name == "nt", "POSIX du contract")
    def test_usage_retries_only_transient_missing_files(self):
        failure = subprocess.CompletedProcess(["du"], 1, "", "du: vanished: No such file or directory\n")
        success = subprocess.CompletedProcess(["du"], 0, "123\tfixture\n", "")
        with patch.object(guard.subprocess, "run", side_effect=[failure, success]) as run, patch.object(guard.time, "sleep"):
            self.assertEqual(guard.directory_usage(Path.cwd()), 123 * 1024)
            self.assertEqual(run.call_count, 2)

    @unittest.skipIf(os.name == "nt", "POSIX du contract")
    def test_usage_refuses_permission_errors_without_retrying(self):
        failure = subprocess.CompletedProcess(["du"], 1, "", "du: fixture: Permission denied\n")
        with patch.object(guard.subprocess, "run", return_value=failure) as run:
            with self.assertRaises(subprocess.CalledProcessError):
                guard.directory_usage(Path.cwd())
            self.assertEqual(run.call_count, 1)

    def test_space_budget_keeps_fixed_reserve_and_reports_no_completion_guarantee(self):
        snapshot = guard.space_snapshot(Path.cwd(), guard.SpacePolicy(), 109 * guard.GIB, 0)
        self.assertEqual(snapshot["available_growth_bytes"], 65 * guard.GIB)
        self.assertEqual(snapshot["reserved_free_bytes"], 37 * guard.GIB)
        self.assertTrue(snapshot["can_prepare"])
        self.assertFalse(snapshot["completion_guaranteed"])

    def test_low_free_space_or_task_budget_refuses_work(self):
        for free, used in ((37, 0), (109, 65), (36, 10), (109, 70)):
            snapshot = guard.space_snapshot(Path.cwd(), guard.SpacePolicy(), free * guard.GIB, used * guard.GIB)
            self.assertFalse(snapshot["can_prepare"])

    def test_cannot_relax_fixed_disk_safety_limits(self):
        for arguments in ((71, 32, 5), (70, 31, 5), (70, 32, 0), (5, 32, 5)):
            with self.assertRaises(ValueError):
                guard.SpacePolicy(*arguments)

    @unittest.skipIf(os.name == "nt", "POSIX owned-process-group contract")
    def test_guard_stops_its_child_and_preserves_an_unrelated_fixture_process(self):
        real_popen = subprocess.Popen
        unrelated = real_popen([sys.executable, "-c", "import time; time.sleep(30)"], start_new_session=True)
        spawned = []
        def capture(*arguments, **options):
            child = real_popen(*arguments, **options)
            spawned.append(child)
            return child
        try:
            with tempfile.TemporaryFile() as log:
                with patch.object(guard.subprocess, "Popen", side_effect=capture), patch.object(guard, "require_space", side_effect=[{}, RuntimeError("fixture limit")]), patch.object(guard.shutil, "disk_usage", return_value=shutil._ntuple_diskusage(200 * guard.GIB, 0, 200 * guard.GIB)):
                    with self.assertRaisesRegex(RuntimeError, "fixture limit"):
                        guard.guarded_run([sys.executable, "-c", "import time; time.sleep(30)"], Path.cwd(), Path.cwd(), guard.SpacePolicy(), os.environ.copy(), log)
            self.assertEqual(len(spawned), 1)
            self.assertIsNotNone(spawned[0].poll())
            self.assertIsNone(unrelated.poll())
        finally:
            unrelated.terminate()
            unrelated.wait(timeout=5)


if __name__ == "__main__":
    unittest.main()
