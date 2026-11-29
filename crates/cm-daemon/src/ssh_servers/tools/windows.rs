//! Claude's commands on a Windows server run in Windows PowerShell, whatever the user's
//! default shell (cmd.exe or PowerShell): `cm_ssh::powershell` gives a line both pass on
//! unchanged. The script prints the marker with PowerShell's pid and start time (`taskkill /T`
//! ends its whole process tree), enters the folder, and runs the command as a script block of
//! its own, so error positions count from the command's first line. The exit code is the
//! command's: its `exit N`, a failed native program's code, or 1 when its last statement failed.

use bytes::Bytes;
use cm_ssh::powershell::{self, MAX_LINE, literal, native_path};

use super::launch::Launch;

/// The first line: `cm-pid:<pid>:<start time as a UTC FILETIME>`, which `kill` checks.
const MARKER: &str = "[Console]::Out.Write('cm-pid:' + $PID + ':' + [Diagnostics.Process]::GetCurrentProcess().StartTime.ToFileTimeUtc() + \"`n\")\n";

/// Runs `$cmCode`. It is parsed alone first, so a syntax error points into the command and
/// not at the status check appended to it.
const RUN: &str = r#"try { $cmBlock = [ScriptBlock]::Create($cmCode); $cmBlock = [ScriptBlock]::Create($cmCode + "`n`n" + 'if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }') } catch { [Console]::Error.WriteLine($_.Exception.GetBaseException().Message); exit 1 }
$ExecutionContext.SessionState.PSVariable.Remove('cmCode'); $ExecutionContext.SessionState.PSVariable.Remove('cmArgs')
. $cmBlock
if (-not $?) { exit 1 }
"#;

/// `command` in `cwd`. A command too long for cmd.exe's line goes ahead of the input instead,
/// which a terminal would echo and mangle, so a terminal job's command must fit the line.
pub(super) fn wrapped(command: &str, cwd: Option<&str>, is_pty: bool) -> Result<Launch, String> {
    let cwd = cwd.map(native_path);
    let inline = script(
        &literal(command),
        cwd.as_deref().map(literal).as_deref(),
        "",
    );
    let line = powershell::command(&inline);
    if line.len() <= MAX_LINE {
        return Ok(Launch {
            line,
            stdin: Bytes::new(),
        });
    }
    if is_pty {
        return Err(format!(
            "this command is too long for a terminal job on a Windows server (its command line is limited to {MAX_LINE} characters); upload it as a .ps1 file and run that, or start the job without pty"
        ));
    }
    let mut values = vec![command];
    values.extend(cwd.as_deref());
    let arguments = powershell::arguments(&values);
    let script = script(
        "$cmArgs[0]",
        cwd.as_ref().map(|_| "$cmArgs[1]"),
        &arguments.reader,
    );
    Ok(Launch {
        line: powershell::command(&script),
        stdin: arguments.stdin,
    })
}

fn script(code: &str, cwd: Option<&str>, reader: &str) -> String {
    let mut script = String::from(MARKER);
    script.push_str(reader);
    if let Some(cwd) = cwd {
        script.push_str(&format!(
            "try {{ $null = $ExecutionContext.SessionState.Path.SetLocation([Management.Automation.WildcardPattern]::Escape({cwd})); [Environment]::CurrentDirectory = $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.ProviderPath }} catch {{ [Console]::Error.WriteLine($_.Exception.GetBaseException().Message); exit 1 }}\n"
        ));
    }
    script.push_str(&format!("$cmCode = {code}\n"));
    script.push_str(RUN);
    script
}

/// Ends the process tree under `pid` if that is still the process that started at `started`:
/// Windows gives the pid of a process that ended to new ones. Windows has no signals to send a
/// console program, so every signal ends it.
pub(super) fn kill(pid: u32, started: u64) -> String {
    powershell::command(&format!(
        "try {{ $cmStarted = [Diagnostics.Process]::GetProcessById({pid}).StartTime.ToFileTimeUtc() }} catch {{ $cmStarted = 0 }}\n\
         if ($cmStarted -ne {started}) {{ [Console]::Error.WriteLine('the process has already ended'); exit 1 }}\n\
         taskkill /PID {pid} /T /F\n\
         if (-not $?) {{ exit 1 }}\n"
    ))
}

#[cfg(test)]
mod tests {
    use base64::Engine;

    use super::*;

    fn decoded(line: &str) -> String {
        let encoded = line.rsplit(' ').next().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let units: Vec<u16> = bytes
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn short_commands_travel_in_the_line_as_literals() {
        let launch = wrapped(
            "Get-ChildItem 'it''s'",
            Some(r"C:\Program Files\it's"),
            false,
        )
        .unwrap();
        assert!(
            launch
                .line
                .starts_with("powershell -NoProfile -NonInteractive -EncodedCommand ")
        );
        assert!(launch.stdin.is_empty());
        let script = decoded(&launch.line);
        assert!(script.contains(
            "[Console]::Out.Write('cm-pid:' + $PID + ':' + [Diagnostics.Process]::GetCurrentProcess().StartTime.ToFileTimeUtc() + \"`n\")\n"
        ));
        assert!(script.contains(
            "SetLocation([Management.Automation.WildcardPattern]::Escape('C:/Program Files/it''s'))"
        ));
        assert!(script.contains("$cmCode = 'Get-ChildItem ''it''''s'''\n"));
        assert!(script.ends_with(RUN));
    }

    #[test]
    fn long_commands_go_ahead_of_the_input() {
        let command = format!("Write-Output '{}'", "x".repeat(10_000));
        let launch = wrapped(&command, Some("~/work"), false).unwrap();
        assert!(launch.line.len() <= MAX_LINE);
        assert_eq!(&launch.stdin[..], format!("{command}\0work").as_bytes());
        let script = decoded(&launch.line);
        assert!(script.contains("$cmCode = $cmArgs[0]\n"));
        assert!(script.contains("Escape($cmArgs[1])"));
        assert!(wrapped(&command, None, true).is_err());
    }

    #[test]
    fn a_terminal_job_takes_a_command_that_fits_the_line() {
        let command = "x".repeat(1000);
        assert!(wrapped(&command, None, true).unwrap().stdin.is_empty());
    }

    #[test]
    fn stopping_ends_the_process_tree_only_of_the_same_process() {
        let line = kill(4242, 134_077_968_000_000_000);
        assert!(line.starts_with("powershell -NoProfile -NonInteractive -EncodedCommand "));
        let script = decoded(&line);
        assert!(script.contains("[Diagnostics.Process]::GetProcessById(4242).StartTime"));
        assert!(script.contains("if ($cmStarted -ne 134077968000000000) {"));
        let check = script.find("$cmStarted -ne").unwrap();
        assert!(script.find("taskkill /PID 4242 /T /F\n").unwrap() > check);
    }
}
