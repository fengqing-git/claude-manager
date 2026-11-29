#!/usr/bin/env python3
"""Create a narrowly scoped Windows native GUI/handle fixture; never install an app."""

from __future__ import annotations

import base64
import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
import re
import signal
import stat
import subprocess
import sys
import uuid

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[2]
TRANSPORT = REPOSITORY / "target/windows-dist/ssh-windows.py"
BUILD_ROOT = r"D:\cm-browser-core-gate\a439552780d64d54903e6a61a5c29647"
SOURCE_ROOT = r"D:\cmcg-a439552780d64d54\r\target\browser-engine\w\src"
PRIVATE_SESSION = HERE.parent / "windows-build/.build/a439552780d64d54903e6a61a5c29647/desktop-session-private.json"


def quote(value):
    return "'" + value.replace("'", "''") + "'"


def checked_run(value):
    if not re.fullmatch(r"[0-9a-f]{32}", value):
        raise ValueError("A canonical dedicated runtime ID is required")
    return value


def load_run(run):
    checked_run(run)
    local = HERE / ".build" / run
    path = local / "run.json"
    if (HERE / ".build").is_symlink() or local.is_symlink() or path.is_symlink():
        raise ValueError("Ordinary scoped runtime metadata is required")
    descriptor = os.open(path, os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        metadata = os.fstat(descriptor)
        if (not stat.S_ISREG(metadata.st_mode) or metadata.st_size > 4096 or
                metadata.st_nlink != 1 or metadata.st_uid != os.geteuid()):
            raise ValueError("Ordinary owned runtime metadata is required")
        contents = os.read(descriptor, 4097)
        if len(contents) > 4096:
            raise ValueError("Runtime metadata grew beyond its bound")
    finally:
        os.close(descriptor)
    data = json.loads(contents)
    if not isinstance(data, dict):
        raise ValueError("Runtime metadata must be an object")
    expected = str(PureWindowsPath("D:/cm-browser-runtime-gate") / run)
    if (data.get("owner") != "claude-manager/windows-runtime-gate-v1" or data.get("run_id") != run or
            str(PureWindowsPath(data.get("root", ""))) != expected):
        raise ValueError("Foreign runtime metadata is refused")
    return local, {**data, "root": expected}


def remote(script, output, timeout=180):
    child = subprocess.Popen([sys.executable, str(TRANSPORT)], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                             start_new_session=True)
    try:
        stdout, stderr = child.communicate("$ErrorActionPreference='Stop'\n" + script, timeout=timeout)
    except (subprocess.TimeoutExpired, KeyboardInterrupt):
        os.killpg(child.pid, signal.SIGTERM)
        try:
            stdout, stderr = child.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            stdout, stderr = child.communicate(timeout=5)
        output.write_text(stdout)
        output.with_suffix(".timeout.json").write_text(json.dumps({"remote_completion": "not_verified"}))
        raise TimeoutError("Scoped Windows transport did not finish")
    output.write_text(stdout)
    if stderr:
        output.with_suffix(".stderr").write_text(stderr)
    if child.returncode:
        raise RuntimeError("Scoped Windows command failed; see its private local output")
    return stdout


def compiler_batch(root):
    sdk = BUILD_ROOT + r"\windows-sdk"
    compiler = SOURCE_ROOT + r"\third_party\llvm-build\Release+Asserts\bin\clang-cl.exe"
    include = ";".join([r"%VCToolsInstallDir%include"] +
                       [sdk + "\\Include\\10.0.28000.0\\" + name for name in ("ucrt", "shared", "um", "winrt", "cppwinrt")])
    libraries = ";".join([r"%VCToolsInstallDir%lib\x64", sdk + r"\Lib\10.0.28000.0\ucrt\x64",
                          sdk + r"\Lib\10.0.28000.0\um\x64"])
    files = " ".join('"' + root + "\\" + name + '"' for name in
                     ("fixture_main.cc", "context.cc", "launch.cc", "pipe_fixture.cc", "private_pipe.cc", "python_host.cc"))
    return "\r\n".join([
        "@echo off",
        'call "C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools\\VC\\Auxiliary\\Build\\vcvars64.bat" > vcvars.log 2>&1',
        "if errorlevel 1 exit /b %errorlevel%",
        f'set "WINDOWSSDKDIR={sdk}\\"', 'set "WindowsSDKVersion=10.0.28000.0\\"',
        f'set "INCLUDE={include}"', f'set "LIB={libraries}"',
        f'set "PATH={sdk}\\bin\\10.0.28000.0\\x64;%PATH%"',
        f'"{compiler}" /nologo /std:c++20 /EHsc /W4 /WX /O2 /MT /guard:cf /DUNICODE /D_UNICODE /DNOMINMAX /showIncludes {files} '
        f'/Fe:"{root}\\fixture.exe" /link /SUBSYSTEM:WINDOWS /DYNAMICBASE /NXCOMPAT /HIGHENTROPYVA /INCREMENTAL:NO '
        '/MANIFEST:EMBED /MANIFESTUAC:"level=\'asInvoker\' uiAccess=\'false\'" '
        'advapi32.lib shell32.lib user32.lib gdi32.lib dwmapi.lib wtsapi32.lib mincore.lib > compiler.log 2>&1',
        "if errorlevel 1 exit /b %errorlevel%",
        f'"{compiler}" /nologo /std:c++20 /EHsc /W4 /WX /O2 /MT /guard:cf /DUNICODE /D_UNICODE /DNOMINMAX /LD '
        f'"{root}\\runtime_bridge.cc" "{root}\\seed_bridge.cc" "{root}\\launch.cc" "{root}\\private_pipe.cc" /Fe:"{root}\\runtime_bridge.dll" '
        '/link /DYNAMICBASE /NXCOMPAT /HIGHENTROPYVA /INCREMENTAL:NO advapi32.lib user32.lib dwmapi.lib mincore.lib >> compiler.log 2>&1',
        "exit /b %errorlevel%", "",
    ])


def upload_files(root, run, files, local):
    prefix = ["$root=" + quote(root), "$run=" + quote(run),
              "$marker=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-runtime-gate.json')|ConvertFrom-Json",
              "if($marker.owner -ne 'claude-manager/windows-runtime-gate-v1' -or $marker.run_id -ne $run){throw 'Foreign upload root'}"]
    statements = []
    for name, data in files.items():
        if name == ".cm-browser-runtime-gate.json":
            continue
        for offset in range(0, len(data) or 1, 4096):
            encoded = base64.b64encode(data[offset:offset + 4096]).decode()
            mode = "CreateNew" if offset == 0 else "Append"
            statements.append("\n".join([
                "$destination=Join-Path $root " + quote(name.replace("/", "\\")),
                "$null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($destination))",
                ("if((Get-Item -LiteralPath $destination).Length -ne " + str(offset) +
                 "){throw 'Upload offset differs'}") if offset else
                "if(Test-Path -LiteralPath $destination){throw 'New upload target already exists'}",
                "$bytes=[Convert]::FromBase64String(" + quote(encoded) + ")",
                "$stream=[IO.File]::Open($destination,[IO.FileMode]::" + mode + ",[IO.FileAccess]::Write,[IO.FileShare]::None)",
                "try{$stream.Write($bytes,0,$bytes.Length);$stream.Flush()}finally{$stream.Dispose()}",
            ]))
    batch, number = list(prefix), 0
    for statement in statements:
        if len("\n".join([*batch, statement])) > 12 * 1024:
            remote("\n".join(batch), local / ("upload-" + str(number) + ".json"), timeout=60)
            batch, number = list(prefix), number + 1
        batch.append(statement)
    if len(batch) > len(prefix):
        remote("\n".join(batch), local / ("upload-" + str(number) + ".json"), timeout=60)


def create():
    os.umask(0o077)
    session = json.loads(PRIVATE_SESSION.read_text())
    if (session["console_matches_ssh"] or not session["console_account_enabled"] or
            session["console_session"] <= 0 or session["ssh_session"] != 0):
        raise RuntimeError("Verified separate active console and SSH identities are required")
    for key in ("console_sid", "ssh_sid"):
        if not re.fullmatch(r"S-1-[0-9]+(?:-[0-9]+)+", session[key]):
            raise ValueError("Invalid private session SID")
    run = uuid.uuid4().hex
    local = HERE / ".build" / run
    local.mkdir(parents=True, mode=0o700)
    root = str(PureWindowsPath("D:/cm-browser-runtime-gate") / run)
    marker = {"owner": "claude-manager/windows-runtime-gate-v1", "run_id": run}
    sources = {path.name: path.read_bytes() for path in HERE.iterdir()
               if path.suffix in {".h", ".cc"} and path.is_file() and not path.is_symlink()}
    if len(sources) != 15:
        raise RuntimeError("The native fixture source inventory differs")
    files = dict(sources)
    for name in ("win_api.py", "win_cdp.py", "win_wire.py", "win_broker.py", "native_runtime.py",
                 "profiles.py", "prerequisites.py", "runtime_entry.py", "win_browser.py", "core_manifest.py",
                 "round_trip.py", "tls_probe.py", "browser_diagnostic.py", "core_source.py", "core_stage.py", "win_file.py",
                 "core_native.py", "core_revalidation.py", "core_gn.py", "win_rust_broker.py", "rust_tls_probe.py", "broker_stage.py",
                 "core_wfp.py", "core_wfp_plan.py", "core_protection.py", "protection_entry.py"):
        path = HERE / name
        if path.is_symlink() or not path.is_file():
            raise ValueError("Ordinary diagnostic runtime module required")
        files[name] = path.read_bytes()
    for name in ("private_config.py", "stdio_bridge.py"):
        path = HERE.parent / "windows-harness" / name
        if path.is_symlink() or not path.is_file():
            raise ValueError("Ordinary owned Rust relay module required")
        files[name] = path.read_bytes()
    for name in ("sample.js", "probe.js", "checks.py", "fixture.py", "doh_fixture.py", "site_storage.py", "site_storage.js",
                 "controlled_proxy.py"):
        path = HERE.parent / "gate" / name
        if path.is_symlink() or not path.is_file():
            raise ValueError("Ordinary shared diagnostic fixture required")
        files["common/" + name] = path.read_bytes()
    files["source-lock.json"] = (HERE.parent / "source-lock.json").read_bytes()
    files[".cm-browser-runtime-gate.json"] = json.dumps(marker, separators=(",", ":")).encode()
    files["gate-config.txt"] = ("CM_BROWSER_GUI_GATE_V1\n" + run + "\n" + session["console_sid"] + "\n" +
                                 session["ssh_sid"] + "\n" + str(session["console_session"]) + "\n").encode()
    files["build/build.cmd"] = compiler_batch(root).encode()
    manifest = {name: hashlib.sha256(data).hexdigest() for name, data in files.items()}
    files["package-manifest.json"] = json.dumps(manifest, indent=2).encode()
    (local / "package-manifest.json").write_text(json.dumps(manifest, indent=2))
    script = [
        "$root=" + quote(root), "$run=" + quote(run),
        "$console=[Security.Principal.SecurityIdentifier]::new(" + quote(session["console_sid"]) + ")",
        "$ssh=[Security.Principal.SecurityIdentifier]::new(" + quote(session["ssh_sid"]) + ")",
        "$system=[Security.Principal.SecurityIdentifier]::new('S-1-5-18')",
        "if([Security.Principal.WindowsIdentity]::GetCurrent().User.Value -ne $ssh.Value){throw 'SSH identity changed'}",
        "$sessions=@(Get-CimInstance Win32_Process -Filter \"Name='explorer.exe'\" | Where-Object {$_.SessionId -eq " + str(session["console_session"]) + "})",
        "if($sessions.Count -ne 1 -or (Invoke-CimMethod -InputObject $sessions[0] -MethodName GetOwnerSid).Sid -ne $console.Value){throw 'Console identity changed'}",
        "function PrivateDirectory($path,$writable){",
        "$acl=[Security.AccessControl.DirectorySecurity]::new(); $acl.SetAccessRuleProtection($true,$false); $acl.SetOwner($ssh)",
        "foreach($sid in @($ssh,$system)){$acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sid,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))}",
        "$rights=if($writable){'FullControl'}else{'ReadAndExecute'}",
        "$acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($console,$rights,'ContainerInherit,ObjectInherit','None','Allow'))",
        "if(Test-Path -LiteralPath $path){throw 'New fixture directory already exists'}",
        "$null=[IO.Directory]::CreateDirectory($path,$acl)",
        "}",
        "$base='D:\\cm-browser-runtime-gate'",
        "if(!(Test-Path -LiteralPath $base)){PrivateDirectory $base $false}",
        "if(([IO.File]::GetAttributes($base) -band [IO.FileAttributes]::ReparsePoint) -ne 0){throw 'Reparse base refused'}",
        "PrivateDirectory $root $false", "PrivateDirectory (Join-Path $root 'state') $true",
        "$null=[IO.Directory]::CreateDirectory((Join-Path $root 'build'))",
    ]
    script += ["[IO.File]::WriteAllBytes((Join-Path $root '.cm-browser-runtime-gate.json'),[Convert]::FromBase64String(" +
               quote(base64.b64encode(files[".cm-browser-runtime-gate.json"]).decode()) + "))"]
    script += [
        "$acl=Get-Acl -LiteralPath $root",
        "if(!$acl.AreAccessRulesProtected -or $acl.Access.Count -ne 3){throw 'Root ACL differs'}",
        "[PSCustomObject]@{run_id=$run;created=$true;binary_console_access='read_execute';state_principals=3;browser_runtime_gate='not_run'}|ConvertTo-Json -Compress",
    ]
    remote("\n".join(script), local / "creation.json", timeout=60)
    (local / "run.json").write_text(json.dumps({**marker, "root": root, "console_session": session["console_session"]}))
    upload_files(root, run, files, local)
    remote("\n".join([
        "$root=" + quote(root),
        "$manifest=Get-Content -Raw -LiteralPath (Join-Path $root 'package-manifest.json')|ConvertFrom-Json",
        "foreach($entry in $manifest.PSObject.Properties){if((Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $root $entry.Name)).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Final upload hash differs'}}",
        "[PSCustomObject]@{package_verified=$true;file_count=$manifest.PSObject.Properties.Name.Count}|ConvertTo-Json -Compress",
    ]), local / "package-verified.json", timeout=60)
    print(json.dumps({"run_id": run, "root": root, "evidence": str(local)}))


if __name__ == "__main__":
    create()
