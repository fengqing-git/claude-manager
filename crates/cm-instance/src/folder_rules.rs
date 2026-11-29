//! What may be shared for a Mac account: the policy part of the folder checks,
//! applied to canonical paths without touching the disk. Any folder may be shared except
//! Claude Manager's own folders and what is inside them, and folders that would cover Linux's
//! own once bound at their Mac path.

use std::path::{Path, PathBuf};

use crate::project_path::Rejection;

/// What may be shared for one Mac account.
#[derive(Debug, Clone, Default)]
pub(crate) struct FolderRules {
    /// Claude Manager's own folders, canonical where they exist.
    protected: Vec<PathBuf>,
}

impl FolderRules {
    /// `protected` comes from the daemon: its data and log folders and the folder holding the
    /// `claudeN` commands.
    pub(crate) fn new(protected: &[PathBuf]) -> Self {
        let protected = protected
            .iter()
            .filter(|path| path.is_absolute())
            .map(|path| std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
            .collect();
        Self { protected }
    }

    /// The folders Linux must never see, also inside a shared folder.
    pub(crate) fn protected(&self) -> &[PathBuf] {
        &self.protected
    }

    /// Policy on an already canonical path; touches nothing on disk.
    pub(crate) fn check(&self, canonical: &Path) -> Result<(), Rejection> {
        let is_protected = self
            .protected
            .iter()
            .any(|protected| is_at_or_inside_ignoring_case(canonical, protected));
        if is_protected {
            return Err(Rejection::Protected);
        }
        let text = canonical.to_str().ok_or(Rejection::NotUtf8)?;
        if let Some(linux) = cm_model::covered_linux_path(text) {
            return Err(Rejection::CoversLinux(linux.to_owned()));
        }
        Ok(())
    }
}

/// Whether `path` is `folder` or lies inside it; Mac volumes ignore case.
fn is_at_or_inside_ignoring_case(path: &Path, folder: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = "/Users/me/Library/Application Support/dev.zoe.claude-manager";

    fn rules() -> FolderRules {
        FolderRules {
            protected: vec![PathBuf::from(DATA), PathBuf::from("/Users/me/.local/bin")],
        }
    }

    #[test]
    fn accepts_any_folder_outside_claude_managers_own() {
        let rules = rules();
        for path in [
            "/Users/me",
            "/Users",
            "/Users/me/Developer/app",
            "/Users/me/my project/中文",
            "/Users/me/Library",
            "/Users/me/Library/Application Support",
            "/Users/me/.ssh",
            "/Users/me/.aws",
            "/Users/me/.config/gh",
            "/Users/me/.claude",
            "/Users/me/.local",
            "/Users/me/.cargo/bin",
            "/Users/Shared/data",
            "/Applications",
            "/opt/homebrew",
            "/Library",
            "/System/Library",
            "/private/tmp/x",
            "/Volumes",
            "/Volumes/Work",
        ] {
            assert!(rules.check(Path::new(path)).is_ok(), "{path}");
        }
    }

    #[test]
    fn refuses_claude_managers_own_folders_in_any_letter_case() {
        let rules = rules();
        for path in [
            DATA,
            "/Users/me/Library/Application Support/dev.zoe.claude-manager/instances",
            "/users/ME/library/application support/DEV.ZOE.CLAUDE-MANAGER",
            "/Users/me/.local/bin",
            "/Users/me/.LOCAL/BIN/tools",
        ] {
            assert!(
                matches!(rules.check(Path::new(path)), Err(Rejection::Protected)),
                "{path}"
            );
        }
    }

    #[test]
    fn refuses_folders_that_would_cover_linuxs_own() {
        let rules = rules();
        for (path, linux) in [
            ("/", "/"),
            ("/usr/local/src", "/usr"),
            ("/bin", "/bin"),
            ("/dev", "/dev"),
            ("/mnt", "/mnt/cm"),
        ] {
            assert!(
                matches!(rules.check(Path::new(path)), Err(Rejection::CoversLinux(found)) if found == linux),
                "{path}"
            );
        }
    }

    #[test]
    fn resolves_the_protected_folders() {
        let directory = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(directory.path())
            .unwrap()
            .join("Data");
        std::fs::create_dir(&real).unwrap();
        let link = real.with_file_name("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let rules = FolderRules::new(&[link, PathBuf::from("relative")]);
        assert_eq!(rules.protected(), std::slice::from_ref(&real));
        assert!(matches!(
            rules.check(&real.join("x")),
            Err(Rejection::Protected)
        ));
    }
}
