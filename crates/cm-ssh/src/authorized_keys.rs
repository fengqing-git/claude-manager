//! Adding our public key to the server's authorized keys: `~/.ssh/authorized_keys`, or on
//! Windows the file Microsoft's OpenSSH reads for the user (administrators share
//! `C:\ProgramData\ssh\administrators_authorized_keys`).

use std::time::Duration;

use bytes::Bytes;

use crate::connection::Connection;
use crate::error::Error;
use crate::exec::ExecRequest;
use crate::keys::HostKey;
use crate::platform::Platform;
use crate::powershell;
use crate::process::Exit;
use crate::transfer::quote::quote;

/// The key line arrives on stdin, never in the command. Appends it only when no line
/// already carries the same key, with `~/.ssh` at 0700 and the file at 0600.
const SCRIPT: &str = r#"umask 077
k=$(cat)
b=$(printf '%s\n' "$k" | awk '{print $2}')
[ -n "$b" ] || { echo "empty key" >&2; exit 1; }
d="$HOME/.ssh"; f="$d/authorized_keys"
mkdir -p "$d" && chmod 700 "$d" || exit 1
[ -f "$f" ] || : > "$f" || exit 1
chmod 600 "$f" || exit 1
if awk -v b="$b" '{ for (i = 1; i <= NF; i++) if ($i == b) found = 1 } END { exit !found }' "$f"; then exit 0; fi
if [ -s "$f" ] && [ -n "$(tail -c 1 "$f")" ]; then printf '\n' >> "$f"; fi
printf '%s\n' "$k" >> "$f""#;

/// Which file: members of Administrators (enabled or deny-only, as sshd's `Match Group
/// administrators` counts them) use the shared one.
const WINDOWS_TARGET: &str = r"$cmAdmin = [bool]((whoami /groups) -match '\bS-1-5-32-544\b')
$cmFile = if ($cmAdmin) { [IO.Path]::Combine($env:ProgramData, 'ssh', 'administrators_authorized_keys') } else { [IO.Path]::Combine($HOME, '.ssh', 'authorized_keys') }
";

/// Takes the key line from `$cmArgs[0]` and `$cmFile`/`$cmAdmin` from before. Appends the
/// line (UTF-8) unless the key is there already. sshd ignores the administrators' file unless
/// only Administrators and SYSTEM may access it, so its ACL is set to exactly that. .NET
/// calls rather than cmdlets, which would read `[` and `]` in a path as wildcards.
const WINDOWS_INSTALL: &str = r#"$ErrorActionPreference = 'Stop'
try {
  $cmKey = $cmArgs[0]
  $cmFields = $cmKey.Split(" `t", [StringSplitOptions]::RemoveEmptyEntries)
  if ($cmFields.Count -lt 2) { [Console]::Error.WriteLine('empty key'); exit 1 }
  [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($cmFile))
  $cmBytes = [byte[]]::new(0)
  if ([IO.File]::Exists($cmFile)) { $cmBytes = [IO.File]::ReadAllBytes($cmFile) }
  if ($cmBytes.Length -ge 2 -and (($cmBytes[0] -eq 0xFF -and $cmBytes[1] -eq 0xFE) -or ($cmBytes[0] -eq 0xFE -and $cmBytes[1] -eq 0xFF))) {
    [Console]::Error.WriteLine("$cmFile is saved as UTF-16, which sshd cannot read"); exit 1
  }
  $cmPresent = $false
  foreach ($cmLine in ([Text.Encoding]::UTF8.GetString($cmBytes) -split "`r?`n")) {
    if ($cmLine.Split(" `t", [StringSplitOptions]::RemoveEmptyEntries) -ccontains $cmFields[1]) { $cmPresent = $true }
  }
  if (-not $cmPresent) {
    $cmText = $cmKey + "`r`n"
    if ($cmBytes.Length -gt 0 -and $cmBytes[$cmBytes.Length - 1] -ne 10) { $cmText = "`r`n" + $cmText }
    $cmData = [Text.UTF8Encoding]::new($false).GetBytes($cmText)
    $cmStream = [IO.File]::Open($cmFile, 'Append', 'Write')
    try { $cmStream.Write($cmData, 0, $cmData.Length) } finally { $cmStream.Close() }
  }
  if ($cmAdmin) {
    $cmAcl = [Security.AccessControl.FileSecurity]::new()
    $cmAcl.SetAccessRuleProtection($true, $false)
    foreach ($cmSid in 'S-1-5-32-544', 'S-1-5-18') {
      $cmAcl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]::new($cmSid), 'FullControl', 'Allow'))
    }
    [IO.File]::SetAccessControl($cmFile, $cmAcl)
  }
} catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
"#;

pub async fn install_public_key(connection: &Connection, public_line: &str) -> Result<(), Error> {
    let line = checked_line(public_line)?;
    let request = match connection.platform() {
        Platform::Unix => ExecRequest {
            command: format!("sh -c {}", quote(SCRIPT)),
            stdin: Some(Bytes::from(format!("{line}\n"))),
            timeout: Duration::from_secs(30),
            max_output: 4096,
        },
        Platform::Windows => windows_request(line, WINDOWS_TARGET),
    };
    run(connection, request).await
}

/// The Windows installer writing to `file` as an administrator (or not) would, for tests
/// that must leave the server's real key files alone.
#[cfg(feature = "test-support")]
pub async fn install_public_key_on_windows_into(
    connection: &Connection,
    public_line: &str,
    file: &str,
    is_admin: bool,
) -> Result<(), Error> {
    let line = checked_line(public_line)?;
    let target = format!(
        "$cmAdmin = ${is_admin}\n$cmFile = {}\n",
        powershell::literal(&powershell::native_path(file))
    );
    run(connection, windows_request(line, &target)).await
}

fn checked_line(public_line: &str) -> Result<&str, Error> {
    let line = public_line.trim();
    if line.contains(['\n', '\r', '\0']) {
        return Err(Error::KeyInvalid {
            detail: "the public key must be one line".into(),
        });
    }
    // Only a well-formed public key line is ever written.
    HostKey::parse_openssh(line)?;
    Ok(line)
}

fn windows_request(line: &str, target: &str) -> ExecRequest {
    let arguments = powershell::arguments(&[line]);
    ExecRequest {
        command: powershell::command(&format!("{}{target}{WINDOWS_INSTALL}", arguments.reader)),
        stdin: Some(arguments.stdin),
        timeout: Duration::from_secs(30),
        max_output: 4096,
    }
}

async fn run(connection: &Connection, request: ExecRequest) -> Result<(), Error> {
    let output = connection.exec(request).await?;
    match output.exit {
        Exit::Code(0) => Ok(()),
        exit => Err(crate::transfer::command_failed(&exit, &output.stderr)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_installer_fits_one_line_and_keeps_the_key_off_it() {
        let line =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl cm";
        let request = windows_request(line, WINDOWS_TARGET);
        assert!(request.command.len() < powershell::MAX_LINE);
        assert!(!request.command.contains("AAAAC3"));
        assert_eq!(request.stdin.as_deref(), Some(line.as_bytes()));
    }
}
