"""Run the unchanged source preparation tool in the owned short root with a combined budget."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import time

from archive_workspace import combined_usage, owned_workspace
from pins import source_pin
from prepare_support import read_json


def with_long_paths(original):
    def child_environment(root, depot):
        environment = original(root, depot)
        index = int(environment["GIT_CONFIG_COUNT"])
        environment.update({"GIT_CONFIG_KEY_" + str(index): "core.longpaths",
                            "GIT_CONFIG_VALUE_" + str(index): "true",
                            "GIT_CONFIG_COUNT": str(index + 1)})
        return environment
    return child_environment


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--resume", action="store_true")
    arguments = parser.parse_args()
    previous, root, _ = owned_workspace()
    pin = source_pin()
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("source_revision") != pin["revision"] or marker.get("chromium_version") != pin["version"]:
        raise ValueError("The short source root belongs to another Windows source pin")
    import space_guard
    import prepare_support
    budget_root = root / "r/target/browser-engine"
    work = budget_root / "w"

    def usage(requested):
        if Path(requested) not in (root, budget_root):
            raise ValueError("Unexpected aggregate source budget path")
        return combined_usage(previous, root)

    space_guard.directory_usage = usage
    if (work / "official-webrtc-import.json").exists():
        from windows_webrtc import configure
        configure()
    prepare_support.child_environment = with_long_paths(prepare_support.child_environment)
    import prepare
    prepare.child_environment = prepare_support.child_environment
    os.environ["PYTHONUTF8"] = "1"
    policy = space_guard.SpacePolicy(70, 32, 5)
    state_path = root / "prepare-state.json"
    if state_path.exists():
        if not arguments.resume:
            raise ValueError("Explicit --resume is required for another source attempt")
        saved = root / ("prepare-state-before-" + str(time.time_ns()) + ".json")
        with saved.open("xb") as output:
            output.write(state_path.read_bytes())
    record = {"owner": marker["owner"], "source_run_id": marker["source_run_id"],
              "source_revision": pin["revision"], "source_version": pin["version"],
              "source_lock_sha256": pin["source_lock_sha256"], "source_prepared": False,
              "budget_roots": [str(previous), str(root)], "combined_budget": True,
              "git_core_longpaths": "child_environment_only", "build": "not_run", "runtime_gate": "not_run",
              "started_at": time.time(), "wrapper_pid": os.getpid(),
              "space_before": space_guard.require_space(root, policy)}
    state_path.write_text(json.dumps(record, indent=2))
    try:
        result = prepare.main(["--platform", "windows-x64", "--stage", "source", "--work-dir", str(work),
                               "--budget-gib", "70", "--headroom-gib", "32"])
        record["child_exit"] = result
        record["source_prepared"] = result == 0
        return result
    finally:
        record["finished_at"] = time.time()
        try:
            record["space_after"] = space_guard.space_snapshot(root, policy)
        except (OSError, ValueError) as error:
            record["space_after_error"] = str(error)
            record["source_prepared"] = False
        state_path.write_text(json.dumps(record, indent=2))


if __name__ == "__main__":
    raise SystemExit(main())
