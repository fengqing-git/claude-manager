//! The ids of the Claude Code launch options an account turned on. Which ids exist, and what
//! each adds to `claude`, is the daemon's catalog; this only keeps a stored list well formed.

/// More than any catalog will hold; a list past it was not written by Claude Manager.
pub const MAX_LAUNCH_OPTIONS: usize = 32;
/// What a new account starts with: Claude Code's fullscreen interface for `claudeN` in a
/// terminal. Accounts from before it got the same by a migration.
pub const NEW_ACCOUNT_LAUNCH_OPTIONS: &[&str] = &["fullscreen"];
const MAX_ID_LENGTH: usize = 48;

/// An id such as `chrome` or `skip-permissions`: lowercase ASCII words joined by `-`.
pub fn is_launch_option_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ID_LENGTH
        && !text.starts_with('-')
        && !text.ends_with('-')
        && !text.contains("--")
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Sorted, without duplicates or malformed ids, and at most [`MAX_LAUNCH_OPTIONS`] of them.
/// Ids this build does not know stay: a newer version may have written them.
pub fn tidy_launch_options(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut ids: Vec<String> = ids
        .into_iter()
        .filter(|id| is_launch_option_id(id))
        .collect();
    ids.sort();
    ids.dedup();
    ids.truncate(MAX_LAUNCH_OPTIONS);
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_lowercase_words_joined_by_single_hyphens() {
        for id in ["chrome", "skip-permissions", "a1", "x-2-y"] {
            assert!(is_launch_option_id(id), "{id}");
        }
        for id in [
            "",
            "Chrome",
            "--chrome",
            "-chrome",
            "chrome-",
            "skip--permissions",
            "skip_permissions",
            "chrome=on",
            "ünicode",
            &"a".repeat(49),
        ] {
            assert!(!is_launch_option_id(id), "{id:?}");
        }
    }

    #[test]
    fn tidying_sorts_drops_duplicates_and_junk_but_keeps_unknown_ids() {
        let tidy = tidy_launch_options(
            [
                "skip-permissions",
                "chrome",
                "BAD",
                "chrome",
                "from-a-newer-version",
            ]
            .map(String::from),
        );
        assert_eq!(tidy, ["chrome", "from-a-newer-version", "skip-permissions"]);
    }

    #[test]
    fn new_accounts_start_with_a_tidy_list() {
        let defaults = NEW_ACCOUNT_LAUNCH_OPTIONS.iter().map(|id| (*id).to_owned());
        assert_eq!(
            tidy_launch_options(defaults),
            NEW_ACCOUNT_LAUNCH_OPTIONS,
            "well formed, sorted and unique"
        );
    }

    #[test]
    fn tidying_caps_the_list() {
        let many = (0..100).map(|index| format!("option-{index:03}"));
        assert_eq!(tidy_launch_options(many).len(), MAX_LAUNCH_OPTIONS);
    }
}
