//! A Windows server's side of a transfer. Files and folders move over SFTP (Microsoft's
//! OpenSSH has no POSIX shell or tar for our streams); checksums and the byte streams to and
//! from the account's Linux are PowerShell scripts, with every path passed on the input.

use bytes::Bytes;

use crate::powershell::{self, native_path};

/// A command and what to send first on its input.
pub(crate) struct Script {
    pub(crate) command: String,
    pub(crate) stdin: Bytes,
}

/// Turns `$cmArgs[n]` into an absolute path the way PowerShell resolves it (relative to the
/// home folder, where commands start), for .NET calls that would use another base.
const RESOLVE: &str = "function cmPath($p) { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($p) }\n";

/// The path as SFTP takes it: forward slashes, and `C:/x` spelled `/C:/x` (the server reads
/// a path without a leading slash as relative to the home folder).
pub(crate) fn sftp_form(path: &str) -> String {
    let unified = path.replace('\\', "/");
    match unified.as_bytes() {
        [drive, b':', ..] if drive.is_ascii_alphabetic() => format!("/{unified}"),
        _ => unified,
    }
}

/// A drive's root (`/C:` or `/C:/`), which cannot be copied as a whole.
pub(crate) fn is_drive_root(path: &str) -> bool {
    matches!(path.trim_end_matches('/').as_bytes(), [b'/', drive, b':'] if drive.is_ascii_alphabetic())
}

fn script(body: &str, arguments: &[&str]) -> Script {
    let arguments = powershell::arguments(arguments);
    Script {
        command: powershell::command(&format!(
            "{}{RESOLVE}$ErrorActionPreference = 'Stop'\ntry {{\n{body}}} catch {{ [Console]::Error.WriteLine($_.Exception.GetBaseException().Message); exit 1 }}\n",
            arguments.reader
        )),
        stdin: arguments.stdin,
    }
}

/// Prints the file's SHA-256 in hex.
pub(crate) fn file_hash(path: &str) -> Script {
    script(
        "(Get-FileHash -LiteralPath $cmArgs[0] -Algorithm SHA256).Hash.ToLowerInvariant()\n",
        &[&native_path(path)],
    )
}

/// Prints `<sha256>  <path>` for every file under the folder, paths relative to it with `/`.
pub(crate) fn folder_hashes(path: &str) -> Script {
    script(
        r"$cmRoot = (Get-Item -LiteralPath $cmArgs[0] -Force).FullName.TrimEnd('\')
Get-ChildItem -LiteralPath $cmRoot -Recurse -File -Force | ForEach-Object {
  (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + $_.FullName.Substring($cmRoot.Length + 1).Replace('\', '/')
}
",
        &[&native_path(path)],
    )
}

/// Prints `<sha256>  <name>` for each NUL-separated name that follows on the input, relative
/// to the folder.
pub(crate) fn hashes(root: &str) -> Script {
    script(
        r"$cmRoot = cmPath $cmArgs[0]
$cmNames = [IO.MemoryStream]::new()
[Console]::OpenStandardInput().CopyTo($cmNames)
foreach ($cmName in [Text.Encoding]::UTF8.GetString($cmNames.ToArray()).Split([char]0)) {
  if ($cmName) { (Get-FileHash -LiteralPath ([IO.Path]::Combine($cmRoot, $cmName)) -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + $cmName }
}
",
        &[&native_path(root)],
    )
}

/// Writes the file's bytes, unchanged, to the output.
pub(crate) fn send_file(path: &str) -> Script {
    script(
        r"$cmFile = [IO.File]::OpenRead((cmPath $cmArgs[0]))
$cmOut = [Console]::OpenStandardOutput()
try { $cmFile.CopyTo($cmOut, 262144); $cmOut.Flush() } finally { $cmFile.Close() }
",
        &[&native_path(path)],
    )
}

/// Receives a file on the input into `target` through the new file `temp`, which only
/// replaces `target` when exactly `size` bytes arrived; its time becomes `mtime`.
pub(crate) fn receive_file(temp: &str, target: &str, size: u64, mtime: i64) -> Script {
    script(
        r"$cmTemp = cmPath $cmArgs[0]
try {
  $cmOut = [IO.File]::Open($cmTemp, 'CreateNew', 'Write')
  try { [Console]::OpenStandardInput().CopyTo($cmOut, 262144) } finally { $cmOut.Close() }
  if ([IO.FileInfo]::new($cmTemp).Length -ne [long]$cmArgs[2]) { throw 'the upload was incomplete' }
  [IO.File]::SetLastWriteTimeUtc($cmTemp, [DateTimeOffset]::FromUnixTimeSeconds([long]$cmArgs[3]).UtcDateTime)
  Move-Item -LiteralPath $cmTemp -Destination (cmPath $cmArgs[1]) -Force
} catch { Remove-Item -LiteralPath $cmTemp -Force -ErrorAction SilentlyContinue; throw }
",
        &[
            &native_path(temp),
            &native_path(target),
            &size.to_string(),
            &mtime.to_string(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sftp_paths_use_forward_slashes_and_a_slash_before_the_drive() {
        assert_eq!(sftp_form(r"C:\Users\me\a b.txt"), "/C:/Users/me/a b.txt");
        assert_eq!(sftp_form("d:/x"), "/d:/x");
        assert_eq!(sftp_form("/C:/x"), "/C:/x");
        assert_eq!(sftp_form("~/x"), "~/x");
        assert_eq!(sftp_form(r"logs\today"), "logs/today");
        assert!(is_drive_root("/C:"));
        assert!(is_drive_root("/C:/"));
        assert!(!is_drive_root("/C:/x"));
    }

    #[test]
    fn scripts_take_their_paths_on_the_input_not_the_line() {
        let long = format!("C:/{}", "x".repeat(4000));
        for script in [
            file_hash(&long),
            folder_hashes(&long),
            hashes(&long),
            send_file(&long),
            receive_file(&long, &long, 1, 2),
        ] {
            assert!(script.command.len() < powershell::MAX_LINE);
            assert!(!script.command.contains("xxxx"));
            assert!(script.stdin.starts_with(long.as_bytes()));
        }
        assert_eq!(
            &receive_file("/C:/t", "~/f", 5, 6).stdin[..],
            b"C:/t\0f\x005\x006"
        );
    }
}
