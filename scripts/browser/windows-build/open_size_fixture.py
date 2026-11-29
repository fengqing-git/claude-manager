"""Test fresh file lengths while a Windows writer is still open, without a whole-tree scan."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import uuid


def main():
    previous = Path(__file__).resolve().parent
    marker = json.loads((previous / ".cm-browser-core-gate.json").read_text())
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != previous.name:
        raise ValueError("Foreign live-size fixture workspace")
    source = previous / "windows_space_v3.py"
    if source.is_symlink() or not source.is_file():
        raise ValueError("Ordinary fresh-stat accounting source required")
    specification = importlib.util.spec_from_file_location("owned_fresh_stat_space", source)
    module = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    root = previous / ("open-size-fixture-" + uuid.uuid4().hex[:8])
    root.mkdir()
    path = root / "active-writer"
    with path.open("xb") as output:
        output.write(b"live Windows bytes")
        output.flush()
        cached = next(os.scandir(root)).stat(follow_symlinks=False).st_size
        fresh = os.stat(path).st_size
        measured = module.directory_usage(root)
        if fresh != 18 or measured != fresh:
            raise ValueError("Live writer bytes were underestimated")
    record = {"source_sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
              "cached_directory_bytes": cached, "fresh_bytes": fresh,
              "measured_while_writer_open": measured, "expected_bytes": 18,
              "writer_was_open_during_measurement": True, "limits_changed": False}
    (previous / "open-size-native.json").write_text(json.dumps(record, indent=2))
    print(json.dumps(record, indent=2))


if __name__ == "__main__":
    main()
