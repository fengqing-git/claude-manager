"""Stage append-only archive adapters and the corrected live-file accounting implementation."""

from __future__ import annotations

import argparse
import hashlib
import re

from deploy import HERE, quote, remote


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{32}", args.run_id):
        raise ValueError("Invalid workspace ID")
    previous = "D:\\cm-browser-core-gate\\" + args.run_id
    root = "D:\\cmcg-" + args.run_id[:16]
    commands = ["$old=" + quote(previous), "$root=" + quote(root),
        "$m=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-core-gate.json')|ConvertFrom-Json",
        "if($m.owner -ne 'claude-manager/windows-core-gate-v1' -or $m.source_run_id -ne " + quote(args.run_id) + "){throw 'Foreign archive retry root'}",
        "if(@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -like '*\\short_entry*.py*'}).Count -ne 0){throw 'A source wrapper is still running'}",
        "if(Test-Path -LiteralPath (Join-Path $root 'r\\target\\browser-engine\\.prepare.lock')){throw 'Source preparation lock remains'}",
        "$path=Join-Path $root 'package-manifest.json';$p=Get-Content -Raw -LiteralPath $path|ConvertFrom-Json;$files=@{}",
        "foreach($entry in $p.files.PSObject.Properties){if((Get-FileHash -LiteralPath (Join-Path $root $entry.Name) -Algorithm SHA256).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Previous source package changed'};$files[$entry.Name]=$entry.Value}",
        "[IO.File]::Copy($path,(Join-Path $root 'package-manifest-before-archive.json'),$false)",
    ]
    for local, name in (("windows_space.py", "windows_space_v3.py"), ("short_entry.py", "short_entry_v3.py"), ("windows_webrtc.py", "windows_webrtc.py")):
        digest = hashlib.sha256((HERE / local).read_bytes()).hexdigest()
        commands += ["$from=Join-Path $old " + quote(name), "$to=Join-Path $root " + quote(name),
            "if((Get-FileHash -LiteralPath $from -Algorithm SHA256).Hash.ToLowerInvariant() -ne " + quote(digest) + "){throw 'Archive adapter changed'}",
            "[IO.File]::Copy($from,$to,$false)", "$files[" + quote(name) + "]=" + quote(digest)]
    commands += ["[IO.File]::WriteAllText($path,(@{files=$files}|ConvertTo-Json -Depth 4),[Text.UTF8Encoding]::new($false))",
                 "[pscustomobject]@{verified_files=$files.Count;fresh_regular_file_stat=$true;previous_wrappers_preserved=$true;limits_changed=$false}|ConvertTo-Json -Compress"]
    print(remote("\n".join(commands), HERE / ".build" / args.run_id / "archive-retry-staging.json", timeout=60).strip())


if __name__ == "__main__":
    main()
