//! Which kind of system a server runs: told by its identification string (Microsoft's
//! OpenSSH says `OpenSSH_for_Windows_9.5`), or for server software that does not say, by one
//! command whose output differs between cmd.exe, PowerShell and POSIX shells.

use std::time::Duration;

use crate::connection::Connection;
use crate::exec::ExecRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Linux, macOS, BSD…: commands go to the user's login shell.
    Unix,
    /// The default shell is cmd.exe or PowerShell; commands are wrapped for PowerShell.
    Windows,
}

/// `%OS%` is expanded by cmd.exe and `$env:OS` by PowerShell, both to `Windows_NT`; POSIX
/// shells expand neither.
const PROBE: &str = "echo %OS% $env:OS";
const PROBE_LIMIT: Duration = Duration::from_secs(5);

/// What `SSH-2.0-<software> <comments>` tells, when it tells anything.
pub(crate) fn from_version(version: &str) -> Option<Platform> {
    let software = version
        .splitn(3, '-')
        .nth(2)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if software.contains("windows") || software.contains("winsshd") {
        Some(Platform::Windows)
    } else if software.starts_with("openssh") || software.starts_with("dropbear") {
        Some(Platform::Unix)
    } else {
        None
    }
}

/// Runs the probe; a server that refuses it or answers otherwise counts as Unix, as before.
pub(crate) async fn probe(connection: &Connection) -> Platform {
    let request = ExecRequest {
        command: PROBE.to_owned(),
        stdin: None,
        timeout: PROBE_LIMIT,
        max_output: 1024,
    };
    match connection.exec(request).await {
        Ok(output) if says_windows(&output.stdout) => Platform::Windows,
        Ok(_) => Platform::Unix,
        Err(error) => {
            tracing::debug!(%error, "the platform probe failed; assuming Unix");
            Platform::Unix
        }
    }
}

fn says_windows(output: &[u8]) -> bool {
    output
        .windows(b"Windows_NT".len())
        .any(|window| window == b"Windows_NT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identification_strings_name_the_platform_when_they_can() {
        let cases = [
            ("SSH-2.0-OpenSSH_for_Windows_9.5", Some(Platform::Windows)),
            ("SSH-2.0-OpenSSH_for_Windows_8.1", Some(Platform::Windows)),
            (
                "SSH-2.0-9.31 FlowSsh: Bitvise SSH Server (WinSSHD) 9.31",
                Some(Platform::Windows),
            ),
            (
                "SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13",
                Some(Platform::Unix),
            ),
            ("SSH-2.0-OpenSSH_10.0", Some(Platform::Unix)),
            ("SSH-2.0-dropbear_2022.83", Some(Platform::Unix)),
            ("SSH-1.99-OpenSSH_3.9p1", Some(Platform::Unix)),
            ("SSH-2.0-russh_0.65.0", None),
            ("SSH-2.0-Go", None),
            ("garbage", None),
        ];
        for (version, expected) in cases {
            assert_eq!(from_version(version), expected, "{version}");
        }
    }

    #[test]
    fn the_probe_output_of_cmd_and_powershell_names_windows() {
        assert!(says_windows(b"Windows_NT $env:OS\r\n"));
        assert!(says_windows(b"%OS%\r\nWindows_NT\r\n"));
        assert!(!says_windows(b"%OS% :OS\n"));
        assert!(!says_windows(b""));
    }
}
