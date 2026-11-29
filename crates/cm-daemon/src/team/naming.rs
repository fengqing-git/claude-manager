//! Task ids, and the branch and worktree each task gets.

use std::path::{Path, PathBuf};

const ID_CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
const MAX_SLUG: usize = 32;
/// Where worktrees go, relative to the repository's top folder, as git inside Linux sees it.
pub(super) const WORKTREES: &str = ".claude/worktrees";
/// The same folder, one part at a time, for paths on this computer (`\\` on Windows).
const WORKTREE_FOLDERS: [&str; 2] = [".claude", "worktrees"];

/// A new id, `t` and four lowercase letters or digits, that `is_taken` does not know.
pub(super) fn job_id(is_taken: impl Fn(&str) -> bool) -> Option<String> {
    (0..64).find_map(|_| {
        let mut random = [0u8; 4];
        getrandom::fill(&mut random).ok()?;
        let id: String =
            std::iter::once('t')
                .chain(random.iter().map(|byte| {
                    char::from(ID_CHARACTERS[usize::from(*byte) % ID_CHARACTERS.len()])
                }))
                .collect();
        (!is_taken(&id)).then_some(id)
    })
}

pub(super) fn is_job_id(text: &str) -> bool {
    text.len() == 5
        && text.starts_with('t')
        && text[1..].bytes().all(|byte| ID_CHARACTERS.contains(&byte))
}

/// The helper's name as it may appear in a branch: lowercase letters, digits and dashes;
/// `command` (`claude3`) when nothing of the name is left.
pub(super) fn slug(name: &str, command: &str) -> String {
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

pub(super) fn branch(slug: &str, job: &str) -> String {
    format!("cm/{slug}/{job}")
}

/// The helper's slug back from a branch made by [`branch`].
pub(super) fn slug_of(branch: &str) -> Option<&str> {
    branch
        .strip_prefix("cm/")
        .and_then(|rest| rest.rsplit_once('/'))
        .map(|(slug, _)| slug)
}

/// Who commits when git in the helper's Linux has no identity of its own: the account,
/// through the variables git reads before any setting. No git setting is changed.
pub(super) fn git_identity(helper: &str, slug: &str) -> Vec<(String, String)> {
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

pub(super) fn worktree(repository: &Path, slug: &str, job: &str) -> PathBuf {
    let mut path = repository.to_owned();
    path.extend(WORKTREE_FOLDERS);
    path.push(format!("cm-{slug}-{job}"));
    path
}

/// The branch and worktree to try instead when the first ones are taken, for example by a
/// task that was cleared long ago: `t7k2a-2`, `t7k2a-3`, …
pub(super) fn alternative(job: &str, attempt: u32) -> String {
    format!("{job}-{attempt}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_t_and_four_lowercase_letters_or_digits() {
        let id = job_id(|_| false).unwrap();
        assert!(is_job_id(&id), "{id}");
        assert!(job_id(|_| true).is_none());
        assert!(!is_job_id("T7k2a"));
        assert!(!is_job_id("t7K2"));
        assert!(!is_job_id("t7k2/"));
        assert!(!is_job_id("t7k2"), "four characters follow the t");
        assert!(is_job_id("t7k2a"));
        assert!(!is_job_id("x7k2a"));
    }

    #[test]
    fn names_become_branch_safe_slugs() {
        assert_eq!(slug("Lucky", "claude2"), "lucky");
        assert_eq!(slug("My Helper #2", "claude2"), "my-helper-2");
        assert_eq!(slug("--Edge--", "claude2"), "edge");
        assert_eq!(slug("小幫手", "claude3"), "claude3");
        assert_eq!(slug(&"a".repeat(80), "claude3").len(), 32);
    }

    #[test]
    fn worktrees_are_built_one_folder_at_a_time() {
        let worktree = worktree(Path::new("/Users/me/repo"), "lucky", "t7k2a");
        let parts: Vec<_> = worktree
            .strip_prefix("/Users/me/repo")
            .unwrap()
            .iter()
            .map(|part| part.to_str().unwrap().to_owned())
            .collect();
        assert_eq!(parts, [".claude", "worktrees", "cm-lucky-t7k2a"]);
        assert!(parts.iter().all(|part| !part.contains(['/', '\\'])));
        assert_eq!(alternative("t7k2a", 2), "t7k2a-2");
        assert_eq!(slug_of("cm/my-helper/t7k2a-2"), Some("my-helper"));
        assert_eq!(slug_of("main"), None);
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

    /// Linux reaches a Windows repository's worktree under `/mnt/cm-host`.
    #[cfg(windows)]
    #[test]
    fn windows_worktrees_reach_linux() {
        let worktree = worktree(Path::new(r"C:\Users\me\repo"), "lucky", "t7k2a");
        assert_eq!(
            worktree.to_str().unwrap(),
            r"C:\Users\me\repo\.claude\worktrees\cm-lucky-t7k2a"
        );
        assert_eq!(
            cm_instance::guest_path(&worktree).as_deref(),
            Some("/mnt/cm-host/c/Users/me/repo/.claude/worktrees/cm-lucky-t7k2a")
        );
    }

    #[test]
    fn branch_and_worktree_follow_the_job() {
        assert_eq!(branch("lucky", "t7k2"), "cm/lucky/t7k2");
        assert_eq!(
            worktree(Path::new("/Users/me/repo"), "lucky", "t7k2"),
            Path::new("/Users/me/repo/.claude/worktrees/cm-lucky-t7k2")
        );
    }
}
