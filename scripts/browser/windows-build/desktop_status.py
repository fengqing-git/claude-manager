"""Compile and run a read-only WTS status probe; never launch or alter a desktop application."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess

from prepare_support import checked_path, read_json


def main():
    root = checked_path(Path(__file__).resolve().parent)
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign desktop status workspace")
    template = root / "sdk-smoke/smoke.cmd"
    source = root / "desktop_status.cpp"
    if template.is_symlink() or source.is_symlink() or not template.is_file() or not source.is_file():
        raise ValueError("Ordinary SDK probe template and WTS source required")
    output = checked_path(root / "desktop-status")
    output.mkdir()
    batch = template.read_text()
    old_source = str(root / "sdk_smoke.cpp")
    if batch.count(old_source) != 1 or batch.count("/Fe:sdk-smoke.exe") != 1:
        raise ValueError("SDK probe template differs from the tested compiler command")
    batch = batch.replace(old_source, str(source)).replace("/Fe:sdk-smoke.exe", "/Fe:sdk-smoke.exe wtsapi32.lib")
    (output / "build.cmd").write_text(batch)
    result = subprocess.run(["cmd.exe", "/d", "/c", str(output / "build.cmd")],
                            cwd=output, timeout=120, check=False)
    record = {"compiler_and_query_exit": result.returncode, "read_only": True,
              "desktop_application_launched": False, "scheduled_task_started": False,
              "visible_browser_gate": "not_run"}
    if result.returncode == 0:
        record["wts"] = json.loads((output / "probe.json").read_text())
    (root / "desktop-status-state.json").write_text(json.dumps(record, indent=2))
    print(json.dumps(record, indent=2))
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
