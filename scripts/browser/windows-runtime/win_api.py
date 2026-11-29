"""Bounded local NPFS channels for a dedicated Windows diagnostic process."""

from __future__ import annotations

import ctypes as c
import math
import sys
import threading
import time
import uuid

HANDLE = c.c_void_p
DWORD = c.c_uint32
BOOL = c.c_int32
INVALID = c.c_void_p(-1).value
PENDING = 997
ABORTED = 995


class Overlapped(c.Structure):
    _fields_ = [("internal", c.c_size_t), ("internal_high", c.c_size_t),
                ("offset", DWORD), ("offset_high", DWORD), ("event", HANDLE)]


class Security(c.Structure):
    _fields_ = [("length", DWORD), ("descriptor", HANDLE), ("inherit", BOOL)]


class NativeError(OSError):
    def __init__(self, operation, code):
        self.operation = operation
        self.code = code
        super().__init__(code, "Private Windows operation failed: " + operation)


class WinApi:
    def __init__(self):
        if sys.platform != "win32" or c.sizeof(HANDLE) != 8:
            raise RuntimeError("This diagnostic requires native Windows x64")
        self.kernel = c.WinDLL("kernel32", use_last_error=True)
        self.advapi = c.WinDLL("advapi32", use_last_error=True)
        declarations = {
            "CreateNamedPipeW": (HANDLE, [c.c_wchar_p, DWORD, DWORD, DWORD, DWORD, DWORD, DWORD, c.POINTER(Security)]),
            "CreateFileW": (HANDLE, [c.c_wchar_p, DWORD, DWORD, c.POINTER(Security), DWORD, DWORD, HANDLE]),
            "ConnectNamedPipe": (BOOL, [HANDLE, c.POINTER(Overlapped)]),
            "ReadFile": (BOOL, [HANDLE, HANDLE, DWORD, c.POINTER(DWORD), c.POINTER(Overlapped)]),
            "WriteFile": (BOOL, [HANDLE, HANDLE, DWORD, c.POINTER(DWORD), c.POINTER(Overlapped)]),
            "CreateEventW": (HANDLE, [HANDLE, BOOL, BOOL, c.c_wchar_p]),
            "WaitForSingleObject": (DWORD, [HANDLE, DWORD]),
            "CancelIoEx": (BOOL, [HANDLE, c.POINTER(Overlapped)]),
            "GetOverlappedResult": (BOOL, [HANDLE, c.POINTER(Overlapped), c.POINTER(DWORD), BOOL]),
            "SetHandleInformation": (BOOL, [HANDLE, DWORD, DWORD]),
            "CloseHandle": (BOOL, [HANDLE]), "LocalFree": (HANDLE, [HANDLE]),
            "GetCurrentProcess": (HANDLE, []), "GetProcessId": (DWORD, [HANDLE]),
            "IsWow64Process2": (BOOL, [HANDLE, c.POINTER(c.c_uint16), c.POINTER(c.c_uint16)]),
            "CreateJobObjectW": (HANDLE, [HANDLE, c.c_wchar_p]),
            "GetExitCodeProcess": (BOOL, [HANDLE, c.POINTER(DWORD)]),
            "TerminateJobObject": (BOOL, [HANDLE, DWORD]),
            "QueryInformationJobObject": (BOOL, [HANDLE, c.c_int, HANDLE, DWORD, c.POINTER(DWORD)]),
        }
        for name, (result, arguments) in declarations.items():
            function = getattr(self.kernel, name)
            function.restype, function.argtypes = result, arguments
        convert = self.advapi.ConvertStringSecurityDescriptorToSecurityDescriptorW
        convert.restype = BOOL
        convert.argtypes = [c.c_wchar_p, DWORD, c.POINTER(HANDLE), c.POINTER(DWORD)]
        for name, result, arguments in (
                ("OpenProcessToken", BOOL, [HANDLE, DWORD, c.POINTER(HANDLE)]),
                ("GetTokenInformation", BOOL, [HANDLE, c.c_int, HANDLE, DWORD, c.POINTER(DWORD)]),
                ("ConvertSidToStringSidW", BOOL, [HANDLE, c.POINTER(HANDLE)])):
            function = getattr(self.advapi, name)
            function.restype, function.argtypes = result, arguments

    def architecture(self):
        process, native = c.c_uint16(), c.c_uint16()
        self.require(self.kernel.IsWow64Process2(self.kernel.GetCurrentProcess(),
                                                c.byref(process), c.byref(native)), "own_native_architecture")
        return {"target": "windows-x64", "pointer_bits": c.sizeof(HANDLE) * 8,
                "process_machine": process.value, "native_machine": native.value,
                "native_amd64": native.value == 0x8664,
                "process_amd64": (process.value or native.value) == 0x8664}

    def current_sid(self):
        token = HANDLE()
        self.require(self.advapi.OpenProcessToken(self.kernel.GetCurrentProcess(), 8, c.byref(token)), "own_token")
        text = HANDLE()
        try:
            size = DWORD()
            self.advapi.GetTokenInformation(token, 1, None, 0, c.byref(size))
            if not 1 <= size.value <= 65536:
                raise ValueError("Invalid token metadata bound")
            data = c.create_string_buffer(size.value)
            self.require(self.advapi.GetTokenInformation(token, 1, data, size, c.byref(size)), "own_token_user")
            sid = HANDLE.from_buffer(data).value
            self.require(self.advapi.ConvertSidToStringSidW(sid, c.byref(text)), "own_sid")
            return c.wstring_at(text)
        finally:
            self.close(token.value)
            if text.value:
                self.kernel.LocalFree(text)

    def require(self, value, operation):
        if not value:
            raise NativeError(operation, c.get_last_error())
        return value

    def close(self, handle):
        if handle not in (None, 0, INVALID):
            self.kernel.CloseHandle(handle)

    def local_pair(self, sid, asynchronous_client):
        if not isinstance(sid, str) or not sid.startswith("S-1-") or any(char not in "S-0123456789" for char in sid):
            raise ValueError("A native current-user SID is required")
        name = "\\\\.\\pipe\\cm-browser-gate-" + uuid.uuid4().hex
        descriptor = HANDLE()
        self.require(self.advapi.ConvertStringSecurityDescriptorToSecurityDescriptorW(
            "D:P(A;;GA;;;" + sid + ")", 1, c.byref(descriptor), None), "pipe_security")
        attributes = Security(c.sizeof(Security), descriptor, False)
        server = self.kernel.CreateNamedPipeW(name, 3 | 0x40000000 | 0x80000,
                                             0x8, 1, 65536, 65536, 0, c.byref(attributes))
        server_error = c.get_last_error()
        self.kernel.LocalFree(descriptor)
        if server in (None, INVALID):
            raise NativeError("create_pipe", server_error)
        event = self.kernel.CreateEventW(None, True, False, None)
        if not event:
            error = c.get_last_error()
            self.close(server)
            raise NativeError("connect_event", error)
        operation = Overlapped(event=event)
        pending = False
        client = None
        try:
            connected = self.kernel.ConnectNamedPipe(server, c.byref(operation))
            error = c.get_last_error()
            if not connected and error not in (PENDING, 535):
                raise NativeError("connect_pipe", error)
            pending = not connected and error == PENDING
            inheritance = Security(c.sizeof(Security), None, True)
            client = self.kernel.CreateFileW(name, 0xC0000000, 0, c.byref(inheritance),
                                            3, 0x40000000 if asynchronous_client else 0, None)
            if client in (None, INVALID):
                raise NativeError("open_client", c.get_last_error())
            if pending:
                if self.kernel.WaitForSingleObject(event, 5000) != 0:
                    raise TimeoutError("Private pipe connect timed out")
                count = DWORD()
                self.require(self.kernel.GetOverlappedResult(server, c.byref(operation), c.byref(count), False),
                             "connect_complete")
                pending = False
            return PipeEnd(self, server), PipeEnd(self, client, asynchronous_client)
        except BaseException:
            if pending:
                self.kernel.CancelIoEx(server, c.byref(operation))
                count = DWORD()
                self.kernel.GetOverlappedResult(server, c.byref(operation), c.byref(count), True)
            self.close(client)
            self.close(server)
            raise
        finally:
            self.close(event)


