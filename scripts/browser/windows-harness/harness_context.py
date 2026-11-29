"""Exact owned Rust subdirectory and the shared fresh-stat build budget."""

from __future__ import annotations

import ctypes as c
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import shutil
import stat
import sys
import uuid

OLD = Path("D:/cm-browser-core-gate/a439552780d64d54903e6a61a5c29647")
TARGET_CAP = 2 * 1024**3
RUST_CAP = 1536 * 1024**2
LOG_RESERVE = 64 * 1024**2
FLOOR = 37 * 1024**3


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        while block := stream.read(1024 * 1024):
            value.update(block)
    return value.hexdigest()


def ordinary(path):
    if path.resolve(strict=True) != path:
        raise ValueError("Canonical owned harness path required")
    for part in (path, *path.parents):
        info = part.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise ValueError("Reparse harness path refused")


def read_json(path):
    ordinary(path)
    info = path.stat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= 8 * 1024**2:
        raise ValueError("Bounded single-link harness metadata required")
    return json.loads(path.read_bytes())


def owned():
    root = Path(__file__).resolve().parent.parent
    if sys.platform != "win32" or root.parent != OLD / "rust-harness" or not re.fullmatch(r"[0-9a-f]{32}", root.name):
        raise ValueError("Only the exact owned Windows Rust task is accepted")
    ordinary(root)
    if read_json(root / ".cm-browser-rust-harness.json") != {
            "owner": "claude-manager/windows-rust-harness-v1", "run_id": root.name}:
        raise ValueError("Foreign Rust harness root")
    for name, expected in read_json(root / "tools-manifest.json").items():
        if not re.fullmatch(r"[a-z_]+\.(?:py|cc)", name):
            raise ValueError("Unexpected owned tool path")
        path = root / "tools" / name
        ordinary(path)
        if digest(path) != expected:
            raise ValueError("Owned Rust tool bytes changed")
    sys.path.append(str(OLD))
    spec = importlib.util.spec_from_file_location("owned_rust_shared_budget", OLD / "archive_workspace_v2.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    previous, _, guard = module.owned_workspace()
    if previous != OLD:
        raise ValueError("Rust task is outside the authenticated build budget")
    return root, guard


def budget(guard, root, prospective=0, reserve=TARGET_CAP + LOG_RESERVE):
    value = guard()
    if value["available_growth_bytes"] < prospective + reserve or shutil.disk_usage(root).free < FLOOR + prospective + reserve:
        raise ValueError("Shared task budget cannot reserve this Rust operation")
    return value


def usage(directory):
    total = 0
    if directory.exists():
        ordinary(directory)
        for path in directory.rglob("*"):
            try:
                info = path.lstat()
            except FileNotFoundError:
                continue
            if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
                raise ValueError("Reparse Rust build output refused")
            if stat.S_ISREG(info.st_mode):
                total += info.st_size
    return total


def record(root, label, value):
    path = root / "state" / (label + "-" + uuid.uuid4().hex + ".json")
    with path.open("x") as stream:
        json.dump(value, stream, indent=2)
    return path


def architecture():
    kernel = c.WinDLL("kernel32", use_last_error=True, winmode=0x800)
    kernel.GetCurrentProcess.restype = c.c_void_p
    kernel.IsWow64Process2.argtypes = [c.c_void_p, c.POINTER(c.c_uint16), c.POINTER(c.c_uint16)]
    kernel.IsWow64Process2.restype = c.c_int32
    process, native = c.c_uint16(), c.c_uint16()
    if not kernel.IsWow64Process2(kernel.GetCurrentProcess(), c.byref(process), c.byref(native)):
        raise OSError(c.get_last_error(), "Native Rust architecture query failed")
    if c.sizeof(c.c_void_p) != 8 or native.value != 0x8664 or process.value not in (0, 0x8664):
        raise ValueError("Native AMD64 Windows and task process required")
    return {"pointer_bits": 64, "process_machine": process.value, "native_machine": native.value}
