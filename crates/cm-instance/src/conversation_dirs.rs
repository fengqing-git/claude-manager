//! The folders of this computer that `~/.claude/projects` in Linux is made of. They come from
//! the daemon, not the user, so only the basic checks apply, and they are created on first use.
//! This computer's library is one folder for every account, and is looked at for all of them at
//! once (`folder_looks`).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use cm_platform::PathsError;
use tokio::time::Instant;

use crate::folder_looks::{Looks, Waiting};
use crate::project_path::{self, Rejection};

/// The canonical path of each, once it is there and can be used.
static DIRS: LazyLock<Looks<ConversationDir, PathBuf>> = LazyLock::new(|| Looks::new(look));

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ConversationDir {
    /// Claude Manager's own, kept private to the user.
    Own(PathBuf),
    /// This computer's Claude Code `projects` folder. It is Claude Code's: created when it is
    /// missing, and otherwise left as it is.
    Library(PathBuf),
}

impl ConversationDir {
    fn path(&self) -> &Path {
        match self {
            Self::Own(path) | Self::Library(path) => path,
        }
    }

    /// Which half of a conversation view it is, for texts that must not say where it is.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Own(_) => "the account's own conversation folder",
            Self::Library(_) => "this computer's conversation folder",
        }
    }

    /// Has it looked at, and created if needed.
    pub(crate) fn begin(&self) -> Waiting<PathBuf> {
        DIRS.begin(self.clone())
    }

    /// Whether it can be used, known by `deadline`. The answer is left for the update of the
    /// shares that follows.
    pub(crate) async fn is_usable(&self, deadline: Instant) -> bool {
        DIRS.peek(self.clone(), deadline, |_: &PathBuf| true).await
    }
}

fn look(dir: &ConversationDir) -> Result<PathBuf, Rejection> {
    #[cfg(feature = "test-util")]
    crate::testing::before_look(dir.path());
    create(dir).map_err(|error| Rejection::Unavailable(without_path(error)))?;
    project_path::canonical_dir(dir.path())
}

fn create(dir: &ConversationDir) -> Result<(), PathsError> {
    match dir {
        ConversationDir::Own(path) if cfg!(windows) => cm_platform::create_private_dir(path),
        ConversationDir::Own(path) | ConversationDir::Library(path) => {
            cm_platform::create_private_dir_if_missing(path)
        }
    }
}

/// What the system said; the folder's path would name the person.
fn without_path(error: PathsError) -> io::Error {
    match error {
        PathsError::Create { source, .. } => source,
        other => io::Error::other(other),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use super::*;
    use crate::error::chain;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    #[tokio::test]
    async fn folders_are_created_private_and_existing_ones_left_as_they_are() {
        let (_scratch, root) = crate::project_path::tests::scratch_dir("conversation-dirs-");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let library = ConversationDir::Library(root.join("home/.claude/projects"));
        assert_eq!(library.begin().until(soon()).await.unwrap(), library.path());
        assert_eq!(mode(library.path()), 0o700);

        let shared = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(library.path(), shared).unwrap();
        assert!(library.is_usable(soon()).await);
        assert_eq!(mode(library.path()), 0o755);
    }

    #[tokio::test]
    async fn a_folder_that_cannot_be_used_is_not_named() {
        let (_scratch, root) = crate::project_path::tests::scratch_dir("conversation-dirs-");
        let file = root.join("secret-name");
        std::fs::write(&file, "").unwrap();
        for dir in [
            ConversationDir::Own(file.clone()),
            ConversationDir::Library(file.join("below")),
        ] {
            let reason = dir.begin().until(soon()).await.unwrap_err();
            assert!(matches!(reason, Rejection::Unavailable(_)), "{reason:?}");
            assert!(!chain(&reason).contains("secret-name"), "{reason:?}");
            assert!(!dir.is_usable(soon()).await);
        }
    }
}
