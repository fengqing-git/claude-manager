"""Copy one bounded build artifact to a new file in the owned Windows root."""

from __future__ import annotations

import argparse
import ast
import hashlib
from pathlib import Path, PureWindowsPath
import re
import subprocess
import uuid

from deploy import HERE, TRANSPORT, quote, remote


def sftp_arguments():
    tree = ast.parse(TRANSPORT.read_text())
    for node in ast.walk(tree):
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                and isinstance(node.func.value, ast.Name) and node.func.value.id == "subprocess"
                and node.func.attr == "run" and isinstance(node.args[0], ast.List)):
            continue
        values = [ast.literal_eval(value) for value in node.args[0].elts[:7]]
        if (values[:5] != ["ssh", "-T", "-o", "BatchMode=yes", "-S"]
                or not Path(values[5]).is_absolute() or not re.fullmatch(r"[^@\s]+@[0-9.]+", values[6])):
            raise ValueError("Unsupported existing SSH transport configuration")
        return ["sftp", "-q", "-oBatchMode=yes", "-oControlPath=" + values[5], "-b", "-", values[6]]
    raise ValueError("Existing SSH transport configuration not found")


def artifact_path(relative):
    path = PureWindowsPath(relative)
    reserved = {"con", "prn", "aux", "nul", *(f"{prefix}{number}" for prefix in ("com", "lpt") for number in range(1, 10))}
    if (not relative or path.is_absolute() or path.drive or ".." in path.parts
            or path.as_posix() != relative.replace("\\", "/")
            or any(not re.fullmatch(r"[A-Za-z0-9_. -]+", item) or item.endswith((".", " "))
                   or item.split(".", 1)[0].casefold() in reserved
                   for item in path.parts)):
        raise ValueError("Invalid owned artifact path")
    return path


def upload(run_id, source, relative):
    if not re.fullmatch(r"[0-9a-f]{32}", run_id):
        raise ValueError("Invalid workspace ID")
    path = artifact_path(relative)
    source = Path(source)
    if source.is_symlink() or not source.is_file() or source.stat().st_size > 64 * 1024 ** 2:
        raise ValueError("An ordinary artifact no larger than 64 MiB is required")
    data = source.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    root = "D:\\cm-browser-core-gate\\" + run_id
    temporary = str(path) + ".upload-" + uuid.uuid4().hex
    commands = [
        "$root=" + quote(root),
        "$marker=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-core-gate.json') | ConvertFrom-Json",
        "if($marker.owner -ne 'claude-manager/windows-core-gate-v1' -or $marker.run_id -ne " + quote(run_id) + ") { throw 'Foreign artifact root' }",
        "$identity=[Security.Principal.WindowsIdentity]::GetCurrent()",
        "$acl=Get-Acl -LiteralPath $root",
        "if(!$acl.AreAccessRulesProtected -or $acl.Access.Count -ne 1 -or $acl.Owner -ne $identity.Name) { throw 'Owner-only root required' }",
        "$path=Join-Path $root " + quote(str(path)),
        "$parent=[IO.DirectoryInfo]::new([IO.Path]::GetDirectoryName($path))",
        "for($check=$parent;$null -ne $check;$check=$check.Parent) { if($check.Exists -and ($check.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Reparse artifact path refused' } }",
        "if(Test-Path -LiteralPath $path) { throw 'Preserve existing artifact' }",
        "$null=[IO.Directory]::CreateDirectory($parent.FullName)",
    ]
    output = HERE / ".build" / run_id / (path.name + ".upload.json")
    remote("\n".join(commands), output.with_suffix(".preflight.json"), timeout=30)
    destination = "/" + (root + "\\" + temporary).replace("\\", "/")
    local = str(source.resolve())
    if any(character in local for character in '\n\r"\\'):
        raise ValueError("Unsupported local SFTP artifact path")
    result = subprocess.run(sftp_arguments(), input=f'put "{local}" "{destination}"\n',
                            text=True, capture_output=True, timeout=180, check=False)
    output.with_suffix(".sftp.log").write_text(result.stdout + result.stderr)
    if result.returncode:
        raise RuntimeError("Owned artifact SFTP copy failed; preserve its partial file")
    commands += ["$temporary=Join-Path $root " + quote(temporary),
                 "if(([IO.File]::GetAttributes($temporary) -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'Reparse artifact refused' }",
                 "$hash=(Get-FileHash -Algorithm SHA256 -LiteralPath $temporary).Hash.ToLowerInvariant()",
                 "if($hash -ne " + quote(digest) + ") { throw 'Artifact copy differs' }",
                 "[IO.File]::Move($temporary,$path)",
                 "[pscustomobject]@{path=$path;bytes=(Get-Item -LiteralPath $path).Length;sha256=$hash} | ConvertTo-Json -Compress"]
    result = remote("\n".join(commands), output, timeout=300)
    print(result.strip())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    parser.add_argument("source", type=Path)
    parser.add_argument("destination")
    arguments = parser.parse_args()
    upload(arguments.run_id, arguments.source, arguments.destination)
