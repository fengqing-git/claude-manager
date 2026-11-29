"""Read only Windows security descriptors and numeric x64 PE version resources."""

import ctypes as c
import hashlib
import struct

from win_api import BOOL, DWORD, HANDLE, NativeError


def acl_digest(path):
    api = c.WinDLL("advapi32.dll", use_last_error=True, winmode=0x800)
    query = api.GetFileSecurityW
    query.restype, query.argtypes = BOOL, [c.c_wchar_p, DWORD, HANDLE, DWORD, c.POINTER(DWORD)]
    size = DWORD()
    query(str(path), 7, None, 0, c.byref(size))
    if not 20 <= size.value <= 65536:
        raise ValueError("Bounded source owner/group/DACL metadata required")
    buffer = c.create_string_buffer(size.value)
    if not query(str(path), 7, buffer, size.value, c.byref(size)):
        raise NativeError("source_acl_query", c.get_last_error())
    return hashlib.sha256(buffer.raw[:size.value]).hexdigest()


def numeric_version(path):
    with path.open("rb") as stream:
        header = stream.read(64)
        if len(header) != 64 or header[:2] != b"MZ":
            raise ValueError("A real x64 PE Core is required")
        offset = struct.unpack_from("<I", header, 0x3c)[0]
        if not 64 <= offset <= min(path.stat().st_size - 24, 1024 * 1024):
            raise ValueError("Bounded PE header required")
        stream.seek(offset)
        pe = stream.read(24)
        if len(pe) != 24 or pe[:4] != b"PE\0\0" or struct.unpack_from("<H", pe, 4)[0] != 0x8664:
            raise ValueError("The Core executable is not an AMD64 image")
    api = c.WinDLL("version.dll", use_last_error=True, winmode=0x800)
    api.GetFileVersionInfoSizeW.restype = DWORD
    api.GetFileVersionInfoSizeW.argtypes = [c.c_wchar_p, c.POINTER(DWORD)]
    api.GetFileVersionInfoW.restype = BOOL
    api.GetFileVersionInfoW.argtypes = [c.c_wchar_p, DWORD, DWORD, HANDLE]
    api.VerQueryValueW.restype = BOOL
    api.VerQueryValueW.argtypes = [HANDLE, c.c_wchar_p, c.POINTER(HANDLE), c.POINTER(DWORD)]
    unused = DWORD()
    size = api.GetFileVersionInfoSizeW(str(path), c.byref(unused))
    if not 52 <= size <= 16 * 1024 * 1024:
        raise ValueError("Bounded numeric Core version resource required")
    buffer = c.create_string_buffer(size)
    if not api.GetFileVersionInfoW(str(path), 0, size, buffer):
        raise NativeError("core_version_resource", c.get_last_error())
    address, length = HANDLE(), DWORD()
    if not api.VerQueryValueW(buffer, "\\", c.byref(address), c.byref(length)) or length.value < 52:
        raise ValueError("Missing numeric Core version resource")
    words = (DWORD * 13).from_address(address.value)
    if words[0] != 0xfeef04bd:
        raise ValueError("Numeric version resource signature differs")
    return ".".join(str(value) for value in (words[2] >> 16, words[2] & 0xffff,
                                             words[3] >> 16, words[3] & 0xffff))
