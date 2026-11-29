"""Inspect only reparse metadata without following links or reading their target data."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import stat


def main():
    previous = Path(__file__).resolve().parent
    marker = json.loads((previous / ".cm-browser-core-gate.json").read_text())
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != previous.name:
        raise ValueError("Foreign inspection workspace")
    short = Path("D:/cmcg-" + previous.name[:16])
    roots = [previous, short]
    report = []
    for root in roots:
        pending = ["\\\\?\\" + str(root)]
        while pending:
            with os.scandir(pending.pop()) as entries:
                for entry in entries:
                    information = entry.stat(follow_symlinks=False)
                    if stat.S_ISLNK(information.st_mode) or getattr(information, "st_file_attributes", 0) & 0x400:
                        target = os.readlink(entry.path)
                        selected = Path(target.removeprefix("\\\\?\\"))
                        if not selected.is_absolute():
                            selected = Path(entry.path.removeprefix("\\\\?\\")).parent / selected
                        normalized = Path(os.path.normpath(selected))
                        owned = next((str(normalized) for owner in roots if normalized.is_relative_to(owner)), None)
                        report.append({"path": entry.path.removeprefix("\\\\?\\"),
                                       "tag": hex(getattr(information, "st_reparse_tag", 0)),
                                       "owned_target": owned,
                                       "target_outside_owned_roots": owned is None,
                                       "target_path_sha256": hashlib.sha256(target.encode()).hexdigest()})
                        if len(report) > 200:
                            raise ValueError("Reparse inspection limit exceeded")
                    elif stat.S_ISDIR(information.st_mode):
                        pending.append(entry.path)
    (previous / "reparse-inspection.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
