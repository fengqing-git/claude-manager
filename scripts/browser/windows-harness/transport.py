"""Use the established SSH control connection without printing its private arguments."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import os
from pathlib import Path, PureWindowsPath
import re
import signal
import subprocess
import sys
import uuid

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[2]
OLD = r"D:\cm-browser-core-gate\a439552780d64d54903e6a61a5c29647"
TOOLS = ("harness_context.py", "harness_environment.py", "rust_toolchain.py", "source_unpack.py", "harness_job.cc", "harness_run.py",
         "stdio_bridge.py", "private_config.py", "mock_socks.py", "stdio_probe.py", "win_api.py", "win_file.py")


def tool_path(name):
    if name not in TOOLS:
        raise ValueError("Unknown snapshotted Rust task tool")
    return HERE.parent / "windows-runtime" / name if name in {"win_api.py", "win_file.py"} else HERE / name


def quote(value):
    return "'" + value.replace("'", "''") + "'"


def local_state(run):
    if not re.fullmatch(r"[0-9a-f]{32}", run):
        raise ValueError("Canonical Rust task ID required")
    local = HERE / ".build" / run
    path = local / "identity.json"
    if local.is_symlink() or path.is_symlink():
        raise ValueError("Ordinary Rust task metadata required")
    data = json.loads(path.read_text())
    if data != {"owner": "claude-manager/windows-rust-harness-v1", "run_id": run}:
        raise ValueError("Foreign Rust task metadata")
    return local, str(PureWindowsPath(OLD) / "rust-harness" / run)


def remote(script, output, timeout=180):
    process = subprocess.Popen([sys.executable, str(REPOSITORY / "target/windows-dist/ssh-windows.py")],
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                               text=True, start_new_session=True)
    try:
        stdout, stderr = process.communicate("$ErrorActionPreference='Stop'\n" + script, timeout=timeout)
    except (subprocess.TimeoutExpired, KeyboardInterrupt):
        os.killpg(process.pid, signal.SIGTERM)
        try:
            stdout, stderr = process.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            stdout, stderr = process.communicate(timeout=5)
        output.with_suffix(".timeout.json").write_text(json.dumps({"remote_completion": "not_verified"}))
        output.write_text(stdout)
        raise TimeoutError("Only the owned local transport was stopped; remote state needs audit")
    output.write_text(stdout)
    if stderr:
        output.with_suffix(".stderr").write_text(stderr)
    if process.returncode:
        raise RuntimeError("Owned Windows step failed; private output retained")
    return stdout


def sftp_arguments():
    directory = HERE.parent / "windows-build"
    sys.path.insert(0, str(directory))
    try:
        spec = importlib.util.spec_from_file_location("existing_owned_sftp_transport", directory / "copy_owned.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module.sftp_arguments()
    finally:
        sys.path.remove(str(directory))


def upload(local, root, path, relative):
    if not re.fullmatch(r"(?:tools/)?[A-Za-z0-9_.-]+", relative):
        raise ValueError("Unexpected owned upload destination")
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 128 * 1024**2:
        raise ValueError("Bounded ordinary Rust payload required")
    temporary = relative + ".upload-" + uuid.uuid4().hex
    destination = "/" + (root + "\\" + temporary.replace("/", "\\")).replace("\\", "/")
    source = str(path.resolve())
    if any(char in source for char in '\n\r"\\'):
        raise ValueError("Unsupported local upload path")
    result = subprocess.run(sftp_arguments(), input=f'put "{source}" "{destination}"\n', text=True,
                            capture_output=True, timeout=180, check=False)
    label = "upload-" + uuid.uuid4().hex
    (local / (label + ".sftp.log")).write_text(result.stdout + result.stderr)
    if result.returncode:
        raise RuntimeError("Owned Rust payload SFTP failed; partial data retained")
    checksum = hashlib.sha256(path.read_bytes()).hexdigest()
    script = ["$root=" + quote(root), "$from=Join-Path $root " + quote(temporary), "$to=Join-Path $root " + quote(relative),
              "if(Test-Path -LiteralPath $to){throw 'Preserve existing Rust artifact'}",
              "if(([IO.File]::GetAttributes($from) -band [IO.FileAttributes]::ReparsePoint) -or (Get-FileHash -Algorithm SHA256 -LiteralPath $from).Hash.ToLowerInvariant() -ne " + quote(checksum) + "){throw 'Rust upload bytes differ'}",
              "[IO.File]::Move($from,$to)", "[PSCustomObject]@{upload_verified=$true}|ConvertTo-Json -Compress"]
    remote("\n".join(script), local / (label + ".json"), timeout=60)


def call_tool(run, name, arguments=(), timeout=300):
    local, root = local_state(run)
    if name not in TOOLS or not name.endswith(".py"):
        raise ValueError("Unknown Rust task tool")
    code = "import runpy,sys;sys.path.insert(0," + repr(root + "\\tools") + ");sys.argv=" + repr([name, *arguments]) + ";runpy.run_path(" + repr(root + "\\tools\\" + name) + ",run_name='__main__')"
    script = "& " + quote(OLD + r"\runtime\python\python.exe") + " -I -u -c " + quote(code) + "\nif($LASTEXITCODE -ne 0){exit $LASTEXITCODE}"
    return remote(script, local / (name[:-3] + "-" + uuid.uuid4().hex + ".out"), timeout=timeout)
