"""Verify real Job cancellation, parent death, argv, streams and handle isolation."""

from __future__ import annotations

import ctypes
from ctypes import wintypes
import hashlib
import json
from pathlib import Path
import subprocess
import time
import uuid


class SECURITY_ATTRIBUTES(ctypes.Structure):
    _fields_ = [("length", wintypes.DWORD), ("security", wintypes.LPVOID), ("inherit", wintypes.BOOL)]


def api():
    kernel = ctypes.WinDLL("kernel32", use_last_error=True, winmode=0x800)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.GetProcessTimes.argtypes = [wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)] * 4)]
    kernel.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
    kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel.WaitForSingleObject.restype = wintypes.DWORD
    kernel.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CreateEventW.argtypes = [ctypes.POINTER(SECURITY_ATTRIBUTES), wintypes.BOOL, wintypes.BOOL, wintypes.LPCWSTR]
    kernel.CreateEventW.restype = wintypes.HANDLE
    return kernel


def creation(kernel, handle):
    times = [wintypes.FILETIME() for _ in range(4)]
    if not kernel.GetProcessTimes(handle, *[ctypes.byref(t) for t in times]):
        raise ctypes.WinError(ctypes.get_last_error())
    return (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime


def identified(kernel, path, executable, minimum):
    until = time.monotonic() + 15
    while True:
        try:
            data = json.loads(path.read_text())
            break
        except (FileNotFoundError, json.JSONDecodeError):
            if time.monotonic() > until:
                raise TimeoutError("The dedicated job child did not identify itself")
            time.sleep(.03)
    handle = kernel.OpenProcess(0x100000 | 0x1000 | 1, False, data["pid"])
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        length = wintypes.DWORD(32768)
        image = ctypes.create_unicode_buffer(length.value)
        if not kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(length)):
            raise ctypes.WinError(ctypes.get_last_error())
        actual = Path(image.value)
        born = creation(kernel, handle)
        if (actual.resolve() != executable.resolve() or born != data["created"] or born < minimum
                or hashlib.sha256(actual.read_bytes()).digest() != hashlib.sha256(executable.read_bytes()).digest()):
            raise ValueError("The fixture PID image or creation time differs")
        return handle
    except BaseException:
        kernel.CloseHandle(handle)
        raise


def trial(kernel, launcher, python, fixture, directory, environment, positive, parent_death):
    directory.mkdir()
    handles = []
    process = None
    with (directory / "output.log").open("xb") as stream:
        try:
            arguments = ([str(python), str(fixture), "parent", str(launcher), str(python), str(directory)]
                         if parent_death else [str(launcher), str(python), str(fixture), "tree", str(directory)])
            process = subprocess.Popen(arguments, cwd=directory, env=environment, stdout=stream, stderr=subprocess.STDOUT)
            minimum = creation(kernel, process._handle)
            if parent_death:
                handles.append(identified(kernel, directory / "launcher.json", launcher, minimum))
            for name in ("child", "grandchild"):
                handles.append(identified(kernel, directory / (name + ".json"), python, minimum))
            if parent_death:
                (directory / "exit-parent").write_text("exit\n")
            else:
                process.terminate()
            process.wait(timeout=10)
            if any(kernel.WaitForSingleObject(handle, 10000) != 0 for handle in handles):
                raise RuntimeError("The dedicated Job retained a child or grandchild")
            if positive.poll() is not None or kernel.WaitForSingleObject(positive._handle, 0) != 258:
                raise RuntimeError("The independent positive-control process was affected")
            return {"child_and_grandchild_exited": True, "positive_control_alive": True,
                    "termination": "parent_natural_exit" if parent_death else "popen_held_handle_terminate",
                    "pid_tree_used": False}
        finally:
            if process is not None and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
            for handle in handles:
                if kernel.WaitForSingleObject(handle, 0) != 0:
                    kernel.TerminateProcess(handle, 74)
                    kernel.WaitForSingleObject(handle, 10000)
                kernel.CloseHandle(handle)


def verify(launcher, python, directory, environment):
    kernel = api()
    fixture = directory / "job_fixture.py"
    fixture.write_bytes((Path(__file__).parent / "job_fixture.py").read_bytes())
    samples = ["", "with spaces", 'quote"end', "C:\\space path\\", "a\\\\\"b", "測試"]
    normal = subprocess.run([str(launcher), str(python), str(fixture), "args", *samples],
                            cwd=directory, env=environment, capture_output=True, timeout=30, check=True)
    parsed = json.loads(normal.stdout)
    if parsed["args"] != samples or Path(parsed["cwd"]) != directory:
        raise ValueError("The native Job launcher changed argv or cwd")
    payload = bytes(range(256)) * 4
    result = subprocess.run([str(launcher), str(python), str(fixture), "streams"], cwd=directory,
                            env=environment, input=payload, capture_output=True, timeout=30, check=False)
    if result.returncode != 42 or result.stdout != payload or result.stderr != bytes(reversed(range(256))):
        raise ValueError("The native Job launcher changed binary streams or exit42")
    security = SECURITY_ATTRIBUTES(ctypes.sizeof(SECURITY_ATTRIBUTES), None, True)
    name = "Local\\CmBrowserBuildJob-" + uuid.uuid4().hex
    event = kernel.CreateEventW(ctypes.byref(security), True, False, name)
    if not event:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        startup = subprocess.STARTUPINFO()
        startup.lpAttributeList = {"handle_list": [event]}
        result = subprocess.run([str(launcher), str(python), str(fixture), "extra", str(event), name],
                                cwd=directory, env=environment, capture_output=True, startupinfo=startup,
                                close_fds=True, timeout=30, check=True)
        if result.stdout.strip() != b"unlisted_event_absent":
            raise ValueError("The explicit stdio whitelist was not exercised")
    finally:
        kernel.CloseHandle(event)
    with (directory / "positive.log").open("xb") as output:
        positive = subprocess.Popen([str(python), str(fixture), "wait", str(directory / "positive.json")],
                                    cwd=directory, env=environment, stdout=output, stderr=subprocess.STDOUT)
        try:
            control = identified(kernel, directory / "positive.json", python, creation(kernel, positive._handle))
            kernel.CloseHandle(control)
            cancelled = trial(kernel, launcher, python, fixture, directory / "cancel", environment, positive, False)
            orphaned = trial(kernel, launcher, python, fixture, directory / "parent-death", environment, positive, True)
        finally:
            if positive.poll() is None:
                positive.terminate()
            positive.wait(timeout=10)
    return {"argv_cwd_preserved": True, "binary_stdio_exit42": True, "stdio_handle_whitelist": True,
            "cancellation": cancelled, "parent_death": orphaned, "positive_control_cleanup": "held_handle_exited"}
