# Observes only this smoke test's descendants; no clicks, keys, focus changes or desktop capture.
param(
    [ValidateSet('opens_and_closes_the_real_core', 'stays_offline_without_its_proxy')]
    [string]$Test = 'opens_and_closes_the_real_core',
    [string]$Folder = 'D:\cm-browser-win\run'
)
$ErrorActionPreference = 'Stop'
$Folder = [IO.Path]::GetFullPath($Folder)
if ($Folder.StartsWith('\\') -or -not (Test-Path -LiteralPath $Folder -PathType Container)) {
    throw 'Use an existing local folder prepared for this one smoke test.'
}
$ancestor = $Folder
while ($ancestor) {
    if (((Get-Item -LiteralPath $ancestor -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw 'The smoke folder cannot pass through a reparse point.'
    }
    $parent = Split-Path -Parent $ancestor
    if ($parent -eq $ancestor) { break }
    $ancestor = $parent
}
foreach ($name in @('smoke-status.txt', 'smoke-close', 'window.jpg', 'smoke-out.txt', 'smoke-err.txt',
    'smoke-evidence.json', 'sandbox.json', 'smoke-driver.lock')) {
    if (Test-Path -LiteralPath (Join-Path $Folder $name)) { throw "Preserve the existing smoke artifact: $name" }
}
$testExecutable = Join-Path $Folder 'cm_daemon_test.exe'
if (-not (Test-Path -LiteralPath $testExecutable -PathType Leaf)) { throw 'The smoke test executable is missing.' }
$coreMarker = Join-Path $Folder 'smoke-core.txt'
$coreRoot = if (Test-Path -LiteralPath $coreMarker) { (Get-Content -LiteralPath $coreMarker -Raw).Trim() } else { Join-Path $Folder 'browser' }
if (-not [IO.Path]::IsPathRooted($coreRoot) -or $coreRoot.StartsWith('\\')) { throw 'Use a local absolute core path.' }
$coreRoot = [IO.Path]::GetFullPath($coreRoot)
$coreExecutable = Join-Path $coreRoot 'chrome.exe'
if (-not (Test-Path -LiteralPath $coreExecutable -PathType Leaf)) { throw 'The core executable is missing.' }
foreach ($path in @($testExecutable, $coreExecutable, $coreMarker)) {
    if ((Test-Path -LiteralPath $path) -and
        (((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0)) {
        throw 'Smoke inputs cannot be reparse points.'
    }
}
$driverLock = [IO.File]::Open((Join-Path $Folder 'smoke-driver.lock'), [IO.FileMode]::CreateNew,
    [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
$script:known = @{}
$script:active = @{}
$testProcess = $null
$failures = New-Object 'System.Collections.Generic.List[string]'
$result = @{ test = $Test; started_utc = [DateTime]::UtcNow.ToString('o');
    run_id = [Guid]::NewGuid().ToString('N');
    test_pid = $null; test_creation_utc = $null; ready = $false; screenshot = $false;
    sandbox_passed = $false; test_exit_code = $null; window = $null; passed = $false;
    cleanup_verified = $false;
    observed_core_processes = @(); remaining_descendants = @(); unattributed_core_pids = @() }

function Write-NewJson([string]$Name, $Value) {
    $bytes = [Text.Encoding]::UTF8.GetBytes(($Value | ConvertTo-Json -Depth 10))
    $file = [IO.File]::Open((Join-Path $Folder $Name), [IO.FileMode]::CreateNew,
        [IO.FileAccess]::Write, [IO.FileShare]::None)
    try { $file.Write($bytes, 0, $bytes.Length) } finally { $file.Dispose() }
}

function Process-Key($Process) {
    if ($null -eq $Process.CreationDate) { throw ('Process PID ' + $Process.ProcessId + ' has no creation identity.') }
    return ([string]$Process.ProcessId + ':' + $Process.CreationDate.ToUniversalTime().Ticks)
}

function Snapshot {
    return @(Get-CimInstance Win32_Process -OperationTimeoutSec 10 -Property ProcessId,
        ParentProcessId, CreationDate, ExecutablePath, Name)
}

function Resolve-ChromeRow($Process) {
    $processId = [int]$Process.ProcessId
    $identity = Process-Key $Process
    $queryFailed = $false
    for ($attempt = 0; $attempt -lt 3; $attempt++) {
        try {
            $current = @(Get-CimInstance Win32_Process -Filter ('ProcessId=' + $processId) `
                -OperationTimeoutSec 2 -Property ProcessId, ParentProcessId, CreationDate, ExecutablePath, Name `
                -ErrorAction Stop)
            $queryFailed = $false
        } catch {
            $queryFailed = $true
        }
        if (-not $queryFailed) {
            if ($current.Count -eq 0) { return $null }
            if ($current.Count -ne 1 -or (Process-Key $current[0]) -ne $identity -or
                $current[0].Name -ine 'chrome.exe') {
                throw "Chrome PID $processId changed identity during its path check; the core is not proven idle."
            }
            if ($current[0].ExecutablePath) { return $current[0] }
        }
        if ($attempt -lt 2) { Start-Sleep -Milliseconds 100 }
    }
    throw "Chrome PID $processId could not be queried with a verified executable path; the core is not proven idle."
}

function Core-Rows([object[]]$Rows) {
    return @(foreach ($row in $Rows) {
        if ($row.Name -ieq 'chrome.exe' -and -not $row.ExecutablePath) {
            $row = Resolve-ChromeRow $row
            if ($null -eq $row) { continue }
        }
        if ($row.ExecutablePath -and [string]::Equals([IO.Path]::GetFullPath($row.ExecutablePath),
            $coreExecutable, [StringComparison]::OrdinalIgnoreCase)) {
            $row
        }
    })
}

function Update-OwnedProcesses {
    $rows = Snapshot
    $script:active = @{}
    $byPid = @{}
    foreach ($row in $rows) {
        if ($row.CreationDate) {
            $script:active[(Process-Key $row)] = $row
            $byPid[[int]$row.ProcessId] = $row
        }
    }
    $changed = $true
    while ($changed) {
        $changed = $false
        foreach ($row in $rows) {
            if (-not $row.CreationDate) { continue }
            $key = Process-Key $row
            if ($script:known.ContainsKey($key)) { continue }
            $parentRow = $byPid[[int]$row.ParentProcessId]
            if ($parentRow -and $parentRow.CreationDate -le $row.CreationDate -and
                $script:known.ContainsKey((Process-Key $parentRow))) {
                $script:known[$key] = $row
                $changed = $true
            }
        }
    }
    $unknown = @(Core-Rows $rows | Where-Object { -not $script:known.ContainsKey((Process-Key $_)) })
    $result.unattributed_core_pids = @($unknown | ForEach-Object { [int]$_.ProcessId })
    if ($unknown.Count -ne 0) { throw 'A core process is outside this test lineage; it was left untouched.' }
}

function Owned-Browsers {
    Update-OwnedProcesses
    return @(Core-Rows @($script:active.Values) | Where-Object {
        $script:known.ContainsKey((Process-Key $_))
    } | ForEach-Object {
        $row = Get-CimInstance Win32_Process -Filter ('ProcessId=' + $_.ProcessId) -OperationTimeoutSec 10
        if (-not $row -or (Process-Key $row) -ne (Process-Key $_)) { throw 'The browser process identity changed.' }
        $kind = if ($row.CommandLine -match '(?:^|\s)--type="?([a-z-]+)') { $Matches[1] } else { 'main' }
        [pscustomobject]@{ ProcessId = [int]$row.ProcessId; ParentProcessId = [int]$row.ParentProcessId;
            CreationDate = $row.CreationDate; ExecutablePath = $row.ExecutablePath; Kind = $kind }
    })
}

function Describe-Process($Process) {
    return @{ pid = [int]$Process.ProcessId; parent_pid = [int]$Process.ParentProcessId;
        creation_utc = $Process.CreationDate.ToUniversalTime().ToString('o') }
}

try {
    if (@(Core-Rows (Snapshot)).Count -ne 0) { throw 'The core already has running processes; no test was started.' }
    if (-not ('CmBrowser.SandboxProbe' -as [type])) {
        . (Join-Path $PSScriptRoot 'sandbox_probe.ps1')
    }
    $testProcess = Start-Process -FilePath $testExecutable -ArgumentList '--ignored', '--nocapture',
        '--test-threads=1', ('native_windows::smoke_test::' + $Test) -WorkingDirectory $Folder `
        -RedirectStandardOutput (Join-Path $Folder 'smoke-out.txt') `
        -RedirectStandardError (Join-Path $Folder 'smoke-err.txt') -PassThru -WindowStyle Hidden
    # Windows PowerShell 5 needs the lazy process handle retained before the process exits.
    $testHandle = $testProcess.Handle
    if ($testHandle -eq [IntPtr]::Zero) { throw 'The owned test process handle could not be retained.' }
    $rootRow = Get-CimInstance Win32_Process -Filter ('ProcessId=' + $testProcess.Id) -OperationTimeoutSec 10
    if (-not $rootRow -or [Math]::Abs(($rootRow.CreationDate.ToUniversalTime() -
        $testProcess.StartTime.ToUniversalTime()).Ticks) -ge 10) { throw 'The test creation identity could not be established.' }
    $script:known[(Process-Key $rootRow)] = $rootRow
    $result.test_pid = $testProcess.Id
    $result.test_creation_utc = $rootRow.CreationDate.ToUniversalTime().ToString('o')
    $deadline = [DateTime]::UtcNow.AddSeconds(120)
    while (-not (Test-Path -LiteralPath (Join-Path $Folder 'smoke-status.txt'))) {
        Update-OwnedProcesses
        $testProcess.Refresh()
        if ($testProcess.HasExited) { throw 'The smoke test ended before its ready marker.' }
        if ([DateTime]::UtcNow -ge $deadline) { throw 'The browser never reported ready.' }
        Start-Sleep -Milliseconds 300
    }
    $result.ready = $true
    $running = @(Owned-Browsers)
    $result.observed_core_processes = @($running | ForEach-Object {
        $row = Describe-Process $_
        $row.kind = $_.Kind
        $row
    })
    $mains = @($running | Where-Object { $_.Kind -eq 'main' })
    if ($mains.Count -ne 1) { throw 'Exactly one owned browser main process is required.' }
    $renderers = @($running | Where-Object { $_.Kind -eq 'renderer' })
    $sandbox = Get-CmSandboxEvidence $renderers $coreExecutable
    Write-NewJson 'sandbox.json' $sandbox
    $result.sandbox_passed = $sandbox.passed
    if (-not $sandbox.passed) { throw 'At least one renderer is required, and every renderer must have low integrity or a restricted token.' }
    $main = $mains[0]
    $window = [CmBrowser.SandboxProbe]::FindWindow($main.ProcessId,
        $main.CreationDate.ToUniversalTime().ToFileTimeUtc(), $coreExecutable)
    $result.window = @{ handle = $window.Handle; pid = $main.ProcessId; title = $window.Title;
        width = $window.Width; height = $window.Height; method = 'PrintWindow; no desktop fallback' }
    [CmBrowser.SandboxProbe]::SaveWindow($window.Handle, $main.ProcessId,
        $main.CreationDate.ToUniversalTime().ToFileTimeUtc(), $coreExecutable, (Join-Path $Folder 'window.jpg'))
    $result.screenshot = $true
} catch {
    $failures.Add($_.Exception.GetBaseException().Message)
} finally {
    if ($testProcess) {
        try {
            $close = [IO.File]::Open((Join-Path $Folder 'smoke-close'), [IO.FileMode]::CreateNew,
                [IO.FileAccess]::Write, [IO.FileShare]::None)
            $close.Dispose()
        } catch { $failures.Add('The close marker could not be created: ' + $_.Exception.GetBaseException().Message) }
        try {
            if (-not $testProcess.WaitForExit(60000)) {
                $failures.Add('The smoke test did not close in time.')
                $testProcess.Kill()
                if (-not $testProcess.WaitForExit(10000)) { $failures.Add('The owned test process remains alive.') }
            }
            $testProcess.Refresh()
            if ($testProcess.HasExited) {
                $exitCode = $testProcess.ExitCode
                if ($null -eq $exitCode) { throw 'The owned test process exit code is unavailable.' }
                $result.test_exit_code = [int]$exitCode
                if ($result.test_exit_code -ne 0) { $failures.Add('The smoke test returned a nonzero exit code.') }
            }
        } catch { $failures.Add('Owned test cleanup failed: ' + $_.Exception.GetBaseException().Message) }
        try {
            $deadline = [DateTime]::UtcNow.AddSeconds(10)
            do {
                Update-OwnedProcesses
                $left = @($script:active.GetEnumerator() | Where-Object { $script:known.ContainsKey($_.Key) } | ForEach-Object { $_.Value })
                if ($left.Count -eq 0) { break }
                Start-Sleep -Milliseconds 300
            } while ([DateTime]::UtcNow -lt $deadline)
            $result.remaining_descendants = @($left | ForEach-Object { Describe-Process $_ })
            $result.cleanup_verified = $left.Count -eq 0
            if ($left.Count -ne 0) { $failures.Add('Owned descendants remain after the test.') }
        } catch { $failures.Add('Descendant verification failed: ' + $_.Exception.GetBaseException().Message) }
        $testProcess.Dispose()
    }
}
try {
    if ($null -eq $result.test_exit_code -or $result.test_exit_code -ne 0 -or
        -not $result.ready -or -not $result.screenshot -or -not $result.sandbox_passed) {
        $failures.Add('The smoke acceptance conditions were not completed.')
    }
    if (Test-Path -LiteralPath (Join-Path $Folder 'smoke-out.txt')) {
        $output = Get-Content -LiteralPath (Join-Path $Folder 'smoke-out.txt') -Raw
        if ($output -notmatch 'test result: ok\.\s+1 passed;\s+0 failed;') {
            $failures.Add('The log does not prove that exactly one smoke test passed.')
        }
    }
    $result.completed_utc = [DateTime]::UtcNow.ToString('o')
    $result.failures = @($failures.ToArray())
    $result.passed = $failures.Count -eq 0
    Write-NewJson 'smoke-evidence.json' $result
    $result | ConvertTo-Json -Depth 10
} catch {
    Write-Error $_
    exit 1
} finally {
    $driverLock.Dispose()
}
if ($result.passed) { exit 0 }
exit 1
