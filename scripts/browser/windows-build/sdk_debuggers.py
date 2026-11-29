"""Extract three signed debugger DLLs from the exact SDK MSI cabinet, without installation."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import struct
import subprocess

from msi_readonly import query
from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, require_space

VERSION = "10.0.28000.2270"
CABINET = "e8bc712abeffd7c9711ee3f55d4aa99b.cab"
CABINET_SHA256 = "6bd5504d4ac911d8fbf37675b65229ebfc5b8fa619c3381c29f254f21e0ad8b5"
MSI_SHA256 = "7f51645f717083393fb50708ff9e57bb1c3475e50d74d88828427817e532cc99"
FILES = {
    "fil794fdb4a4e8ce6a65f13620408aaae3f": ("dbgcore.dll", 309704, 481,
        "ac0d77dbf86dd201ded50bda379a382a1f7831fc650f57d4f84405654feb04d2"),
    "filf8d927c644b4f94753cd743319e58f07": ("symsrv.dll", 1845744, 486,
        "01ef9ebe71fbfff37ef0e9f79f344396c7c692af617fcd26246b8acecaf2702a"),
    "filfb53ea2a0e8cd4ed3cecf59eb0ad62c5": ("dbghelp.dll", 735728, 487,
        "575e0d4f2859e8b368dd3dc21e4b16e4ad4f885dceeb44abe6466cfb4e4141f5"),
}


def ordinary_bytes(path, size, digest):
    checked_path(path.parent)
    information = path.lstat()
    if (path.is_symlink() or not path.is_file() or information.st_nlink != 1
            or getattr(information, "st_file_attributes", 0) & 0x400 or information.st_size != size):
        raise ValueError("Ordinary bounded debugger data required")
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("Debugger data differs from the exact SDK image member")
    return data


def signature(path):
    literal = "'" + str(path).replace("'", "''") + "'"
    command = (
        "$ErrorActionPreference='Stop';$p=" + literal + ";$s=Get-AuthenticodeSignature -LiteralPath $p;"
        "$i=(Get-Item -LiteralPath $p).VersionInfo;"
        "[pscustomobject]@{status=[string]$s.Status;"
        "microsoft_signer=($null -ne $s.SignerCertificate -and "
        "$s.SignerCertificate.Subject -match '(?:CN|O)=Microsoft Corporation(?:,|$)');"
        "version=('{0}.{1}.{2}.{3}' -f $i.FileMajorPart,$i.FileMinorPart,$i.FileBuildPart,$i.FilePrivatePart)}|ConvertTo-Json -Compress"
    )
    result = subprocess.run(["powershell.exe", "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", command],
                            capture_output=True, text=True, timeout=60, check=True)
    report = json.loads(result.stdout)
    if report.get("status") != "Valid" or report.get("microsoft_signer") is not True:
        raise ValueError("Debugger Microsoft Authenticode verification failed")
    return report


def selected_files(database):
    files = query(database, "SELECT `File`,`FileName`,`FileSize`,`Version`,`Sequence`,`Component_` FROM `File`", 6)
    media = sorted(query(database, "SELECT `DiskId`,`LastSequence`,`Cabinet` FROM `Media`", 3), key=lambda row: int(row[1]))
    components = dict(query(database, "SELECT `Component`,`Directory_` FROM `Component`", 2))
    directories = {row[0]: row[1:] for row in query(database, "SELECT `Directory`,`Directory_Parent`,`DefaultDir` FROM `Directory`", 3)}
    selected = []
    for row in files:
        token, name, size, version, sequence, component = row
        if token not in FILES:
            continue
        expected = FILES[token]
        if (name, int(size), int(sequence), version) != (*expected[:3], VERSION):
            raise ValueError("Debugger MSI File table differs from the pinned selection")
        parts = []
        key = components[component]
        visited = set()
        while key:
            if key in visited or len(visited) >= 32:
                raise ValueError("Debugger MSI directory cycle refused")
            visited.add(key)
            key, directory = directories[key]
            parts.insert(0, directory.split(":", 1)[0].split("|")[-1])
        if parts[-2:] != ["Debuggers", "x64"]:
            raise ValueError("Only the direct SDK x64 debugger directory is allowed")
        cabinet = next((row[2] for row in media if int(row[1]) >= int(sequence)), None)
        if cabinet != "#" + CABINET:
            raise ValueError("Debugger MSI Media table differs from the selected embedded cabinet")
        selected.append({"token": token, "name": name, "bytes": int(size), "sequence": int(sequence),
                         "cabinet": cabinet, "directory": parts})
    if len(selected) != 3 or {row["token"] for row in selected} != set(FILES):
        raise ValueError("Debugger MSI selection is incomplete")
    return selected


def main():
    root = checked_path(Path(__file__).resolve().parent)
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign debugger workspace")
    policy = SpacePolicy()
    require_space(root, policy)
    source = root / "debugger-source-sftp"
    database = source / "X64 Debuggers And Tools-x64_en-us.msi"
    ordinary_bytes(database, 45678592, MSI_SHA256)
    msi_signature = signature(database)
    selected = selected_files(database)
    cabinet = source / CABINET
    ordinary_bytes(cabinet, 2478034, CABINET_SHA256)
    output = checked_path(root / "debugger-dlls-verified")
    if output.exists():
        raise RuntimeError("Preserve the existing debugger extraction for review")
    output.mkdir()
    sdk = checked_path(root / "windows-sdk/Debuggers/x64")
    sdk.mkdir(parents=True, exist_ok=True)
    report = {"version": VERSION, "installer_executed": False, "image_mounted": False,
              "system_sdk_changed": False, "msi_signature": msi_signature,
              "msi_selection": selected, "files": [], "debuggers_ready": False}
    try:
        for item in selected:
            token = item["token"]
            name, size, _, digest = FILES[token]
            result = subprocess.run(["C:/Windows/System32/expand.exe", "-F:" + token, str(cabinet), str(output)],
                                    capture_output=True, timeout=30, check=False)
            (output / (name + ".expand.log")).write_bytes(result.stdout + result.stderr)
            if result.returncode:
                raise RuntimeError("Windows cabinet expansion failed")
            data = ordinary_bytes(output / token, size, digest)
            offset = struct.unpack_from("<I", data, 0x3c)[0]
            if (data[:2] != b"MZ" or not 64 <= offset <= len(data) - 24
                    or data[offset:offset + 4] != b"PE\0\0" or struct.unpack_from("<H", data, offset + 4)[0] != 0x8664):
                raise ValueError("Debugger DLL is not an x64 PE image")
            verified = signature(output / token)
            if verified.get("version") != VERSION:
                raise ValueError("Debugger DLL version differs from the pinned SDK")
            destination = sdk / name
            with destination.open("xb") as stream:
                stream.write(data)
            report["files"].append({"name": name, "bytes": size, "sha256": digest, "signature": verified})
            report["space"] = require_space(root, policy)
        report["debuggers_ready"] = len(report["files"]) == 3
    finally:
        (root / "sdk-debuggers-state.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
