"""Adapt the unmodified official-archive verifier to Windows file-mode semantics."""

from __future__ import annotations

import os
from pathlib import Path
import stat


def configure():
    if os.name != "nt":
        raise ValueError("The Windows archive adapter requires Windows")
    import official_archive
    from pins import LOCKS, archive_rule
    from prepare_support import checked_path, load_lock
    if Path(official_archive.__file__).resolve().parent != LOCKS:
        raise ValueError("The archive verifier and the Windows pins use different locks")
    lock, _ = load_lock(LOCKS / "source-lock.json")
    rule, _ = official_archive.rule_for(lock, "windows-x64")
    pinned = archive_rule()
    pinned.pop("archive_lock_sha256")
    if rule != pinned:
        raise ValueError("The Windows archive adapter received different source pins")

    def verify_windows_tree(tree, manifest, selected_rule):
        checked_path(tree)
        expected = {entry["path"]: entry for entry in manifest["files"]}
        seen = set()
        for directory, names, files in os.walk(tree, followlinks=False):
            for name in names:
                information = official_archive.identity(Path(directory) / name)
                if not stat.S_ISDIR(information.st_mode) or name == ".git":
                    raise ValueError("Unexpected directory in the Windows source import")
            for name in files:
                path = Path(directory) / name
                relative = path.relative_to(tree).as_posix()
                entry = expected.get(relative)
                information = official_archive.identity(path)
                if (entry is None or not stat.S_ISREG(information.st_mode)
                        or information.st_nlink != 1 or information.st_size != entry["bytes"]):
                    raise ValueError("Windows source member type, link count or size differs")
                if official_archive.sha256_file(path) != entry["sha256"]:
                    raise ValueError("Windows source member content differs from its manifest")
                seen.add(relative)
        if seen != set(expected) or len(seen) != selected_rule["selected_tree"]["files"]:
            raise ValueError("Windows source import is incomplete")

    official_archive.verify_tree = verify_windows_tree
    return official_archive
