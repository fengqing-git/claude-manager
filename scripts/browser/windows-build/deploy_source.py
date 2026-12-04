#!/usr/bin/env python3
"""Create the owned short Windows source root, refresh its verified package and start tools detached."""

from __future__ import annotations

import argparse
import base64
from datetime import datetime, timezone
import hashlib
import json
import re
import sys

from deploy import HERE, quote, remote
from pins import source_pin
from tool_entry import TOOLS

sys.path.insert(0, str(HERE.parent))
from space_guard import GIB, SpacePolicy, add_arguments as add_space_arguments

SHARED = ("prepare.py", "prepare_support.py", "space_guard.py", "source-lock.json", "archive-lock.json",
          "official_archive.py", "import_official_webrtc.py", "fingerprint/package_version.py",
          "dcheck_guard.py")
SUFFIXES = {".py", ".json", ".cc", ".h", ".txt"}
# Native tools that measure the selected budget themselves.
BUDGETED_TOOLS = {"native-apply", "native-delta", "native-run", "native-export", "core-package"}


def package_files():
    base = HERE.parent
    result = {"r/scripts/browser/" + name: (base / name).read_bytes() for name in SHARED}
    for path in sorted(HERE.iterdir()):
        if (path.is_file() and not path.is_symlink() and path.suffix in SUFFIXES
                and not path.name.startswith("test_")):
            result["r/scripts/browser/windows-build/" + path.name] = path.read_bytes()
    return result


def evidence_name():
    return "source-" + source_pin()["version"].split(".", 1)[0]


def roots(run_id):
    if not re.fullmatch(r"[0-9a-f]{32}", run_id):
        raise ValueError("Invalid toolchain workspace ID")
    return "D:\\cm-browser-core-gate\\" + run_id, "D:\\cmcg-" + run_id[:16]


def preamble(previous, root):
    return [
        "$previous=" + quote(previous), "$root=" + quote(root),
        "$identity=[Security.Principal.WindowsIdentity]::GetCurrent()",
        "$old=Get-Content -Raw -LiteralPath (Join-Path $previous '.cm-browser-core-gate.json')|ConvertFrom-Json",
        "if($old.owner -ne 'claude-manager/windows-core-gate-v1' -or $old.run_id -ne (Split-Path -Leaf $previous)){throw 'Foreign toolchain root'}",
    ]


def write_files(files):
    script = []
    for name, value in files.items():
        script += ["$path=Join-Path $root " + quote(name.replace("/", "\\")),
                   "$null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))",
                   "$temporary=$path+'.new'",
                   "[IO.File]::WriteAllBytes($temporary,[Convert]::FromBase64String(" + quote(base64.b64encode(value).decode()) + "))",
                   "if(Test-Path -LiteralPath $path){[IO.File]::Copy($temporary,$path,$true);[IO.File]::Delete($temporary)}"
                   "else{[IO.File]::Move($temporary,$path)}"]
    return script


def quiet_check():
    return ["$prefix=$root.TrimEnd('\\')+'\\'",
            "$active=@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -and $_.CommandLine.IndexOf($prefix,[StringComparison]::OrdinalIgnoreCase) -ge 0})",
            "if($active.Count -ne 0){throw 'Owned source processes are still running'}",
            "if(Test-Path -LiteralPath (Join-Path $root 'r\\target\\browser-engine\\.prepare.lock')){throw 'Source preparation lock remains'}"]


def free_space_check(policy):
    """Refuse on the host before a package update or tool start could cross the reserve."""
    reserve = (policy.headroom_gib + policy.margin_gib) * GIB
    return ["$free=([IO.DriveInfo]::new([IO.Path]::GetPathRoot($root))).AvailableFreeSpace",
            "if($free -le " + str(reserve) + "){throw 'Free space is at the selected reserve'}"]


def with_policy(tool, arguments, policy):
    """Pass an explicit budget on to the tool, and refuse two different budgets."""
    selected = {name: arguments[arguments.index(name) + 1]
                for name in ("--budget-gib", "--headroom-gib") if name in arguments}
    expected = {"--budget-gib": str(policy.budget_gib), "--headroom-gib": str(policy.headroom_gib)}
    if policy == SpacePolicy():
        return list(arguments)
    if tool not in BUDGETED_TOOLS or any(selected[name] != expected[name] for name in selected):
        raise ValueError("The tool cannot honor the selected space budget")
    if selected:
        return list(arguments)
    return ["--budget-gib", expected["--budget-gib"], "--headroom-gib", expected["--headroom-gib"], *arguments]


