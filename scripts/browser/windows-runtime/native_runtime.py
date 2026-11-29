"""Own a suspended Chromium launch and inspect only members of its native job."""

from __future__ import annotations

import ctypes as c
from pathlib import Path
import time

from win_api import BOOL, DWORD, HANDLE, INVALID, NativeError, Security, WinApi


class SandboxInfo(c.Structure):
    _fields_ = [(name, DWORD) for name in ("size", "pid", "restricted", "app_container", "integrity",
                                          "elevated", "win32k_disabled", "active")] + [("created", c.c_uint64)]


class WindowInfo(c.Structure):
    _fields_ = [("size", DWORD), ("pid", DWORD), ("visible_count", DWORD),
                ("width", c.c_int32), ("height", c.c_int32)]


class Accounting(c.Structure):
    _fields_ = [(name, c.c_int64) for name in ("user", "kernel", "period_user", "period_kernel")] + [
        (name, DWORD) for name in ("page_faults", "total", "active", "terminated")]


class NativeRuntime:
    def __init__(self, root: Path):
        self.root = root.resolve(strict=True)
        self.api = WinApi()
        self.architecture = self.api.architecture()
        if not self.architecture["native_amd64"] or not self.architecture["process_amd64"]:
            raise RuntimeError("Native AMD64 host and AMD64 diagnostic process are required")
        self.library = c.WinDLL(str(self.root / "runtime_bridge.dll"), use_last_error=True)
        self.library.GateSpawnCore.restype = DWORD
        self.library.GateSpawnCore.argtypes = [c.c_wchar_p, c.c_wchar_p, c.POINTER(HANDLE), DWORD,
                                               HANDLE, HANDLE, c.POINTER(HANDLE), c.POINTER(HANDLE), c.POINTER(DWORD)]
        self.library.GateInspectProcess.restype = DWORD
        self.library.GateInspectProcess.argtypes = [HANDLE, DWORD, c.POINTER(SandboxInfo)]
        self.library.GateInspectWindow.restype = DWORD
        self.library.GateInspectWindow.argtypes = [HANDLE, DWORD, c.POINTER(WindowInfo)]
        for name in ("GateWriteSeed", "GateReadSeed"):
            function = getattr(self.library, name)
            function.restype = DWORD
            function.argtypes = [c.c_wchar_p, c.POINTER(c.c_ubyte), DWORD]

    def write_seed(self, account, seed):
        if not isinstance(seed, bytes) or len(seed) != 32:
            raise ValueError("Exactly 32 seed bytes required")
        data = (c.c_ubyte * 32).from_buffer_copy(seed)
        code = self.library.GateWriteSeed(account, data, 32)
        if code:
            raise NativeError("write_private_seed", code)

    def read_seed(self, account):
        data = (c.c_ubyte * 32)()
        code = self.library.GateReadSeed(account, data, 32)
        if code:
            raise NativeError("read_private_seed", code)
        return bytes(data)

    def spawn(self, arguments, endpoints, log: Path):
        if len(endpoints) != 4:
            raise ValueError("Exactly four private browser endpoints are required")
        from core_protection import require_core_protection
        self.protection = require_core_protection(self.root)
        attributes = Security(c.sizeof(Security), None, True)
        null = self.api.kernel.CreateFileW("NUL", 0xC0000000, 3, c.byref(attributes), 3, 0, None)
        if null in (None, INVALID):
            raise NativeError("core_null", c.get_last_error())
        stderr = None
        try:
            stderr = self.api.kernel.CreateFileW(str(log), 0x40000000, 1, c.byref(attributes), 1, 0x80, None)
            if stderr in (None, INVALID):
                raise NativeError("core_log", c.get_last_error())
            values = [endpoint.handle for endpoint in endpoints] + [null, stderr]
            if len(set(values)) != 6:
                raise ValueError("Private browser handles must be different")
            handles = (HANDLE * 6)(*values)
            process, job, pid = HANDLE(), HANDLE(), DWORD()
            code = self.library.GateSpawnCore(str(self.root / "core/chrome.exe"), arguments, handles, 6,
                                             null, stderr, c.byref(process), c.byref(job), c.byref(pid))
            if code:
                raise NativeError("spawn_core", code)
            result = OwnedCore(self, process.value, job.value, pid.value)
            result.report["wfp_admission"] = self.protection
            return result
        finally:
            self.api.close(stderr)
            self.api.close(null)


class OwnedCore:
    def __init__(self, runtime, process, job, pid):
        self.runtime, self.process, self.job, self.pid = runtime, process, job, pid
        self.closed = False
        self.report = {"exit_code": None, "forced": False, "remaining_job_processes": None}

    def inspect(self, pid):
        result = SandboxInfo(size=c.sizeof(SandboxInfo))
        code = self.runtime.library.GateInspectProcess(self.job, pid, c.byref(result))
        if code:
            raise NativeError("inspect_owned_core", code)
        return {name: getattr(result, name) for name, _ in result._fields_ if name != "size"}

    def window(self):
        result = WindowInfo(size=c.sizeof(WindowInfo))
        code = self.runtime.library.GateInspectWindow(self.job, self.pid, c.byref(result))
        if code:
            raise NativeError("inspect_owned_window", code)
        return {name: getattr(result, name) for name, _ in result._fields_ if name != "size"}

    def active_count(self):
        result = Accounting()
        self.runtime.api.require(self.runtime.api.kernel.QueryInformationJobObject(
            self.job, 1, c.byref(result), c.sizeof(result), None), "job_count")
        return result.active

    def close(self):
        if self.closed:
            return
        self.closed = True
        api = self.runtime.api
        try:
            deadline = time.monotonic() + 20
            while self.active_count() and time.monotonic() < deadline:
                time.sleep(0.05)
            if self.active_count():
                self.report["forced"] = True
                api.require(api.kernel.TerminateJobObject(self.job, 74), "terminate_owned_job")
                deadline = time.monotonic() + 5
                while self.active_count() and time.monotonic() < deadline:
                    time.sleep(0.05)
            count = self.active_count()
            code = DWORD()
            api.require(api.kernel.GetExitCodeProcess(self.process, c.byref(code)), "core_exit")
            self.report.update({"exit_code": code.value, "remaining_job_processes": count})
        finally:
            api.close(self.job)
            api.close(self.process)
