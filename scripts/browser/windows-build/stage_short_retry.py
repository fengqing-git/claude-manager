"""Add versioned retry wrappers after quiescence, preserving every earlier source receipt."""

from __future__ import annotations

import argparse
import hashlib
import re

from deploy import HERE, quote, remote


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    arguments = parser.parse_args()
    run_id = arguments.run_id
    if not re.fullmatch(r"[0-9a-f]{32}", run_id):
        raise ValueError("Invalid workspace ID")
    previous = "D:\\cm-browser-core-gate\\" + run_id
    root = "D:\\cmcg-" + run_id[:16]
    script = [
        "$old=" + quote(previous), "$root=" + quote(root),
        "$m=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-core-gate.json')|ConvertFrom-Json",
        "if($m.owner -ne 'claude-manager/windows-core-gate-v1' -or $m.source_run_id -ne " + quote(run_id) + "){throw 'Foreign retry root'}",
        "if(@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -like ('*'+$old+'*') -or $_.CommandLine -like ('*'+$root+'*')}).Count -ne 0){throw 'Owned processes remain before retry'}",
        "if(Test-Path -LiteralPath (Join-Path $root 'r\\target\\browser-engine\\.prepare.lock')){throw 'Source preparation lock remains'}",
        "$manifest=Join-Path $root 'package-manifest.json';$package=Get-Content -Raw -LiteralPath $manifest|ConvertFrom-Json;$files=@{}",
        "foreach($entry in $package.files.PSObject.Properties){$path=Join-Path $root $entry.Name;"
        "if((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Original migrated package changed'};$files[$entry.Name]=$entry.Value}",
        "[IO.File]::Copy($manifest,(Join-Path $root 'package-manifest-before-retry2.json'),$false)",
        "[IO.File]::Copy((Join-Path $root 'space-accounting-native.json'),(Join-Path $root 'space-accounting-native-before-v2.json'),$false)",
    ]
    for local, name in (("windows_space.py", "windows_space_v2.py"), ("short_entry.py", "short_entry_v2.py")):
        digest = hashlib.sha256((HERE / local).read_bytes()).hexdigest()
        script += ["$from=Join-Path $old " + quote(name), "$to=Join-Path $root " + quote(name),
                   "if((Get-FileHash -LiteralPath $from -Algorithm SHA256).Hash.ToLowerInvariant() -ne " + quote(digest) + "){throw 'Retry wrapper source changed'}",
                   "[IO.File]::Copy($from,$to,$false)", "$files[" + quote(name) + "]=" + quote(digest)]
    script += [
        "[IO.File]::WriteAllText($manifest,(@{files=$files}|ConvertTo-Json -Depth 4),[Text.UTF8Encoding]::new($false))",
        "[pscustomobject]@{owned_processes_before_retry=0;verified_files=$files.Count;original_wrappers_preserved=$true;"
        "canonical_root_reparse_policy_changed=$false;leaf_symlink_policy='known_file_tag_relative_target_inside_same_owned_root_not_followed'}|ConvertTo-Json -Compress",
    ]
    print(remote("\n".join(script), HERE / ".build" / run_id / "short-retry-staging.json", timeout=60).strip())


if __name__ == "__main__":
    main()
