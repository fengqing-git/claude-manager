"""Physically clone the approved Python using the same fresh-stat task budget."""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess

OLD = Path("D:/cm-browser-core-gate/a439552780d64d54903e6a61a5c29647")
RESERVE = 576 * 1024 * 1024


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as stream:
        while block := stream.read(1024 * 1024):
            result.update(block)
    return result.hexdigest()


def ordinary(path):
    if path.resolve(strict=True) != path or path.is_symlink() or path.lstat().st_file_attributes & 0x400:
        raise ValueError("Canonical ordinary staging paths required")


def stage(root):
    root = root.resolve(strict=True)
    ordinary(root)
    marker = json.loads((root / ".cm-browser-runtime-gate.json").read_text())
    if marker != {"owner": "claude-manager/windows-runtime-gate-v1", "run_id": root.name}:
        raise ValueError("Foreign runtime staging root")
    spec = importlib.util.spec_from_file_location("approved_shared_runtime_budget", OLD / "archive_workspace_v2.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    previous, _, guard = module.owned_workspace()
    if root not in module.runtime_roots(previous):
        raise ValueError("New runtime root is not registered in the shared budget")
    source = OLD / "runtime/python"
    ordinary(source)
    files = sorted(path for path in source.rglob("*") if path.is_file())
    if len(files) != 34:
        raise ValueError("Approved portable Python inventory differs")
    for path in files:
        ordinary(path)
        if not stat.S_ISREG(path.stat().st_mode):
            raise ValueError("Ordinary Python source files required")
    growth = sum(path.stat().st_size for path in files)
    before = guard()
    if before["available_growth_bytes"] < growth + RESERVE:
        raise ValueError("Shared budget cannot reserve Python, profiles and logs")
    target = root / "runtime/python"
    if target.exists():
        raise ValueError("A fresh physical Python staging target is required")
    target.mkdir(parents=True)
    rows = []
    for path in files:
        if shutil.disk_usage(root).free < 37 * 1024**3 + path.stat().st_size:
            raise ValueError("Free-space floor reached during staging")
        relative = path.relative_to(source)
        destination = target / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        original = path.stat()
        original_sha = digest(path)
        with path.open("rb") as incoming, destination.open("xb") as outgoing:
            shutil.copyfileobj(incoming, outgoing, 1024 * 1024)
        copied = destination.stat()
        if (path.stat().st_size != original.st_size or path.stat().st_mtime_ns != original.st_mtime_ns or
                copied.st_nlink != 1 or (copied.st_dev, copied.st_ino) == (original.st_dev, original.st_ino) or
                digest(destination) != original_sha or digest(path) != original_sha):
            raise ValueError("Physical Python copy identity differs")
        rows.append({"path": str(relative), "bytes": original.st_size, "sha256": original_sha,
                     "source_file_id": original.st_ino, "copy_file_id": copied.st_ino, "hardlinked": False})
    configuration = target / "python313._pth"
    configuration.write_text("python313.zip\n.\n..\\..\n..\\..\\common\n", newline="\n")
    result = subprocess.run([str(target / "python.exe"), "-I", "-c",
                             "import struct,sys,win_api; assert struct.calcsize('P') == 8; "
                             "assert sys.flags.isolated; print('isolated_runtime_import=passed')"],
                            cwd=root, capture_output=True, text=True, timeout=15, check=True)
    after = guard()
    record = {"kind": "physical_official_python_stage", "files": rows, "bytes": growth,
              "source_acl_modified": False, "source_files_unchanged": True,
              "private_path_configuration_sha256": digest(configuration), "probe": result.stdout.strip(),
              "space_before": before, "space_after": after, "profile_log_reserve_bytes": RESERVE,
              "browser_runtime_gate": "not_run"}
    with (root / "python-stage.json").open("x") as stream:
        json.dump(record, stream, indent=2)
    print(json.dumps({"physical_copy_passed": True, "bytes": growth, "file_count": len(rows),
                      "budget_includes_all_owned_roots": True}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    stage(parser.parse_args().root)
