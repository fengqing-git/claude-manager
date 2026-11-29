"""Inspect an ordinary x64 PE and its numeric Windows version resource."""

from __future__ import annotations

import ctypes
from ctypes import wintypes
import struct


def version(path):
    with path.open("rb") as stream:
        header = stream.read(64)
        if len(header) != 64 or header[:2] != b"MZ":
            raise ValueError("An x64 PE executable is required")
        offset = struct.unpack_from("<I", header, 0x3C)[0]
        if not 64 <= offset <= min(path.stat().st_size - 24, 1024 * 1024):
            raise ValueError("The PE header offset is outside the image")
        stream.seek(offset)
        pe = stream.read(24)
        if pe[:4] != b"PE\0\0" or struct.unpack_from("<H", pe, 4)[0] != 0x8664:
            raise ValueError("The executable is not a Windows x64 image")
    api = ctypes.WinDLL("version.dll", use_last_error=True, winmode=0x800)
    api.GetFileVersionInfoSizeW.argtypes = [wintypes.LPCWSTR, ctypes.POINTER(wintypes.DWORD)]
    api.GetFileVersionInfoSizeW.restype = wintypes.DWORD
    api.GetFileVersionInfoW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, wintypes.LPVOID]
    api.GetFileVersionInfoW.restype = wintypes.BOOL
    api.VerQueryValueW.argtypes = [wintypes.LPCVOID, wintypes.LPCWSTR,
                                 ctypes.POINTER(wintypes.LPVOID), ctypes.POINTER(wintypes.UINT)]
    api.VerQueryValueW.restype = wintypes.BOOL
    unused = wintypes.DWORD()
    size = api.GetFileVersionInfoSizeW(str(path), ctypes.byref(unused))
    if not 52 <= size <= 16 * 1024 * 1024:
        raise ValueError("A bounded numeric Windows version resource is required")
    buffer = ctypes.create_string_buffer(size)
    if not api.GetFileVersionInfoW(str(path), 0, size, buffer):
        raise ctypes.WinError(ctypes.get_last_error())
    address, length = wintypes.LPVOID(), wintypes.UINT()
    if not api.VerQueryValueW(buffer, "\\", ctypes.byref(address), ctypes.byref(length)) or length.value < 52:
        raise ValueError("The fixed Windows version resource is missing")
    words = (ctypes.c_uint32 * 13).from_address(address.value)
    if words[0] != 0xFEEF04BD:
        raise ValueError("The Windows fixed version signature differs")
    return ".".join(str(value) for value in (words[2] >> 16, words[2] & 0xFFFF,
                                             words[3] >> 16, words[3] & 0xFFFF))
