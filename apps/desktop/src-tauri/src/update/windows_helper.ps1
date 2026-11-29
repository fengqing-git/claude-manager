# Runs as the person, never elevated: waits for the setup program the app started with
# administrator rights, records how the update ended in result.txt, and opens the app again.
# The app puts $Records, $App, $Status, $Attempt, $Version, $InstallerPid and $WaitMinutes first.
$ErrorActionPreference = 'Continue'
$log = Join-Path $Records 'update.log'
# The app creates the folder; without it nothing could be recorded.
New-Item -ItemType Directory -Force -Path $Records -ErrorAction SilentlyContinue | Out-Null

function Say([string]$Text) {
    try {
        if ((Test-Path -LiteralPath $log) -and (Get-Item -LiteralPath $log).Length -gt 1MB) {
            Move-Item -LiteralPath $log -Destination ($log + '.old') -Force
        }
        $stamp = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
        Add-Content -LiteralPath $log -Value "$stamp $Text" -Encoding UTF8
    } catch { }
}

# The setup program's update-status.txt, when it describes this attempt. It is read sharing write
# and delete access, so the setup program can always replace it meanwhile.
function Read-Lines {
    try {
        $stream = [IO.FileStream]::new($Status, [IO.FileMode]::Open, [IO.FileAccess]::Read,
            [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete)
        try {
            if ($stream.Length -gt 65536) { return $null }
            $reader = [IO.StreamReader]::new($stream)
            return $reader.ReadToEnd() -split "`r?`n"
        } finally { $stream.Dispose() }
    } catch {
        # Constrained language allows no .NET calls; a plain read still works (or tells why not).
        if ((Get-Item -LiteralPath $Status -ErrorAction Stop).Length -gt 65536) { return $null }
        return Get-Content -LiteralPath $Status -ErrorAction Stop
    }
}

function Read-Status {
    try {
        $lines = Read-Lines
        if ($null -eq $lines) { return $null }
        $fields = @{}
        foreach ($line in $lines) {
            $at = $line.IndexOf('=')
            if ($at -gt 0) { $fields[$line.Substring(0, $at)] = $line.Substring($at + 1) }
        }
        if ($fields['attempt'] -ne $Attempt) { return $null }
        return $fields
    } catch { return $null }
}

function Save-Result([string]$Result, [string]$Stage, [string]$Changed, [string]$Detail) {
    $lines = @("attempt=$Attempt", "version=$Version", "result=$Result", "stage=$Stage",
        "changed=$Changed", "detail=$Detail")
    $temporary = Join-Path $Records ('.result-' + $PID)
    try {
        Set-Content -LiteralPath $temporary -Value $lines -Encoding UTF8 -ErrorAction Stop
        Move-Item -LiteralPath $temporary -Destination (Join-Path $Records 'result.txt') -Force -ErrorAction Stop
    } catch {
        Say "could not record the result: $($_.Exception.Message)"
    }
}

function Test-Running {
    $null -ne (Get-Process -Id $InstallerPid -ErrorAction SilentlyContinue)
}

Say "the setup program (process $InstallerPid) is installing $Version; waiting for it"
$deadline = (Get-Date).AddMinutes($WaitMinutes)
$fields = $null
while ($true) {
    $fields = Read-Status
    if ($fields -and ($fields['result'] -eq 'ok' -or $fields['result'] -eq 'failed')) { break }
    if (-not (Test-Running)) {
        # It may have finished between the two looks.
        $fields = Read-Status
        break
    }
    if ((Get-Date) -gt $deadline) { break }
    Start-Sleep -Milliseconds 500
}

if ($fields -and $fields['result'] -eq 'ok') {
    Save-Result 'ok' '' $fields['changed'] ''
    Say "the setup program installed $Version"
} elseif ($fields -and $fields['result'] -eq 'failed') {
    Save-Result 'failed' $fields['stage'] $fields['changed'] $fields['detail']
    Say "the setup program stopped at $($fields['stage']) (files changed: $($fields['changed'])): $($fields['detail'])"
} elseif (Test-Running) {
    $changed = if ($fields) { $fields['changed'] } else { '' }
    Save-Result 'failed' 'timeout' $changed ''
    Say "the setup program was still running after $WaitMinutes minutes"
} else {
    $changed = if ($fields) { $fields['changed'] } else { '' }
    Save-Result 'failed' 'interrupted' $changed ''
    Say 'the setup program ended without recording a result'
}

# Its window closes a moment after it records the result.
try { Wait-Process -Id $InstallerPid -Timeout 30 -ErrorAction Stop } catch { }
Say "opening $App"
try {
    Start-Process -FilePath $App -ErrorAction Stop
} catch {
    Say "could not open the app: $($_.Exception.Message)"
}
