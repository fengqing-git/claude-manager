#!/usr/bin/env python3
"""Create one private Rust child of the existing authenticated build root."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

from snapshot import REPOSITORY, sha256
from transport import OLD, TOOLS, call_tool, local_state, quote, remote, tool_path, upload


def prepare(run):
    local, root = local_state(run)
    inputs = json.loads((local / "source-inputs.json").read_text())
    if any(sha256(REPOSITORY / path) != expected for path, expected in inputs.items()):
        raise ValueError("Snapshot is stale; collect the latest harness source")
    snapshot = json.loads((local / "snapshot-result.json").read_text())
    if sha256(local / "source.zip") != snapshot["zip_sha256"]:
        raise ValueError("Source/vendor archive changed")
    tools = {name: sha256(tool_path(name)) for name in TOOLS}
    (local / "tools-manifest.json").write_text(json.dumps(tools, indent=2))
    guard_code = "import sys,json;sys.path.append(" + repr(OLD) + ");import archive_workspace_v2;print(json.dumps(archive_workspace_v2.owned_workspace()[2]()))"
    script = ["$old=" + quote(OLD), "$root=" + quote(root), "$run=" + quote(run),
        "$marker=Get-Content -Raw -LiteralPath (Join-Path $old '.cm-browser-core-gate.json')|ConvertFrom-Json",
        "if($marker.owner -ne 'claude-manager/windows-core-gate-v1' -or $marker.run_id -ne 'a439552780d64d54903e6a61a5c29647'){throw 'Foreign existing build root'}",
        "$identity=[Security.Principal.WindowsIdentity]::GetCurrent();$sid=$identity.User",
        "$parentAcl=Get-Acl -LiteralPath $old",
        "if(!$parentAcl.AreAccessRulesProtected -or $parentAcl.Access.Count -ne 1 -or $parentAcl.Owner -ne $identity.Name){throw 'Preserve existing owner-only build permissions'}",
        r"$budget=@(& (Join-Path $old 'runtime\python\python.exe') -I -c " + quote(guard_code) + ")",
        "if($LASTEXITCODE -ne 0){throw 'Combined fresh budget refused Rust preparation'}",
        "$budget=($budget -join \"`n\")|ConvertFrom-Json",
        "if($budget.available_growth_bytes -lt 5GB){throw 'Cannot reserve bounded Rust source/toolchain/target'}",
        "function PrivateDirectory($path){",
        "if(Test-Path -LiteralPath $path){throw 'Preserve existing Rust task directory'}",
        "$acl=[Security.AccessControl.DirectorySecurity]::new();$acl.SetOwner($sid);$acl.SetAccessRuleProtection($true,$false)",
        "$acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sid,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))",
        "$null=[IO.Directory]::CreateDirectory($path,$acl)", "}",
        "$base=Join-Path $old 'rust-harness'",
        "if(!(Test-Path -LiteralPath $base)){PrivateDirectory $base}",
        "$item=[IO.DirectoryInfo]::new($base);for($check=$item;$null -ne $check;$check=$check.Parent){if(!$check.Exists -or ($check.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Reparse Rust task parent refused'}}",
        "PrivateDirectory $root",
        "foreach($name in @('tools','state','downloads','tmp','cargo-home')){$null=[IO.Directory]::CreateDirectory((Join-Path $root $name))}",
        "[IO.File]::WriteAllText((Join-Path $root '.cm-browser-rust-harness.json'),('{\"owner\":\"claude-manager/windows-rust-harness-v1\",\"run_id\":\"'+$run+'\"}'),[Text.UTF8Encoding]::new($false))",
        "[PSCustomObject]@{created=$true;run_id=$run;shared_guard=$budget;global_permissions_changed=$false}|ConvertTo-Json -Depth 5 -Compress",
    ]
    remote("\n".join(script), local / "creation.json", timeout=120)
    for name in TOOLS:
        upload(local, root, tool_path(name), "tools/" + name)
    for name in ("tools-manifest.json", "payload-manifest.json", "source.zip"):
        upload(local, root, local / name, name)
    call_tool(run, "source_unpack.py", timeout=300)
    print(json.dumps({"run_id": run, "root": root, "source_vendor_verified": True,
                      "source_file_count": snapshot["source_file_count"], "source_vendor_bytes": snapshot["unpacked_bytes"]}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    prepare(parser.parse_args().run_id)
