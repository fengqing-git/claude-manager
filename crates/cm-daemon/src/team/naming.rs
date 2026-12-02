//! Task ids, and the branch and worktree each task gets.

const MAX_SLUG: usize = 32;
/// Where worktrees go, relative to the repository's top folder, as git inside Linux sees it.
pub(crate) const WORKTREES: &str = ".claude/worktrees";

/// The helper's name as it may appear in a branch: lowercase letters, digits and dashes;
/// `command` (`claude3`) when nothing of the name is left.
pub(crate) fn slug(name: &str, command: &str) -> String {
    let mut slug = String::new();
    for character in name.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        command.to_owned()
    } else {
        slug.to_owned()
    }
}

/// Who commits when git in the helper's Linux has no identity of its own: the account,
/// through the variables git reads before any setting. No git setting is changed.
pub(crate) fn git_identity(helper: &str, slug: &str) -> Vec<(String, String)> {
    let name = format!("{helper} (Claude Manager)");
    let email = format!("{slug}@claude-manager.invalid");
    ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"]
        .into_iter()
        .map(|variable| (variable.to_owned(), name.clone()))
        .chain(
            ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"]
                .into_iter()
                .map(|variable| (variable.to_owned(), email.clone())),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_branch_safe_slugs() {
        assert_eq!(slug("Lucky", "claude2"), "lucky");
        assert_eq!(slug("My Helper #2", "claude2"), "my-helper-2");
        assert_eq!(slug("--Edge--", "claude2"), "edge");
        assert_eq!(slug("小幫手", "claude3"), "claude3");
        assert_eq!(slug(&"a".repeat(80), "claude3").len(), 32);
    }

    #[test]
    fn who_commits_is_named_after_the_member() {
        assert_eq!(
            git_identity("Lucky", "lucky"),
            [
                (
                    "GIT_AUTHOR_NAME".to_owned(),
                    "Lucky (Claude Manager)".to_owned()
                ),
                (
                    "GIT_COMMITTER_NAME".to_owned(),
                    "Lucky (Claude Manager)".to_owned()
                ),
                (
                    "GIT_AUTHOR_EMAIL".to_owned(),
                    "lucky@claude-manager.invalid".to_owned()
                ),
                (
                    "GIT_COMMITTER_EMAIL".to_owned(),
                    "lucky@claude-manager.invalid".to_owned()
                ),
            ]
        );
    }
}
