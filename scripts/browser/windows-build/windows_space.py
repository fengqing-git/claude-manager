"""Count the same logical file bytes using cached Windows directory metadata."""

from __future__ import annotations

import json
import os
from pathlib import Path
import stat
import time


def is_internal_leaf_link(path, information, root):
    if (getattr(information, "st_reparse_tag", 0) != 0xA000000C
            or getattr(information, "st_file_attributes", 0) & 0x10):
        return False
    target = Path(os.readlink(path).removeprefix("\\\\?\\"))
    if not target.is_absolute():
        target = Path(str(path).removeprefix("\\\\?\\")).parent / target
    target = Path(os.path.normpath(target))
    return target.is_relative_to(root) and target != root


def directory_usage(root, allow_internal_leaf_links=False):
    root = Path(root)
    information = root.lstat()
    if root.is_symlink() or getattr(information, "st_file_attributes", 0) & 0x400 or not stat.S_ISDIR(information.st_mode):
        raise ValueError("An ordinary directory is required for space accounting")
    total = 0
    absolute = str(root.absolute())
    pending = ["\\\\?\\" + absolute if os.name == "nt" else absolute]
    while pending:
        current = pending.pop()
        try:
            with os.scandir(current) as entries:
                for entry in entries:
                    try:
                        information = entry.stat(follow_symlinks=False)
                    except FileNotFoundError:
                        continue
                    if stat.S_ISLNK(information.st_mode) or getattr(information, "st_file_attributes", 0) & 0x400:
                        if allow_internal_leaf_links and is_internal_leaf_link(entry.path, information, root):
                            continue
                        raise ValueError("Unsupported or escaping reparse point in the owned budget root: " + entry.path)
                    if stat.S_ISDIR(information.st_mode):
                        pending.append(entry.path)
                    elif stat.S_ISREG(information.st_mode):
                        try:
                            information = os.stat(entry.path, follow_symlinks=False)
                        except FileNotFoundError:
                            continue
                        if not stat.S_ISREG(information.st_mode) or getattr(information, "st_file_attributes", 0) & 0x400:
                            raise ValueError("File type changed during owned budget accounting")
                        total += information.st_size
                    else:
                        raise ValueError("Special files are refused in the owned budget root")
        except FileNotFoundError:
            continue
    return total


def install():
    if os.name == "nt":
        import space_guard
        space_guard.directory_usage = lambda root: directory_usage(root, allow_internal_leaf_links=True)


if __name__ == "__main__":
    root = Path(__file__).resolve().parent
    marker = json.loads((root / ".cm-browser-core-gate.json").read_text())
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign measurement workspace")
    started = time.monotonic()
    size = directory_usage(root, allow_internal_leaf_links=True)
    print(json.dumps({"task_bytes": size, "measurement_seconds": time.monotonic() - started,
                      "accounting": "logical_bytes_without_links_or_reparse", "limits_changed": False}))
