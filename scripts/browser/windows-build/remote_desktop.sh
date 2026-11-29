#!/bin/bash
# Runs a cmd.exe command line in the desktop user's interactive session on the Windows test PC
# through its own temporary scheduled task, preserving its output (%OUT%) and receipt.
# Usage: CM_WINDOWS_TEST_USER=<desktop user> remote_desktop.sh '<command line>' [timeout seconds]
#        [limited|highest]  (the host comes from remote_powershell.sh's CM_WINDOWS_TEST_HOST)
set -euo pipefail
desktop_user="${CM_WINDOWS_TEST_USER:?set CM_WINDOWS_TEST_USER to the desktop user of the test PC}"
if [[ ! $desktop_user =~ ^[A-Za-z0-9._-]{1,64}$ ]]; then
    printf 'CM_WINDOWS_TEST_USER must be a plain Windows user name.\n' >&2
    exit 2
fi
cmdline="$1"
timeout="${2:-240}"
level="${3:-limited}"
case "$level" in
    limited) task_level=Limited ;;
    highest) task_level=Highest ;;
    *) printf 'The desktop run level must be limited or highest.\n' >&2; exit 2 ;;
esac
if [[ ! $timeout =~ ^[0-9]+$ || $timeout -lt 1 || $timeout -gt 540 ]]; then
    printf 'The desktop timeout must be 1 to 540 seconds.\n' >&2
    exit 2
fi
command_payload=$(printf '%s' "$cmdline" | base64 | tr -d '\r\n')
dir="$(dirname "$0")"
"$dir/remote_powershell.sh" <<PS
\$ProgressPreference='SilentlyContinue'
\$run = [Guid]::NewGuid().ToString('N')
\$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
\$desktop = ([Security.Principal.NTAccount]::new('$desktop_user')).Translate([Security.Principal.SecurityIdentifier])
\$base = 'C:\Users\Public\cm-agent'
if ('$task_level' -eq 'Highest') {
    \$base = 'D:\cm-browser-m3-tools-20261101'
    \$parent = Get-Item -LiteralPath \$base
    \$parentAcl = Get-Acl -LiteralPath \$base
    if ((\$parent.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or
        -not \$parentAcl.AreAccessRulesProtected -or
        \$parentAcl.GetOwner([Security.Principal.SecurityIdentifier]).Value -ne \$identity.User.Value) {
        throw 'An elevated desktop task requires the protected owned tool folder.'
    }
    foreach (\$rule in \$parentAcl.GetAccessRules(\$true,\$true,[Security.Principal.SecurityIdentifier])) {
        if (\$rule.AccessControlType -eq 'Allow' -and
            \$rule.IdentityReference.Value -notin @(\$identity.User.Value,'S-1-5-18','S-1-5-32-544') -and
            ([long]\$rule.FileSystemRights -band [long]0x500d0156) -ne 0) {
            throw 'The elevated task parent has an untrusted writer.'
        }
    }
}
\$folder = Join-Path \$base \$run
\$acl = [Security.AccessControl.DirectorySecurity]::new()
\$acl.SetOwner(\$identity.User)
\$acl.SetAccessRuleProtection(\$true,\$false)
foreach (\$sid in @(\$identity.User,[Security.Principal.SecurityIdentifier]::new('S-1-5-18'),[Security.Principal.SecurityIdentifier]::new('S-1-5-32-544'))) {
    \$acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(\$sid,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
}
\$desktopRights = if ('$task_level' -eq 'Highest') { 'ReadAndExecute' } else { 'Modify' }
\$acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(\$desktop,\$desktopRights,'ContainerInherit,ObjectInherit','None','Allow'))
\$null = [IO.Directory]::CreateDirectory(\$folder,\$acl)
\$out = Join-Path \$folder 'gui-out.txt'
if ('$task_level' -eq 'Highest') {
    [IO.File]::WriteAllText(\$out,'',[Text.UTF8Encoding]::new(\$false))
}
\$name = 'CmAgentInteractive-' + \$run
\$line = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('$command_payload')).Replace('%OUT%', \$out)
\$action = New-ScheduledTaskAction -Execute (Join-Path ([Environment]::SystemDirectory) 'cmd.exe') -Argument ('/d /c ' + \$line) -WorkingDirectory \$folder
\$principal = New-ScheduledTaskPrincipal -UserId '$desktop_user' -LogonType Interactive -RunLevel $task_level
\$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Minutes 10) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
\$registered = \$false
\$receipt = @{task=\$name;run_id=\$run;run_level='$task_level';output=\$out;started_utc=[DateTime]::UtcNow.ToString('o');completed=\$false}
try {
    Register-ScheduledTask -TaskName \$name -Action \$action -Principal \$principal -Settings \$settings | Out-Null
    \$registered = \$true
    \$initial = (Get-ScheduledTaskInfo -TaskName \$name).LastRunTime
    Start-ScheduledTask -TaskName \$name
    \$deadline = [DateTime]::UtcNow.AddSeconds($timeout)
    do {
        Start-Sleep -Milliseconds 500
        \$info = Get-ScheduledTaskInfo -TaskName \$name
        \$running = (Get-ScheduledTask -TaskName \$name).State -eq 'Running'
        if (\$info.LastRunTime -ne \$initial -and -not \$running -and
            \$info.LastTaskResult -notin @(267009,267011)) { break }
    } while ([DateTime]::UtcNow -lt \$deadline)
    if (\$info.LastRunTime -eq \$initial -or \$running -or
        \$info.LastTaskResult -in @(267009,267011)) { throw 'The owned desktop task timed out.' }
    \$receipt.result = \$info.LastTaskResult
    \$receipt.completed = \$true
    'task result: ' + \$info.LastTaskResult
    if (Test-Path -LiteralPath \$out) { Get-Content -LiteralPath \$out -Encoding UTF8 }
    if (\$info.LastTaskResult -ne 0) { throw ('The desktop command failed: ' + \$info.LastTaskResult) }
} finally {
    if (\$registered) {
        if ((Get-ScheduledTask -TaskName \$name).State -eq 'Running') { Stop-ScheduledTask -TaskName \$name }
        Unregister-ScheduledTask -TaskName \$name -Confirm:\$false
    }
    \$receipt.ended_utc = [DateTime]::UtcNow.ToString('o')
    \$receipt | ConvertTo-Json | Set-Content -LiteralPath (Join-Path \$folder 'task.json') -Encoding UTF8
    'task receipt: ' + (Join-Path \$folder 'task.json')
}
PS
