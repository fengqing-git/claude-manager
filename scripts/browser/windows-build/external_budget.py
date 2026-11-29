"""Include only explicitly registered runtime roots with exact static ownership markers."""

from __future__ import annotations

import hashlib
from pathlib import Path
import re

from prepare_support import checked_path, read_json


def runtime_roots(previous):
    path = previous / "external-budget-roots.json"
    if not path.exists():
        return []
    config = read_json(path)
    if (config.get("owner") != "claude-manager/windows-external-budget-v1"
            or config.get("source_run_id") != previous.name or len(config.get("roots", [])) > 64):
        raise ValueError("Foreign external budget registration")
    roots = []
    for item in config["roots"]:
        root = checked_path(Path(item["path"]))
        if root.parent != Path("D:/cm-browser-runtime-gate") or not re.fullmatch(r"[0-9a-f]{32}", root.name) or root in roots:
            raise ValueError("External budget root is outside its explicit runtime scope")
        marker_path = root / ".cm-browser-runtime-gate.json"
        expected = {"owner": "claude-manager/windows-runtime-gate-v1", "run_id": root.name}
        if (read_json(marker_path) != expected
                or hashlib.sha256(marker_path.read_bytes()).hexdigest() != item["marker_sha256"]):
            raise ValueError("External runtime ownership marker changed")
        roots.append(root)
    return roots
