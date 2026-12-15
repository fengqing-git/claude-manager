param([Parameter(Mandatory = $true)][string]$InstallRoot)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'install-acl.ps1')
$root = Assert-InstallationRoot $InstallRoot
$installer = Join-Path $root 'installer'
Assert-Trusted $installer
$executable = Join-Path $root 'cm-runtime-service.exe'
Assert-Trusted $executable
$log = Join-Path $installer 'runtime-install.log'
if (Test-Path -LiteralPath $log) { Assert-Trusted $log }
$encoding = [Text.UTF8Encoding]::new($false)
[IO.File]::WriteAllText($log, '', $encoding)
$acl = Get-Acl -LiteralPath $log
$acl.SetOwner($administrators)
Set-Acl -LiteralPath $log -AclObject $acl

function Write-Diagnostic([string]$Message) {
    Write-Output $Message
    [IO.File]::AppendAllText($log, $Message + [Environment]::NewLine, $encoding)
}

$process = [Diagnostics.Process]::new()
try {
    Write-Diagnostic ('Runtime installation started: ' + [DateTimeOffset]::Now.ToString('o'))
    Grant-BrowserSandboxRead $root
    Grant-PluginHostSandboxRead $root
    $started = [DateTime]::Now.AddSeconds(-1)
    $process.StartInfo.FileName = $executable
    $process.StartInfo.Arguments = '--install'
    $process.StartInfo.WorkingDirectory = $root
    $process.StartInfo.UseShellExecute = $false
    $process.StartInfo.CreateNoWindow = $true
    $process.StartInfo.RedirectStandardOutput = $true
    $process.StartInfo.RedirectStandardError = $true
    if (-not $process.Start()) { throw 'The runtime installer process could not start.' }
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(300000)) {
        $process.Kill()
        throw 'Runtime verification or service installation exceeded five minutes.'
    }
    foreach ($output in @($stdout.GetAwaiter().GetResult(), $stderr.GetAwaiter().GetResult())) {
        if ($output) { Write-Diagnostic $output.TrimEnd() }
    }
    $code = $process.ExitCode
    Write-Diagnostic ('Runtime installer exit code: ' + $code)
    if ($code -ne 0) {
        try {
            $events = @(Get-WinEvent -LogName Application -FilterXPath "*[System[Provider[@Name='ClaudeManagerRuntime'] and (EventID=1001)]]" -MaxEvents 4 -ErrorAction Stop |
                Where-Object { $_.TimeCreated -ge $started })
            foreach ($event in $events) {
                foreach ($property in $event.Properties) {
                    if ($null -ne $property.Value) { Write-Diagnostic ('Service detail: ' + [string]$property.Value) }
                }
            }
        } catch {
            Write-Diagnostic 'No additional service startup event was available.'
        }
    }
    Write-Diagnostic ('Diagnostic log: ' + $log)
    exit $code
} catch {
    Write-Diagnostic ('Runtime installation error: ' + $_.Exception.Message)
    Write-Diagnostic ('Diagnostic log: ' + $log)
    exit 1
} finally {
    $process.Dispose()
}