class PipeEnd:
    def __init__(self, api, handle, asynchronous=True):
        self.api, self.handle = api, handle
        self.asynchronous = asynchronous
        self.closed = False
        self.active = 0
        self.condition = threading.Condition()

    def _io(self, reading, data, timeout):
        length = data if reading else len(data)
        if not self.asynchronous or type(length) is not int or not 1 <= length <= 65536:
            raise ValueError("Bounded overlapped server I/O is required")
        if timeout is not None and not 0 < timeout <= 900:
            raise TimeoutError("Private pipe deadline expired")
        buffer = c.create_string_buffer(length) if reading else c.create_string_buffer(data)
        event = self.api.kernel.CreateEventW(None, True, False, None)
        self.api.require(event, "io_event")
        operation = Overlapped(event=event)
        count = DWORD()
        issued = False
        try:
            with self.condition:
                if self.closed:
                    raise NativeError("closed_pipe", ABORTED)
                self.active += 1
                issued = True
                function = self.api.kernel.ReadFile if reading else self.api.kernel.WriteFile
                complete = function(self.handle, buffer, length, c.byref(count), c.byref(operation))
                error = c.get_last_error()
            if not complete:
                if error != PENDING:
                    raise NativeError("read_pipe" if reading else "write_pipe", error)
                milliseconds = 0xffffffff if timeout is None else max(1, math.ceil(timeout * 1000))
                if self.api.kernel.WaitForSingleObject(event, milliseconds) != 0:
                    self.api.kernel.CancelIoEx(self.handle, c.byref(operation))
                    self.api.kernel.GetOverlappedResult(self.handle, c.byref(operation), c.byref(count), True)
                    raise TimeoutError("Private pipe I/O timed out")
                self.api.require(self.api.kernel.GetOverlappedResult(
                    self.handle, c.byref(operation), c.byref(count), False), "io_complete")
            if not 0 < count.value <= length:
                raise NativeError("closed_pipe", 109)
            return buffer.raw[:count.value] if reading else count.value
        finally:
            self.api.close(event)
            if issued:
                with self.condition:
                    self.active -= 1
                    self.condition.notify_all()

    def read_some(self, limit=65536, timeout=20):
        return self._io(True, limit, timeout)

    def read_exact(self, count, timeout=None):
        if type(count) is not int or not 1 <= count <= 65536:
            raise ValueError("Invalid private read size")
        deadline = None if timeout is None else time.monotonic() + timeout
        data = bytearray()
        while len(data) < count:
            remaining = None if deadline is None else deadline - time.monotonic()
            data.extend(self.read_some(count - len(data), remaining))
        return bytes(data)

    def write_all(self, data, timeout=20):
        if not isinstance(data, bytes) or not 0 < len(data) <= 65540:
            raise ValueError("Invalid private write size")
        deadline = time.monotonic() + timeout
        offset = 0
        while offset < len(data):
            offset += self._io(False, data[offset:offset + 65536], deadline - time.monotonic())

    def close(self):
        with self.condition:
            if self.closed:
                return
            self.closed = True
            if self.active:
                self.api.kernel.CancelIoEx(self.handle, None)
            deadline = time.monotonic() + 5
            while self.active:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise RuntimeError("Private pipe cancellation did not complete")
                self.condition.wait(remaining)
            self.api.close(self.handle)
            self.handle = None
