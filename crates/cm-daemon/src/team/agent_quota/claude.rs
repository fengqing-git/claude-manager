//! A host Claude Code's own report of its usage: `claude -p /usage`, the command accounts are
//! asked with in their Linux (`quota/probe.rs`), run here as the agent runs, with its
//! environment, keeping no session, starting no MCP server and running none of the user's
//! hooks. Only a Claude Code at least as new as the oldest Claude Manager supports
//! ([`cm_model::ClaudeVersion::MINIMUM`]) is asked. It always runs in the same private folder:
//! Claude Code notes every folder it runs in (`~/.claude.json`), so a new one each time would
//! make that file grow. Claude Code answers it itself; Claude Manager never reads Claude's
//! credentials or caches and never calls claude.ai.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_model::ClaudeVersion;
use jiff::Timestamp;

use super::super::agents::{Computer, Run};
use super::super::quota::readings::{self, Reported};
use super::super::quota::usage_command;
use super::window::Failure;

/// How long the report may take, and the most of it read: as for accounts.
const LIMIT: Duration = Duration::from_secs(45);
const MAX_OUTPUT: usize = 256 * 1024;

/// None of the user's hooks run for the report.
const NO_HOOKS: &str = r#"{"disableAllHooks":true}"#;

/// Whether the Claude Code that said `version` (`2.1.325 (Claude Code)`) may be asked.
pub(in crate::team) fn is_supported(version: Option<&str>) -> bool {
    version
        .and_then(ClaudeVersion::from_cli_output)
        .is_some_and(|version| version >= ClaudeVersion::MINIMUM)
}

/// The arguments after the program.
fn args() -> Vec<String> {
    let mut args: Vec<String> = usage_command().into_iter().skip(1).collect();
    args.extend(["--settings".to_owned(), NO_HOOKS.to_owned()]);
    args
}

/// Every window the Claude Code at `program` reports, by Claude Code's own kind, run in
/// `folder` (made private when it is not there yet).
pub(in crate::team) async fn read(
    computer: &Computer,
    program: &Path,
    env: Vec<(String, String)>,
    folder: PathBuf,
) -> Result<Vec<Reported>, Failure> {
    let folder = tokio::task::spawn_blocking(move || private_folder(&folder))
        .await
        .map_err(|_| Failure::Failed)?
        .map_err(|error| {
            tracing::debug!(kind = ?error.kind(), "no folder to ask Claude Code's usage in");
            Failure::Failed
        })?;
    let args = args();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let printed = computer
        .run(Run {
            program,
            args: &args,
            env,
            cwd: &folder,
            limit: LIMIT,
            max_stdout: MAX_OUTPUT,
        })
        .await
        .map_err(|_| Failure::Failed)?;
    let found = parse(&printed.stdout, Timestamp::now());
    if found.is_empty() {
        return Err(Failure::Failed);
    }
    Ok(found)
}

/// `folder`, made if missing, only the user's on a Mac; refused when it is anything but a
/// folder (a link, say).
fn private_folder(folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let metadata = std::fs::symlink_metadata(folder)?;
    if !metadata.is_dir() {
        return Err(std::io::Error::other("not a folder"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o777 != 0o700 {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(folder.to_owned())
}

fn parse(output: &[u8], now: Timestamp) -> Vec<Reported> {
    output
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
        .flat_map(|line| readings::from_usage_report(&line, now))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_report_line_among_the_others() {
        let output = concat!(
            r#"{"type":"system","subtype":"init","session_id":"s"}"#,
            "\n",
            "not json\n",
            r#"{"type":"assistant","message":{"content":[]},"usage_report":{"rate_limits":{"limits":["#,
            r#"{"kind":"session","percent":91,"resets_at":"2027-01-15T10:00:00Z"},"#,
            r#"{"kind":"weekly_scoped","percent":30,"resets_at":"2027-01-19T08:00:00Z","scope":{"model":{"display_name":"Opus"}}}"#,
            "]}}}\n",
            r#"{"type":"result","subtype":"success"}"#,
        );
        let found = parse(
            output.as_bytes(),
            Timestamp::from_second(1_800_000_000).unwrap(),
        );
        let kinds: Vec<&str> = found.iter().map(|row| row.kind.as_str()).collect();
        assert_eq!(kinds, ["five_hour", "seven_day_opus"]);
        assert_eq!(found[0].reading.used_percent, Some(91));
        assert_eq!(found[1].name.as_deref(), Some("Opus"));
        assert!(parse(b"{}\n", Timestamp::now()).is_empty());
    }

    #[test]
    fn only_a_claude_code_claude_manager_supports_is_asked_and_without_hooks() {
        assert!(is_supported(Some("2.1.325 (Claude Code)")));
        assert!(is_supported(Some("2.1.332 (Claude Code)")));
        assert!(!is_supported(Some("2.1.324 (Claude Code)")));
        assert!(!is_supported(Some("claude")));
        assert!(!is_supported(None), "a version never read is not asked");
        let args = args();
        assert_eq!(args[..2], ["-p", "/usage"]);
        assert!(args.contains(&"--no-session-persistence".to_owned()));
        let settings = args.iter().position(|arg| arg == "--settings").unwrap();
        let settings: serde_json::Value = serde_json::from_str(&args[settings + 1]).unwrap();
        assert_eq!(settings, serde_json::json!({"disableAllHooks": true}));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn it_runs_in_the_same_private_folder_every_time() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let computer = super::super::super::testing::computer(root.path());
        let program = root.path().join("claude");
        let report = r#"{"type":"assistant","usage_report":{"rate_limits":{"limits":[{"kind":"session","percent":12,"resets_at":"2099-01-15T10:00:00Z"}]}}}"#;
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\npwd >> '{}'\nprintf '%s\\n' \"$@\" > '{}'\necho '{report}'\n",
                root.path().join("cwd").display(),
                root.path().join("args").display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let folder = root.path().join("agent-usage");
        for _ in 0..2 {
            let found = read(&computer, &program, Vec::new(), folder.clone())
                .await
                .unwrap();
            assert_eq!(found[0].reading.used_percent, Some(12));
        }
        let folders = std::fs::read_to_string(root.path().join("cwd")).unwrap();
        let folders: Vec<&str> = folders.lines().collect();
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0], folders[1], "the same folder both times");
        assert!(folders[0].ends_with("agent-usage"));
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let args = std::fs::read_to_string(root.path().join("args")).unwrap();
        assert!(args.contains("disableAllHooks"));
    }
}
