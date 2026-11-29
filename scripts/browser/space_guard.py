"""Bound only subprocesses started by the browser source preparation tool."""

import os
import shutil
import signal
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

GIB = 1024 ** 3


@dataclass(frozen=True)
class SpacePolicy:
    budget_gib: int = 70
    headroom_gib: int = 32
    margin_gib: int = 5

    def __post_init__(self):
        if not 5 < self.budget_gib <= 128:
            raise ValueError("The task budget must be greater than 5 and at most 128 GiB")
        if self.headroom_gib < 32 or self.margin_gib != 5:
            raise ValueError("Keep at least 32 GiB headroom and the fixed 5 GiB margin")
        if self.budget_gib > 70 and self.headroom_gib < 64:
            raise ValueError("A task budget above 70 GiB requires at least 64 GiB headroom")


def add_arguments(parser):
    parser.add_argument("--budget-gib", type=int, default=70,
                        help="Task limit (default 70; at most 128 GiB with 64 GiB headroom)")
    parser.add_argument("--headroom-gib", type=int, default=32,
                        help="Free-space headroom, plus the fixed 5 GiB margin (default 32)")


def directory_usage(root):
    root = Path(root)
    if not root.exists():
        return 0
    if os.name != "nt":
        for attempt in range(3):
            result = subprocess.run(
                ["du", "-sk", str(root)], capture_output=True, text=True
            )
            if result.returncode == 0:
                return int(result.stdout.split()[0]) * 1024
            errors = result.stderr.splitlines()
            if attempt == 2 or not errors or any(
                not line.endswith("No such file or directory") for line in errors
            ):
                raise subprocess.CalledProcessError(
                    result.returncode, result.args, result.stdout, result.stderr
                )
            time.sleep(0.2)
        raise RuntimeError("Could not measure the preparation directory")
    total = 0
    for directory, names, files in os.walk(root, followlinks=False):
        names[:] = [name for name in names if not (Path(directory) / name).is_symlink()]
        for name in files:
            entry = Path(directory) / name
            if not entry.is_symlink():
                try:
                    total += entry.stat().st_size
                except FileNotFoundError:
                    pass
    return total


def space_snapshot(root, policy, free_bytes=None, used_bytes=None):
    root = Path(root)
    ancestor = root
    while not ancestor.exists():
        ancestor = ancestor.parent
    free = shutil.disk_usage(ancestor).free if free_bytes is None else free_bytes
    used = directory_usage(root) if used_bytes is None else used_bytes
    reserve = (policy.headroom_gib + policy.margin_gib) * GIB
    task_limit = (policy.budget_gib - policy.margin_gib) * GIB
    return {
        "free_bytes": free,
        "task_bytes": used,
        "budget_bytes": policy.budget_gib * GIB,
        "headroom_bytes": policy.headroom_gib * GIB,
        "margin_bytes": policy.margin_gib * GIB,
        "reserved_free_bytes": reserve,
        "available_growth_bytes": max(0, min(free - reserve, task_limit - used)),
        "can_prepare": free > reserve and used < task_limit,
        "completion_guaranteed": False,
    }


def require_space(root, policy):
    snapshot = space_snapshot(root, policy)
    if not snapshot["can_prepare"]:
        raise RuntimeError(
            "Disk guard refused preparation: "
            f"free={snapshot['free_bytes'] / GIB:.2f} GiB, "
            f"task={snapshot['task_bytes'] / GIB:.2f} GiB"
        )
    return snapshot


def terminate_owned(child):
    if child.poll() is not None:
        return
    if os.name == "nt":
        subprocess.run(
            ["taskkill", "/PID", str(child.pid), "/T", "/F"],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        child.wait(timeout=10)
        return
    os.killpg(child.pid, signal.SIGTERM)
    try:
        child.wait(timeout=5)
    except subprocess.TimeoutExpired:
        os.killpg(child.pid, signal.SIGKILL)
        child.wait(timeout=5)


def guarded_run(arguments, cwd, budget_root, policy, env, log):
    require_space(budget_root, policy)
    options = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if os.name == "nt" else {"start_new_session": True}
    child = subprocess.Popen(
        arguments, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT, **options
    )
    last_usage = 0.0
    try:
        while child.poll() is None:
            if shutil.disk_usage(budget_root).free <= (policy.headroom_gib + policy.margin_gib) * GIB:
                raise RuntimeError("Disk guard reached the reserved free-space margin")
            now = time.monotonic()
            if now - last_usage >= 5:
                require_space(budget_root, policy)
                last_usage = now
            time.sleep(0.5)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, arguments)
        return require_space(budget_root, policy)
    except BaseException:
        terminate_owned(child)
        raise
