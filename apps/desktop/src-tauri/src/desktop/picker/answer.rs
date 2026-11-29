//! The person's answer in the picker, turned into what Linux opens: Linux paths. A folder of
//! this computer the account cannot see yet is shared first, only when the page asked for it
//! (`share`, its "share and choose" button); a folder inside or around other shared folders
//! comes back as the daemon's error, for the page to ask about.

use std::path::PathBuf;

use cm_desktop_wire::{MAX_CHOSEN_FOLDERS, is_absolute_clean};
use cm_model::InstanceId;
use cm_proto::method::FolderAdd;
use cm_proto::{AddFolder, ApiError, ErrorCode};
use serde::Deserialize;

use super::{resolve_folder, shown};
use crate::desktop::files::Shares;
use crate::link::DaemonLink;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Answer {
    Cancel,
    /// Folders of this computer, the account's shared folders among them.
    Host {
        paths: Vec<String>,
        share: bool,
        #[serde(default)]
        replace: bool,
    },
    /// Linux's own folders, as Linux named them.
    Linux {
        paths: Vec<String>,
    },
}

/// What to tell Linux; none when the person cancelled.
pub(super) async fn resolve(
    link: &DaemonLink,
    instance: InstanceId,
    answer: Answer,
) -> Result<Vec<String>, ApiError> {
    match answer {
        Answer::Cancel => Ok(Vec::new()),
        Answer::Linux { paths } => linux_folders(paths),
        Answer::Host {
            paths,
            share,
            replace,
        } => host_folders(link, instance, paths, share, replace).await,
    }
}

fn linux_folders(paths: Vec<String>) -> Result<Vec<String>, ApiError> {
    check_count(paths.len())?;
    if !paths
        .iter()
        .all(|path| path == "/" || is_absolute_clean(path))
    {
        return Err(ApiError::invalid_request(
            "a Linux folder must be an absolute path",
        ));
    }
    Ok(deduplicated(paths))
}

async fn host_folders(
    link: &DaemonLink,
    instance: InstanceId,
    paths: Vec<String>,
    share: bool,
    replace: bool,
) -> Result<Vec<String>, ApiError> {
    check_count(paths.len())?;
    let resolved: Vec<PathBuf> = tokio::task::spawn_blocking(move || {
        paths
            .iter()
            .map(|path| resolve_folder(path))
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(|_| ApiError::internal("the folders could not be checked"))??;
    let shares = Shares::of(link, instance).await;
    for folder in resolved.iter().filter(|folder| !shares.contains(folder)) {
        if !share {
            return Err(ApiError::new(
                ErrorCode::FolderNotShared,
                "the folder is not shared with this account",
            ));
        }
        let params = AddFolder {
            path: shown(folder),
            instances: vec![instance.to_string()],
            replace,
        };
        link.call_typed::<FolderAdd>(params).await?;
        tracing::info!(%instance, "shared a folder chosen for Claude Desktop");
    }
    let linux = resolved
        .iter()
        .map(|folder| {
            cm_model::guest_path(folder)
                .filter(|path| is_absolute_clean(path))
                .ok_or_else(|| {
                    ApiError::new(ErrorCode::FolderForbidden, "Linux cannot see this folder")
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(deduplicated(linux))
}

fn check_count(count: usize) -> Result<(), ApiError> {
    if count == 0 || count > MAX_CHOSEN_FOLDERS {
        return Err(ApiError::invalid_request(format!(
            "choose between 1 and {MAX_CHOSEN_FOLDERS} folders"
        )));
    }
    Ok(())
}

fn deduplicated(paths: Vec<String>) -> Vec<String> {
    let mut seen = Vec::with_capacity(paths.len());
    for path in paths {
        if !seen.contains(&path) {
            seen.push(path);
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_three_kinds_of_answer() {
        let read = |json: serde_json::Value| serde_json::from_value::<Answer>(json);
        assert_eq!(
            read(serde_json::json!({"kind": "cancel"})).unwrap(),
            Answer::Cancel
        );
        assert_eq!(
            read(serde_json::json!({"kind": "host", "paths": ["/a"], "share": true})).unwrap(),
            Answer::Host {
                paths: vec!["/a".into()],
                share: true,
                replace: false
            }
        );
        assert_eq!(
            read(serde_json::json!({"kind": "linux", "paths": ["/home/ann"]})).unwrap(),
            Answer::Linux {
                paths: vec!["/home/ann".into()]
            }
        );
        assert!(read(serde_json::json!({"kind": "host", "paths": ["/a"]})).is_err());
        assert!(read(serde_json::json!({"kind": "other"})).is_err());
        assert!(read(serde_json::json!({"kind": "linux", "paths": [], "extra": 1})).is_err());
    }

    #[test]
    fn linux_answers_are_clean_absolute_paths() {
        assert_eq!(
            linux_folders(vec!["/home/ann/a".into(), "/home/ann/a".into()]).unwrap(),
            ["/home/ann/a"]
        );
        assert!(linux_folders(vec!["/home/ann/../root".into()]).is_err());
        assert!(linux_folders(vec!["relative".into()]).is_err());
        assert!(linux_folders(Vec::new()).is_err());
        assert!(linux_folders(vec!["/a".into(); MAX_CHOSEN_FOLDERS + 1]).is_err());
    }
}
