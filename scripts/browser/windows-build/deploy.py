#!/usr/bin/env python3
"""Copy auditable preparation tools and bootstrap Python in one Windows root."""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import uuid

from pins import source_pin

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[2]
TRANSPORT = REPOSITORY / "target/windows-dist/ssh-windows.py"
PYTHON_URL = "https://www.python.org/ftp/python/3.13.17/python-3.13.17-embed-amd64.zip"
PYTHON_SHA256 = "9e35319bffedab8b36ad44d8f377cb4f1733bcec257a0b6d04d94f01486ddb38"


def quote(value):
    return "'" + value.replace("'", "''") + "'"


def remote(script, output, timeout=300):
    child = subprocess.Popen([sys.executable, str(TRANSPORT)], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                             start_new_session=True)
    timed_out = False
    try:
        stdout, stderr = child.communicate(script, timeout=timeout)
    except (subprocess.TimeoutExpired, KeyboardInterrupt):
        timed_out = True
        os.killpg(child.pid, signal.SIGTERM)
        try:
            stdout, stderr = child.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            stdout, stderr = child.communicate(timeout=5)
    output.write_text(stdout)
    if stderr:
        output.with_suffix(".stderr").write_text(stderr)
    if timed_out:
        output.with_suffix(".timeout.json").write_text(json.dumps({"timeout_seconds": timeout,
            "owned_local_process_group_terminated": True, "remote_completion": "not_verified"}, indent=2))
        raise TimeoutError(f"Windows command timed out; see {output}")
    if child.returncode:
        raise RuntimeError(f"Windows command failed ({child.returncode}); see {output}")
    return stdout


def package_files():
    base = REPOSITORY / "scripts/browser"
    names = ["prepare.py", "prepare_support.py", "space_guard.py", "source-lock.json",
             "archive-lock.json", "official_archive.py", "import_official_webrtc.py"]
    for folder in ["build", "bootstrap", "network", "fingerprint"]:
        names += [str(path.relative_to(base)) for path in sorted((base / folder).iterdir())
                  if path.is_file() and not path.is_symlink()]
    result = {}
    for name in names:
        path = base / name
        if path.is_symlink():
            raise ValueError("Cannot package a source symlink")
        result["repository/scripts/browser/" + name] = path.read_bytes()
    for name in ("prepare_entry.py", "configure_longpaths.py", "windows_space.py", "source_entry.py", "pins.py"):
        result["repository/scripts/browser/windows-build/" + name] = (HERE / name).read_bytes()
    return result


def create():
    run_id = uuid.uuid4().hex
    output = HERE / ".build" / run_id
    output.mkdir(parents=True, mode=0o700)
    root = "D:\\cm-browser-core-gate\\" + run_id
    files = package_files()
    manifest = {"files": {name: hashlib.sha256(value).hexdigest() for name, value in files.items()}}
    marker = {"owner": "claude-manager/windows-core-gate-v1", "run_id": run_id,
              "source_revision": source_pin()["revision"]}
    files["package-manifest.json"] = (json.dumps(manifest, indent=2) + "\n").encode()
    files[".cm-browser-core-gate.json"] = (json.dumps(marker, indent=2) + "\n").encode()
    script = [
        "$base='D:\\cm-browser-core-gate'", "$root=" + quote(root),
        "$identity=[Security.Principal.WindowsIdentity]::GetCurrent()",
        "$security=[Security.AccessControl.DirectorySecurity]::new()",
        "$security.SetAccessRuleProtection($true,$false)",
        "$security.SetOwner($identity.User)",
        "$rule=[Security.AccessControl.FileSystemAccessRule]::new($identity.User,'FullControl','ContainerInherit,ObjectInherit','None','Allow')",
        "$security.AddAccessRule($rule)",
        "if(!(Test-Path -LiteralPath $base)) { $null=[IO.Directory]::CreateDirectory($base,$security) }",
        "if(([IO.File]::GetAttributes($base) -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'Reparse base refused' }",
        "if(Test-Path -LiteralPath $root) { throw 'Workspace already exists' }",
        "$null=[IO.Directory]::CreateDirectory($root,$security)",
    ]
    for name, value in files.items():
        encoded = base64.b64encode(value).decode()
        script += ["$path=Join-Path $root " + quote(name.replace("/", "\\")),
                   "$null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))",
                   "[IO.File]::WriteAllBytes($path,[Convert]::FromBase64String(" + quote(encoded) + "))"]
    script += [
        "$acl=Get-Acl -LiteralPath $root",
        "if(!$acl.AreAccessRulesProtected -or $acl.Access.Count -ne 1 -or $acl.Owner -ne $identity.Name) { throw 'Owner-only ACL validation failed' }",
        "[PSCustomObject]@{root=$root; owner_only_acl=$true; package_file_count=" + str(len(manifest["files"])) + "; free_bytes=([IO.DriveInfo]::new('D:')).AvailableFreeSpace} | ConvertTo-Json -Compress",
    ]
    remote("\n".join(script), output / "creation.json")
    (output / "package-manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    bootstrap = (HERE / "bootstrap_commands.txt").read_text()
    bootstrap = bootstrap.replace("__ROOT__", root).replace("__PYTHON_URL__", PYTHON_URL).replace("__PYTHON_SHA256__", PYTHON_SHA256)
    remote(bootstrap, output / "python-bootstrap.json")
    print(json.dumps({"run_id": run_id, "root": root, "evidence": str(output)}, indent=2))


def start(run_id):
    if not re.fullmatch(r"[0-9a-f]{32}", run_id):
        raise ValueError("Invalid workspace ID")
    root = "D:\\cm-browser-core-gate\\" + run_id
    output = HERE / ".build" / run_id
    command = "if(Test-Path -LiteralPath " + quote(root + "\\source-migration.json") + "){throw 'Use the recorded short source workspace after migration'}\n"
    command += "& " + quote(root + "\\runtime\\python\\python.exe") + " -u " + quote(root + "\\repository\\scripts\\browser\\windows-build\\prepare_entry.py") + "\nexit $LASTEXITCODE"
    remote(command, output / "source-wrapper-output.log", timeout=28800)


def sdk(run_id):
    if not re.fullmatch(r"[0-9a-f]{32}", run_id):
        raise ValueError("Invalid workspace ID")
    root = "D:\\cm-browser-core-gate\\" + run_id
    output = HERE / ".build" / run_id
    commands = []
    for name in ("portable_sdk.py", "sdk-lock.json"):
        payload = (HERE / name).read_bytes()
        commands += [
            "$path=" + quote(root + "\\" + name),
            "if(Test-Path -LiteralPath $path) { throw 'SDK input already exists' }",
            "[IO.File]::WriteAllBytes($path,[Convert]::FromBase64String(" + quote(base64.b64encode(payload).decode()) + "))",
        ]
    commands += ["& " + quote(root + "\\runtime\\python\\python.exe") + " -u " + quote(root + "\\portable_sdk.py"),
                 "exit $LASTEXITCODE"]
    remote("\n".join(commands), output / "sdk-acquisition-output.log", timeout=7200)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--start", metavar="RUN_ID")
    selection.add_argument("--sdk", metavar="RUN_ID")
    arguments = parser.parse_args()
    if arguments.start:
        start(arguments.start)
    elif arguments.sdk:
        sdk(arguments.sdk)
    else:
        create()
