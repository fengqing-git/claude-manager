# Waits until no program from the installation folder runs, or none of the named ones, for at most
# Seconds. Prints what still runs and exits 2 when anything does; exits 0 otherwise. The installer
# runs it before it replaces files, so a running program never leaves an old file behind.
param(
    [Parameter(Mandatory = $true)][string]$Root,
    [string]$Names = '',
    [int]$Seconds = 0
)
$ErrorActionPreference = 'Stop'
$prefix = $Root.TrimEnd('\') + '\'
$wanted = @($Names.Split(',') | ForEach-Object { $_.Trim() } | Where-Object { $_ })

function Get-Running {
    # Win32_Process shows every user's programs with their paths; Get-Process may not.
    $all = try {
        @(Get-CimInstance -ClassName Win32_Process -Property Name, ExecutablePath -ErrorAction Stop |
            ForEach-Object { $_.ExecutablePath })
    } catch {
        @(Get-Process | ForEach-Object { $_.Path })
    }
    @($all | Where-Object {
        $_ -and $_.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) -and
        ($wanted.Count -eq 0 -or $wanted -contains [IO.Path]::GetFileName($_))
    })
}

$deadline = (Get-Date).AddSeconds($Seconds)
while ($true) {
    $running = Get-Running
    if ($running.Count -eq 0) { exit 0 }
    if ((Get-Date) -ge $deadline) { break }
    Start-Sleep -Milliseconds 500
}
Write-Output ((@($running | ForEach-Object { [IO.Path]::GetFileName($_) }) | Sort-Object -Unique) -join ', ')
exit 2
