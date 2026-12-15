//! Where a tool's folders come from and how its answers write paths: this computer's own paths
//! for `cm plugins mcp`, Linux paths for a conversation in an account, which reaches only the
//! folders that account shares with the computer.

use std::path::{Component, Path, PathBuf};

use cm_model::InstanceId;

use super::Failure;
use crate::mcp::is_within;

/// Who called a tool, for the paths it takes and gives.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Origin<'a> {
    /// Claude Code on this computer, through `cm plugins mcp`.
    Computer,
    /// Claude in a conversation of `account`, working in `cwd` (a Linux path); `shared` are the
    /// folders the account shares, as this computer's paths.
    Conversation {
        account: InstanceId,
        cwd: Option<&'a str>,
        shared: &'a [PathBuf],
    },
}

impl Origin<'_> {
    /// The account a conversation belongs to.
    pub(crate) fn account(&self) -> Option<InstanceId> {
        match self {
            Self::Computer => None,
            Self::Conversation { account, .. } => Some(*account),
        }
    }

    /// The folder on this computer that `given` names, as the caller may name it.
    pub(crate) async fn folder(&self, given: &str) -> Result<PathBuf, Failure> {
        self.path(given, "folder").await
    }

    /// The file on this computer that `given` names, as the caller may name it.
    pub(crate) async fn file(&self, given: &str) -> Result<PathBuf, Failure> {
        self.path(given, "file").await
    }

    async fn path(&self, given: &str, field: &'static str) -> Result<PathBuf, Failure> {
        let given = given.trim();
        match self {
            // Developer mode checks the path itself, as for the settings page.
            Self::Computer => Ok(PathBuf::from(given)),
            Self::Conversation { cwd, shared, .. } => in_shared(given, *cwd, shared, field).await,
        }
    }

    /// `path`, a path on this computer, as the caller writes it.
    pub(crate) fn show(&self, path: &str) -> String {
        match self {
            Self::Computer => path.to_owned(),
            Self::Conversation { .. } => {
                cm_model::guest_path(Path::new(path)).unwrap_or_else(|| path.to_owned())
            }
        }
    }
}

/// What a Linux path names on this computer, when it is inside one of the account's shared
/// folders.
async fn in_shared(
    given: &str,
    cwd: Option<&str>,
    shared: &[PathBuf],
    field: &'static str,
) -> Result<PathBuf, Failure> {
    let linux = absolute(given, cwd).ok_or_else(|| {
        Failure::new(
            "invalid_arguments",
            format!("The {field} must be a whole path in this Linux, such as /Users/name/code/my-plugin."),
        )
        .param("field", field)
    })?;
    let outside = || {
        let folders: Vec<String> = shared
            .iter()
            .filter_map(|folder| cm_model::guest_path(folder))
            .collect();
        Failure::new(
            "folder_not_shared",
            format!(
                "{linux} is not in a folder Claude Manager shares with this account, so the app \
                 can't read it. The {field} must be inside one of the shared folders: {}.",
                if folders.is_empty() {
                    "none yet (add one in Claude Manager)".to_owned()
                } else {
                    folders.join(", ")
                }
            ),
        )
        .param("field", field)
    };
    let host = cm_model::host_path(&linux).ok_or_else(outside)?;
    let Ok(found) = tokio::fs::canonicalize(&host).await else {
        return Err(Failure::new(
            "not_found",
            format!("{linux} does not exist, or the app can't read it."),
        )
        .param("field", field));
    };
    for folder in shared {
        let folder = tokio::fs::canonicalize(folder)
            .await
            .unwrap_or_else(|_| folder.clone());
        if is_within(&found, &folder) {
            return Ok(plain(found));
        }
    }
    Err(outside())
}

/// `given` as a whole Linux path without `.` or `..`, from `cwd` when it is relative.
fn absolute(given: &str, cwd: Option<&str>) -> Option<String> {
    let joined = if given.starts_with('/') {
        PathBuf::from(given)
    } else {
        Path::new(cwd.filter(|cwd| cwd.starts_with('/'))?).join(given)
    };
    let mut parts: Vec<String> = Vec::new();
    for part in joined.components() {
        match part {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::Normal(name) => parts.push(name.to_str()?.to_owned()),
            Component::Prefix(_) => return None,
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// Without Windows' `\\?\` before a drive letter, which nobody reads.
fn plain(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(rest);
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_folders_are_read_from_the_working_folder() {
        assert_eq!(
            absolute("plugin", Some("/Users/me/code")),
            Some("/Users/me/code/plugin".to_owned())
        );
        assert_eq!(
            absolute("./a/../b/", Some("/Users/me")),
            Some("/Users/me/b".to_owned())
        );
        assert_eq!(
            absolute("/Users/me/./x", None),
            Some("/Users/me/x".to_owned())
        );
        assert_eq!(absolute("plugin", None), None);
        assert_eq!(absolute("../../../..", Some("/Users")), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_conversation_reaches_only_shared_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let shared = root.join("shared");
        let plugin = shared.join("plugin");
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, shared.join("link")).unwrap();
        let folders = [shared.clone()];
        let origin = Origin::Conversation {
            account: InstanceId::generate(),
            cwd: Some(shared.to_str().unwrap()),
            shared: &folders,
        };
        assert_eq!(origin.folder("plugin").await.unwrap(), plugin);
        for refused in [elsewhere.to_str().unwrap(), "link", "/"] {
            let failure = origin.folder(refused).await.unwrap_err();
            assert_eq!(failure.code, "folder_not_shared", "{refused}");
        }
    }
}
