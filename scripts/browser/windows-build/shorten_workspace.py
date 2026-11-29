"""Move only stopped, freshly owned source assets into an owner-only shorter root."""

from __future__ import annotations

import argparse
import hashlib
import json
import re

from deploy import HERE, quote, remote
from pins import source_pin


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    arguments = parser.parse_args()
    run_id = arguments.run_id
    if not re.fullmatch(r"[0-9a-f]{32}", run_id):
        raise ValueError("Invalid workspace ID")
    previous = "D:\\cm-browser-core-gate\\" + run_id
    target = "D:\\cmcg-" + run_id[:16]
    pin = source_pin()
    script = [
        "$old=" + quote(previous), "$new=" + quote(target),
        "$oldMarker=Get-Content -Raw -LiteralPath (Join-Path $old '.cm-browser-core-gate.json')|ConvertFrom-Json",
        "if($oldMarker.owner -ne 'claude-manager/windows-core-gate-v1' -or $oldMarker.run_id -ne " + quote(run_id) + "){throw 'Foreign migration source'}",
        "if(Test-Path -LiteralPath $new){throw 'Preserve the existing short root'}",
        "$active=@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -like ('*'+$old+'*') -or $_.CommandLine -like ('*'+$new+'*')})",
        "if($active.Count -ne 0){throw 'Owned build processes must exit before migration'}",
        "$scan=& (Join-Path $old 'runtime\\python\\python.exe') (Join-Path $old 'windows_space_extended.py');"
        "if($LASTEXITCODE -ne 0){throw 'Strict recursive source path validation failed'};$usage=$scan|ConvertFrom-Json;"
        "if($usage.task_bytes -ge 65GB -or ([IO.DriveInfo]::new('D:')).AvailableFreeSpace -le 37GB){throw 'Aggregate source budget refused migration'}",
        "$oldBudget=Join-Path $old 'repository\\target\\browser-engine';$oldWork=Join-Path $oldBudget 'windows-x64'",
        "if(Test-Path -LiteralPath (Join-Path $oldBudget '.prepare.lock')){throw 'Source preparation lock remains'}",
        "$state=Get-Content -Raw -LiteralPath (Join-Path $old 'prepare-state.json')|ConvertFrom-Json",
        "if($state.source_prepared -or $state.child_exit -ne 2){throw 'Expected the preserved failed source attempt'}",
        "$identity=[Security.Principal.WindowsIdentity]::GetCurrent();$security=[Security.AccessControl.DirectorySecurity]::new()",
        "$security.SetAccessRuleProtection($true,$false);$security.SetOwner($identity.User)",
        "$security.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($identity.User,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))",
        "$null=[IO.Directory]::CreateDirectory($new,$security)",
        "$newBudget=Join-Path $new 'r\\target\\browser-engine';$newWork=Join-Path $newBudget 'w'",
        "$null=[IO.Directory]::CreateDirectory($newBudget)",
        "$git='C:\\Program Files\\Git\\cmd\\git.exe';$env:GIT_CONFIG_NOSYSTEM='1';$env:GIT_CONFIG_GLOBAL='NUL';$env:GIT_TERMINAL_PROMPT='0'",
        "$checks=@(@('src'," + quote(pin["revision"]) + "),@('depot_tools'," + quote(pin["depot_tools_revision"]) + "))",
        "foreach($check in $checks){$repo=Join-Path $oldWork $check[0];$head=& $git --no-optional-locks -C $repo rev-parse HEAD;if($LASTEXITCODE -ne 0 -or $head -ne $check[1]){throw 'Source pin changed before migration'};"
        "$status=& $git --no-optional-locks -C $repo status --porcelain --untracked-files=no;if($LASTEXITCODE -ne 0 -or $status){throw 'Tracked source edits before migration'}}",
        "$package=Get-Content -Raw -LiteralPath (Join-Path $old 'package-manifest.json')|ConvertFrom-Json;$files=@{}",
        "foreach($entry in $package.files.PSObject.Properties){if(!$entry.Name.StartsWith('repository/scripts/browser/') -or $entry.Name.Contains('..')){throw 'Unsafe original package member'};"
        "$from=Join-Path $old $entry.Name;$relative='r/'+$entry.Name.Substring('repository/'.Length);$to=Join-Path $new $relative;"
        "if((Get-FileHash -LiteralPath $from -Algorithm SHA256).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Original package bytes changed'};"
        "$null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to));[IO.File]::Copy($from,$to,$false);"
        "if((Get-FileHash -LiteralPath $to -Algorithm SHA256).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Copied package bytes differ'};$files[$relative]=$entry.Value}",
        "foreach($name in @('source.log','preparation-receipt.json')){[IO.File]::Copy((Join-Path $oldWork $name),(Join-Path $old ('attempt1-'+$name)),$false)}",
        "[IO.File]::Copy((Join-Path $oldBudget '.cm-browser-prepare.json'),(Join-Path $newBudget '.cm-browser-prepare.json'),$false)",
        "$record=[ordered]@{owner='claude-manager/windows-source-migration-v1';previous_root=$old;short_root=$new;"
        "previous_work=$oldWork;short_work=$newWork;source_revision=" + quote(pin["revision"]) + ";"
        "system_registry_changed=$false;junction_or_subst_used=$false;combined_budget_gib=70;free_reserve_gib=37;status='moving'}",
        "$record|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $old 'source-migration.json') -Encoding UTF8",
        "if(@(Get-CimInstance Win32_Process|Where-Object {$_.CommandLine -like ('*'+$old+'*') -or $_.CommandLine -like ('*'+$new+'*')}).Count -ne 0){throw 'Owned process appeared before migration'}",
        "[IO.Directory]::Move($oldWork,$newWork)",
        "[IO.Directory]::Move((Join-Path $oldBudget 'tool-cache'),(Join-Path $newBudget 'tool-cache'))",
        "[IO.File]::Move((Join-Path $newWork 'preparation-receipt.json'),(Join-Path $newWork 'preparation-receipt-before-migration.json'))",
        "foreach($check in $checks){$repo=Join-Path $newWork $check[0];$head=& $git --no-optional-locks -C $repo rev-parse HEAD;if($LASTEXITCODE -ne 0 -or $head -ne $check[1]){throw 'Source pin changed after migration'};"
        "$status=& $git --no-optional-locks -C $repo status --porcelain --untracked-files=no;if($LASTEXITCODE -ne 0 -or $status){throw 'Tracked source edits after migration'}}",
    ]
    for source, destination in (("windows_space_extended.py", "windows_space.py"), ("short_entry.py", "short_entry.py")):
        digest = hashlib.sha256((HERE / ("windows_space.py" if source.startswith("windows_space") else source)).read_bytes()).hexdigest()
        script += ["$from=Join-Path $old " + quote(source), "$to=Join-Path $new " + quote(destination),
                   "if((Get-FileHash -LiteralPath $from -Algorithm SHA256).Hash.ToLowerInvariant() -ne " + quote(digest) + "){throw 'Migration helper changed'}",
                   "[IO.File]::Copy($from,$to,$false)", "$files[" + quote(destination) + "]=" + quote(digest)]
    marker = {"owner": "claude-manager/windows-core-gate-v1", "run_id": "cmcg-" + run_id[:16],
              "source_run_id": run_id, "previous_root": previous,
              "source_revision": pin["revision"]}
    script += [
        "[IO.File]::WriteAllText((Join-Path $new '.cm-browser-core-gate.json')," + quote(json.dumps(marker)) + ",[Text.UTF8Encoding]::new($false))",
        "[IO.File]::WriteAllText((Join-Path $new 'package-manifest.json'),(@{files=$files}|ConvertTo-Json -Depth 4),[Text.UTF8Encoding]::new($false))",
        "$record.status='moved_and_reverified';$record.copied_files=$files.Count;$record.owned_processes_before_move=0;"
        "$record|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $old 'source-migration.json') -Encoding UTF8;"
        "$record|ConvertTo-Json -Depth 4|Set-Content -LiteralPath (Join-Path $new 'source-migration.json') -Encoding UTF8;"
        "$record|ConvertTo-Json -Depth 4 -Compress",
    ]
    output = HERE / ".build" / run_id / "source-migration.json"
    print(remote("\n".join(script), output, timeout=1200).strip())


if __name__ == "__main__":
    main()
