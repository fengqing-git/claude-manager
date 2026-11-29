"""Verify numeric-only diagnostics without applying patches or opening windows."""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

import ui_frame_diagnostics as patch

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "target/browser-engine/macos-arm64/src"
STATE = SOURCE.parent / "native-build/macos-spawn-state.json"


def pristine(path):
    state = json.loads(STATE.read_text()) if STATE.is_file() else {}
    if path in state.get("originals", {}):
        saved = Path(state["baseline"]) / path
        payload = saved.read_bytes()
        if hashlib.sha256(payload).hexdigest() != state["originals"][path]:
            raise ValueError("Recorded first-frame baseline changed")
        return payload.decode()
    return (SOURCE / path).read_text()


class UiFrameRecipeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.original = {name: pristine(name) for name in patch.PATHS}
        cls.modified = {name: patch.apply(name, text) for name, text in cls.original.items()}

    def test_only_host_and_bridge_are_instrumented(self):
        self.assertEqual(patch.PATHS, (
            "ui/views/cocoa/native_widget_mac_ns_window_host.mm",
            "components/remote_cocoa/app_shim/native_widget_ns_window_bridge.mm"))
        self.assertEqual(patch.ADDITIONS, {})
        self.assertEqual(patch.LIMIT, 96)
        self.assertLess(len(Path(patch.__file__).read_text().splitlines()), 400)
        for name, source in self.modified.items():
            with self.subTest(name=name):
                self.assertEqual(source.count(patch.FLAG), 1)
                self.assertEqual(source.count("std::fprintf(stderr,"), 1)
                self.assertEqual(source.count(patch.HELPER), 1)
                for forbidden in ("CM_ACCOUNT", "AccountFingerprint", "seed", "url", "title"):
                    self.assertNotIn(forbidden, patch.HELPER)

    def test_removing_only_inserted_diagnostics_recovers_original_control_flow(self):
        for name, source in self.modified.items():
            with self.subTest(name=name):
                restored = source
                for before, after in reversed(patch.edits(name)):
                    self.assertEqual(restored.count(after), 1)
                    restored = restored.replace(after, before, 1)
                self.assertEqual(restored, self.original[name])
                for statement in (
                        "window_.alphaValue = 0.0;",
                        "window_.alphaValue = pending_alpha_value_.value();",
                        "pending_alpha_value_ = std::nullopt;",
                        "compositor_->Unsuspend();", "compositor_->Suspend();",
                        "layer()->SchedulePaint(layer()->bounds());"):
                    self.assertEqual(source.count(statement), self.original[name].count(statement))

    def test_incomplete_ambiguous_unknown_and_already_patched_inputs_fail_closed(self):
        with self.assertRaises(ValueError):
            patch.apply("chrome/browser/unrelated.mm", "")
        for name, source in self.original.items():
            with self.subTest(name=name), self.assertRaises(ValueError):
                patch.apply(name, self.modified[name])
            for before, _ in patch.edits(name):
                with self.subTest(name=name, anchor=before), self.assertRaises(ValueError):
                    patch.apply(name, source.replace(before, "", 1))
                with self.subTest(name=name, anchor=before), self.assertRaises(ValueError):
                    patch.apply(name, source + "\n" + before)

    def test_real_frame_and_alpha_guards_remain_unchanged(self):
        host, bridge = (self.modified[name] for name in patch.PATHS)
        callback = host[host.index("void NativeWidgetMacNSWindowHost::AcceleratedWidgetCALayerParamsUpdated("):]
        self.assertLess(callback.index('"host_frame"'),
                        callback.index("GetNSWindowMojo()->SetCALayerParams(std::move(ca_layer_params))"))
        frame = bridge[bridge.index("void NativeWidgetNSWindowBridge::SetCALayerParams("):]
        self.assertLess(frame.index('"bridge_frame"'),
                        frame.index("if (content_dip_size_ != frame_dip_size)"))
        self.assertLess(frame.index("pending_alpha_value_ = std::nullopt;"),
                        frame.index('"bridge_alpha_restored"'))
        self.assertLess(frame.index('"bridge_alpha_restored"'),
                        frame.index("postNotificationName:NSWindowDidChangeOcclusionStateNotification"))
        calls = re.findall(r'CmUiFirstFrameDiagnostic\(\s*"([a-z_]+)"', host + bridge)
        self.assertEqual(set(calls), {
            "host_compositor_visibility", "host_unsuspend", "host_suspend", "host_visibility",
            "host_geometry", "host_frame", "bridge_alpha_wait", "bridge_visibility",
            "bridge_frame", "bridge_alpha_restored"})
        self.assertEqual(len(calls), 10)


class UiFrameNativeLoggerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        compiler = shutil.which("clang++")
        if not compiler:
            raise RuntimeError("Native compiler is required for the first-frame logger tests")
        cls.directory = tempfile.TemporaryDirectory(prefix="cm-ui-frame-diagnostic-")
        root = Path(cls.directory.name)
        cls.binary = root / "logger"
        source = r"""
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <thread>
#include <vector>
#include "base/compiler_specific.h"
__HELPER__
void Emit() {
  for (int i = 0; i < 250; ++i) {
    CmUiFirstFrameDiagnostic("host_frame", 1, 0, 640, 480, 1280, 960,
                             2, 1, 1, 1, 0);
  }
}
int main(int argc, char** argv) {
  if (argc == 2 && std::strcmp(argv[1], "parallel") == 0) {
    std::vector<std::thread> threads;
    for (int i = 0; i < 8; ++i) {
      threads.emplace_back(Emit);
    }
    for (auto& thread : threads) {
      thread.join();
    }
  } else {
    Emit();
  }
}
""".replace("__HELPER__", patch.HELPER)
        native = root / "logger.cc"
        native.write_text(source)
        result = subprocess.run([compiler, "-std=c++20", "-Wall", "-Wextra", "-Werror",
                                 "-pthread", "-I", str(SOURCE), "-I", str(SOURCE / "out/CmGate/gen"),
                                 str(native), "-o", str(cls.binary)],
                                text=True, capture_output=True, timeout=60)
        if result.returncode:
            cls.directory.cleanup()
            raise RuntimeError(result.stderr)

    @classmethod
    def tearDownClass(cls):
        cls.directory.cleanup()

    def run_logger(self, value, parallel=False):
        environment = dict(os.environ)
        environment.pop(patch.FLAG, None)
        if value is not None:
            environment[patch.FLAG] = value
        command = [str(self.binary)] + (["parallel"] if parallel else [])
        result = subprocess.run(command, env=environment, text=True,
                                capture_output=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "")
        return result.stderr.splitlines()

    def test_disabled_unless_exact_private_environment_value_is_one(self):
        for value in (None, "", "0", "true", "01", "1x", " 1", "1\n"):
            with self.subTest(value=value):
                self.assertEqual(self.run_logger(value), [])

    def test_only_fixed_numeric_fields_and_static_event_are_written(self):
        lines = self.run_logger("1")
        self.assertEqual(len(lines), patch.LIMIT)
        expected = (
            "CM_UI_FRAME event=host_frame visible=1 suspended=0 width=640 height=480 "
            "pixel_width=1280 pixel_height=960 scale=2.000000 match=1 "
            "pending_alpha=1 pending_alpha_value=1.000000 window_alpha=0.000000")
        self.assertEqual(lines, [expected] * patch.LIMIT)

    def test_parallel_emission_cannot_exceed_per_translation_unit_budget(self):
        self.assertEqual(self.run_logger("1", parallel=True), self.run_logger("1"))


if __name__ == "__main__":
    unittest.main()
