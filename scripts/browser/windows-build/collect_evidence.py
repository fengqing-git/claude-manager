"""Collect bounded build receipts and scoped process metadata without credentials."""

from __future__ import annotations

import argparse
import json
import re

from deploy import HERE, quote, remote

FILES = ["prepare-state.json", "sdk-state.json", "sdk-smoke-state.json", "sdk-debuggers-state.json",
         "sdk-image-state.json", "debugger-msi-signature.json", "python-private-module-path.json",
         "git-longpaths.json", ".cm-browser-core-gate.json", "package-manifest.json",
         "toolchain-probe-state.json", "source-migration.json", "sdk-clang-smoke-state.json",
         "clang-provenance.json", "open-size-native.json", "webrtc-archive-state.json",
         "webrtc-extraction-state.json", "windows-webrtc-import-state.json", "desktop-status-state.json",
         "external-budget-roots.json", "toolchain-setup-probe/receipt.json",
         "portable-toolchain/receipt.json", "toolchain-activation.json",
         "x86-toolchain-source/receipt.json", "gn-dispatcher/receipt.json",
         "gn-dispatcher/attempt-2/receipt.json", "packaged-clang-smoke/receipt.json",
         "gn-dispatcher/attempt-3/receipt.json", "packaged-clang-smoke-2/receipt.json",
         "packaged-clang-smoke-3/receipt.json", "atl-source/download-receipt.json",
         "atl-source/receipt.json", "atl-source/opc-signature-verification.json", "build-job/attempt-1/receipt.json",
         "gn-json-contract/d792a1d8d88e4251abd592cb4e8b9ca0/receipt.json"]
