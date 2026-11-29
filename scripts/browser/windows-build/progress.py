"""Read a bounded live native log using a shared file handle, not directory metadata."""

import argparse
import json
import re

from deploy import HERE, quote, remote


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    parser.add_argument("--tail-lines", type=int, choices=range(1, 201), default=12)
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{32}", args.run_id):
        raise ValueError("Invalid workspace ID")
    root = "D:\\cmcg-" + args.run_id[:16]
    script = ["$root=" + quote(root),
        "$m=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-core-gate.json')|ConvertFrom-Json",
        "if($m.owner -ne 'claude-manager/windows-core-gate-v1' -or $m.source_run_id -ne " + quote(args.run_id) + "){throw 'Foreign live-log root'}",
        "$state=Join-Path $root 'r\\target\\browser-engine\\w\\native-build-win'",
        "$log=Get-ChildItem -LiteralPath $state -Filter '*.log' -File|Sort-Object Name|Select-Object -Last 1",
        "if(!$log){throw 'No native log yet'};if($log.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Reparse log refused'}",
        "$share=[IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete",
        "$stream=[IO.File]::Open($log.FullName,[IO.FileMode]::Open,[IO.FileAccess]::Read,$share)",
        "try{$length=$stream.Length;$null=$stream.Seek([Math]::Max(0,$length-16384),[IO.SeekOrigin]::Begin);"
        "$reader=[IO.StreamReader]::new($stream,[Text.UTF8Encoding]::new($false,$false),$true,4096,$true);"
        "try{$tail=$reader.ReadToEnd()}finally{$reader.Dispose()}}finally{$stream.Dispose()}",
        "[pscustomobject]@{observed_at=[DateTime]::UtcNow.ToString('o');log=$log.FullName;fresh_bytes=$length;"
        "tail=$tail;directory_length_used=$false}|ConvertTo-Json -Depth 3 -Compress"]
    path = HERE / ".build" / args.run_id / "native-progress.json"
    payload = json.loads(remote("\n".join(script), path, timeout=30))
    lines = payload["tail"].splitlines()
    payload["tail"] = "\n".join(lines[-args.tail_lines:])
    payload["display_truncated"] = len(lines) > args.tail_lines
    print(json.dumps(payload, indent=2))


if __name__ == "__main__":
    main()
