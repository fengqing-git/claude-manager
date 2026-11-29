#!/usr/bin/env python3
"""Compile and exercise the dedicated native pipe fixture on Windows."""

import argparse
import uuid

from deploy import BUILD_ROOT, SOURCE_ROOT, load_run, quote, remote


def build(run):
    local, state = load_run(run)
    root = state["root"]
    script = [
        "$root=[IO.Path]::GetFullPath(" + quote(root) + ")", "$run=" + quote(run),
        "$marker=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-runtime-gate.json')|ConvertFrom-Json",
        "if($marker.owner -ne 'claude-manager/windows-runtime-gate-v1' -or $marker.run_id -ne $run){throw 'Foreign fixture root'}",
        "$manifest=Get-Content -Raw -LiteralPath (Join-Path $root 'package-manifest.json')|ConvertFrom-Json",
        "foreach($entry in $manifest.PSObject.Properties){$path=Join-Path $root $entry.Name; if((Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Fixture source hash differs'}}",
        "$old=" + quote(BUILD_ROOT), "$src=" + quote(SOURCE_ROOT),
        "$oldMarker=Get-Content -Raw -LiteralPath (Join-Path $old '.cm-browser-core-gate.json')|ConvertFrom-Json",
        "if($oldMarker.owner -ne 'claude-manager/windows-core-gate-v1' -or $oldMarker.run_id -ne 'a439552780d64d54903e6a61a5c29647'){throw 'Foreign SDK root'}",
        "if((Get-Content -Raw -LiteralPath (Join-Path $src 'third_party\llvm-build\Release+Asserts\cr_build_revision')).Trim() -ne 'llvmorg-24-init-7747-g62397f8b-67'){throw 'Compiler pin differs'}",
        "if(Test-Path -LiteralPath (Join-Path $root 'fixture.exe')){throw 'Fixture executable already exists'}",
        "$self=Get-Process -Id $PID",
        "[PSCustomObject]@{pid=$PID;started_utc_ticks=$self.StartTime.ToUniversalTime().Ticks;kind='owned_runtime_build_controller'}|ConvertTo-Json -Compress|Set-Content -LiteralPath (Join-Path $root 'build-controller.json')",
        "Push-Location -LiteralPath (Join-Path $root 'build')",
        "try{& $env:ComSpec /d /c build.cmd;$code=$LASTEXITCODE}finally{Pop-Location}",
        "$log=Get-Content -Raw -LiteralPath (Join-Path $root 'build\compiler.log')",
        "if($log.Contains('10.0.26100.0')){throw 'System SDK header fallback refused'}",
        "if($code -ne 0){[PSCustomObject]@{compile_exit=$code;passed=$false;tail=($log -split \"`r?`n\"|Select-Object -Last 25)}|ConvertTo-Json -Depth 4 -Compress;exit 1}",
        "$exe=Join-Path $root 'fixture.exe'",
        "$native=Start-Process -FilePath $exe -ArgumentList '--pipe-self-test' -WorkingDirectory $root -PassThru",
        "$nativeStarted=$native.StartTime",
        "if(!$native.WaitForExit(90000)){if($native.Path -ne $exe -or $native.StartTime -ne $nativeStarted){throw 'Owned fixture identity changed'};$native.Kill();$null=$native.WaitForExit(5000);throw 'Native pipe fixture timed out'}",
        "$native.Refresh();$nativeExit=$native.ExitCode",
        "$result=Get-Content -Raw -LiteralPath (Join-Path $root 'state\pipe-result.json')|ConvertFrom-Json",
        "$record=[PSCustomObject]@{compile_exit=$code;native_exit=$nativeExit;exe_sha256=(Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash.ToLowerInvariant();bridge_sha256=(Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $root 'runtime_bridge.dll')).Hash.ToLowerInvariant();sdk_header_fallback=$false;pipe_result=$result;browser_runtime_gate='not_run'}",
        "$record|ConvertTo-Json -Depth 5|Set-Content -Encoding UTF8 -LiteralPath (Join-Path $root 'build-state.json')",
        "$record|ConvertTo-Json -Depth 5 -Compress",
        "if($nativeExit -ne 0 -or !$result.passed -or $result.cases -ne 5 -or $result.remaining_children -ne 0){exit 1}",
    ]
    remote("\n".join(script), local / ("build-output-" + uuid.uuid4().hex + ".json"), timeout=240)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    build(parser.parse_args().run_id)
