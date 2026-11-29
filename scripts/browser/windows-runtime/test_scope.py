import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import build
import deploy
import run_gui


class ScopeTests(unittest.TestCase):
    def test_malformed_identifiers_never_reach_windows(self):
        for value in ("", "../other", "0" * 31, "A" * 32, "0" * 32 + "\n", "0" * 32 + "'; Stop-Process -Id 1"):
            with self.subTest(value=value), patch("build.remote") as builder, patch("run_gui.remote") as runner:
                with self.assertRaises(ValueError):
                    build.build(value)
                with self.assertRaises(ValueError):
                    run_gui.run(value)
                builder.assert_not_called()
                runner.assert_not_called()

    def test_tampered_remote_root_and_marker_never_reach_windows(self):
        run = "1" * 32
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            local = root / ".build" / run
            local.mkdir(parents=True)
            for field, value in (("root", "C:\\Users\\preserved"), ("owner", "foreign"), ("run_id", "2" * 32)):
                data = {"owner": "claude-manager/windows-runtime-gate-v1", "run_id": run,
                        "root": "D:\\cm-browser-runtime-gate\\" + run}
                data[field] = value
                (local / "run.json").write_text(json.dumps(data))
                with patch("deploy.HERE", root), patch("build.remote") as builder, patch("run_gui.remote") as runner:
                    with self.assertRaises(ValueError):
                        build.build(run)
                    with self.assertRaises(ValueError):
                        run_gui.run(run)
                    builder.assert_not_called()
                    runner.assert_not_called()

    def test_metadata_symlink_does_not_read_or_run_its_target(self):
        run = "1" * 32
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            local = root / ".build" / run
            local.mkdir(parents=True)
            target = root / "preserved"
            target.write_text("preserved fixture")
            (local / "run.json").symlink_to(target)
            with patch("deploy.HERE", root), patch("run_gui.remote") as runner:
                with self.assertRaises(ValueError):
                    run_gui.run(run)
                runner.assert_not_called()
            self.assertEqual(target.read_text(), "preserved fixture")

    def test_nonregular_metadata_is_refused_without_waiting_for_a_writer(self):
        run = "1" * 32
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            local = root / ".build" / run
            local.mkdir(parents=True)
            os.mkfifo(local / "run.json")
            with patch("deploy.HERE", root), patch("run_gui.remote") as runner:
                with self.assertRaises(ValueError):
                    run_gui.run(run)
                runner.assert_not_called()


if __name__ == "__main__":
    unittest.main()
