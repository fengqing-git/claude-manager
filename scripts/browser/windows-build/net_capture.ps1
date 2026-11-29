# Starts or stops an owned network/DNS/process trace. Run elevated in a trusted local folder.
param(
    [Parameter(Mandatory = $true)][ValidateSet('start', 'stop')][string]$Action,
    [Parameter(Mandatory = $true)][string]$Folder,
    [string]$DnsControlName,
    [ValidateRange(0, 2147483647)][int]$DnsControlPid = 0
)
$ErrorActionPreference = 'Stop'
$session = 'cm-browser-net'
$owner = 'claude-manager-browser-net-capture-v1'
if (-not [IO.Path]::IsPathRooted($Folder) -or $Folder.StartsWith('\\')) {
    throw 'Use an absolute local capture folder.'
}
$Folder = [IO.Path]::GetFullPath($Folder).TrimEnd('\')
$ancestor = $Folder
while ($ancestor) {
    if (Test-Path -LiteralPath $ancestor) {
        $item = Get-Item -LiteralPath $ancestor -Force
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw 'Reparse points are not capture folders.'
        }
    }
    $parent = Split-Path -Parent $ancestor
    if ($parent -eq $ancestor) { break }
    $ancestor = $parent
}
$trace = Join-Path $Folder 'net.etl'
$receipt = Join-Path $Folder 'capture.json'
$state = $null

function Save-State {
    $state | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $receipt -Encoding UTF8
    ($state | ConvertTo-Json -Depth 10 -Compress) |
        Add-Content -LiteralPath (Join-Path $Folder 'capture-history.jsonl') -Encoding UTF8
}

function Invoke-Checked([string]$Tool, [string[]]$Arguments, [string]$LogName) {
    $log = Join-Path $Folder $LogName
    if (Test-Path -LiteralPath $log) { throw "The command log already exists: $LogName" }
    if ($Tool -notin @('logman', 'tracerpt', 'netsh')) { throw 'Unexpected capture tool.' }
    $application = Join-Path ([Environment]::SystemDirectory) ($Tool + '.exe')
    if (-not (Test-Path -LiteralPath $application -PathType Leaf)) { throw "The capture tool is missing: $Tool" }
    $before = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        $global:LASTEXITCODE = $null
        $output = & $application @Arguments 2>&1
        $code = $global:LASTEXITCODE
    } finally {
        $ErrorActionPreference = $before
    }
    $output | Out-File -LiteralPath $log -Encoding UTF8
    $record = @{ tool = $Tool; arguments = $Arguments; exit_code = $code;
        log = $LogName; utc = [DateTime]::UtcNow.ToString('o') }
    ($record | ConvertTo-Json -Depth 4 -Compress) |
        Add-Content -LiteralPath (Join-Path $Folder 'commands.jsonl') -Encoding UTF8
    if ($null -eq $code -or $code -ne 0) { throw "$Tool failed; see $LogName (exit $code)." }
    return ($output | Out-String)
}

function Save-Processes([string]$Name) {
    $rows = @(Get-CimInstance Win32_Process | ForEach-Object {
        @{ pid = [int]$_.ProcessId; image = $_.ExecutablePath;
            created_utc = $(if ($_.CreationDate) { $_.CreationDate.ToUniversalTime().ToString('o') } else { $null }) }
    })
    @{ captured_utc = [DateTime]::UtcNow.ToString('o'); processes = $rows } |
        ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $Folder $Name) -Encoding UTF8
}

function Confirm-OwnedTrace([string]$LogName) {
    $details = Invoke-Checked 'logman' @('query', $session, '-ets') $LogName
    $outputLine = '(?im)^[^:\r\n]+:[ \t]*' + [regex]::Escape($trace) + '[ \t]*\r?$'
    if ($details -notmatch $outputLine) {
        throw 'The active trace output does not match this capture; it was not stopped.'
    }
}

