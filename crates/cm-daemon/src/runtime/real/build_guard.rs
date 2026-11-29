//! The build guard of a Claude Code session the daemon starts (docs/host-builds.md): its hooks
//! and shell prefix go into that session's own settings, never Claude Code's managed settings,
//! which would seat its security plugin above the chat's plugin (docs/organizations.md).

use cm_instance::SessionCommand;

const SHELL_PREFIX_VARIABLE: &str = "CLAUDE_CODE_SHELL_PREFIX";

/// `request` with the build guard when it starts a Claude Code session, interactive or `-p`
/// (not `--version`, `--help` or a subcommand): merged into the `--settings` the session
/// reads, and the prefix also in its environment, for a session whose settings are a file.
/// Only for a Linux whose current boot put the guard in place: a prefix naming a program that
/// is not there would fail every command.
pub(super) fn with_build_guard(
    mut request: cm_instance::SessionRequest,
) -> cm_instance::SessionRequest {
    let SessionCommand::Claude(args) = &mut request.command else {
        return request;
    };
    if !crate::claude_launch::is_session(args) {
        return request;
    }
    let settings = cm_instance::build_guard_settings();
    *args = crate::claude_launch::with_settings(std::mem::take(args), &settings);
    // First, so that a value the session sets itself comes later and wins.
    request.env.insert(
        0,
        (
            SHELL_PREFIX_VARIABLE.to_owned(),
            cm_instance::BUILD_SHELL_PREFIX.to_owned(),
        ),
    );
    request
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::{Value, json};

    use super::*;

    const PREFIX: &str = "/usr/local/libexec/cm/claude-shell";
    const GUARD: &str = "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard";

    fn claude(args: &[&str], env: &[(&str, &str)]) -> cm_instance::SessionRequest {
        cm_instance::SessionRequest {
            cwd: PathBuf::from("/Users/me/app"),
            command: SessionCommand::Claude(args.iter().map(|arg| (*arg).to_owned()).collect()),
            pty: None,
            env: env
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            is_task: false,
        }
    }

    fn args(request: &cm_instance::SessionRequest) -> &[String] {
        match &request.command {
            SessionCommand::Claude(args) => args,
            other => panic!("not Claude Code: {other:?}"),
        }
    }

    /// The settings Claude Code reads: the value of the last `--settings`.
    fn settings(args: &[String]) -> Value {
        let index = args
            .iter()
            .rposition(|arg| arg == "--settings" || arg.starts_with("--settings="))
            .expect("a --settings");
        let text = match args[index].strip_prefix("--settings=") {
            Some(text) => text,
            None => &args[index + 1],
        };
        serde_json::from_str(text).unwrap()
    }

    fn guard(event: &str) -> String {
        format!("{GUARD} {event}")
    }

    /// The guard's three hooks are among `hooks`, and the prefix among `env`.
    fn assert_guarded(settings: &Value) {
        let commands = |event: &str| -> Vec<String> {
            settings["hooks"][event]
                .as_array()
                .unwrap_or_else(|| panic!("no {event} hooks: {settings}"))
                .iter()
                .flat_map(|group| group["hooks"].as_array().cloned().unwrap_or_default())
                .filter_map(|hook| hook["command"].as_str().map(str::to_owned))
                .collect()
        };
        assert!(
            commands("PreToolUse").contains(&guard("bash")),
            "{settings}"
        );
        assert!(
            commands("SessionStart").contains(&guard("session")),
            "{settings}"
        );
        assert!(
            commands("UserPromptSubmit").contains(&guard("prompt")),
            "{settings}"
        );
        assert_eq!(settings["env"][SHELL_PREFIX_VARIABLE], PREFIX, "{settings}");
    }

    #[test]
    fn a_chat_tab_keeps_its_own_settings_and_gains_the_guard() {
        // As the chat starts it, after the launch options and the MCP servers went in.
        let chat = claude(
            &[
                "--allowedTools=mcp__host__run",
                "--mcp-config=/home/u/.cache/cm/mcp/session-1.json",
                "--dangerously-skip-permissions",
                "--plugin-dir",
                "/home/u/.cache/cm/plugin-1",
                "--settings",
                r#"{"skipDangerousModePermissionPrompt":true,"worktree":{"baseRef":"head"},"env":{"CM_RENDEZVOUS":"/home/u/.cache/cm/s-1.json"}}"#,
                "--model",
                "opus",
                "--resume",
                "s",
            ],
            &[("COLORTERM", "truecolor")],
        );
        let count = args(&chat).len();
        let guarded = with_build_guard(chat);
        let args = args(&guarded);
        assert_eq!(args.len(), count, "no second --settings: {args:?}");
        let settings = settings(args);
        assert_guarded(&settings);
        assert_eq!(
            settings["env"]["CM_RENDEZVOUS"],
            "/home/u/.cache/cm/s-1.json"
        );
        assert_eq!(settings["worktree"]["baseRef"], "head");
        assert_eq!(settings["skipDangerousModePermissionPrompt"], true);
        assert_eq!(
            guarded.env,
            [
                (SHELL_PREFIX_VARIABLE.to_owned(), PREFIX.to_owned()),
                ("COLORTERM".to_owned(), "truecolor".to_owned()),
            ]
        );
    }

    #[test]
    fn terminal_tabs_and_the_command_line_get_settings_of_their_own() {
        for launched in [&[][..], &["--chrome", "fix the build"], &["-c"]] {
            let guarded = with_build_guard(claude(launched, &[]));
            let args = args(&guarded);
            assert_eq!(args.len(), launched.len() + 1, "{args:?}");
            assert!(args[0].starts_with("--settings={"), "{args:?}");
            assert_eq!(&args[1..], launched);
            assert_guarded(&settings(args));
        }
    }

    #[test]
    fn a_task_of_another_account_keeps_its_permissions_and_gains_the_guard() {
        let task = claude(
            &[
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--permission-mode",
                "bypassPermissions",
                "--input-format",
                "stream-json",
                "--replay-user-messages",
                r#"--settings={"permissions":{"defaultMode":"acceptEdits","allow":["Bash(git add:*)"]}}"#,
                "--model",
                "opus",
                "--append-system-prompt",
                "You are helping.",
            ],
            &[("GIT_AUTHOR_NAME", "Helper")],
        );
        let guarded = with_build_guard(task);
        let settings = settings(args(&guarded));
        assert_guarded(&settings);
        assert_eq!(
            settings["permissions"],
            json!({"defaultMode": "acceptEdits", "allow": ["Bash(git add:*)"]})
        );
        assert_eq!(guarded.env[1].0, "GIT_AUTHOR_NAME");
    }

    #[test]
    fn hooks_and_variables_a_session_sets_itself_run_beside_the_guard() {
        let own = r#"{"hooks":{"PreToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"lint"}]}]},"env":{"CLAUDE_CODE_SHELL_PREFIX":"/opt/mine"}}"#;
        let guarded = with_build_guard(claude(&["--settings", own], &[]));
        let settings = settings(args(&guarded));
        let pre_tool_use = settings["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre_tool_use[0]["hooks"][0]["command"], "lint");
        assert_eq!(pre_tool_use[1]["hooks"][0]["command"], guard("bash"));
        assert_eq!(pre_tool_use.len(), 2);
        assert_eq!(
            settings["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            guard("session")
        );
        assert_eq!(
            settings["env"][SHELL_PREFIX_VARIABLE], "/opt/mine",
            "a value the session sets is its own"
        );
        // Arguments that carry the guard already get nothing twice.
        let text = settings.to_string();
        let again = with_build_guard(claude(&["--settings", &text], &[]));
        assert_eq!(self::settings(args(&again)), settings);
    }

    #[test]
    fn a_settings_file_stays_and_the_prefix_still_comes_in_the_environment() {
        let launched = ["--settings", "/home/u/settings.json", "-c"];
        let guarded = with_build_guard(claude(&launched, &[]));
        assert_eq!(args(&guarded), launched);
        assert_eq!(
            guarded.env,
            [(SHELL_PREFIX_VARIABLE.to_owned(), PREFIX.to_owned())]
        );
    }

    #[test]
    fn only_claude_code_sessions_get_the_guard() {
        for other in [
            &["--version"][..],
            &["--help"],
            &["mcp", "list"],
            &["plugin", "install", "x"],
            &["-p", "doctor"],
        ] {
            let request = claude(other, &[]);
            assert_eq!(with_build_guard(request.clone()), request, "{other:?}");
        }
        for command in [
            SessionCommand::Shell,
            SessionCommand::Exec(vec!["claude".into(), "-c".into()]),
        ] {
            let request = cm_instance::SessionRequest {
                command,
                ..claude(&[], &[])
            };
            assert_eq!(with_build_guard(request.clone()), request);
        }
    }
}
