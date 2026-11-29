# Runs the real-core smoke test elevated (High integrity, UAC on) in the logged-on
# user's desktop session, then checks that the account browser started in place.
# Before the do-not-de-elevate fix Chromium relaunched itself de-elevated through
# the shell, the copy had no control or network pipe, and the handshake failed.
#
# Usage: run from an elevated shell (an administrator's SSH session is elevated)
# while that administrator is logged on to the desktop; the task runs in that
# desktop session. Place the test binary beside the core staged by
# windows-build/core_package.py, as for the plain smoke test:
#   powershell -ExecutionPolicy Bypass -File elevated_smoke.ps1 -TestExe D:\cmcore\cm_daemon-<hash>.exe
param(
    [Parameter(Mandatory = $true)] [string] $TestExe,
    [int] $TimeoutSeconds = 300
)
$ErrorActionPreference = 'Stop'

$exe = (Resolve-Path -LiteralPath $TestExe).Path
$folder = Split-Path -Parent $exe
$log = Join-Path $folder 'elevated-smoke.log'
$groups = Join-Path $folder 'elevated-smoke-groups.txt'
$status = Join-Path $folder 'smoke-status.txt'
$close = Join-Path $folder 'smoke-close'
foreach ($stale in @($log, $groups, $status, $close)) {
    Remove-Item -LiteralPath $stale -Force -ErrorAction SilentlyContinue
}

$policy = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
if ($policy.EnableLUA -ne 1) {
    throw 'UAC is off; Chromium only de-elevates with UAC on, so this check would prove nothing'
}

$test = 'native_windows::smoke_test::opens_and_closes_the_real_core'
$command = "/c whoami /groups > `"$groups`" & `"$exe`" --ignored --nocapture --test-threads=1 $test > `"$log`" 2>&1"
$action = New-ScheduledTaskAction -Execute 'cmd.exe' -Argument $command -WorkingDirectory $folder
$principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" `
    -LogonType Interactive -RunLevel Highest
$name = 'cm-elevated-smoke-' + [guid]::NewGuid().ToString('N')
Register-ScheduledTask -TaskName $name -Action $action -Principal $principal | Out-Null
try {
    Start-ScheduledTask -TaskName $name
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while (-not (Test-Path -LiteralPath $status) -and (Get-Date) -lt $deadline -and
           (Get-ScheduledTask -TaskName $name).State -eq 'Running') {
        Start-Sleep -Seconds 2
    }
    New-Item -ItemType File -Path $close -Force | Out-Null
    while ((Get-ScheduledTask -TaskName $name).State -eq 'Running' -and (Get-Date) -lt $deadline) {
        Start-Sleep -Seconds 2
    }
    $result = (Get-ScheduledTaskInfo -TaskName $name).LastTaskResult
} finally {
    Unregister-ScheduledTask -TaskName $name -Confirm:$false
}

if (-not (Test-Path -LiteralPath $groups) -or
    -not (Select-String -LiteralPath $groups -Pattern 'S-1-16-12288' -Quiet)) {
    throw "The test did not run at High integrity; see $groups"
}
$output = if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Raw } else { '' }
if ($result -ne 0 -or $output -notmatch 'PASS ready handshake' -or
    $output -notmatch 'test result: ok\. 1 passed') {
    throw "The elevated account browser did not start in place (task result $result); see $log"
}
'PASS an elevated (High integrity) account browser starts and closes normally'
