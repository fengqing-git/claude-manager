"""Run the pinned checkout's own gclient hooks in the owned child environment with preserved receipts."""

from __future__ import annotations

from datetime import datetime, timezone
import json
from pathlib import Path
import time

from archive_workspace import combined_usage, owned_workspace
from pins import source_pin
from prepare_support import (CHROMIUM, DEPOT, atomic_json, checked_path, child_environment, preparation_lock,
                             read_json, verify_checkout)
from short_entry import with_long_paths


def main():
    previous, root, guard = owned_workspace()
    pin = source_pin()
    state = read_json(root / "prepare-state.json")
    if not state.get("source_prepared") or state.get("source_revision") != pin["revision"]:
        raise ValueError("Complete pinned source preparation before running hooks")
    import space_guard
    budget_root = root / "r/target/browser-engine"
    work = checked_path(budget_root / "w")

    def usage(requested):
        if Path(requested) != budget_root:
            raise ValueError("Unexpected hook budget root")
        return combined_usage(previous, root)

    space_guard.directory_usage = usage
    if (work / "official-webrtc-import.json").exists():
        from windows_webrtc import configure
        configure()
    environment = with_long_paths(child_environment)(budget_root, work / "depot_tools")
    environment["PYTHONUTF8"] = "1"
    git = "C:/Program Files/Git/cmd/git.exe"
    receipt_path = root / "source-hooks.json"
    if receipt_path.exists():
        raise ValueError("Preserve the existing hook receipt")
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    log_path = work / ("hooks-" + stamp + ".log")
    command = [str(work / "depot_tools/gclient.bat"), "runhooks", "--jobs", "2"]
    report = {"owner": "claude-manager/windows-source-hooks-v1", "source_revision": pin["revision"],
              "source_lock_sha256": pin["source_lock_sha256"], "command": command, "cwd": str(work),
              "log": str(log_path), "status": "running", "started_at": time.time(),
              "environment": {name: environment.get(name) for name in
                              ("DEPOT_TOOLS_WIN_TOOLCHAIN", "DEPOT_TOOLS_UPDATE", "DEPOT_TOOLS_METRICS")},
              "build": "not_run", "runtime_gate": "not_run"}
    policy = space_guard.SpacePolicy(70, 32, 5)
    with preparation_lock(budget_root):
        report["space_before"] = space_guard.require_space(budget_root, policy)
        atomic_json(receipt_path, report)
        try:
            with log_path.open("xb") as log:
                space_guard.guarded_run(command, work, budget_root, policy, environment, log)
            verify_checkout(git, work / "depot_tools", DEPOT, pin["depot_tools_revision"], environment)
            verify_checkout(git, work / "src", CHROMIUM, pin["revision"], environment)
            report.update({"status": "complete", "returncode": 0, "tracked_source_modified": False})
        except BaseException as error:
            report.update({"status": "failed_preserved", "error_type": type(error).__name__,
                           "error": str(error)[:300]})
            raise
        finally:
            report["finished_at"] = time.time()
            try:
                report["space_after"] = guard()
            except (OSError, ValueError) as error:
                report.update({"status": "failed_preserved", "space_after_error": str(error)[:300]})
            atomic_json(receipt_path, report)
    print(json.dumps({"receipt": str(receipt_path), "status": report["status"]}))


if __name__ == "__main__":
    main()
