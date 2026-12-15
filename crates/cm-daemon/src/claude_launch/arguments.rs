//! Adding an account's launch options to the arguments and environment of one `claude` it
//! starts, and settings of the daemon's own to its `--settings`.
//!
//! Only sessions get them: never `--version`, `--help` or a subcommand such as `mcp`. Only
//! arguments before `--` count; after it everything is the prompt's.

use serde_json::{Map, Value};

use super::catalog::{self, LaunchOption};

const SETTINGS: &str = "--settings";
/// Claude Code 2.1.326's subcommands, with `config` and `migrate-installer` from earlier
/// versions. `claude doctor` and `claude -p doctor` both run one, so the first word that is
/// not an option decides.
const SUBCOMMANDS: &[&str] = &[
    "agents",
    "attach",
    "auth",
    "auto-mode",
    "config",
    "doctor",
    "gateway",
    "import",
    "install",
    "kill",
    "logs",
    "mcp",
    "migrate-installer",
    "plugin",
    "plugins",
    "purge",
    "respawn",
    "rm",
    "setup-token",
    "stop",
    "ultrareview",
    "update",
    "upgrade",
];
const NOT_A_SESSION: &[&str] = &["-v", "--version", "-h", "--help"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Invocation {
    Session { is_print: bool },
    Other,
}

fn options_part(args: &[String]) -> &[String] {
    let end = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    &args[..end]
}

fn invocation(args: &[String]) -> Invocation {
    let options = options_part(args);
    if options
        .iter()
        .any(|arg| NOT_A_SESSION.contains(&arg.as_str()))
    {
        return Invocation::Other;
    }
    if options
        .iter()
        .find(|arg| !arg.starts_with('-'))
        .is_some_and(|word| SUBCOMMANDS.contains(&word.as_str()))
    {
        return Invocation::Other;
    }
    let is_print = options
        .iter()
        .any(|arg| arg == "-p" || arg == "--print" || arg.starts_with("--print="));
    Invocation::Session { is_print }
}

fn mentions(args: &[String], flag: &str) -> bool {
    args.iter().any(|arg| {
        arg == flag
            || arg
                .strip_prefix(flag)
                .is_some_and(|rest| rest.starts_with('='))
    })
}

/// Where a session's `claude` shows, for the options only some places get.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Surface {
    /// `claudeN` or `cm claude` in a terminal on this computer.
    CommandLine,
    /// The app's terminal and chat tabs, delegated tasks, and runs without a terminal.
    Elsewhere,
}

/// What one `claude` starts with once the account's options are in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    pub(crate) args: Vec<String>,
    /// Goes in before the session's own variables, so that one it sets itself wins.
    pub(crate) env: Vec<(String, String)>,
}

/// `args` with the flags of every option in `enabled` that applies added in front, and the
/// variables those options set. Ids this build does not know are ignored; explicit arguments
/// always win.
pub(crate) fn with_options(args: Vec<String>, enabled: &[String], surface: Surface) -> Launch {
    with_catalog(args, enabled, surface, catalog::OPTIONS)
}

fn with_catalog(
    args: Vec<String>,
    enabled: &[String],
    surface: Surface,
    catalog: &[LaunchOption],
) -> Launch {
    let Invocation::Session { is_print } = invocation(&args) else {
        return Launch {
            args,
            env: Vec::new(),
        };
    };
    let options = options_part(&args);
    let chosen: Vec<&LaunchOption> = catalog
        .iter()
        .filter(|option| enabled.iter().any(|id| id == option.id))
        .filter(|option| option.is_for_print_mode || !is_print)
        .filter(|option| option.is_for_app || surface == Surface::CommandLine)
        .filter(|option| !option.decided_by.iter().any(|flag| mentions(options, flag)))
        .collect();
    let env = chosen
        .iter()
        .flat_map(|option| option.env.iter())
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Launch {
        args: with_flags(args, &chosen),
        env,
    }
}

/// Whether `args` start a session, interactive or `-p`: not `--version`, `--help` or a
/// subcommand.
pub(crate) fn is_session(args: &[String]) -> bool {
    matches!(invocation(args), Invocation::Session { .. })
}

/// Whether `args` start Claude Code restricted: a plugin's conversation
/// (`crate::chat::plugin_tier`), which gets none of the account's options, MCP servers,
/// attachments or build hooks.
pub(crate) fn is_restricted(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--restricted")
}