SHORT_FILES = ["prepare-state.json", "space-accounting-native.json", ".cm-browser-core-gate.json",
               "webrtc-archive-state.json", "webrtc-extraction-state.json", "windows-webrtc-import-state.json",
               "sdk-reverify-state.json", "toolchain-reverify.json", "toolchain-activation.json", "source-hooks.json"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    arguments = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{32}", arguments.run_id):
        raise ValueError("Invalid workspace ID")
    root = "D:\\cm-browser-core-gate\\" + arguments.run_id
    script = ["$root=" + quote(root), "$states=@{}"]
    for name in FILES:
        script += ["$path=Join-Path $root " + quote(name),
                   "if(Test-Path -LiteralPath $path){if((Get-Item -LiteralPath $path).Length -gt 1048576){throw 'Oversized receipt'};"
                   "$states[" + quote(name) + "]=[string](Get-Content -Raw -LiteralPath $path)}"]
    script += [
        "$marker=$states['.cm-browser-core-gate.json']|ConvertFrom-Json",
        "if($marker.owner -ne 'claude-manager/windows-core-gate-v1' -or $marker.run_id -ne " + quote(arguments.run_id) + "){throw 'Foreign evidence root'}",
        "$short='D:\\cmcg-" + arguments.run_id[:16] + "'",
        "if($states.ContainsKey('source-migration.json')){$migration=$states['source-migration.json']|ConvertFrom-Json;"
        "if([IO.Path]::GetFullPath($migration.short_root) -ne [IO.Path]::GetFullPath($short)){throw 'Foreign short evidence root'};"
        "if(([IO.File]::GetAttributes($short) -band [IO.FileAttributes]::ReparsePoint) -ne 0){throw 'Reparse short evidence root'};"
        "$m=Get-Content -Raw -LiteralPath (Join-Path $short '.cm-browser-core-gate.json')|ConvertFrom-Json;"
        "if($m.owner -ne $marker.owner -or $m.source_run_id -ne $marker.run_id){throw 'Foreign short source marker'};"
        "foreach($name in @(" + ",".join("'" + name + "'" for name in SHORT_FILES) + ")){$p=Join-Path $short $name;if(Test-Path -LiteralPath $p){"
        "if((Get-Item -LiteralPath $p).Length -gt 1048576){throw 'Oversized short receipt'};"
        "$states['short-'+$name]=[string](Get-Content -Raw -LiteralPath $p)}};"
        "foreach($name in @('preparation-receipt.json','official-webrtc-import.json')){"
        "$p=Join-Path $short ('r\\target\\browser-engine\\w\\'+$name);if(Test-Path -LiteralPath $p){"
        "if((Get-Item -LiteralPath $p).Length -gt 1048576){throw 'Oversized short source receipt'};"
        "$states['short-'+$name]=[string](Get-Content -Raw -LiteralPath $p)}};"
        "foreach($folder in @('gn-dispatcher','gn-smoke')){$base=Join-Path $short $folder;if(Test-Path -LiteralPath $base){"
        "foreach($p in @(Get-ChildItem -LiteralPath $base -Recurse -Depth 1 -Filter '*.json' -File|Where-Object {$_.Name -ne 'invocations.jsonl'})){"
        "if($p.Length -gt 1048576 -or ($p.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Invalid short receipt'};"
        "$states['short-'+$folder+'-'+$p.Directory.Name+'-'+$p.Name]=[string](Get-Content -Raw -LiteralPath $p.FullName)}}};"
        "$shortPackage=Get-Content -Raw -LiteralPath (Join-Path $short 'package-manifest.json')|ConvertFrom-Json;$shortVerified=0;"
        "foreach($entry in $shortPackage.files.PSObject.Properties){$path=Join-Path $short $entry.Name;"
        "if((Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Short package source changed'};$shortVerified++};"
        "$states['short-package-files-reverified']=[string]$shortVerified;"
        "$native=Join-Path $short 'r\\target\\browser-engine\\w\\native-build-win';"
        "if(Test-Path -LiteralPath $native){if(([IO.File]::GetAttributes($native) -band [IO.FileAttributes]::ReparsePoint) -ne 0){throw 'Reparse native evidence root'};"
        "$receipts=@(Get-ChildItem -LiteralPath $native -Filter '*.json' -File);if($receipts.Count -gt 100){throw 'Too many native receipts'};"
        "foreach($p in $receipts){if($p.Length -gt 1048576 -or ($p.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Invalid native receipt'};"
        "$states['native-'+$p.Name]=[string](Get-Content -Raw -LiteralPath $p.FullName)}}}",
        "$package=$states['package-manifest.json']|ConvertFrom-Json;$verified=0",
        "foreach($entry in $package.files.PSObject.Properties){$path=Join-Path $root $entry.Name;"
        "if((Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Copied preparation source changed'};$verified++}",
        "$identity=[Security.Principal.WindowsIdentity]::GetCurrent();$acl=Get-Acl -LiteralPath $root",
        "$oldPrefix=$root.TrimEnd('\\')+'\\';$shortPrefix=$short.TrimEnd('\\')+'\\'",
        "$processes=@(Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,ExecutablePath,ReadTransferCount,WriteTransferCount|Where-Object {$p=$_;"
        "$p.ExecutablePath -and ($p.ExecutablePath.StartsWith($oldPrefix,[StringComparison]::OrdinalIgnoreCase) -or "
        "$p.ExecutablePath.StartsWith($shortPrefix,[StringComparison]::OrdinalIgnoreCase))}"
        "|Select-Object ProcessId,ParentProcessId,Name,ReadTransferCount,WriteTransferCount)",
        "$sdk='C:\\Program Files (x86)\\Windows Kits\\10\\Include'",
        "[pscustomobject]@{observed_at=[DateTime]::UtcNow.ToString('o');states=$states;"
        "package_files_reverified=$verified;owner_only_acl=($acl.AreAccessRulesProtected -and $acl.Access.Count -eq 1 -and $acl.Owner -eq $identity.Name);"
        "processes=$processes;drive_free_bytes=([IO.DriveInfo]::new('D:')).AvailableFreeSpace;"
        "system_sdk_versions=@(Get-ChildItem -LiteralPath $sdk -Directory|Select-Object -ExpandProperty Name);"
        "long_paths_enabled=(Get-ItemProperty -LiteralPath 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\FileSystem').LongPathsEnabled;"
        "session_id=[Diagnostics.Process]::GetCurrentProcess().SessionId}|ConvertTo-Json -Depth 5 -Compress",
    ]
    output = HERE / ".build" / arguments.run_id / "evidence-raw.json"
    payload = json.loads(remote("\n".join(script), output, timeout=60))
    payload["states"] = {name: json.loads(value.lstrip("\ufeff")) for name, value in payload["states"].items()}
    snapshot = output.parent / ("evidence-" + re.sub(r"[^0-9]", "", payload["observed_at"]) + ".json")
    snapshot.write_text(json.dumps(payload, indent=2) + "\n")
    (output.parent / "evidence.json").write_bytes(snapshot.read_bytes())
    print(json.dumps({"evidence": str(output.parent / "evidence.json"),
                      "source_prepared": payload["states"].get("short-prepare-state.json", payload["states"]["prepare-state.json"])["source_prepared"],
                      "debuggers_ready": payload["states"]["sdk-debuggers-state.json"]["debuggers_ready"],
                      "owner_only_acl": payload["owner_only_acl"]}, indent=2))


if __name__ == "__main__":
    main()
