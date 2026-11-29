$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($PSVersionTable.PSEdition -ne 'Desktop' -or -not [Environment]::Is64BitProcess) {
    throw 'Run with native Windows PowerShell 5.1, matching the installer.'
}
. (Join-Path (Split-Path $PSScriptRoot -Parent) 'install-acl.ps1')
$current = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($current)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $current.Dispose()
    throw 'Administrator privileges are required for the isolated ACL fixtures.'
}
$user = $current.User

function Assert-Condition([bool]$Value, [string]$Message) {
    if (-not $Value) { throw $Message }
}
function Assert-Rejected([scriptblock]$Action) {
    $rejected = $false
    try { & $Action | Out-Null } catch { $rejected = $true }
    Assert-Condition $rejected 'Unsafe or incomplete directory was unexpectedly accepted.'
}
function New-IncompleteAcl([switch]$UntrustedWriter) {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($user)
    $acl.SetAccessRuleProtection($true, $false)
    $sids = @($user.Value, 'S-1-5-18', 'S-1-5-32-544')
    if ($UntrustedWriter) { $sids += 'S-1-1-0' }
    foreach ($sid in $sids) {
        $rule = [Security.AccessControl.FileSystemAccessRule]::new(
            [Security.Principal.SecurityIdentifier]::new($sid),
            [Security.AccessControl.FileSystemRights]::FullControl,
            [Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [Security.AccessControl.InheritanceFlags]::ObjectInherit,
            [Security.AccessControl.PropagationFlags]::None,
            [Security.AccessControl.AccessControlType]::Allow)
        $acl.AddAccessRule($rule)
    }
    return $acl
}

$root = Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFiles)) ('ClaudeManagerAclTest-' + [Guid]::NewGuid().ToString('N'))
$junction = Join-Path $root 'junction'
try {
    Assert-Rejected {
        $old = [Security.AccessControl.DirectorySecurity]::new()
        $old.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
            'S-1-5-18', [Security.AccessControl.FileSystemRights]::FullControl,
            [Security.AccessControl.AccessControlType]::Allow))
    }
    $acl = New-TrustedAcl
    Assert-Condition ($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -eq 'S-1-5-32-544') 'Owner must be Administrators.'
    Assert-Condition $acl.AreAccessRulesProtected 'DACL must not inherit writable permissions.'
    $rules = @($acl.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]))
    Assert-Condition ($rules.Count -eq 3) 'Exactly the three fixed SID rules are required.'
    foreach ($rule in $rules) {
        $expected = if ($rule.IdentityReference.Value -eq 'S-1-5-32-545') {
            [Security.AccessControl.FileSystemRights]::ReadAndExecute -bor [Security.AccessControl.FileSystemRights]::Synchronize
        } else { [Security.AccessControl.FileSystemRights]::FullControl }
        Assert-Condition ($rule.IdentityReference.Value -in @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-32-545')) 'Unexpected SID.'
        Assert-Condition ($rule.FileSystemRights -eq $expected) 'Unexpected access rights.'
    }
    $dataVolumeRoot = 'O:SYD:(A;OICIIO;GRGWGXSD;;;AU)(A;;0x1301bf;;;AU)(A;;FA;;;SY)(A;OICIIO;GA;;;SY)(A;OICIIO;GA;;;BA)(A;;FA;;;BA)(A;;0x1200a9;;;BU)(A;OICIIO;GRGX;;;BU)'
    $rootAcl = [Security.AccessControl.DirectorySecurity]::new()
    $rootAcl.SetSecurityDescriptorSddlForm($dataVolumeRoot)
    Assert-NoUntrustedWriter $rootAcl $trustedOwners -VolumeRoot
    Assert-Rejected { Assert-NoUntrustedWriter $rootAcl $trustedOwners }
    foreach ($dangerous in @('0x40', 'WD', 'WO', 'GA', 'GW')) {
        $unsafeRoot = [Security.AccessControl.DirectorySecurity]::new()
        $unsafeRoot.SetSecurityDescriptorSddlForm($dataVolumeRoot + "(A;;$dangerous;;;AU)")
        Assert-Rejected { Assert-NoUntrustedWriter $unsafeRoot $trustedOwners -VolumeRoot }
    }
    New-TrustedDirectory $root
    New-TrustedDirectory $root
    Assert-Trusted $root
    Assert-Condition ((Assert-InstallationRoot $root) -eq $root) 'Custom installation folder was not preserved.'
    Assert-Rejected { Assert-InstallationRoot ([IO.Path]::GetPathRoot($root)) }
    Assert-Rejected { Assert-InstallationRoot '\\server\share\Claude Manager' }

    $empty = Join-Path $root 'interrupted-empty'
    [IO.Directory]::CreateDirectory($empty, (New-IncompleteAcl)) | Out-Null
    Assert-Rejected { New-TrustedDirectory $empty }
    New-TrustedDirectory $empty -RecoverIncomplete
    Assert-Trusted $empty
    Assert-Condition (@(Get-ChildItem -LiteralPath $empty -Force).Count -eq 0) 'Recovered directory must stay empty.'

    $populated = Join-Path $root 'interrupted-with-data'
    [IO.Directory]::CreateDirectory($populated, (New-IncompleteAcl)) | Out-Null
    $sentinel = Join-Path $populated 'keep.txt'
    [IO.File]::WriteAllText($sentinel, 'preserve this data')
    Assert-Rejected { New-TrustedDirectory $populated -RecoverIncomplete }
    Assert-Condition ([IO.File]::ReadAllText($sentinel) -eq 'preserve this data') 'Existing contents were changed.'

    $writable = Join-Path $root 'untrusted-writer'
    [IO.Directory]::CreateDirectory($writable, (New-IncompleteAcl -UntrustedWriter)) | Out-Null
    Assert-Rejected { New-TrustedDirectory $writable -RecoverIncomplete }

    New-Item -ItemType Junction -Path $junction -Value $populated | Out-Null
    Assert-Rejected { New-TrustedDirectory $junction -RecoverIncomplete }
    Assert-Condition ([IO.File]::ReadAllText($sentinel) -eq 'preserve this data') 'Junction target contents were changed.'
    Write-Output 'PASS: original failure, SID rules, data-volume root, fresh/repeated creation, empty recovery, nonempty rejection, writer rejection, junction rejection.'
} finally {
    if (Test-Path -LiteralPath $junction) { [IO.Directory]::Delete($junction, $false) }
    if (Test-Path -LiteralPath $root) { [IO.Directory]::Delete($root, $true) }
    $current.Dispose()
}
