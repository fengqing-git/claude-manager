"""Stop one receipt-identified Ninja through a validated, held process handle."""

from __future__ import annotations

import argparse
import ctypes
from ctypes import wintypes
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re
import stat
import subprocess

from prepare_support import atomic_json, checked_path, read_json


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    parser.add_argument("receipt")
    parser.add_argument("pid", type=int)
    args = parser.parse_args()
    if not 0 < args.pid < 2**32 or not re.fullmatch(r"[0-9a-f]{32}", args.run_id) or not re.fullmatch(r"[0-9]{8}T[0-9]{6}\.[0-9]{6}Z-compile\.json", args.receipt):
        raise ValueError("An exact owned compile receipt is required")
    previous = checked_path(Path("D:/cm-browser-core-gate") / args.run_id)
    source_root = checked_path(Path("D:/cmcg-" + args.run_id[:16]))
    marker = read_json(previous / ".cm-browser-core-gate.json")
    short_marker = read_json(source_root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != args.run_id:
        raise ValueError("Foreign stop workspace")
    if short_marker.get("owner") != marker["owner"] or short_marker.get("source_run_id") != args.run_id:
        raise ValueError("Foreign short stop workspace")
    state = checked_path(source_root / "r/target/browser-engine/w/native-build-win")
    receipt = read_json(state / args.receipt)
    command = receipt.get("commands", [[]])[0]
    ninja = checked_path(source_root / "r/target/browser-engine/w/src/third_party/ninja") / "ninja.exe"
    info = ninja.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or getattr(info, "st_file_attributes", 0) & 0x400:
        raise ValueError("The compile's Ninja must be an ordinary single-link image")
    if receipt.get("stage") != "compile" or receipt.get("status") != "running" or not command or Path(command[0]) != ninja:
        raise ValueError("Only an active exact Ninja compile may be stopped")
    kernel = ctypes.WinDLL("kernel32", use_last_error=True, winmode=0x800)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.GetProcessTimes.argtypes = [wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)] * 4)]
    kernel.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
    kernel.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel.WaitForSingleObject.restype = wintypes.DWORD
    shell = ctypes.WinDLL("shell32", use_last_error=True, winmode=0x800)
    shell.CommandLineToArgvW.argtypes = [wintypes.LPCWSTR, ctypes.POINTER(ctypes.c_int)]
    shell.CommandLineToArgvW.restype = ctypes.POINTER(wintypes.LPWSTR)
    kernel.LocalFree.argtypes = [wintypes.HLOCAL]
    handle = kernel.OpenProcess(0x100000 | 0x1000 | 1, False, args.pid)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        length = wintypes.DWORD(32768)
        image = ctypes.create_unicode_buffer(length.value)
        times = [wintypes.FILETIME() for _ in range(4)]
        if not kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(length)) or not kernel.GetProcessTimes(handle, *[ctypes.byref(t) for t in times]):
            raise ctypes.WinError(ctypes.get_last_error())
        created = (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime
        started = datetime.strptime(args.receipt.split("-compile")[0], "%Y%m%dT%H%M%S.%fZ").replace(tzinfo=timezone.utc)
        minimum = int((started.timestamp() + 11644473600) * 10_000_000)
        if Path(image.value).resolve() != ninja.resolve() or created < minimum:
            raise ValueError("The held handle does not identify this compile's Ninja")
        powershell = "C:/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"
        script = (f"$p=Get-CimInstance Win32_Process -Filter 'ProcessId={args.pid}';"
                  "if(!$p){throw 'Ninja exited'};[pscustomobject]@{command=$p.CommandLine;"
                  "created=$p.CreationDate.ToFileTimeUtc()}|ConvertTo-Json -Compress")
        metadata = json.loads(subprocess.check_output([powershell, "-NoProfile", "-NonInteractive", "-Command", script], text=True))
        count = ctypes.c_int()
        values = shell.CommandLineToArgvW(metadata["command"], ctypes.byref(count))
        if not values:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            actual = [values[index] for index in range(count.value)]
        finally:
            kernel.LocalFree(values)
        if actual != command or abs(created - int(metadata["created"])) > 10:
            raise ValueError("The held image, creation time and receipt argv disagree")
        checksum = hashlib.sha256(ninja.read_bytes()).hexdigest()
        report = {"owner": "claude-manager/windows-native-stop-v1", "pid": args.pid,
                  "image": str(ninja), "image_sha256": checksum, "created_filetime": created,
                  "compile_receipt": args.receipt, "receipt_argv_verified": True,
                  "pid_tree_used": False, "reason": "replace_tree_cleanup_with_private_kernel_job"}
        destination = state / (args.receipt.removesuffix(".json") + "-controlled-stop.json")
        if destination.exists():
            raise ValueError("Preserve the existing controlled-stop receipt")
        if kernel.WaitForSingleObject(handle, 0) == 0:
            report["result"] = "already_exited"
        else:
            if not kernel.TerminateProcess(handle, 60001) or kernel.WaitForSingleObject(handle, 10000) != 0:
                raise ctypes.WinError(ctypes.get_last_error())
            report.update({"result": "held_ninja_terminated", "exit_code": 60001})
        atomic_json(destination, report)
        print(json.dumps(report))
    finally:
        kernel.CloseHandle(handle)


if __name__ == "__main__":
    main()
