"""Enforce the unchanged disk policy through a private Windows Kernel Job."""

import hashlib
import os
from pathlib import Path
import shutil
import stat
import subprocess
import time

from prepare_support import checked_path, read_json
from space_guard import GIB, require_space

_launcher = None
_roots = ()


def configure(previous, root):
    global _launcher, _roots
    if os.name != "nt":
        raise RuntimeError("The private Kernel Job guard is Windows-only")
    directory = checked_path(previous / "build-job/attempt-1")
    report = read_json(directory / "receipt.json")
    verification = report.get("verification", {})
    candidate = directory / "build-job.exe"
    info = candidate.lstat()
    if (report.get("owner") != "claude-manager/windows-build-job-v1" or report.get("status") != "ready"
            or report.get("compile_exit") != 0 or report.get("pid_tree_used") is not False
            or not all(verification.get(name) is True for name in
                       ("argv_cwd_preserved", "binary_stdio_exit42", "stdio_handle_whitelist"))
            or any(verification.get(name) != {"child_and_grandchild_exited": True,
                    "positive_control_alive": True, "termination": mode, "pid_tree_used": False}
                   for name, mode in (("cancellation", "popen_held_handle_terminate"),
                                      ("parent_death", "parent_natural_exit")))
            or candidate.is_symlink() or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400
            or hashlib.sha256(candidate.read_bytes()).hexdigest() != report.get("launcher_sha256")):
        raise ValueError("The real private Kernel Job launcher has not passed its scope controls")
    _launcher, _roots = candidate, (previous, root)


def launcher():
    if _launcher is None:
        raise RuntimeError("Configure the verified private Kernel Job before running a child")
    return _launcher


def guarded_run(arguments, cwd, budget_root, policy, env, log):
    executable = Path(arguments[0])
    checked_path(executable.parent)
    if not executable.is_absolute() or not any(executable.is_relative_to(root) for root in _roots):
        raise ValueError("A build child must be inside the exact owned roots")
    require_space(budget_root, policy)
    child = subprocess.Popen([str(launcher()), *arguments], cwd=cwd, env=env,
                             stdout=log, stderr=subprocess.STDOUT)
    last_usage = 0.0
    try:
        while child.poll() is None:
            if shutil.disk_usage(budget_root).free <= (policy.headroom_gib + policy.margin_gib) * GIB:
                raise RuntimeError("Disk guard reached the reserved free-space margin")
            now = time.monotonic()
            if now - last_usage >= 5:
                require_space(budget_root, policy)
                last_usage = now
            time.sleep(.5)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, arguments)
        return require_space(budget_root, policy)
    except BaseException:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=10)
        raise
