"""Register only the ready private package in the owned source checkout metadata."""

from __future__ import annotations

import json
import subprocess

from archive_workspace import owned_workspace
from pins import source_pin
from prepare_support import atomic_json, checked_path, preparation_lock, read_json
from toolchain_config import descriptor, reverified


def main():
    previous, root, guard = owned_workspace()
    revision = source_pin()["revision"]
    source = checked_path(root / "r/target/browser-engine/w/src")
    state = read_json(root / "prepare-state.json")
    if not state.get("source_prepared") or state.get("source_revision") != revision:
        raise ValueError("Complete pinned source preparation before registering the package")
    git = "C:/Program Files/Git/cmd/git.exe"
    if subprocess.check_output([git, "--no-optional-locks", "-C", str(source), "rev-parse", "HEAD"], text=True).strip() != revision:
        raise ValueError("The source revision changed")
    data = descriptor(previous)
    reverified(previous, root)
    destination = source / "build/win_toolchain.json"
    with preparation_lock(source.parent.parent):
        guard()
        if destination.exists() or destination.is_symlink():
            raise ValueError("Preserve an existing toolchain descriptor")
        atomic_json(destination, data)
        report = {"owner": "claude-manager/windows-portable-toolchain-v1", "source_revision": revision,
                  "descriptor": data, "google_toolchain_hash_claimed": False,
                  "tracked_source_modified": False, "runtime_gate": "not_run"}
        atomic_json(root / "toolchain-activation.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
