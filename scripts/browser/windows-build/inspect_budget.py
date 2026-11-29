"""Record aggregate logical usage of both owned build roots without changing the running guard."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import importlib.util
import json
from pathlib import Path

from space_guard import SpacePolicy, add_arguments as add_space_arguments, space_snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    args = parser.parse_args()
    previous = Path(__file__).resolve().parent
    marker = json.loads((previous / ".cm-browser-core-gate.json").read_text())
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != previous.name:
        raise ValueError("Foreign aggregate budget workspace")
    root = Path("D:/cmcg-" + previous.name[:16])
    short = json.loads((root / ".cm-browser-core-gate.json").read_text())
    if short.get("source_run_id") != previous.name or short.get("owner") != marker["owner"]:
        raise ValueError("Foreign short budget workspace")
    source = root / "windows_space_v2.py"
    digest = json.loads((root / "package-manifest.json").read_text())["files"][source.name]
    if source.is_symlink() or hashlib.sha256(source.read_bytes()).hexdigest() != digest:
        raise ValueError("Aggregate accounting source changed")
    specification = importlib.util.spec_from_file_location("owned_aggregate_space", source)
    module = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    usage = {str(path): module.directory_usage(path, allow_internal_leaf_links=True) for path in (previous, root)}
    report = {"observed_at": datetime.now(timezone.utc).isoformat(), "roots": usage,
              "space": space_snapshot(previous, SpacePolicy(args.budget_gib, args.headroom_gib),
                                      used_bytes=sum(usage.values())),
              "running_guard_changed": False}
    (previous / "combined-space-observation.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
