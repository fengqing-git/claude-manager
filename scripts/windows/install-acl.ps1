$administrators = [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
$trustedOwners = @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464')
$writeMask = [long]0x500d0156
$volumeRootWriteMask = [long]0x500c0040

function Assert-NoUntrustedWriter($Acl, [string[]]$AllowedSids, [switch]$VolumeRoot) {
    $mask = if ($VolumeRoot) { $volumeRootWriteMask } else { $writeMask }
    foreach ($rule in $Acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
        if ($rule.AccessControlType -eq [Security.AccessControl.AccessControlType]::Allow -and
            ($rule.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly) -eq 0 -and
            $AllowedSids -notcontains $rule.IdentityReference.Value -and
            ([long]$rule.FileSystemRights -band $mask) -ne 0) {
            throw 'An installation path is writable by another principal.'
        }
    }
}

function Assert-Trusted([string]$Path, [switch]$VolumeRoot) {
    $item = Get-Item -LiteralPath $Path -Force
    if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw 'An installation path is a reparse point.'
    }
    $acl = Get-Acl -LiteralPath $Path
    if ($trustedOwners -notcontains $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value) {
        throw 'An installation path has an untrusted owner.'
    }
    Assert-NoUntrustedWriter $acl $trustedOwners -VolumeRoot:$VolumeRoot
}

function Assert-InstallationRoot([string]$Path) {
    if ($Path -notmatch '^[A-Za-z]:[\\/]' -or $Path.Length -gt 100) {
        throw 'Choose a local installation folder with a path of at most 100 characters.'
    }
    $root = [IO.Path]::GetFullPath($Path).TrimEnd('\')
    $volume = [IO.Path]::GetPathRoot($root)
    if ($root.Length -le $volume.Length) { throw 'The drive root cannot be the installation folder.' }
    $drive = [IO.DriveInfo]::new($volume)
    if ($drive.DriveType -ne [IO.DriveType]::Fixed) { throw 'The installation requires a local fixed disk.' }
    $current = $root
    while ($current) {
        Assert-Trusted $current -VolumeRoot:($current -eq $volume)
        $current = [IO.Path]::GetDirectoryName($current)
    }
    return $root
}

# Chromium's AppContainer sandboxes must read the program, and only Program Files grants that.
function Grant-BrowserSandboxRead([string]$Root) {
    $browser = Join-Path $Root 'browser'
    if (-not (Test-Path -LiteralPath $browser)) { return }
    Assert-Trusted $browser
    $icacls = Join-Path ([Environment]::GetFolderPath('System')) 'icacls.exe'
    & $icacls $browser /grant '*S-1-15-2-1:(OI)(CI)(RX)' '*S-1-15-2-2:(OI)(CI)(RX)' /T /C /Q | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The browser folder could not be opened to its sandboxes.' }
    Assert-Trusted $browser
}

# The plugin host's AppContainers must read the program; nothing else of the installation is open
# to them. A DLL put beside it would be closed to them, so the program could not start there.
function Grant-PluginHostSandboxRead([string]$Root) {
    $program = Join-Path $Root 'cm-plugin-host.exe'
    if (-not (Test-Path -LiteralPath $program -PathType Leaf)) { return }
    Assert-Trusted $program
    $icacls = Join-Path ([Environment]::GetFolderPath('System')) 'icacls.exe'
    & $icacls $program /grant '*S-1-15-2-1:(RX)' /C /Q | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The plugin host could not be opened to its sandboxes.' }
    Assert-Trusted $program
}

function New-TrustedAcl {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($administrators)
    $acl.SetAccessRuleProtection($true, $false)
    $inherit = [Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [Security.AccessControl.InheritanceFlags]::ObjectInherit
    foreach ($sid in @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-32-545')) {
        $identity = [Security.Principal.SecurityIdentifier]::new($sid)
        $rights = if ($sid -eq 'S-1-5-32-545') {
            [Security.AccessControl.FileSystemRights]::ReadAndExecute
        } else {
            [Security.AccessControl.FileSystemRights]::FullControl
        }
        $rule = [Security.AccessControl.FileSystemAccessRule]::new(
            [Security.Principal.IdentityReference]$identity, $rights, $inherit,
            [Security.AccessControl.PropagationFlags]::None,
            [Security.AccessControl.AccessControlType]::Allow)
        $acl.AddAccessRule($rule)
    }
    return $acl
}

function New-TrustedDirectory([string]$Path, [switch]$RecoverIncomplete) {
    $parent = [IO.Path]::GetDirectoryName($Path)
    Assert-Trusted $parent
    $acl = New-TrustedAcl
    $existing = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if ($null -eq $existing) {
        [IO.Directory]::CreateDirectory($Path, $acl) | Out-Null
        Assert-Trusted $Path
        return
    }
    if (-not $existing.PSIsContainer -or
        ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw 'An installation directory is not a regular directory.'
    }
    try {
        Assert-Trusted $Path
        return
    } catch {
        if (-not $RecoverIncomplete) { throw }
    }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try { $installerSid = $identity.User.Value } finally { $identity.Dispose() }
    $previousAcl = Get-Acl -LiteralPath $Path
    $allowed = @($trustedOwners) + @($installerSid)
    if ($allowed -notcontains $previousAcl.GetOwner([Security.Principal.SecurityIdentifier]).Value) {
        throw 'An incomplete installation directory has an unrelated owner.'
    }
    Assert-NoUntrustedWriter $previousAcl $allowed
    if ($null -ne (Get-ChildItem -LiteralPath $Path -Force | Select-Object -First 1)) {
        throw 'An incomplete installation directory is not empty; its contents were preserved.'
    }
    $previous = $Path + '.incomplete-' + [Guid]::NewGuid().ToString('N')
    [IO.Directory]::Move($Path, $previous)
    try {
        [IO.Directory]::CreateDirectory($Path, $acl) | Out-Null
        Assert-Trusted $Path
    } catch {
        if (-not (Test-Path -LiteralPath $Path)) { [IO.Directory]::Move($previous, $Path) }
        throw
    }
    # Non-recursive removal cannot discard content added while the directory was moved.
    try { [IO.Directory]::Delete($previous, $false) } catch {
        Write-Output 'An earlier incomplete directory was preserved because it could not be removed safely.'
    }
}