/// `args` with `ours` merged into the `--settings` Claude Code reads (`merge_settings`), or
/// given in a `--settings` of their own in front when there is none.
pub(crate) fn with_settings(mut args: Vec<String>, ours: &Map<String, Value>) -> Vec<String> {
    if ours.is_empty() || merge_settings(&mut args, ours) {
        return args;
    }
    let mut front = vec![format!("{SETTINGS}={}", Value::Object(ours.clone()))];
    front.extend(args);
    front
}

fn with_flags(mut args: Vec<String>, chosen: &[&LaunchOption]) -> Vec<String> {
    if chosen.is_empty() {
        return args;
    }
    let mut settings = Map::new();
    for text in chosen.iter().filter_map(|option| option.settings) {
        if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text) {
            settings.extend(object);
        }
    }
    let mut front: Vec<String> = chosen
        .iter()
        .flat_map(|option| option.flags.iter().map(|flag| (*flag).to_owned()))
        .collect();
    if !settings.is_empty() && !merge_settings(&mut args, &settings) {
        front.push(format!("{SETTINGS}={}", Value::Object(settings)));
    }
    front.extend(args);
    front
}

/// Merges `ours` into the last `--settings` before `--` (the one Claude Code reads), keeping
/// every value it already sets (`merge_into`); `false` when there is none. A settings file,
/// or text that is not a JSON object, is the caller's choice and stays as it is.
fn merge_settings(args: &mut [String], ours: &Map<String, Value>) -> bool {
    let end = options_part(args).len();
    let Some(index) = args[..end]
        .iter()
        .rposition(|arg| arg == SETTINGS || arg.starts_with("--settings="))
    else {
        return false;
    };
    let (value_index, prefix) = if args[index] == SETTINGS {
        if index + 1 >= end {
            return true;
        }
        (index + 1, "")
    } else {
        (index, "--settings=")
    };
    let text = &args[value_index][prefix.len()..];
    let Ok(Value::Object(mut theirs)) = serde_json::from_str::<Value>(text) else {
        return true;
    };
    merge_into(&mut theirs, ours);
    args[value_index] = format!("{prefix}{}", Value::Object(theirs));
    true
}

