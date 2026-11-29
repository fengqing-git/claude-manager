//! The launch options an account can turn on. Adding one is an entry here plus its words in
//! the app's locales; the rules for applying them are in `arguments.rs`.

pub(crate) struct LaunchOption {
    pub(crate) id: &'static str,
    /// Added in front of the session's own arguments.
    pub(crate) flags: &'static [&'static str],
    /// Set in the environment `claude` starts with; a variable the session sets itself wins.
    pub(crate) env: &'static [(&'static str, &'static str)],
    /// Any of these among the session's own arguments, alone or as `flag=value`, means the
    /// caller already chose: the option stays out.
    pub(crate) decided_by: &'static [&'static str],
    /// A JSON object merged into the session's `--settings`, keys it sets itself winning.
    pub(crate) settings: Option<&'static str>,
    /// Whether `claude -p` (headless, including delegated tasks) gets it too.
    pub(crate) is_for_print_mode: bool,
    /// Whether the app's own terminal and chat tabs get it too; `claudeN` and `cm claude` in
    /// a terminal on this computer always do.
    pub(crate) is_for_app: bool,
    /// Lets Claude do more without asking; the app confirms before turning it on.
    pub(crate) is_risky: bool,
    /// Claude Code calls the feature experimental: it may change or go away in any release.
    pub(crate) is_experimental: bool,
}

pub(crate) const OPTIONS: &[LaunchOption] = &[
    // Claude Code's own browser integration, through the Claude extension in the account's
    // browser. Headless runs get it too: an explicit `--chrome` works with `-p`, and a task
    // that is not near the browser just finds the extension unconnected.
    LaunchOption {
        id: "chrome",
        flags: &["--chrome"],
        env: &[],
        decided_by: &["--chrome", "--no-chrome"],
        settings: None,
        is_for_print_mode: true,
        is_for_app: true,
        is_risky: false,
        is_experimental: false,
    },
    // The CLI's own startup warning is the app's confirmation, given once when turned on. Any
    // explicit permission choice (the chat's per-tab mode, delegated tasks) stays in charge.
    LaunchOption {
        id: "skip-permissions",
        flags: &["--dangerously-skip-permissions"],
        env: &[],
        decided_by: &[
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "--permission-mode",
        ],
        settings: Some(r#"{"skipDangerousModePermissionPrompt":true}"#),
        is_for_print_mode: true,
        is_for_app: true,
        is_risky: true,
        is_experimental: false,
    },
    // Claude writes JavaScript that chains its tool calls (code.claude.com/docs/en/code-mode).
    // Interactive sessions only: Claude Code does not run it with `-p`. Claude Code checks the
    // rest itself (version, sign-in, model) and says at the top of the session when it starts
    // without it. The variable, not `--settings`: a chat tab's own `env` there would hide ours.
    LaunchOption {
        id: "code-mode",
        flags: &[],
        env: &[("CLAUDE_CODE_EXPERIMENTAL_CODE_MODE", "1")],
        decided_by: &[],
        settings: None,
        is_for_print_mode: false,
        is_for_app: true,
        is_risky: false,
        is_experimental: true,
    },
    // Claude Code's fullscreen interface (code.claude.com/docs/en/fullscreen): drawn on the
    // alternate screen like `vim`, so the shell's history and our own questions are out of
    // view while Claude runs and come back as they were when it ends. Only for `claudeN` and
    // `cm claude` in a terminal: the chat reads the terminal behind it, and a tab's own find
    // and selection would no longer see the conversation. Every account has it unless turned
    // off (`cm_model::NEW_ACCOUNT_LAUNCH_OPTIONS`, migration 0041). The `cm` command line
    // passes `CLAUDE_CODE_NO_FLICKER=0` itself where Claude Code would keep the classic one.
    LaunchOption {
        id: "fullscreen",
        flags: &[],
        env: &[("CLAUDE_CODE_NO_FLICKER", "1")],
        decided_by: &[],
        settings: None,
        is_for_print_mode: false,
        is_for_app: false,
        is_risky: false,
        is_experimental: false,
    },
];

pub(crate) fn find(id: &str) -> Option<&'static LaunchOption> {
    OPTIONS.iter().find(|option| option.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_well_formed() {
        let mut ids: Vec<&str> = OPTIONS.iter().map(|option| option.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), OPTIONS.len(), "ids are unique");
        for option in OPTIONS {
            assert!(cm_model::is_launch_option_id(option.id), "{}", option.id);
            assert!(
                !option.flags.is_empty() || !option.env.is_empty(),
                "{}: adds something",
                option.id
            );
            for (name, value) in option.env {
                assert!(
                    name.starts_with(|first: char| first.is_ascii_uppercase())
                        && name
                            .chars()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
                    "{name}"
                );
                assert!(!value.is_empty() && !value.contains('\0'), "{name}");
            }
            for flag in option.flags {
                assert!(flag.starts_with("--"), "{flag}");
                assert!(
                    option.decided_by.contains(flag),
                    "{}: its own flag counts as decided",
                    option.id
                );
            }
            if let Some(settings) = option.settings {
                let parsed: serde_json::Value = serde_json::from_str(settings).unwrap();
                assert!(parsed.is_object(), "{}", option.id);
            }
        }
    }

    #[test]
    fn new_accounts_start_with_options_from_the_catalog() {
        for id in cm_model::NEW_ACCOUNT_LAUNCH_OPTIONS {
            assert!(find(id).is_some(), "{id}");
        }
    }
}
