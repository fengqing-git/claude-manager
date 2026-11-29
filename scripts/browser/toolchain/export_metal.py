#!/usr/bin/env python3
"""Request an official Metal export and record any automatic system registration."""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import uuid

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from space_guard import SpacePolicy, guarded_run, require_space


def component_state():
    try:
        result = subprocess.run(
            ["/usr/bin/xcodebuild", "-showComponent", "MetalToolchain", "-json"],
            capture_output=True, text=True, timeout=10,
        )
    except subprocess.TimeoutExpired:
        return {"exit_code": None, "state": "query_timeout"}
    return {"exit_code": result.returncode, "stdout": result.stdout, "stderr": result.stderr}


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    if sys.platform != "darwin":
        raise SystemExit("Metal component export requires macOS")
    budget = ROOT / "target/browser-engine"
    space = require_space(budget, SpacePolicy())
    if not args.download:
        print(json.dumps({"component": component_state(), "space": space, "download_attempted": False}))
        return 0
    os.umask(0o077)
    run = budget / "toolchain-assets" / uuid.uuid4().hex
    run.mkdir(parents=True, mode=0o700)
    exported = run / "export"
    exported.mkdir(mode=0o700)
    temporary = run / "tmp"
    temporary.mkdir(mode=0o700)
    receipt = {
        "started_at_utc": datetime.now(timezone.utc).isoformat(),
        "component": "MetalToolchain", "operation": "export_only",
        "system_import_requested": False, "status": "inspecting_component",
        "export_path": str(exported), "space_before": space,
        "documentation": "https://developer.apple.com/documentation/xcode/downloading-and-installing-additional-xcode-components",
    }
    (run / "receipt.json").write_text(json.dumps(receipt, indent=2))
    print(json.dumps({"run": str(run), "operation": "export_only"}), flush=True)
    try:
        receipt["before"] = component_state()
        receipt["status"] = "exporting"
        (run / "receipt.json").write_text(json.dumps(receipt, indent=2))
        environment = os.environ.copy()
        environment["TMPDIR"] = str(temporary) + "/"
        with (run / "export.log").open("xb") as log:
            receipt["space_after"] = guarded_run(
                ["/usr/bin/xcodebuild", "-downloadComponent", "MetalToolchain",
                 "-exportPath", str(exported)], ROOT, budget, SpacePolicy(), environment, log,
            )
        files = []
        for path in exported.rglob("*"):
            if path.is_symlink():
                raise RuntimeError("Official export unexpectedly contains a symlink")
            if path.is_file():
                files.append({"path": str(path.relative_to(exported)),
                              "bytes": path.stat().st_size, "sha256": sha256(path)})
        if not files:
            raise RuntimeError("Official component export produced no files")
        receipt["files"] = files
        receipt["status"] = "export_complete"
    except Exception as error:
        receipt["status"] = "failed"
        receipt["error_type"] = type(error).__name__
    finally:
        receipt["after"] = component_state()
        try:
            before_status = json.loads(receipt.get("before", {}).get("stdout", "{}" )).get("status")
            after_status = json.loads(receipt["after"].get("stdout", "{}")).get("status")
            receipt["system_install_observed"] = before_status == "uninstalled" and after_status == "installed"
        except (ValueError, TypeError):
            receipt["system_install_observed"] = None
        receipt["finished_at_utc"] = datetime.now(timezone.utc).isoformat()
        (run / "receipt.json").write_text(json.dumps(receipt, indent=2))
    print(json.dumps({"receipt": str(run / "receipt.json"), "status": receipt["status"]}))
    return 0 if receipt["status"] == "export_complete" else 1


if __name__ == "__main__":
    raise SystemExit(main())