def create(run_id):
    previous, root = roots(run_id)
    pin = source_pin()
    files = package_files()
    manifest = {"files": {name: hashlib.sha256(value).hexdigest() for name, value in files.items()}}
    marker = {"owner": "claude-manager/windows-core-gate-v1", "run_id": "cmcg-" + run_id[:16],
              "source_run_id": run_id, "previous_root": previous,
              "source_revision": pin["revision"], "chromium_version": pin["version"]}
    script = preamble(previous, root) + [
        "if(Test-Path -LiteralPath $root){throw 'Preserve the existing short root'}",
        "$security=[Security.AccessControl.DirectorySecurity]::new()",
        "$security.SetAccessRuleProtection($true,$false)",
        "$security.SetOwner($identity.User)",
        "$security.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($identity.User,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))",
        "$null=[IO.Directory]::CreateDirectory($root,$security)",
        "$null=[IO.Directory]::CreateDirectory((Join-Path $root 'logs'))",
    ] + write_files({**files, ".cm-browser-core-gate.json": (json.dumps(marker, indent=2) + "\n").encode(),
                     "package-manifest.json": (json.dumps(manifest, indent=2) + "\n").encode()}) + [
        "$acl=Get-Acl -LiteralPath $root",
        "if(!$acl.AreAccessRulesProtected -or $acl.Access.Count -ne 1 -or $acl.Owner -ne $identity.Name){throw 'Owner-only ACL validation failed'}",
        "[pscustomobject]@{root=$root;owner_only_acl=$true;package_files=" + str(len(files)) +
        ";free_bytes=([IO.DriveInfo]::new('D:')).AvailableFreeSpace}|ConvertTo-Json -Compress",
    ]
    output = HERE / ".build" / run_id / evidence_name() / "creation.json"
    output.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    (output.parent / "package-manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(remote("\n".join(script), output, timeout=300).strip())


def update(run_id, policy=None):
    previous, root = roots(run_id)
    files = package_files()
    manifest = {"files": {name: hashlib.sha256(value).hexdigest() for name, value in files.items()}}
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    script = preamble(previous, root) + quiet_check() + free_space_check(policy or SpacePolicy()) + [
        "$current=Join-Path $root 'package-manifest.json'",
        "[IO.File]::Copy($current,(Join-Path $root " + quote("package-manifest-before-" + stamp + ".json") + "),$false)",
    ]
    script += write_files(files) + write_files({"package-manifest.json": (json.dumps(manifest, indent=2) + "\n").encode()})
    script += ["[pscustomobject]@{root=$root;package_files=" + str(len(files)) + ";previous_manifest_preserved=$true}|ConvertTo-Json -Compress"]
    output = HERE / ".build" / run_id / evidence_name() / ("update-" + stamp + ".json")
    output.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    (output.parent / ("package-manifest-" + stamp + ".json")).write_text(json.dumps(manifest, indent=2) + "\n")
    print(remote("\n".join(script), output, timeout=300).strip())


def start(run_id, tool, arguments, policy=None):
    previous, root = roots(run_id)
    policy = policy or SpacePolicy()
    arguments = with_policy(tool, arguments, policy)
    if tool not in TOOLS or any(not re.fullmatch(r"[A-Za-z0-9_.=:\\/-]+", value) for value in arguments):
        raise ValueError("Unsupported tool or argument")
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    log = root + "\\logs\\" + stamp + "-" + tool + ".log"
    python = previous + "\\runtime\\python\\python.exe"
    entry = root + "\\r\\scripts\\browser\\windows-build\\tool_entry.py"
    # Chromium's test suites refuse to run below normal priority; builds yield to the desktop.
    testing = tool == "native-run" and arguments[arguments.index("--stage") + 1] == "test"
    priority = "32" if testing else "16384"
    inner = '"' + python + '" -u "' + entry + '" ' + " ".join([tool, *arguments])
    command = 'cmd.exe /d /v:on /c "' + inner + ' > "' + log + '" 2>&1 & echo tool_entry_exit=!errorlevel! >> "' + log + '""'
    script = preamble(previous, root) + free_space_check(policy) + [
        "if(Test-Path -LiteralPath " + quote(log) + "){throw 'Preserve the existing log'}",
        "$startup=New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ShowWindow=[uint16]0;PriorityClass=[uint32]" + priority + "}",
        "$result=Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine=" + quote(command) +
        ";CurrentDirectory=$root;ProcessStartupInformation=$startup}",
        "if($result.ReturnValue -ne 0){throw ('Detached start failed: '+$result.ReturnValue)}",
        "[pscustomobject]@{pid=$result.ProcessId;log=" + quote(log) + "}|ConvertTo-Json -Compress",
    ]
    output = HERE / ".build" / run_id / evidence_name() / (stamp + "-" + tool + "-start.json")
    output.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    print(remote("\n".join(script), output, timeout=60).strip())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    parser.add_argument("action", choices=("create", "update", "start"))
    parser.add_argument("run_id")
    parser.add_argument("tool", nargs="?")
    parser.add_argument("arguments", nargs=argparse.REMAINDER)
    options = parser.parse_args()
    selected = SpacePolicy(options.budget_gib, options.headroom_gib)
    if options.action == "create":
        create(options.run_id)
    elif options.action == "update":
        update(options.run_id, selected)
    else:
        start(options.run_id, options.tool, options.arguments, selected)
