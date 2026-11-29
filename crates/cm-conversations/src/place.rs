//! Which project folder of an account's conversation list a conversation belongs to: the folder
//! it started in, as this computer names it when the folder is shared, and a worktree Claude
//! Code made at `<repository>/.claude/worktrees/<name>` belongs to its repository.

use crate::{Rules, is_windows_path, is_within};

/// Where a conversation is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The project folder: on this computer, or in Linux when `is_linux_only`.
    pub project: String,
    /// Where it started, named the same way.
    pub cwd: String,
    /// The worktree it started in, when it did.
    pub worktree: Option<String>,
    /// Outside every shared folder: only in the account's Linux.
    pub is_linux_only: bool,
}

impl Rules {
    /// Where a conversation that started in `cwd`, as Linux or this computer wrote it, is
    /// listed. A worktree belongs to its repository only when that is in the same shared
    /// folder (or both are only in Linux), so a project is never a folder the account lacks.
    pub fn place(&self, cwd: &str) -> Place {
        let (cwd, shared) = match self.host_place(cwd) {
            Some((host, folder)) => (host, Some(folder)),
            None => (cwd.to_owned(), None),
        };
        let is_reachable = |repository: &str| {
            shared.is_none_or(|folder| is_within(repository, &self.folders[folder].host_path, true))
        };
        let (project, worktree) = match split_worktree(&cwd, is_reachable) {
            Some((project, name)) => (project, Some(name)),
            None => (cwd.clone(), None),
        };
        Place {
            project,
            cwd,
            worktree,
            is_linux_only: shared.is_none(),
        }
    }

    /// `cwd` as this computer names it, when it is inside a shared folder: a Linux path is
    /// moved from the folder's Linux path to its path here, the innermost folder winning.
    pub fn host_path(&self, cwd: &str) -> Option<String> {
        self.host_place(cwd).map(|(path, _)| path)
    }

    /// [`Rules::host_path`] with the shared folder it is in.
    fn host_place(&self, cwd: &str) -> Option<(String, usize)> {
        let in_linux = self
            .folders
            .iter()
            .enumerate()
            .filter(|(_, folder)| is_within(cwd, &folder.guest_path, false))
            .max_by_key(|(_, folder)| folder.guest_path.len());
        if let Some((index, folder)) = in_linux {
            let rest = &cwd[folder.guest_path.trim_end_matches('/').len()..];
            let host = if rest.is_empty() {
                folder.host_path.clone()
            } else if is_windows_path(&folder.host_path) {
                let base = folder.host_path.trim_end_matches('\\');
                format!("{base}{}", rest.replace('/', "\\"))
            } else {
                format!("{}{rest}", folder.host_path.trim_end_matches('/'))
            };
            return Some((host, index));
        }
        self.folders
            .iter()
            .enumerate()
            .filter(|(_, folder)| is_within(cwd, &folder.host_path, true))
            .max_by_key(|(_, folder)| folder.host_path.len())
            .map(|(index, _)| (cwd.to_owned(), index))
    }
}

