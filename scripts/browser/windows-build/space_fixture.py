"""Verify real Windows accounting of long filenames and hardlinks inside the owned fixture."""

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
        raise ValueError("Foreign accounting fixture workspace")
    root = Path("D:/cmcg-" + previous.name[:16])
    short_marker = json.loads((root / ".cm-browser-core-gate.json").read_text())
    if short_marker.get("source_run_id") != previous.name or short_marker.get("owner") != marker["owner"]:
        raise ValueError("Foreign short accounting workspace")
    files = json.loads((root / "package-manifest.json").read_text())["files"]
    name = "windows_space_v2.py" if "windows_space_v2.py" in files else "windows_space.py"
    source = root / name
    expected = files[name]
    if source.is_symlink() or hashlib.sha256(source.read_bytes()).hexdigest() != expected:
        raise ValueError("Accounting source changed after migration")
    specification = importlib.util.spec_from_file_location("owned_windows_space", source)
    module = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    fixture = root / ("space-fixture-" + uuid.uuid4().hex[:8])
    fixture.mkdir()
    (fixture / "ordinary").write_bytes(b"1234567")
    os.link(fixture / "ordinary", fixture / "hardlink")
    long_directory = "\\\\?\\" + str(fixture) + "\\" + "\\".join(["x" * 80] * 3)
    os.makedirs(long_directory)
    long_file = long_directory + "\\long.dat"
    with open(long_file, "xb") as output:
        output.write(b"12345678901")
    os.symlink("ordinary", fixture / "internal-link")
    measured = module.directory_usage(fixture, allow_internal_leaf_links=True)
    if measured != 25 or len(long_file.removeprefix("\\\\?\\")) <= 260:
        raise ValueError("Windows accounting omitted a long file or deduplicated the hardlink")
    record = {"platform": "windows_x64", "source_sha256": expected, "logical_bytes": measured,
              "expected_bytes": 25, "long_filename_characters": len(long_file.removeprefix("\\\\?\\")),
              "hardlink_counted_twice": True, "long_filename_counted": True,
              "internal_leaf_link_followed": False,
              "registry_changed": False, "fixture": str(fixture)}
    (root / "space-accounting-native.json").write_text(json.dumps(record, indent=2))
    print(json.dumps(record, indent=2))


if __name__ == "__main__":
    main()
