//! Claude Code launch options: flags and environment variables an account adds to every new
//! `claude` session, such as `--chrome`. The catalog says which exist, `arguments` how a
//! session gets them.

mod arguments;
mod catalog;

use cm_proto::{ApiError, ClaudeLaunchOption, ClaudeLaunchVariable};

pub(crate) use arguments::{Surface, is_restricted, is_session, with_options, with_settings};

/// The catalog as clients see it (`claude.launchOptions`).
pub(crate) fn catalog() -> Vec<ClaudeLaunchOption> {
    catalog::OPTIONS
        .iter()
        .map(|option| ClaudeLaunchOption {
            id: option.id.to_owned(),
            flags: option.flags.iter().map(|flag| (*flag).to_owned()).collect(),
            env: option
                .env
                .iter()
                .map(|(name, value)| ClaudeLaunchVariable {
                    name: (*name).to_owned(),
                    value: (*value).to_owned(),
                })
                .collect(),
            decided_by: option
                .decided_by
                .iter()
                .map(|flag| (*flag).to_owned())
                .collect(),
            is_for_print_mode: option.is_for_print_mode,
            is_for_app: option.is_for_app,
            is_risky: option.is_risky,
            is_experimental: option.is_experimental,
        })
        .collect()
}

/// The set an account asked for, tidied. Each id must be in the catalog, or already be the
/// account's: one a newer version turned on may stay without this build knowing it.
pub(crate) fn chosen(requested: Vec<String>, current: &[String]) -> Result<Vec<String>, ApiError> {
    if requested.len() > cm_model::MAX_LAUNCH_OPTIONS {
        return Err(ApiError::invalid_request("too many launch options"));
    }
    if let Some(unknown) = requested
        .iter()
        .find(|id| catalog::find(id).is_none() && !current.contains(id))
    {
        let known: Vec<&str> = catalog::OPTIONS.iter().map(|option| option.id).collect();
        let shown: String = unknown.chars().take(48).collect();
        return Err(
            ApiError::invalid_request(format!("unknown launch option {shown:?}"))
                .with_param("option", &shown)
                .with_param("known", known.join(", ")),
        );
    }
    Ok(cm_model::tidy_launch_options(requested))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_catalog_lists_chrome_skipping_permissions_code_mode_and_fullscreen() {
        let catalog = catalog();
        let ids: Vec<&str> = catalog.iter().map(|option| option.id.as_str()).collect();
        assert_eq!(
            ids,
            ["chrome", "skip-permissions", "code-mode", "fullscreen"]
        );
        let chrome = &catalog[0];
        assert_eq!(chrome.flags, ["--chrome"]);
        assert!(chrome.env.is_empty());
        assert!(!chrome.is_risky && !chrome.is_experimental);
        let skip = &catalog[1];
        assert_eq!(skip.flags, ["--dangerously-skip-permissions"]);
        assert!(skip.is_risky);
        assert!(skip.decided_by.contains(&"--permission-mode".to_owned()));
        let code = &catalog[2];
        assert!(code.flags.is_empty() && code.decided_by.is_empty());
        assert_eq!(
            code.env,
            [ClaudeLaunchVariable {
                name: "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE".into(),
                value: "1".into(),
            }]
        );
        assert!(code.is_experimental && !code.is_risky && !code.is_for_print_mode);
        assert!(catalog[..3].iter().all(|option| option.is_for_app));
        let fullscreen = &catalog[3];
        assert!(fullscreen.flags.is_empty());
        assert_eq!(
            fullscreen.env,
            [ClaudeLaunchVariable {
                name: "CLAUDE_CODE_NO_FLICKER".into(),
                value: "1".into(),
            }]
        );
        assert!(!fullscreen.is_for_app && !fullscreen.is_for_print_mode);
        assert!(!fullscreen.is_risky && !fullscreen.is_experimental);
    }

    #[test]
    fn chosen_sets_are_tidied() {
        assert_eq!(
            chosen(strings(&["skip-permissions", "chrome", "chrome"]), &[]).unwrap(),
            ["chrome", "skip-permissions"]
        );
        assert_eq!(
            chosen(strings(&["skip-permissions", "code-mode"]), &[]).unwrap(),
            ["code-mode", "skip-permissions"]
        );
        assert!(
            chosen(Vec::new(), &strings(&["chrome"]))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn unknown_ids_are_refused_unless_the_account_already_has_them() {
        let refused = chosen(strings(&["chrome", "turbo"]), &[]).unwrap_err();
        assert_eq!(refused.param("option"), Some("turbo"));
        assert_eq!(
            refused.param("known"),
            Some("chrome, skip-permissions, code-mode, fullscreen")
        );
        let kept = strings(&["from-a-newer-version"]);
        assert_eq!(
            chosen(strings(&["from-a-newer-version", "chrome"]), &kept).unwrap(),
            ["chrome", "from-a-newer-version"]
        );
    }

    #[test]
    fn oversized_requests_are_refused() {
        let many: Vec<String> = (0..=cm_model::MAX_LAUNCH_OPTIONS)
            .map(|_| "chrome".to_owned())
            .collect();
        assert!(chosen(many, &[]).is_err());
    }
}
