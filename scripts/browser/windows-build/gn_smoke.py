"""Run an unpatched GN generation smoke in its own output directory with preserved receipts."""

from __future__ import annotations

from datetime import datetime, timezone
import hashlib
import json

from native_args import smoke_args
from native_context import REVISION, context, file_hash, git, install_budget
from prepare_support import atomic_json, checked_path, preparation_lock
from space_guard import SpacePolicy, require_space
from toolchain_config import extended
from windows_job_guard import guarded_run, launcher


def main():
    previous, root, work, source, _, environment, guard = context(require_patches=False)
    if git(source, environment, "status", "--porcelain", "--untracked-files=no"):
        raise ValueError("The GN smoke requires an unpatched pinned checkout")
    install_budget(previous, root, work.parent, guard)
    arguments = smoke_args()
    output = checked_path(source / "out/CmSmokeWindows")
    gn = source / "buildtools/win/gn.exe"
    if gn.is_symlink() or not gn.is_file():
        raise ValueError("The pinned GN binary is required")
    dispatcher = extended(previous)
    state = checked_path(root / "gn-smoke")
    state.mkdir(exist_ok=True)
    name = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ") + "-gen"
    command = [str(gn), "gen", str(output), "--fail-on-unused-args", "--script-executable=" + str(dispatcher)]
    report = {"owner": "claude-manager/windows-gn-smoke-v1", "source_revision": REVISION, "stage": "gen",
              "patched": False, "commands": [command], "cwd": str(source), "log": str(state / (name + ".log")),
              "build_args": arguments, "build_args_sha256": hashlib.sha256(arguments.encode()).hexdigest(),
              "gn_sha256": file_hash(gn), "script_executable": str(dispatcher),
              "script_executable_sha256": file_hash(dispatcher),
              "win_toolchain_json_sha256": file_hash(source / "build/win_toolchain.json"),
              "job_launcher": str(launcher()), "job_launcher_sha256": file_hash(launcher()),
              "status": "running", "compile": "not_run", "native_tests": "not_run", "runtime_gate": "not_run"}
    with preparation_lock(work.parent):
        if output.exists():
            raise ValueError("Preserve the existing GN smoke output")
        output.mkdir(parents=True)
        (output / "args.gn").write_bytes(arguments.encode())
        report["space_before"] = require_space(work.parent, SpacePolicy())
        receipt = state / (name + ".json")
        atomic_json(receipt, report)
        try:
            with (state / (name + ".log")).open("xb") as stream:
                guarded_run(command, source, work.parent, SpacePolicy(), environment, stream)
            for generated in ("build.ninja", "build.ninja.d", "toolchain.ninja", "args.gn"):
                if file_hash(output / generated) is None:
                    raise ValueError("GN did not produce " + generated)
            report["generated"] = {item: file_hash(output / item) for item in ("args.gn", "build.ninja")}
            report["status"] = "complete"
            report["returncode"] = 0
        except BaseException as error:
            report["status"] = "failed_preserved"
            report["error_type"] = type(error).__name__
            raise
        finally:
            try:
                report["space_after"] = guard()
            except (OSError, ValueError) as error:
                report["space_after_error"] = str(error)
                report["status"] = "failed_preserved"
            atomic_json(receipt, report)
            print(json.dumps({"receipt": str(receipt), "status": report["status"], "runtime_gate": "not_run"}))


if __name__ == "__main__":
    main()
