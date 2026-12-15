//! Shared folders. Which folders a plugin may share, and that the accounts it adds only read
//! them, the daemon checks where it shares them (`handlers::folders::Sharer`), on the path it
//! resolved; here what only the person decides is refused first, and `folders.check` answers
//! only about paths inside shared folders.

use cm_plugin_channel::ApiError;
use cm_proto::method::{FolderAdd, FolderCheck, FolderList, FolderSetReadOnly, Method};
use serde_json::Value;

use super::{Call, cut, refused};
use crate::handlers::folders::is_inside;

pub(super) async fn add(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if super::params::<FolderAdd>(&params)?.replace {
        return Err(refused(
            "only_the_person",
            Some("replace"),
            "only the person lets a folder replace the shared folders inside it",
        ));
    }
    call.daemon(params).await
}

pub(super) async fn set_read_only(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if !super::params::<FolderSetReadOnly>(&params)?.read_only {
        return Err(refused(
            "reads_only",
            Some("readOnly"),
            "only the person lets an account change a shared folder",
        ));
    }
    call.daemon(params).await
}

/// Only paths inside shared folders, spelled as the folders are: what lies elsewhere on the
/// disk is not a plugin's to learn. A suggestion outside the shared folders, as a link inside
/// one may lead to, is left out.
pub(super) async fn check(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let path = super::params::<FolderCheck>(&params)?.path;
    let shared: Vec<String> = call
        .ask::<FolderList>(&())
        .await?
        .into_iter()
        .map(|folder| folder.path)
        .collect();
    if !is_within(&path, &shared) {
        return Err(refused(
            "shared_only",
            Some("path"),
            "plugins ask only about paths inside shared folders",
        ));
    }
    let answer = call.daemon(params).await?;
    cut::<<FolderCheck as Method>::Output>(answer, |check| {
        if check
            .suggestion
            .as_deref()
            .is_some_and(|suggestion| !is_within(suggestion, &shared))
        {
            check.suggestion = None;
        }
    })
}

/// Whether `path` is one of `folders` or lies inside one, without `.` or `..` that could lead
/// it out again.
fn is_within(path: &str, folders: &[String]) -> bool {
    let is_plain = !path
        .split(['/', '\\'])
        .any(|name| name == "." || name == "..");
    is_plain
        && folders
            .iter()
            .any(|folder| path == folder || is_inside(path, folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `path` as this computer spells it.
    fn native(path: &str) -> String {
        if cfg!(windows) && path.starts_with('/') {
            format!("C:{}", path.replace('/', "\\"))
        } else {
            path.to_owned()
        }
    }

    #[test]
    fn paths_count_only_inside_shared_folders() {
        let shared = vec![native("/Users/alice/code")];
        assert!(is_within(&native("/Users/alice/code"), &shared));
        assert!(is_within(&native("/Users/alice/code/project/src"), &shared));
        for path in [
            "/Users/alice",
            "/Users/alice/codex",
            "/Users/alice/code/../.ssh",
            "/Users/alice/code/./project",
            "/Users/alice/code/project/..",
            "code/project",
            "",
        ] {
            assert!(!is_within(&native(path), &shared), "{path}");
        }
        assert!(!is_within(&native("/Users/alice/code"), &[]));
    }
}
