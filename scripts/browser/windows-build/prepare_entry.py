"""Run the unchanged pinned preparation tool inside one private Windows root."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time

from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, require_space, space_snapshot, terminate_owned
from configure_longpaths import configure
from windows_space import install as install_space_accounting
from pins import source_pin

OWNER = "claude-manager/windows-core-gate-v1"


def main():
    install_space_accounting()
    entry = Path(__file__).resolve()
    repository = entry.parents[3]
    root = checked_path(entry.parents[4])
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != OWNER or marker.get("run_id") != root.name:
        raise RuntimeError("Foreign Windows core workspace")
    if root.parent != Path("D:/cm-browser-core-gate"):
        raise RuntimeError("Windows core workspace is outside the owned root")
    package = read_json(root / "package-manifest.json")
    for name, digest in package["files"].items():
        relative = Path(name)
        if relative.is_absolute() or ".." in relative.parts:
            raise RuntimeError("Invalid copied source path")
        path = root / relative
        checked_path(path.parent)
        if path.is_symlink() or not path.is_file() or hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise RuntimeError("Copied preparation source changed")
    lock = read_json(repository / "scripts/browser/source-lock.json")
    target = lock["platforms"]["windows-x64"]
    pin = source_pin()
    if target["revision"] != pin["revision"] or target["version"] != pin["version"]:
        raise RuntimeError("Windows source pin differs from the authorized version")
    policy = SpacePolicy(70, 32, 5)
    environment = dict(os.environ)
    environment.update({
        "PATH": str(root / "runtime/python") + os.pathsep + environment.get("PATH", ""),
        "PYTHONDONTWRITEBYTECODE": "1", "PYTHONUTF8": "1",
        "DEPOT_TOOLS_WIN_TOOLCHAIN": "0", "DEPOT_TOOLS_UPDATE": "0",
        "DEPOT_TOOLS_METRICS": "0",
    })
    arguments = [sys.executable, "-u", str(entry.with_name("source_entry.py")),
                 "--platform", "windows-x64", "--stage", "source",
                 "--budget-gib", "70", "--headroom-gib", "32"]
    report = {"owner": OWNER, "source_revision": pin["revision"], "source_version": pin["version"],
              "source_prepared": False, "build": "not_run", "runtime_gate": "not_run",
              "started_at": time.time(), "wrapper_pid": os.getpid(), "error_type": None,
              "initial_space": require_space(root, policy)}
    (root / "prepare-state.json").write_text(json.dumps(report, indent=2))
    child = None
    try:
        with (root / "prepare-output.log").open("xb") as output:
            child = subprocess.Popen(arguments, cwd=repository, env=environment,
                                     stdout=output, stderr=subprocess.STDOUT,
                                     creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
            report["child_pid"] = child.pid
            (root / "prepare-state.json").write_text(json.dumps(report, indent=2))
            while child.poll() is None:
                if not report.get("local_git_longpaths") and (repository / "target/browser-engine/windows-x64/src/.git/config").is_file():
                    report["local_git_longpaths"] = configure(root)
                report["space"] = require_space(root, policy)
                report["observed_at"] = time.time()
                (root / "prepare-state.json").write_text(json.dumps(report, indent=2))
                time.sleep(5)
            report["child_exit"] = child.returncode
            report["source_prepared"] = child.returncode == 0
            if child.returncode:
                raise subprocess.CalledProcessError(child.returncode, arguments)
    except BaseException as error:
        report["error_type"] = type(error).__name__
        if child is not None:
            terminate_owned(child)
        raise
    finally:
        report["finished_at"] = time.time()
        report["space"] = space_snapshot(root, policy)
        (root / "prepare-state.json").write_text(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