if ($Action -eq 'start') {
    if (Test-Path -LiteralPath $Folder) { throw 'The capture folder already exists; preserve it and choose a new folder.' }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($identity.User)
    $acl.SetAccessRuleProtection($true, $false)
    foreach ($sid in @($identity.User,
        [Security.Principal.SecurityIdentifier]::new('S-1-5-18'),
        [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544'))) {
        $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
            $sid, 'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
    }
    [IO.Directory]::CreateDirectory($Folder, $acl) | Out-Null
    $state = @{ schema = 1; owner = $owner; run_id = [Guid]::NewGuid().ToString('N');
        folder = $Folder; trace = $trace; session = $session; state = 'initializing';
        requested_utc = [DateTime]::UtcNow.ToString('o'); enabled_providers = @();
        trace_started = $false; trace_stopped = $false; capture_completed = $false;
        capture_started_utc = $null; capture_ended_utc = $null; dns_control = $null;
        start_error = $null; stop_error = $null; artifacts = @{} }
    Save-State
    try {
        $sessions = Invoke-Checked 'logman' @('query', '-ets') 'sessions-before.txt'
        if ($sessions -match ('(?im)^\s*' + [regex]::Escape($session) + '(?:\s|$)')) {
            throw 'The named trace is already active; it was not changed.'
        }
        $null = Invoke-Checked 'logman' @('create', 'trace', $session, '-o', $trace,
            '-ets', '-bs', '256', '-nb', '64', '256', '-p',
            'Microsoft-Windows-Kernel-Network', '0xFFFFFFFF', '0x4') 'start-network.txt'
        $state.trace_started = $true
        $state.enabled_providers += 'Microsoft-Windows-Kernel-Network'
        Save-State
        $null = Invoke-Checked 'logman' @('update', 'trace', $session, '-ets', '-p',
            'Microsoft-Windows-DNS-Client', '0xFFFFFFFFFFFFFFFF', '0xFF') 'enable-dns.txt'
        $state.enabled_providers += 'Microsoft-Windows-DNS-Client'
        $null = Invoke-Checked 'logman' @('update', 'trace', $session, '-ets', '-p',
            'Microsoft-Windows-Kernel-Process', '0x10', '0x4') 'enable-process.txt'
        $state.enabled_providers += 'Microsoft-Windows-Kernel-Process'
        $state.capture_started_utc = [DateTime]::UtcNow.ToString('o')
        Save-Processes 'processes-start.json'
        $state.state = 'recording'
        Save-State
        "started $session; capture $($state.run_id)"
    } catch {
        $state.state = 'start_failed'
        $state.start_error = $_.Exception.Message
        Save-State
        if ($state.trace_started) {
            try {
                Confirm-OwnedTrace 'failed-start-query.txt'
                $null = Invoke-Checked 'logman' @('stop', $session, '-ets') 'failed-start-stop.txt'
                $state.trace_stopped = $true
            } catch { $state.stop_error = $_.Exception.Message }
            Save-State
        }
        throw
    }
} else {
    if (-not (Test-Path -LiteralPath $receipt -PathType Leaf)) { throw 'The capture ownership receipt is missing.' }
    if (((Get-Item -LiteralPath $receipt -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw 'The capture receipt cannot be a reparse point.'
    }
    $saved = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json
    if ($saved.owner -ne $owner -or $saved.schema -ne 1 -or $saved.folder -ne $Folder -or
        $saved.trace -ne $trace -or $saved.session -ne $session -or
        -not $saved.trace_started -or $saved.trace_stopped) {
        throw 'The capture receipt does not identify an active owned trace.'
    }
    $state = @{}
    $saved.PSObject.Properties | ForEach-Object { $state[$_.Name] = $_.Value }
    try {
        if ($DnsControlName -or $DnsControlPid) {
            if (-not $DnsControlName -or $DnsControlPid -eq 0 -or
                $DnsControlName.Length -gt 253 -or
                $DnsControlName -notmatch '^[a-zA-Z0-9.-]+\.invalid\.?$' -or
                [Uri]::CheckHostName($DnsControlName.TrimEnd('.')) -ne [UriHostNameType]::Dns) {
                throw 'Provide both a DNS control PID and a unique .invalid DNS name.'
            }
            $state.dns_control = @{ pid = $DnsControlPid; query_name = $DnsControlName.TrimEnd('.').ToLowerInvariant() }
        }
        foreach ($name in @('processes-end.json', 'net.xml', 'net-summary.txt', 'net-report.xml', 'wfp-events.xml')) {
            if (Test-Path -LiteralPath (Join-Path $Folder $name)) { throw "Preserve the existing capture artifact: $name" }
        }
        Confirm-OwnedTrace 'sessions-before-stop.txt'
        Save-Processes 'processes-end.json'
        $state.capture_ended_utc = [DateTime]::UtcNow.ToString('o')
        $null = Invoke-Checked 'logman' @('stop', $session, '-ets') 'stop-trace.txt'
        $state.trace_stopped = $true
        $state.state = 'converting'
        Save-State
        $null = Invoke-Checked 'tracerpt' @($trace, '-o', (Join-Path $Folder 'net.xml'), '-of', 'XML',
            '-summary', (Join-Path $Folder 'net-summary.txt'), '-report', (Join-Path $Folder 'net-report.xml'), '-y') 'tracerpt.txt'
        $null = Invoke-Checked 'netsh' @('wfp', 'show', 'netevents', ('file=' + (Join-Path $Folder 'wfp-events.xml'))) 'wfp-export.txt'
        $state.artifacts = @{}
        foreach ($name in @('net.etl', 'net.xml', 'net-summary.txt', 'net-report.xml',
            'wfp-events.xml', 'processes-start.json', 'processes-end.json', 'commands.jsonl')) {
            $item = Get-Item -LiteralPath (Join-Path $Folder $name)
            if ($item.Length -eq 0 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
                throw "The capture artifact is empty or unsafe: $name"
            }
            $state.artifacts[$name] = @{ bytes = $item.Length;
                sha256 = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
        }
        $state.capture_completed = -not $state.start_error
        $state.state = 'complete'
        Save-State
        "stopped $session; capture $($state.run_id); lost-event status requires the summary/report"
    } catch {
        $state.state = 'stop_failed'
        $state.stop_error = $_.Exception.Message
        Save-State
        throw
    }
}
