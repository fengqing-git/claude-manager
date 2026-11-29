"""Register exact same-task runtime root markers without scanning unrelated directories."""

from __future__ import annotations

import argparse
from pathlib import PureWindowsPath
import re
import uuid

from deploy import HERE, quote, remote


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    parser.add_argument("--root", action="append", required=True)
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{32}", args.run_id):
        raise ValueError("Invalid workspace ID")
    roots = [PureWindowsPath(path) for path in args.root]
    for path in roots:
        if path.parent != PureWindowsPath("D:/cm-browser-runtime-gate") or not re.fullmatch(r"[0-9a-f]{32}", path.name):
            raise ValueError("Invalid same-task runtime root")
    previous = "D:\\cm-browser-core-gate\\" + args.run_id
    nonce = uuid.uuid4().hex[:12]
    script = ["$old=" + quote(previous), "$configPath=Join-Path $old 'external-budget-roots.json';$registered=@{}",
        "if(Test-Path -LiteralPath $configPath){$previousConfig=Get-Content -Raw -LiteralPath $configPath|ConvertFrom-Json;"
        "if($previousConfig.owner -ne 'claude-manager/windows-external-budget-v1' -or $previousConfig.source_run_id -ne " + quote(args.run_id) + "){throw 'Foreign existing runtime budget config'};"
        "foreach($item in $previousConfig.roots){$registered[$item.path]=$item};"
        "[IO.File]::Copy($configPath,(Join-Path $old " + quote("external-budget-roots-before-" + nonce + ".json") + "),$false)}",
    ]
    for path in roots:
        script += ["$root=" + quote(str(path)),
            "$item=[IO.DirectoryInfo]::new($root);for($check=$item;$null -ne $check;$check=$check.Parent){"
            "if(!$check.Exists -or ($check.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Missing or reparse runtime root'}}",
            "$markerPath=Join-Path $root '.cm-browser-runtime-gate.json';$marker=Get-Content -Raw -LiteralPath $markerPath|ConvertFrom-Json",
            "if($marker.owner -ne 'claude-manager/windows-runtime-gate-v1' -or $marker.run_id -ne " + quote(path.name) + " -or @($marker.PSObject.Properties).Count -ne 2){throw 'Runtime marker differs from its explicit ownership schema'}",
            "$registered[$root]=[ordered]@{path=$root;marker_sha256=(Get-FileHash -LiteralPath $markerPath -Algorithm SHA256).Hash.ToLowerInvariant()}"]
    script += ["$config=[ordered]@{owner='claude-manager/windows-external-budget-v1';source_run_id=" + quote(args.run_id) + ";roots=@($registered.Values)}",
        "$temporary=$configPath+" + quote(".new-" + nonce) + ";[IO.File]::WriteAllText($temporary,($config|ConvertTo-Json -Depth 5),[Text.UTF8Encoding]::new($false));"
        "if(Test-Path -LiteralPath $configPath){[IO.File]::Replace($temporary,$configPath,(Join-Path $old "
        + quote("external-budget-roots-replaced-" + nonce + ".json") + "))}else{[IO.File]::Move($temporary,$configPath)}",
        "[pscustomobject]@{registered_roots=$registered.Count;unrelated_roots_scanned=$false;limits_changed=$false}|ConvertTo-Json -Compress"]
    print(remote("\n".join(script), HERE / ".build" / args.run_id / ("runtime-roots-" + nonce + ".json"), timeout=60).strip())


if __name__ == "__main__":
    main()
