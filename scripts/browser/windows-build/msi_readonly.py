"""Query only File and Media metadata; never invoke Windows Installer actions."""

from __future__ import annotations

import ctypes
from ctypes import wintypes
import hashlib
import json
from pathlib import Path

from prepare_support import checked_path, read_json


def query(database, sql, columns):
    library = ctypes.WinDLL("msi.dll")
    handle = wintypes.UINT
    library.MsiOpenDatabaseW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR, ctypes.POINTER(handle)]
    library.MsiDatabaseOpenViewW.argtypes = [handle, wintypes.LPCWSTR, ctypes.POINTER(handle)]
    library.MsiViewExecute.argtypes = [handle, handle]
    library.MsiViewFetch.argtypes = [handle, ctypes.POINTER(handle)]
    library.MsiRecordGetStringW.argtypes = [handle, wintypes.UINT, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
    library.MsiCloseHandle.argtypes = [handle]
    for name in ("MsiOpenDatabaseW", "MsiDatabaseOpenViewW", "MsiViewExecute", "MsiViewFetch",
                 "MsiRecordGetStringW", "MsiCloseHandle"):
        getattr(library, name).restype = wintypes.UINT

    def require(code):
        if code:
            raise OSError(code, "Read-only MSI metadata query failed")

    opened = handle()
    view = handle()
    rows = []
    require(library.MsiOpenDatabaseW(str(database), None, ctypes.byref(opened)))
    try:
        require(library.MsiDatabaseOpenViewW(opened, sql, ctypes.byref(view)))
        try:
            require(library.MsiViewExecute(view, 0))
            while True:
                record = handle()
                code = library.MsiViewFetch(view, ctypes.byref(record))
                if code == 259:
                    break
                require(code)
                try:
                    if len(rows) >= 10000:
                        raise ValueError("MSI metadata row limit exceeded")
                    row = []
                    for index in range(1, columns + 1):
                        text = ctypes.create_unicode_buffer(8192)
                        length = wintypes.DWORD(len(text))
                        require(library.MsiRecordGetStringW(record, index, text, ctypes.byref(length)))
                        row.append(text.value)
                    rows.append(row)
                finally:
                    library.MsiCloseHandle(record)
        finally:
            library.MsiCloseHandle(view)
    finally:
        library.MsiCloseHandle(opened)
    return rows


def main():
    root = checked_path(Path(__file__).resolve().parent)
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign MSI workspace")
    database = root / "debugger-source-sftp/X64 Debuggers And Tools-x64_en-us.msi"
    checked_path(database.parent)
    if database.is_symlink() or not database.is_file() or database.stat().st_size != 45678592:
        raise ValueError("Pinned debugger MSI required")
    if hashlib.sha256(database.read_bytes()).hexdigest() != "7f51645f717083393fb50708ff9e57bb1c3475e50d74d88828427817e532cc99":
        raise ValueError("Debugger MSI differs from the verified SDK image member")
    files = query(database, "SELECT `File`,`FileName`,`FileSize`,`Version`,`Sequence`,`Component_` FROM `File`", 6)
    media = query(database, "SELECT `DiskId`,`LastSequence`,`Cabinet` FROM `Media`", 3)
    components = query(database, "SELECT `Component`,`Directory_` FROM `Component`", 2)
    directories = query(database, "SELECT `Directory`,`Directory_Parent`,`DefaultDir` FROM `Directory`", 3)
    report = {"installer_executed": False, "database_mode": "read_only", "file_rows": len(files),
              "files": [row for row in files if row[1].split("|")[-1].casefold() in
                        {"dbghelp.dll", "dbgcore.dll", "symsrv.dll"}],
              "media": media, "components": components, "directories": directories}
    (root / "debuggers-msi-metadata.json").write_text(json.dumps(report, indent=2))
    print(json.dumps({key: value for key, value in report.items() if key not in {"components", "directories"}}, indent=2))


if __name__ == "__main__":
    main()