/// Adds `ours` to `theirs` all the way down: objects key by key, lists gaining the items they
/// lack, so hooks and variables both set run side by side. Any other value `theirs` sets stays.
fn merge_into(theirs: &mut Map<String, Value>, ours: &Map<String, Value>) {
    for (key, value) in ours {
        match (theirs.get_mut(key), value) {
            (None, _) => {
                theirs.insert(key.clone(), value.clone());
            }
            (Some(Value::Object(theirs)), Value::Object(ours)) => merge_into(theirs, ours),
            (Some(Value::Array(theirs)), Value::Array(ours)) => {
                for item in ours {
                    if !theirs.contains(item) {
                        theirs.push(item.clone());
                    }
                }
            }
            (Some(_), _) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    fn launched(args: &[&str], enabled: &[&str]) -> Vec<String> {
        let launch = with_options(strings(args), &strings(enabled), Surface::Elsewhere);
        assert!(
            launch.env.is_empty() || enabled.contains(&"code-mode"),
            "{launch:?}"
        );
        launch.args
    }

    const CODE_MODE: (&str, &str) = ("CLAUDE_CODE_EXPERIMENTAL_CODE_MODE", "1");

    fn environment(args: &[&str], enabled: &[&str]) -> Vec<(String, String)> {
        with_options(strings(args), &strings(enabled), Surface::Elsewhere).env
    }

    fn from_a_terminal(args: &[&str], enabled: &[&str]) -> Launch {
        with_options(strings(args), &strings(enabled), Surface::CommandLine)
    }

    const FULLSCREEN: (&str, &str) = ("CLAUDE_CODE_NO_FLICKER", "1");

    fn variables(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    const SKIP_SETTINGS: &str = r#"--settings={"skipDangerousModePermissionPrompt":true}"#;

    #[test]
    fn nothing_turned_on_changes_nothing() {
        assert_eq!(launched(&["-c"], &[]), ["-c"]);
        assert_eq!(
            launched(&[], &["from-a-newer-version"]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn chrome_is_added_in_front_of_a_session() {
        assert_eq!(launched(&[], &["chrome"]), ["--chrome"]);
        assert_eq!(
            launched(&["--resume", "abc", "fix it"], &["chrome"]),
            ["--chrome", "--resume", "abc", "fix it"]
        );
    }

    #[test]
    fn an_explicit_choice_wins() {
        assert_eq!(launched(&["--no-chrome"], &["chrome"]), ["--no-chrome"]);
        assert_eq!(launched(&["--chrome"], &["chrome"]), ["--chrome"]);
        for decided in [
            &["--permission-mode", "plan"][..],
            &["--permission-mode=acceptEdits"],
            &["--dangerously-skip-permissions"],
            &["--allow-dangerously-skip-permissions"],
        ] {
            assert_eq!(launched(decided, &["skip-permissions"]), strings(decided));
        }
    }

    #[test]
    fn only_whole_flags_count_as_a_choice() {
        assert_eq!(
            launched(&["--chromeish"], &["chrome"]),
            ["--chrome", "--chromeish"]
        );
    }

    #[test]
    fn version_help_and_subcommands_get_nothing() {
        for args in [
            &["--version"][..],
            &["-v"],
            &["--help"],
            &["-h"],
            &["mcp", "list"],
            &["config", "get", "theme"],
            &["update"],
            &["doctor"],
            &["plugin", "install", "x"],
            &["install", "stable"],
            &["setup-token"],
            &["-p", "doctor"],
            &["--debug", "mcp", "list"],
        ] {
            assert_eq!(
                launched(args, &["chrome", "skip-permissions"]),
                strings(args),
                "{args:?}"
            );
        }
    }

    #[test]
    fn words_after_the_end_of_options_are_the_prompt() {
        assert_eq!(
            launched(&["-p", "--", "--version", "mcp"], &["chrome"]),
            ["--chrome", "-p", "--", "--version", "mcp"]
        );
        assert_eq!(
            launched(&["--", "--no-chrome"], &["chrome"]),
            ["--chrome", "--", "--no-chrome"]
        );
        assert_eq!(
            launched(&["say", "update"], &["chrome"]),
            ["--chrome", "say", "update"]
        );
    }

    #[test]
    fn headless_runs_get_the_options_meant_for_them() {
        assert_eq!(
            launched(&["-p", "hello"], &["chrome"]),
            ["--chrome", "-p", "hello"]
        );
        assert_eq!(
            launched(&["--print", "hello"], &["skip-permissions"]),
            [
                "--dangerously-skip-permissions",
                SKIP_SETTINGS,
                "--print",
                "hello"
            ]
        );
    }

    #[test]
    fn options_not_meant_for_headless_runs_stay_out_of_them() {
        let catalog = [LaunchOption {
            id: "interactive-only",
            flags: &["--fancy"],
            env: &[("FANCY", "yes")],
            decided_by: &["--fancy"],
            settings: None,
            is_for_print_mode: false,
            is_for_app: true,
            is_risky: false,
            is_experimental: false,
        }];
        let enabled = strings(&["interactive-only"]);
        let headless = with_catalog(
            strings(&["-p", "hi"]),
            &enabled,
            Surface::CommandLine,
            &catalog,
        );
        assert_eq!(headless.args, ["-p", "hi"]);
        assert!(headless.env.is_empty());
        let interactive = with_catalog(strings(&["hi"]), &enabled, Surface::Elsewhere, &catalog);
        assert_eq!(interactive.args, ["--fancy", "hi"]);
        assert_eq!(interactive.env, variables(&[("FANCY", "yes")]));
        let decided = with_catalog(
            strings(&["--fancy=no"]),
            &enabled,
            Surface::Elsewhere,
            &catalog,
        );
        assert!(
            decided.env.is_empty(),
            "a flag that decides keeps out the whole option"
        );
    }

    #[test]
    fn code_mode_is_a_variable_for_interactive_sessions() {
        assert_eq!(environment(&[], &["code-mode"]), variables(&[CODE_MODE]));
        assert_eq!(
            launched(&["--resume", "abc"], &["code-mode"]),
            ["--resume", "abc"]
        );
        assert_eq!(
            environment(&["--chrome", "--resume", "abc"], &["chrome", "code-mode"]),
            variables(&[CODE_MODE])
        );
        // The chat's own settings stay as they are: nothing is merged into them.
        let chat = [
            "--plugin-dir",
            "/p",
            "--settings",
            r#"{"env":{"CM_RENDEZVOUS":"r"}}"#,
        ];
        let launch = with_options(strings(&chat), &strings(&["code-mode"]), Surface::Elsewhere);
        assert_eq!(launch.args, strings(&chat));
        assert_eq!(launch.env, variables(&[CODE_MODE]));
    }

    #[test]
    fn fullscreen_is_for_claude_in_a_terminal_on_this_computer() {
        assert_eq!(
            from_a_terminal(&["--resume", "abc"], &["fullscreen"]),
            Launch {
                args: strings(&["--resume", "abc"]),
                env: variables(&[FULLSCREEN]),
            }
        );
        assert_eq!(
            from_a_terminal(&[], &["code-mode", "fullscreen", "chrome"]),
            Launch {
                args: strings(&["--chrome"]),
                env: variables(&[CODE_MODE, FULLSCREEN]),
            },
            "in catalog order"
        );
        assert!(
            environment(&[], &["fullscreen"]).is_empty(),
            "not the app's tabs"
        );
        for args in [&["-p", "hi"][..], &["--version"], &["mcp", "list"]] {
            assert!(
                from_a_terminal(args, &["fullscreen"]).env.is_empty(),
                "{args:?}"
            );
        }
    }

    #[test]
    fn code_mode_stays_out_of_headless_runs_and_other_invocations() {
        let task = [
            "-p",
            "--output-format",
            "stream-json",
            "--permission-mode",
            "bypassPermissions",
        ];
        for args in [
            &task[..],
            &["--print", "hi"],
            &["--version"],
            &["mcp", "list"],
            &["doctor"],
        ] {
            let launch = with_options(
                strings(args),
                &strings(&["code-mode", "chrome"]),
                Surface::CommandLine,
            );
            assert!(launch.env.is_empty(), "{args:?}");
        }
        assert_eq!(
            launched(&task, &["code-mode", "chrome"])[0],
            "--chrome",
            "a delegated task still gets the options meant for it"
        );
    }

    #[test]
    fn delegated_tasks_keep_their_permission_mode_and_get_chrome() {
        let task = [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-mode",
            "bypassPermissions",
            "--model",
            "opus",
        ];
        let mut expected = strings(&["--chrome"]);
        expected.extend(strings(&task));
        assert_eq!(launched(&task, &["chrome", "skip-permissions"]), expected);
    }

    #[test]
    fn skipping_permissions_also_skips_the_cli_warning() {
        assert_eq!(
            launched(&[], &["skip-permissions"]),
            ["--dangerously-skip-permissions", SKIP_SETTINGS]
        );
    }

    #[test]
    fn options_come_in_catalog_order_whatever_the_stored_order() {
        assert_eq!(
            launched(&["fix it"], &["skip-permissions", "chrome"]),
            [
                "--chrome",
                "--dangerously-skip-permissions",
                SKIP_SETTINGS,
                "fix it"
            ]
        );
    }

    #[test]
    fn chrome_goes_with_any_permission_choice() {
        assert_eq!(
            launched(
                &["--dangerously-skip-permissions"],
                &["chrome", "skip-permissions"]
            ),
            ["--chrome", "--dangerously-skip-permissions"]
        );
        assert_eq!(
            launched(
                &["--permission-mode", "default"],
                &["chrome", "skip-permissions"]
            ),
            ["--chrome", "--permission-mode", "default"]
        );
    }

    #[test]
    fn settings_merge_into_the_ones_the_caller_passed() {
        // The chat passes its own settings, without a permission mode when it leaves the CLI's.
        let chat = [
            "--plugin-dir",
            "/tmp/plugin",
            "--settings",
            r#"{"env":{"CM_RENDEZVOUS":"abc"}}"#,
        ];
        let launched = launched(&chat, &["skip-permissions"]);
        assert_eq!(
            launched[..4],
            [
                "--dangerously-skip-permissions",
                "--plugin-dir",
                "/tmp/plugin",
                "--settings"
            ]
        );
        assert_eq!(launched.len(), 5, "no second --settings");
        let merged: Value = serde_json::from_str(&launched[4]).unwrap();
        assert_eq!(
            merged,
            serde_json::json!({
                "env": {"CM_RENDEZVOUS": "abc"},
                "skipDangerousModePermissionPrompt": true,
            })
        );
    }

    #[test]
    fn keys_the_caller_set_win_and_the_equals_form_is_kept() {
        let launched = launched(
            &[r#"--settings={"skipDangerousModePermissionPrompt":false}"#],
            &["skip-permissions"],
        );
        assert_eq!(
            launched,
            [
                "--dangerously-skip-permissions",
                r#"--settings={"skipDangerousModePermissionPrompt":false}"#
            ]
        );
    }

    #[test]
    fn the_last_settings_is_the_one_merged() {
        let launched = launched(
            &["--settings", r#"{"a":1}"#, "--settings", r#"{"b":2}"#],
            &["skip-permissions"],
        );
        assert_eq!(launched[2], r#"{"a":1}"#);
        let merged: Value = serde_json::from_str(&launched[4]).unwrap();
        assert_eq!(
            merged,
            serde_json::json!({"b": 2, "skipDangerousModePermissionPrompt": true})
        );
    }

    #[test]
    fn a_settings_file_stays_and_gets_nothing_merged() {
        assert_eq!(
            launched(
                &["--settings", "/home/me/settings.json"],
                &["skip-permissions"]
            ),
            [
                "--dangerously-skip-permissions",
                "--settings",
                "/home/me/settings.json"
            ]
        );
        assert_eq!(
            launched(&["--settings"], &["skip-permissions"]),
            ["--dangerously-skip-permissions", "--settings"]
        );
    }

    #[test]
    fn settings_after_the_end_of_options_are_not_touched() {
        assert_eq!(
            launched(&["--", "--settings", "{}"], &["skip-permissions"]),
            [
                "--dangerously-skip-permissions",
                SKIP_SETTINGS,
                "--",
                "--settings",
                "{}"
            ]
        );
    }

    #[test]
    fn invocations_are_told_apart() {
        assert_eq!(
            invocation(&strings(&[])),
            Invocation::Session { is_print: false }
        );
        assert_eq!(
            invocation(&strings(&["--print=", "x"])),
            Invocation::Session { is_print: true }
        );
        assert_eq!(
            invocation(&strings(&["--model", "opus", "explain"])),
            Invocation::Session { is_print: false }
        );
        assert_eq!(invocation(&strings(&["auth", "status"])), Invocation::Other);
    }

    fn object(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(object) => object,
            other => panic!("not an object: {other}"),
        }
    }

    #[test]
    fn settings_of_ours_join_the_ones_claude_code_reads() {
        let ours = object(serde_json::json!({
            "env": {"A": "1"},
            "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "ours"}]}]},
        }));
        let chat = with_settings(
            strings(&[
                "--settings",
                r#"{"env":{"CM_RENDEZVOUS":"/r.json"}}"#,
                "--resume",
                "s",
            ]),
            &ours,
        );
        assert_eq!(chat.len(), 4);
        let merged: Value = serde_json::from_str(&chat[1]).unwrap();
        assert_eq!(
            merged,
            serde_json::json!({
                "env": {"CM_RENDEZVOUS": "/r.json", "A": "1"},
                "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "ours"}]}]},
            })
        );
        let alone = with_settings(strings(&["-c"]), &ours);
        assert_eq!(alone.len(), 2);
        let settings: Value =
            serde_json::from_str(alone[0].strip_prefix("--settings=").unwrap()).unwrap();
        assert_eq!(settings, Value::Object(ours.clone()));
        assert_eq!(alone[1], "-c");
        assert_eq!(with_settings(strings(&["-c"]), &Map::new()), ["-c"]);
    }

    #[test]
    fn hooks_and_values_the_session_sets_stay_beside_ours() {
        let ours = object(serde_json::json!({
            "env": {"A": "ours"},
            "hooks": {"Stop": ["ours"], "SessionStart": ["ours"]},
        }));
        let launched = with_settings(
            strings(&[r#"--settings={"env":{"A":"theirs"},"hooks":{"Stop":["theirs","ours"]}}"#]),
            &ours,
        );
        let merged: Value =
            serde_json::from_str(launched[0].strip_prefix("--settings=").unwrap()).unwrap();
        assert_eq!(
            merged,
            serde_json::json!({
                "env": {"A": "theirs"},
                "hooks": {"Stop": ["theirs", "ours"], "SessionStart": ["ours"]},
            })
        );
        // Neither a file nor what follows `--` is anyone's to change.
        let file = strings(&["--settings", "/home/me/settings.json"]);
        assert_eq!(with_settings(file.clone(), &ours), file);
        let after = with_settings(strings(&["--", "--settings", "{}"]), &ours);
        assert_eq!(after.len(), 4);
        assert!(after[0].starts_with("--settings={"), "{after:?}");
    }

    #[test]
    fn only_sessions_are_sessions() {
        assert!(is_session(&strings(&[])));
        assert!(is_session(&strings(&["--resume", "s"])));
        assert!(is_session(&strings(&["-p", "explain"])));
        assert!(is_session(&strings(&["--settings", "{\"a\":1}", "-c"])));
        assert!(!is_session(&strings(&["--version"])));
        assert!(!is_session(&strings(&["mcp", "list"])));
        assert!(!is_session(&strings(&["-p", "doctor"])));
    }
}
