//! Claude Code reads attached files without asking: every Claude Code session the daemon starts
//! allows `Read` of the attachments folder, and of nothing else, in its own settings. The folder
//! is outside the session's own, so each new upload would otherwise be asked about.

use cm_instance::{ATTACHMENTS_FOLDER, SessionCommand};
use serde_json::{Map, Value, json};

/// `request` with that permission when it starts a Claude Code session, interactive or `-p`
/// (not `--version`, `--help` or a subcommand): merged into the `--settings` the session reads,
/// beside what is there. Settings given as a file stay as they are, without it.
pub(super) fn with_attachment_access(
    mut request: cm_instance::SessionRequest,
) -> cm_instance::SessionRequest {
    let SessionCommand::Claude(args) = &mut request.command else {
        return request;
    };
    if !crate::claude_launch::is_session(args) {
        return request;
    }
    *args = crate::claude_launch::with_settings(std::mem::take(args), &settings());
    request
}

fn settings() -> Map<String, Value> {
    let rule = format!("Read(~/{ATTACHMENTS_FOLDER}/**)");
    Map::from_iter([("permissions".to_owned(), json!({ "allow": [rule] }))])
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "Read(~/.cache/cm/attachments/**)";
    const OWN_SETTINGS: &str =
        r#"--settings={"permissions":{"allow":["Read(~/.cache/cm/attachments/**)"]}}"#;

    fn request(command: SessionCommand) -> cm_instance::SessionRequest {
        cm_instance::SessionRequest {
            cwd: "/Users/me/app".into(),
            command,
            pty: None,
            env: Vec::new(),
            is_task: false,
        }
    }

    fn claude(args: &[&str]) -> SessionCommand {
        SessionCommand::Claude(args.iter().map(|arg| (*arg).to_owned()).collect())
    }

    fn launched(args: &[&str]) -> Vec<String> {
        match with_attachment_access(request(claude(args))).command {
            SessionCommand::Claude(args) => args,
            other => panic!("not Claude Code: {other:?}"),
        }
    }

    #[test]
    fn sessions_without_settings_get_the_permission_alone() {
        for args in [&[][..], &["-c"], &["fix the build"], &["-p", "hi"]] {
            let launched = launched(args);
            assert_eq!(launched[0], OWN_SETTINGS, "{args:?}");
            assert_eq!(&launched[1..], args);
        }
    }

    #[test]
    fn it_joins_the_permissions_a_session_already_has() {
        let own = r#"{"env":{"A":"1"},"permissions":{"defaultMode":"acceptEdits","allow":["Bash(git add:*)"]}}"#;
        let args = launched(&["-p", "--settings", own, "hi"]);
        assert_eq!(args.len(), 4, "no second --settings: {args:?}");
        let settings: Value = serde_json::from_str(&args[2]).unwrap();
        assert_eq!(
            settings,
            json!({
                "env": {"A": "1"},
                "permissions": {
                    "defaultMode": "acceptEdits",
                    "allow": ["Bash(git add:*)", RULE],
                },
            })
        );
        // Given again, nothing comes twice.
        let again = launched(&["--settings", &args[2]]);
        assert_eq!(
            serde_json::from_str::<Value>(&again[1]).unwrap(),
            settings,
            "{again:?}"
        );
    }

    #[test]
    fn it_shares_the_settings_with_the_build_guard() {
        let guarded = super::super::build_guard::with_build_guard(request(claude(&["-c"])));
        let SessionCommand::Claude(args) = with_attachment_access(guarded).command else {
            panic!("not Claude Code");
        };
        assert_eq!(args.len(), 2, "one --settings: {args:?}");
        let settings: Value =
            serde_json::from_str(args[0].strip_prefix("--settings=").unwrap()).unwrap();
        assert_eq!(settings["permissions"], json!({"allow": [RULE]}));
        assert!(settings["hooks"]["PreToolUse"].is_array(), "{settings}");
    }

    #[test]
    fn a_settings_file_stays_the_callers() {
        let args = ["--settings", "/home/u/settings.json", "-c"];
        assert_eq!(launched(&args), args);
    }

    #[test]
    fn only_claude_code_sessions_get_it() {
        for args in [
            &["--version"][..],
            &["--help"],
            &["mcp", "list"],
            &["plugin", "install", "x"],
            &["auth", "login"],
            &["-p", "doctor"],
        ] {
            assert_eq!(launched(args), args, "{args:?}");
        }
        for command in [
            SessionCommand::Shell,
            SessionCommand::Exec(vec!["claude".into(), "-c".into()]),
        ] {
            let request = request(command);
            assert_eq!(with_attachment_access(request.clone()), request);
        }
    }
}
