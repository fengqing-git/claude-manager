"""Create a new owner-protected diagnostic config without changing existing files."""

import ctypes as c
import json

from win_api import DWORD, HANDLE, INVALID, Security, WinApi


def create(path, value):
    data = json.dumps(value, separators=(",", ":")).encode()
    if not 0 < len(data) <= 16384:
        raise ValueError("Bounded private fixture configuration required")
    api = WinApi()
    sid = api.current_sid()
    descriptor = HANDLE()
    api.require(api.advapi.ConvertStringSecurityDescriptorToSecurityDescriptorW(
        "O:" + sid + "G:" + sid + "D:P(A;;GA;;;" + sid + ")", 1, c.byref(descriptor), None), "private_config_security")
    attributes = Security(c.sizeof(Security), descriptor, False)
    handle = None
    try:
        handle = api.kernel.CreateFileW(str(path), 0xc0020000, 1, c.byref(attributes), 1, 0x00200080, None)
        if handle in (None, INVALID):
            raise OSError(c.get_last_error(), "New private config creation failed")
        count = DWORD()
        api.require(api.kernel.WriteFile(handle, data, len(data), c.byref(count), None), "private_config_write")
        if count.value != len(data):
            raise OSError("Private config write was incomplete")
        api.kernel.FlushFileBuffers.argtypes = [HANDLE]
        api.kernel.FlushFileBuffers.restype = c.c_int32
        api.require(api.kernel.FlushFileBuffers(handle), "private_config_flush")
    finally:
        api.close(handle)
        api.kernel.LocalFree(descriptor)
    if path.stat().st_nlink != 1 or path.stat().st_size != len(data):
        raise ValueError("Private config physical file shape differs")
