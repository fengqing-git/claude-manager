use serde_json::{Value, json};

use super::*;

#[test]
fn only_claude_codes_own_variables_are_taken() {
    let place = parse(
        &json!({
            "env": {
                "CLAUDE_CONFIG_DIR": "/home/user/.claude-desktop",
                "CLAUDE_CODE_PLUGIN_CACHE_DIR": "/home/user/.claude/plugins",
            },
            "status": {"isSignedIn": true, "email": "desk@example.com"},
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(place.env.len(), 2);
    assert_eq!(
        place.signed_in,
        Some(SignedInPlace {
            is_signed_in: true,
            email: Some("desk@example.com".into()),
            has_key: false,
        })
    );
    for env in [
        json!({"LD_PRELOAD": "/tmp/x.so"}),
        json!({"CLAUDE_CONFIG_DIR": "relative"}),
        json!({"CLAUDE_CONFIG_DIR": "/a\nb"}),
        json!({"CLAUDE_CONFIG_DIR": format!("/{}", "a".repeat(MAX_PATH))}),
    ] {
        assert!(parse(&json!({"env": env}).to_string()).is_err(), "{env}");
    }
    let odd = parse(
        &json!({"env": {}, "status": {"isSignedIn": true, "email": "no address"}}).to_string(),
    )
    .unwrap();
    assert_eq!(odd.signed_in.unwrap().email, None);
    assert!(parse("").is_err());
    assert!(
        parse(r#"{"refused":"taken"}"#)
            .unwrap_err()
            .contains("rename")
    );
}

#[cfg(unix)]
mod in_linux {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;

    struct Home(tempfile::TempDir);

    impl Home {
        fn new() -> Self {
            let home = Self(tempfile::tempdir().unwrap());
            home.write(".claude/settings.json", "{\"model\":\"opus\"}");
            home.claude("echo '{\"loggedIn\":false,\"authMethod\":\"none\"}'");
            home
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn write(&self, name: &str, contents: &str) {
            let path = self.path(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }

        fn text(&self, name: &str) -> String {
            std::fs::read_to_string(self.path(name)).unwrap()
        }

        fn json(&self, name: &str) -> Value {
            serde_json::from_str(&self.text(name)).unwrap()
        }

        fn claude(&self, body: &str) {
            self.write(".local/bin/claude", &format!("#!/bin/sh\n{body}\n"));
            std::fs::set_permissions(
                self.path(".local/bin/claude"),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }

        fn run(&self, request: &Value) -> Value {
            let program = SCRIPT.replace(
                "pwd.getpwuid(os.getuid()).pw_dir",
                "os.environ[\"TEST_HOME\"]",
            );
            let output = cm_platform::std_child_output(
                Command::new("python3")
                    .args(["-I", "-c", &program, &request.to_string()])
                    .env_remove("CLAUDE_CONFIG_DIR")
                    .env("TEST_HOME", self.0.path()),
            )
            .unwrap();
            let errors = String::from_utf8_lossy(&output.stderr).into_owned();
            assert!(output.status.success(), "{errors}");
            serde_json::from_slice(&output.stdout).unwrap()
        }

        fn prepare(&self, cwd: &str) -> Value {
            self.run(&json!({"action": "prepare", "place": "second", "cwd": cwd, "check": false}))
        }
    }

    fn mode(path: &std::path::Path) -> u32 {
        std::fs::symlink_metadata(path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn it_is_private_and_shares_everything_but_the_sign_in() {
        let home = Home::new();
        let answer = home.prepare("/work/app");
        let second = home.path(".claude-desktop");
        assert_eq!(mode(&second), 0o700);
        assert_eq!(
            answer["env"],
            json!({
                "CLAUDE_CONFIG_DIR": second,
                "CLAUDE_CODE_PLUGIN_CACHE_DIR": home.path(".claude/plugins"),
            })
        );
        for name in ["projects", "agents", "file-history", "sessions", "plans"] {
            assert_eq!(
                std::fs::read_link(second.join(name)).unwrap(),
                home.path(".claude").join(name)
            );
        }
        home.write(".claude-desktop/projects/-work/a.jsonl", "{}");
        assert!(home.path(".claude/projects/-work/a.jsonl").exists());
        assert!(home.text(".claude-desktop/settings.json").contains("opus"));
        // Written through where there was none.
        home.write(".claude-desktop/history.jsonl", "one\n");
        assert_eq!(home.text(".claude/history.jsonl"), "one\n");
        for own in [
            ".credentials.json",
            "remote-settings.json",
            "policy-limits.json",
            "plugins",
            "cache",
            "backups",
            "jobs",
            "daemon",
        ] {
            assert!(!second.join(own).exists(), "{own}");
        }
        assert_eq!(mode(&second.join(".claude.json")), 0o600);
        assert_eq!(home.prepare("/work/app"), answer, "again changes nothing");
    }

    #[test]
    fn skills_of_the_users_are_shared_and_synced_ones_are_not() {
        let home = Home::new();
        home.write(".claude/skills/mine/SKILL.md", "x");
        home.write(".claude/skills/synced/theirs/SKILL.md", "x");
        home.write(".claude-desktop-unused", "");
        home.prepare("/work");
        assert!(home.path(".claude-desktop/skills/mine/SKILL.md").exists());
        assert!(!home.path(".claude-desktop/skills/synced").exists());
        home.write(".claude-desktop/skills/synced/other/SKILL.md", "x");
        home.write(".claude-desktop/skills/made-here/SKILL.md", "x");
        std::fs::remove_dir_all(home.path(".claude/skills/mine")).unwrap();
        home.write(".claude/skills/next/SKILL.md", "x");
        home.prepare("/work");
        let names = |folder: &str| -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(home.path(folder))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(
            names(".claude-desktop/skills"),
            ["made-here", "next", "synced"]
        );
        assert_eq!(names(".claude/skills"), ["next", "synced"]);
    }

    #[test]
    fn trust_and_mcp_servers_of_the_folder_come_along_and_the_account_does_not() {
        let home = Home::new();
        let own = json!({
            "oauthAccount": {"emailAddress": "cli@example.com"},
            "userID": "u",
            "theme": "light",
            "mcpServers": {"mine": {"command": "a"}},
            "projects": {
                "/work": {"hasTrustDialogAccepted": true, "lastCost": 3},
                "/work/app": {"mcpServers": {"local": {"command": "b"}},
                              "enabledMcpjsonServers": ["x"]},
                "/other": {"hasTrustDialogAccepted": true},
            },
        });
        home.write(".claude.json", &own.to_string());
        home.prepare("/work/app");
        let first = home.json(".claude-desktop/.claude.json");
        assert_eq!(
            first,
            json!({
                "hasCompletedOnboarding": true,
                "theme": "light",
                "mcpServers": {"mine": {"command": "a"}},
                "projects": {
                    "/work": {"hasTrustDialogAccepted": true},
                    "/work/app": {"mcpServers": {"local": {"command": "b"}},
                                  "enabledMcpjsonServers": ["x"]},
                },
            })
        );
        // What Claude Code wrote there stays; a server taken out of the own place goes.
        let mut second = first;
        second["oauthAccount"] = json!({"emailAddress": "desk@example.com"});
        second["theme"] = json!("dark");
        second["mcpServers"]["only-here"] = json!({"command": "c"});
        second["projects"]["/work"]["lastCost"] = json!(9);
        home.write(".claude-desktop/.claude.json", &second.to_string());
        let mut own = own;
        own["mcpServers"] = json!({"new": {"command": "n"}});
        home.write(".claude.json", &own.to_string());
        home.prepare("/work/app");
        let after = home.json(".claude-desktop/.claude.json");
        assert_eq!(after["oauthAccount"]["emailAddress"], "desk@example.com");
        assert_eq!(after["theme"], "dark");
        assert_eq!(after["projects"]["/work"]["lastCost"], 9);
        assert_eq!(
            after["mcpServers"],
            json!({"new": {"command": "n"}, "only-here": {"command": "c"}})
        );
        assert_eq!(
            home.json(".claude.json"),
            own,
            "the own place is never written"
        );
    }

    const LOCK: &str = ".claude.json.lock";

    impl Home {
        fn finish_first_start(&self) -> Value {
            self.run(&json!({"action": "finishFirstStart", "place": "own", "check": false}))
        }

        /// What stands beside the folders of the home folder.
        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.0.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .filter(|name| name.starts_with(".claude."))
                .collect();
            names.sort();
            names
        }
    }

    #[test]
    fn the_first_screens_are_over_and_the_rest_of_the_file_stays_to_the_letter() {
        let done = "\n  \"hasCompletedOnboarding\": true";
        for (before, after) in [
            (None, format!("{{{done}\n}}\n")),
            (Some("{}"), format!("{{{done}\n}}")),
            (Some(" { } "), format!(" {{{done}\n }} ")),
            (
                Some("{\n  \"a\": 1.50,\n  \"b\": \"\\u4f60\\/\",\n  \"c\": 1e3\n}\n"),
                format!("{{{done},\n  \"a\": 1.50,\n  \"b\": \"\\u4f60\\/\",\n  \"c\": 1e3\n}}\n"),
            ),
            // Another one's word, deeper in the file, is not Claude Code's.
            (
                Some(r#"{"projects":{"/w":{"hasCompletedOnboarding":false}}}"#),
                format!(r#"{{{done},"projects":{{"/w":{{"hasCompletedOnboarding":false}}}}}}"#),
            ),
            // Signed out in a conversation or a terminal.
            (
                Some(r#"{"a" : [1, {"b": "}"}], "hasCompletedOnboarding" : false, "c":2.0}"#),
                r#"{"a" : [1, {"b": "}"}], "hasCompletedOnboarding" : true, "c":2.0}"#.to_owned(),
            ),
        ] {
            let home = Home::new();
            if let Some(before) = before {
                home.write(".claude.json", before);
            }
            assert_eq!(home.finish_first_start(), json!({"env": {}}), "{before:?}");
            assert_eq!(home.text(".claude.json"), after, "{before:?}");
            assert_eq!(mode(&home.path(".claude.json")), 0o600);
            let written = std::fs::metadata(home.path(".claude.json")).unwrap();
            home.finish_first_start();
            let again = std::fs::metadata(home.path(".claude.json")).unwrap();
            assert_eq!(written.modified().unwrap(), again.modified().unwrap());
            assert_eq!(home.files(), [".claude.json"], "nothing is left beside it");
        }
    }

    #[test]
    fn a_file_nobody_can_read_or_that_is_being_written_is_left_alone() {
        for broken in ["", "{\"a\":", "[]", "{\"a\":1} x"] {
            let home = Home::new();
            home.write(".claude.json", broken);
            assert_eq!(home.finish_first_start(), json!({"refused": "config"}));
            assert_eq!(home.text(".claude.json"), broken);
            assert_eq!(home.files(), [".claude.json"]);
        }
        let home = Home::new();
        home.write("elsewhere.json", "{}");
        symlink(home.path("elsewhere.json"), home.path(".claude.json")).unwrap();
        assert_eq!(home.finish_first_start(), json!({"refused": "config"}));
        assert_eq!(home.text("elsewhere.json"), "{}");

        let home = Home::new();
        home.write(".claude.json", "{}");
        std::fs::create_dir(home.path(LOCK)).unwrap();
        assert_eq!(home.finish_first_start(), json!({"refused": "busy"}));
        assert_eq!(home.text(".claude.json"), "{}");
        assert_eq!(home.files(), [".claude.json", LOCK], "it is another's");
        // Left by a Claude Code that was killed: it takes no notice of it either.
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::open(home.path(LOCK))
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        assert_eq!(home.finish_first_start(), json!({"env": {}}));
        assert_eq!(home.json(".claude.json")["hasCompletedOnboarding"], true);
        assert_eq!(home.files(), [".claude.json", LOCK]);
    }

    #[test]
    fn what_another_claude_code_writes_meanwhile_is_kept() {
        let home = Home::new();
        home.write(".claude.json", "{}");
        std::fs::create_dir(home.path(LOCK)).unwrap();
        let answer = std::thread::scope(|scope| {
            let ours = scope.spawn(|| home.finish_first_start());
            std::thread::sleep(std::time::Duration::from_millis(700));
            home.write(".claude.json", r#"{"numStartups":7}"#);
            std::fs::remove_dir(home.path(LOCK)).unwrap();
            ours.join().unwrap()
        });
        assert_eq!(answer, json!({"env": {}}));
        assert_eq!(
            home.json(".claude.json"),
            json!({"hasCompletedOnboarding": true, "numStartups": 7})
        );
    }

    #[test]
    fn a_folder_that_is_something_else_is_left_alone() {
        let home = Home::new();
        home.write(".claude-desktop/notes.txt", "mine");
        assert_eq!(home.prepare("/work"), json!({"refused": "taken"}));
        assert_eq!(home.text(".claude-desktop/notes.txt"), "mine");
        assert!(!home.path(".claude-desktop/projects").exists());
        let linked = Home::new();
        linked.write("real/x", "");
        symlink(linked.path("real"), linked.path(".claude-desktop")).unwrap();
        assert!(linked.prepare("/work")["refused"].is_string());
        assert!(!linked.path("real/projects").exists());
        let own = Home::new();
        own.write("dotfiles/claude/settings.json", "{}");
        let _ = std::fs::remove_dir_all(own.path(".claude"));
        symlink(own.path("dotfiles/claude"), own.path(".claude")).unwrap();
        assert_eq!(own.prepare("/work"), json!({"refused": "own_link"}));
        assert!(!own.path(".claude-desktop").exists());
    }

    #[test]
    fn what_claude_code_made_in_a_links_place_is_kept_aside() {
        let home = Home::new();
        home.prepare("/work");
        std::fs::remove_file(home.path(".claude-desktop/CLAUDE.md")).unwrap();
        home.write(".claude-desktop/CLAUDE.md", "here");
        home.prepare("/work");
        assert!(
            std::fs::symlink_metadata(home.path(".claude-desktop/CLAUDE.md"))
                .unwrap()
                .is_symlink()
        );
        let kept = std::fs::read_dir(home.path(".claude-desktop"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .find(|name| name.starts_with("CLAUDE.md.kept-"))
            .unwrap();
        assert_eq!(home.text(&format!(".claude-desktop/{kept}")), "here");
    }

    #[test]
    fn claude_codes_own_word_says_whom_the_place_is_signed_in_as() {
        let home = Home::new();
        let check = |place: &str| {
            home.run(&json!({"action": "prepare", "place": place, "check": true}))["status"].clone()
        };
        home.claude(
            "if [ \"$CLAUDE_CONFIG_DIR\" = \"$TEST_HOME/.claude-desktop\" ]; then\n\
             echo '{\"loggedIn\":true,\"authMethod\":\"claude.ai\",\"email\":\"desk@example.com\"}'\n\
             else echo '{\"loggedIn\":true,\"authMethod\":\"api_key\"}'; fi",
        );
        assert_eq!(
            check("second"),
            json!({"isSignedIn": true, "email": "desk@example.com", "hasKey": false})
        );
        assert_eq!(
            check("own"),
            json!({"isSignedIn": false, "email": null, "hasKey": true})
        );
        home.claude("echo '{\"loggedIn\":false,\"authMethod\":\"none\"}'");
        assert_eq!(
            check("own"),
            json!({"isSignedIn": false, "email": null, "hasKey": false})
        );
        home.claude("echo broken");
        assert_eq!(
            home.run(&json!({"action": "prepare", "place": "own", "check": true})),
            json!({"refused": "claude"})
        );
    }

    #[test]
    fn signing_out_is_claude_codes_own_in_that_place() {
        let home = Home::new();
        home.claude(
            "[ \"$2\" = logout ] && echo \"$CLAUDE_CONFIG_DIR\" >> \"$TEST_HOME/out\"\n\
             echo '{\"loggedIn\":false}'",
        );
        let sign_out =
            |place: &str| home.run(&json!({"action": "signOut", "place": place, "check": true}));
        assert_eq!(sign_out("second")["status"]["isSignedIn"], false);
        assert!(!home.path("out").exists(), "there is no second place yet");
        home.prepare("/work");
        sign_out("second");
        sign_out("own");
        let second = home.path(".claude-desktop");
        assert_eq!(home.text("out"), format!("{}\n\n", second.display()));
    }
}
