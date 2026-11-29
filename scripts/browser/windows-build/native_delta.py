"""Apply a patch that moves the already built Windows source to the next verified combined patch.

Only the files that really change are touched, so ninja rebuilds only what depends on them.
"""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re

from native_apply import COMBINED_LIMIT, COMBINED_PREFIXES, inventory
from native_context import context, file_hash, git, install_budget
from native_history import HISTORY, read_history, read_receipt, sources
from prepare_support import atomic_json, checked_path, preparation_lock
from space_guard import SpacePolicy, add_arguments as add_space_arguments, require_space

def current_combined(state):
    """The combined patch this tree is at: the last delta's target, or the first full patch."""
    return sources(state, read_receipt(state / "patch-receipt.json"))[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    parser.add_argument("--patch", type=Path, required=True)
    parser.add_argument("--sha256", required=True)
    parser.add_argument("--from-combined", required=True)
    parser.add_argument("--to-combined", required=True)
    args = parser.parse_args()
    for value in (args.sha256, args.from_combined, args.to_combined):
        if not re.fullmatch(r"[0-9a-f]{64}", value):
            raise ValueError("Full SHA-256 values are required")
    policy = SpacePolicy(budget_gib=args.budget_gib, headroom_gib=args.headroom_gib)
    previous, root, work, source, state, environment, guard = context(require_patches=True, policy=policy)
    patch = checked_path(args.patch.parent) / args.patch.name
    data = patch.read_bytes()
    if patch.parent != root / "native-input" or hashlib.sha256(data).hexdigest() != args.sha256:
        raise ValueError("The delta must sit in native-input and match its SHA-256")
    names = inventory(data, COMBINED_PREFIXES, COMBINED_LIMIT)
    install_budget(previous, root, work.parent, guard)
    with preparation_lock(work.parent):
        require_space(work.parent, policy)
        if current_combined(state) != args.from_combined:
            raise ValueError("The built source is not at the delta's starting point")
        before = {name: file_hash(source / name) for name in names}
        kept = state / "patches" / ("delta-" + args.sha256[:16] + ".patch")
        kept.write_bytes(data)
        git(source, environment, "apply", "--check", "--whitespace=error", str(kept))
        git(source, environment, "apply", "--whitespace=error", str(kept))
        files = [{"path": name, "before_sha256": before[name], "after_sha256": file_hash(source / name)}
                 for name in names]
        history_path = state / HISTORY
        history = read_history(history_path) if history_path.exists() else {"applied": []}
        history["applied"].append({"at": datetime.now(timezone.utc).isoformat(), "delta_sha256": args.sha256,
                                   "from_combined_sha256": args.from_combined,
                                   "to_combined_sha256": args.to_combined, "files": files,
                                   "space_policy": {"budget_gib": policy.budget_gib,
                                       "headroom_gib": policy.headroom_gib, "margin_gib": policy.margin_gib}})
        atomic_json(history_path, history)
    print(json.dumps({"delta": args.sha256, "to_combined": args.to_combined, "files": len(files)}))


if __name__ == "__main__":
    main()
