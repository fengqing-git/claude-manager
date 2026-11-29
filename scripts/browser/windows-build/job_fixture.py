"""Dedicated native-job test children; never inspect or control unrelated processes."""

import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import subprocess
import sys
import time


def api():
    kernel = ctypes.WinDLL("kernel32", use_last_error=True, winmode=0x800)
    kernel.GetProcessTimes.argtypes = [wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)] * 4)]
    return kernel


def record(path, pid, handle):
    times = [wintypes.FILETIME() for _ in range(4)]
    if not api().GetProcessTimes(handle, *[ctypes.byref(t) for t in times]):
        raise ctypes.WinError(ctypes.get_last_error())
    value = {"pid": pid, "created": (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime}
    Path(str(path) + ".tmp").write_text(json.dumps(value))
    os.replace(str(path) + ".tmp", path)


def main():
    mode, *arguments = sys.argv[1:]
    if mode == "streams":
        sys.stdout.buffer.write(sys.stdin.buffer.read())
        sys.stderr.buffer.write(bytes(reversed(range(256))))
        raise SystemExit(42)
    if mode == "args":
        print(json.dumps({"args": arguments, "cwd": os.getcwd()}))
        return
    if mode == "extra":
        kernel = api()
        kernel.OpenEventW.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.LPCWSTR]
        kernel.OpenEventW.restype = wintypes.HANDLE
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        compare = ctypes.WinDLL("kernelbase", use_last_error=True, winmode=0x800).CompareObjectHandles
        compare.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
        compare.restype = wintypes.BOOL
        expected = kernel.OpenEventW(0x100000, False, arguments[1])
        if not expected:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            if compare(expected, wintypes.HANDLE(int(arguments[0]))):
                raise RuntimeError("The launcher leaked an unlisted inheritable event")
        finally:
            kernel.CloseHandle(expected)
        print("unlisted_event_absent")
        return
    if mode == "parent":
        directory = Path(arguments[2])
        child = subprocess.Popen([arguments[0], arguments[1], __file__, "tree", str(directory)])
        record(directory / "launcher.json", child.pid, child._handle)
        while not (directory / "exit-parent").exists():
            time.sleep(.02)
        os._exit(0)
    if mode == "tree":
        directory = Path(arguments[0])
        subprocess.Popen([sys.executable, __file__, "wait", str(directory / "grandchild.json")])
        record(directory / "child.json", os.getpid(), wintypes.HANDLE(-1))
    elif mode == "wait":
        record(Path(arguments[0]), os.getpid(), wintypes.HANDLE(-1))
    else:
        raise ValueError("Unknown dedicated job fixture mode")
    time.sleep(120)


if __name__ == "__main__":
    main()
