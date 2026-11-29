"""Offline safety contracts; these tests do not execute Chromium."""

import tempfile
import unittest
from pathlib import Path

from apply_patches import file_hash, inventory
from inspect_bundle import diagnostic_build_enabled
from platforms import MACOS, WINDOWS, before_dchecks_off
from run import ARGS, build_args, validate_transition
from space_guard import GIB, SpacePolicy, space_snapshot


class NativeBuildSafety(unittest.TestCase):
    def test_patch_inventory_rejects_traversal_absolute_and_repeated_paths(self):
        for content in ("+++ b/../private/file\n", "+++ b//private/file\n",
                        "+++ b/chrome/file\n+++ b/chrome/file\n", "empty"):
            with self.assertRaises(ValueError):
                inventory(content)
        self.assertEqual(inventory("--- a/chrome/file\n+++ b/chrome/file\n"), ["chrome/file"])

    def test_hash_does_not_follow_a_symlink(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            real = root / "real"
            real.write_bytes(b"preserved data")
            link = root / "link"
            link.symlink_to(real)
            with self.assertRaises(ValueError):
                file_hash(link)
            self.assertEqual(real.read_bytes(), b"preserved data")
            self.assertIsNone(file_hash(root / "missing"))

    def test_disk_guard_retains_the_full_floor_and_task_margin(self):
        policy = SpacePolicy()
        root = Path(__file__).resolve().parent
        for free, used in ((37, 38), (58, 65)):
            snapshot = space_snapshot(root, policy, free * GIB, used * GIB)
            self.assertFalse(snapshot["can_prepare"])
        snapshot = space_snapshot(root, policy, 58 * GIB, 38 * GIB)
        self.assertEqual(snapshot["available_growth_bytes"], 21 * GIB)
        self.assertFalse(snapshot["completion_guaranteed"])

    def test_gate_args_keep_native_sandbox_and_local_toolchain(self):
        self.assertIn("cm_browser_gate_build = true", ARGS)
        self.assertIn("use_remoteexec = false", ARGS)
        self.assertIn("use_siso = false", ARGS)
        self.assertNotIn("no-sandbox", ARGS)
        self.assertNotIn("disable-web-security", ARGS)

    def test_release_cores_build_without_fatal_dchecks(self):
        for platform in (MACOS, WINDOWS):
            for production in (False, True):
                self.assertIn("is_official_build = false\ndcheck_always_on = false\n",
                              build_args(production, platform))

    def test_outputs_configured_before_dchecks_were_off_can_move_on(self):
        for platform in (MACOS, WINDOWS):
            legacy_gate = before_dchecks_off(build_args(False, platform))
            legacy_product = before_dchecks_off(build_args(True, platform))
            self.assertNotIn("dcheck_always_on", legacy_gate)
            validate_transition(legacy_gate, platform=platform)
            validate_transition(legacy_product, production=True, platform=platform)
            validate_transition(legacy_gate, production=True, platform=platform)
            with self.assertRaises(ValueError):
                validate_transition(legacy_product, platform=platform)
        with self.assertRaises(ValueError):
            validate_transition(before_dchecks_off(build_args(True)), production=True, platform=WINDOWS)

    def test_production_changes_only_private_diagnostic_gate(self):
        self.assertEqual(build_args(), ARGS)
        self.assertIn("cm_browser_gate_build = false", build_args(True))
        self.assertEqual(build_args(True).replace("cm_browser_gate_build = false", "cm_browser_gate_build = true"), ARGS)

    def test_reenabling_diagnostics_requires_an_explicit_exact_transition(self):
        validate_transition(build_args(True), diagnostic=True)
        validate_transition(build_args(False), production=True)
        for altered in (build_args(True) + "\nforeign = true\n", build_args(True).replace("arm64", "x64")):
            with self.assertRaises(ValueError):
                validate_transition(altered, diagnostic=True)
        with self.assertRaises(ValueError):
            validate_transition(build_args(True))
        with self.assertRaises(ValueError):
            validate_transition(build_args(True), production=True, diagnostic=True)

    def test_windows_mode_switches_never_accept_macos_arguments(self):
        validate_transition(build_args(True, WINDOWS), diagnostic=True, platform=WINDOWS)
        validate_transition(build_args(False, WINDOWS), production=True, platform=WINDOWS)
        self.assertIn('target_os = "win"', build_args(True, WINDOWS))
        for previous in (build_args(True), build_args(False)):
            with self.assertRaises(ValueError):
                validate_transition(previous, production=True, platform=WINDOWS)

    def test_bundle_inspection_uses_only_the_private_diagnostic_header(self):
        with tempfile.TemporaryDirectory() as name:
            output = Path(name)
            generated = output / "gen/chrome/common"
            generated.mkdir(parents=True)
            shared = generated / "buildflags.h"
            private = generated / "cm_browser_diagnostic_buildflags.h"
            shared.write_text('#define BUILDFLAG_INTERNAL_CM_BROWSER_GATE_BUILD() (0)\n')
            for value, expected in [('1', True), ('0', False)]:
                private.write_text(f'#define BUILDFLAG_INTERNAL_CM_BROWSER_DIAGNOSTIC_BUILD() ({value})\n')
                self.assertEqual(diagnostic_build_enabled(output), expected)
            shared.write_text('#define BUILDFLAG_INTERNAL_CM_BROWSER_GATE_BUILD() (1)\n')
            with self.assertRaises(ValueError):
                diagnostic_build_enabled(output)


if __name__ == "__main__":
    unittest.main()