/// `<repository>/.claude/worktrees/<name>[/…]` as the repository and the worktree's name: the
/// outermost such part whose repository `is_accepted`; either separator counts.
fn split_worktree(cwd: &str, is_accepted: impl Fn(&str) -> bool) -> Option<(String, String)> {
    let is_separator = |character: char| character == '/' || character == '\\';
    for (at, character) in cwd.char_indices() {
        if !is_separator(character) {
            continue;
        }
        let Some(rest) = cwd[at + 1..].strip_prefix(".claude") else {
            continue;
        };
        let Some(rest) = rest
            .strip_prefix(is_separator)
            .and_then(|rest| rest.strip_prefix("worktrees"))
            .and_then(|rest| rest.strip_prefix(is_separator))
        else {
            continue;
        };
        let name = rest.split(is_separator).next().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let repository = &cwd[..at];
        // The root itself, as `/` or `C:\`.
        let repository = if repository.is_empty() || repository.ends_with(':') {
            &cwd[..=at]
        } else {
            repository
        };
        if is_accepted(repository) {
            return Some((repository.to_owned(), name.to_owned()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Folder;

    fn place(rules: &Rules, cwd: &str) -> (String, String, Option<String>, bool) {
        let place = rules.place(cwd);
        (
            place.project,
            place.cwd,
            place.worktree,
            place.is_linux_only,
        )
    }

    fn owned(
        project: &str,
        cwd: &str,
        worktree: Option<&str>,
        is_linux_only: bool,
    ) -> (String, String, Option<String>, bool) {
        (
            project.into(),
            cwd.into(),
            worktree.map(str::to_owned),
            is_linux_only,
        )
    }

    #[test]
    fn a_mac_folder_is_the_same_in_linux() {
        let rules = Rules::new(vec![Folder::new("/Users/me/app", "/Users/me/app")]);
        assert_eq!(
            place(&rules, "/Users/me/app/src"),
            owned("/Users/me/app/src", "/Users/me/app/src", None, false)
        );
        assert_eq!(
            place(&rules, "/Users/me/app/.claude/worktrees/fix-login/src"),
            owned(
                "/Users/me/app",
                "/Users/me/app/.claude/worktrees/fix-login/src",
                Some("fix-login"),
                false
            )
        );
        assert_eq!(
            place(&rules, "/home/zoe/scratch/.claude/worktrees/try"),
            owned(
                "/home/zoe/scratch",
                "/home/zoe/scratch/.claude/worktrees/try",
                Some("try"),
                true
            )
        );
        assert_eq!(
            place(&rules, "/Users/me/app-old"),
            owned("/Users/me/app-old", "/Users/me/app-old", None, true),
            "a sibling with a longer name is not inside"
        );
    }

    #[test]
    fn a_windows_folder_is_moved_from_its_linux_path() {
        let rules = Rules::new(vec![
            Folder::new("/mnt/cm-host/c/Users/me/app", r"C:\Users\me\app"),
            Folder::new("/mnt/cm-host/d", r"D:\"),
        ]);
        assert_eq!(
            place(
                &rules,
                "/mnt/cm-host/c/Users/me/app/.claude/worktrees/fix-x/src"
            ),
            owned(
                r"C:\Users\me\app",
                r"C:\Users\me\app\.claude\worktrees\fix-x\src",
                Some("fix-x"),
                false
            )
        );
        assert_eq!(
            place(&rules, "/mnt/cm-host/c/Users/me/app"),
            owned(r"C:\Users\me\app", r"C:\Users\me\app", None, false)
        );
        assert_eq!(
            place(&rules, r"c:\users\me\APP\docs"),
            owned(
                r"c:\users\me\APP\docs",
                r"c:\users\me\APP\docs",
                None,
                false
            ),
            "this computer's own spelling stays"
        );
        assert_eq!(
            place(&rules, "/mnt/cm-host/d/notes"),
            owned(r"D:\notes", r"D:\notes", None, false)
        );
        assert_eq!(
            place(&rules, "/mnt/cm-host/d"),
            owned(r"D:\", r"D:\", None, false)
        );
    }

    fn any(_: &str) -> bool {
        true
    }

    #[test]
    fn a_worktree_belongs_to_a_repository_only_in_the_same_shared_folder() {
        // The shared folder is itself inside some other repository's worktree.
        let shared = "/Users/me/repo/.claude/worktrees/wt/app";
        let rules = Rules::new(vec![Folder::new(shared, shared)]);
        assert_eq!(
            place(&rules, shared),
            owned(shared, shared, None, false),
            "not the outer repository, which the account lacks"
        );
        let inner = format!("{shared}/.claude/worktrees/fix");
        assert_eq!(
            place(&rules, &inner),
            owned(shared, &inner, Some("fix"), false)
        );
        // A worktree shared on its own is its own project.
        let alone = "/Users/me/other/.claude/worktrees/x";
        let rules = Rules::new(vec![Folder::new(alone, alone)]);
        assert_eq!(place(&rules, alone), owned(alone, alone, None, false));
    }

    #[test]
    fn only_a_named_worktree_folder_counts() {
        assert_eq!(split_worktree("/a/.claude/worktrees/", any), None);
        assert_eq!(split_worktree("/a/.claude/worktreesx/b", any), None);
        assert_eq!(split_worktree("/a/claude/worktrees/b", any), None);
        assert_eq!(
            split_worktree("/.claude/worktrees/b", any),
            Some(("/".into(), "b".into()))
        );
        assert_eq!(
            split_worktree(r"C:\.claude\worktrees\b", any),
            Some((r"C:\".into(), "b".into()))
        );
        assert_eq!(
            split_worktree("/r/.claude/worktrees/a/.claude/worktrees/b", any),
            Some(("/r".into(), "a".into())),
            "the outermost repository"
        );
    }
}
