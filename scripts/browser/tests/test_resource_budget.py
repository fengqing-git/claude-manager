"""Explicit larger budgets keep the same shared root and stronger free-space reserve."""

import argparse
import importlib.util
import json
from pathlib import Path
import sys
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parents[1]
WINDOWS_BUILD = HERE / "windows-build"
sys.path[:0] = [str(HERE), str(HERE / "build"), str(WINDOWS_BUILD)]
import core_package
import deploy_source
import native_context
import package_macos
import space_guard as guard

spec = importlib.util.spec_from_file_location("resource_budget_build", HERE / "build/run.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)
spec = importlib.util.spec_from_file_location("resource_budget_refresh", HERE / "build/refresh_patches.py")
refresh = importlib.util.module_from_spec(spec)
spec.loader.exec_module(refresh)


class ResourceBudgetTests(unittest.TestCase):
    def test_mutating_cli_exposes_the_same_explicit_budget_options(self):
        for name in ("prepare.py", "build/apply_patches.py", "product_patch.py",
                     "macos_spawn_patch.py", "build/run.py", "package_macos.py",
                     "build/refresh_patches.py", "build/modified.py",
                     "macos_spawn_compile.py"):
            with self.subTest(command=name):
                result = subprocess.run([sys.executable, "-B", str(HERE / name), "--help"],
                                        text=True, capture_output=True, check=True)
                self.assertIn("--budget-gib", result.stdout)
                self.assertIn("--headroom-gib", result.stdout)

    def test_defaults_and_explicit_cli_limits(self):
        parser = argparse.ArgumentParser()
        guard.add_arguments(parser)
        default = parser.parse_args([])
        self.assertEqual(guard.SpacePolicy(default.budget_gib, default.headroom_gib),
                         guard.SpacePolicy(70, 32, 5))
        selected = parser.parse_args(["--budget-gib", "128", "--headroom-gib", "64"])
        policy = guard.SpacePolicy(selected.budget_gib, selected.headroom_gib)
        self.assertEqual(policy, guard.SpacePolicy(128, 64, 5))
        for arguments in ((128, 63, 5), (71, 32, 5), (129, 64, 5), (128, 64, 0)):
            with self.subTest(arguments=arguments), self.assertRaises(ValueError):
                guard.SpacePolicy(*arguments)

    def test_larger_budget_keeps_both_hard_boundaries_and_fixed_margin(self):
        with tempfile.TemporaryDirectory() as directory:
            policy = guard.SpacePolicy(128, 64)
            for free, used in ((69, 0), (200, 123), (68, 20)):
                outcome = guard.space_snapshot(Path(directory), policy,
                                               free * guard.GIB, used * guard.GIB)
                self.assertFalse(outcome["can_prepare"])
            outcome = guard.space_snapshot(Path(directory), policy,
                                           200 * guard.GIB, 60 * guard.GIB)
            self.assertTrue(outcome["can_prepare"])
            self.assertEqual(outcome["available_growth_bytes"], 63 * guard.GIB)
            self.assertEqual(outcome["reserved_free_bytes"], 69 * guard.GIB)
            self.assertEqual(outcome["margin_bytes"], 5 * guard.GIB)
            self.assertFalse(outcome["completion_guaranteed"])

    def test_build_uses_the_selected_policy_on_the_shared_root(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            target = SimpleNamespace(root=root, source=root / "src", state=root / "state",
                                     output=root / "out", platform="macos-arm64", windows=False,
                                     python_directory=root / "python", gn=root / "gn", ninja=root / "ninja")
            target.source.mkdir()
            target.state.mkdir()
            target.output.mkdir()
            target.gn.write_text("fixture")
            target.ninja.write_text("fixture")
            (target.state / "patch-receipt.json").write_text('{"status":"applied"}')
            (target.output / "args.gn").write_text(build.build_args(True))
            policy = guard.SpacePolicy(128, 64)
            snapshot = guard.space_snapshot(root, policy, 200 * guard.GIB, 60 * guard.GIB)
            with patch.object(build, "validate", return_value=({"PATH": ""}, "a" * 40, "b" * 64)), \
                 patch.object(build, "require_space", return_value=snapshot) as checked, \
                 patch.object(build, "guarded_run", return_value=snapshot) as ran:
                build.execute("compile", ["chrome"], 8, production=True,
                              target=target, policy=policy)
            checked.assert_called_once_with(root, policy)
            self.assertEqual(ran.call_args.args[2:4], (root, policy))
            reports = [json.loads(p.read_text()) for p in target.state.glob("*-compile.json")]
            self.assertEqual(len(reports), 1)
            self.assertEqual(reports[0]["budget_root"], str(root))
            self.assertEqual(reports[0]["space_before"]["budget_bytes"], 128 * guard.GIB)
            self.assertEqual(reports[0]["space_after"]["reserved_free_bytes"], 69 * guard.GIB)

    def test_package_preserves_selected_reserve_and_records_budget(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            source = root / "src"
            output = source / "out/CmGate"
            output.mkdir(parents=True)
            destination = root / "stage/browser"
            destination.parent.mkdir()
            receipt = destination.parent / "browser-receipt.json"
            package_macos.write_new(receipt, {"status": "complete"})
            policy = guard.SpacePolicy(128, 64)
            snapshot = guard.space_snapshot(root, policy, 200 * guard.GIB, 60 * guard.GIB)
            with patch.object(package_macos, "SOURCE", source), \
                 patch.object(package_macos, "GUARD_ROOT", root), \
                 patch.object(package_macos, "validate", return_value=({}, "a" * 40, "b" * 64)), \
                 patch.object(package_macos, "require_space", return_value=snapshot) as checked, \
                 patch.object(package_macos.subprocess, "check_output", return_value="ninja: no work to do.\n"), \
                 patch.object(package_macos.shutil, "disk_usage", return_value=SimpleNamespace(free=200 * guard.GIB)), \
                 patch.object(package_macos, "_stage", return_value={"status": "complete"}) as staged:
                package_macos.stage(output, destination, "fixture signer", False, policy=policy)
            self.assertTrue(all(call.args == (root, policy) for call in checked.call_args_list))
            self.assertEqual(staged.call_args.kwargs["reserve"], 69 * guard.GIB)
            saved = json.loads(receipt.read_text())
            self.assertEqual(saved["space_after"]["budget_bytes"], 128 * guard.GIB)
            with patch.object(package_macos.shutil, "disk_usage", return_value=SimpleNamespace(free=68 * guard.GIB)):
                with self.assertRaises(ValueError):
                    package_macos.require_reserve(root, 69 * guard.GIB)

    def test_refresh_preserves_the_selected_policy_before_any_source_change(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            state = root / "state"
            state.mkdir()
            (state / "patch-receipt.json").write_text('{"status":"incomplete"}')
            policy = guard.SpacePolicy(128, 64)
            with patch.object(refresh, "ROOT", root), \
                 patch.object(refresh, "STATE", state), \
                 patch.object(refresh, "validate", return_value=({}, "a" * 40, "b" * 64)), \
                 patch.object(refresh, "require_space") as checked:
                with self.assertRaisesRegex(ValueError, "Only an applied owned patch"):
                    refresh.refresh("fixture", policy=policy)
            checked.assert_called_once_with(root, policy)

    def test_windows_native_tools_expose_the_same_budget_options(self):
        environment = {"PYTHONDONTWRITEBYTECODE": "1",
                       "PYTHONPATH": str(HERE) + ":" + str(WINDOWS_BUILD)}
        for name in ("native_apply.py", "native_delta.py", "native_run.py", "native_export.py",
                     "core_package.py", "deploy_source.py"):
            with self.subTest(command=name):
                result = subprocess.run([sys.executable, "-B", str(WINDOWS_BUILD / name), "--help"],
                                        text=True, capture_output=True, check=True, env=environment)
                self.assertIn("--budget-gib", result.stdout)
                self.assertIn("--headroom-gib", result.stdout)

    def test_one_time_windows_budget_matches_the_recorded_authorization(self):
        policy = guard.SpacePolicy(128, 64)
        self.assertEqual((policy.margin_gib, policy.headroom_gib + policy.margin_gib), (5, 69))
        self.assertEqual(guard.SpacePolicy(), guard.SpacePolicy(70, 32, 5))
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for free, used, allowed in ((103.75, 62.4, True), (69.5, 62.4, True), (69, 62.4, False),
                                        (68.9, 62.4, False), (103.75, 123, False)):
                outcome = guard.space_snapshot(root, policy, int(free * guard.GIB), int(used * guard.GIB))
                self.assertEqual(outcome["can_prepare"], allowed, (free, used))
            default = guard.space_snapshot(root, guard.SpacePolicy(), int(103.75 * guard.GIB), int(66 * guard.GIB))
            self.assertFalse(default["can_prepare"])

    def test_host_start_forwards_only_a_selected_budget_to_budgeted_tools(self):
        policy = guard.SpacePolicy(128, 64)
        default = guard.SpacePolicy()
        self.assertEqual(deploy_source.with_policy("native-run", ["--stage", "gen"], default), ["--stage", "gen"])
        self.assertEqual(deploy_source.with_policy("dotfile", [], default), [])
        for tool in sorted(deploy_source.BUDGETED_TOOLS):
            self.assertEqual(deploy_source.with_policy(tool, ["--x"], policy),
                             ["--budget-gib", "128", "--headroom-gib", "64", "--x"])
        same = ["--budget-gib", "128", "--headroom-gib", "64", "--stage", "gen"]
        self.assertEqual(deploy_source.with_policy("native-run", same, policy), same)
        with self.assertRaises(ValueError):
            deploy_source.with_policy("dotfile", [], policy)
        with self.assertRaises(ValueError):
            deploy_source.with_policy("native-run", ["--budget-gib", "100"], policy)
        check = "\n".join(deploy_source.free_space_check(policy))
        self.assertIn(str(69 * guard.GIB), check)
        self.assertIn("AvailableFreeSpace", check)

    def test_core_package_copy_cannot_cross_the_selected_reserve(self):
        policy = guard.SpacePolicy(128, 64)
        with tempfile.TemporaryDirectory() as directory, \
             patch.object(core_package.shutil, "disk_usage", return_value=SimpleNamespace(free=75 * guard.GIB)):
            root = Path(directory)
            self.assertEqual(core_package.require_reserve(root, policy, 5 * guard.GIB), 75 * guard.GIB)
            with self.assertRaises(ValueError):
                core_package.require_reserve(root, policy, 6 * guard.GIB)
            with self.assertRaises(ValueError):
                core_package.require_reserve(root, guard.SpacePolicy(128, 71), 0)

    def test_installed_budget_measures_the_combined_roots_with_the_selected_guard(self):
        policy = guard.SpacePolicy(128, 64)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            calls = []
            def combined():
                calls.append(policy)
                return guard.space_snapshot(root, policy, 200 * guard.GIB, 60 * guard.GIB)
            original = guard.directory_usage
            try:
                with patch("windows_job_guard.configure") as configured:
                    native_context.install_budget(root, root, root, combined)
                configured.assert_called_once_with(root, root)
                snapshot = guard.require_space(root, policy)
                self.assertEqual(snapshot["task_bytes"], 60 * guard.GIB)
                self.assertTrue(calls)
                with self.assertRaises(ValueError):
                    guard.directory_usage(root / "other")
            finally:
                guard.directory_usage = original


if __name__ == "__main__":
    unittest.main()
