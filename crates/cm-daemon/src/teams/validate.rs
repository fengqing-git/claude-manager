//! Checks of what the person gives a project or its members, before anything is kept.

use std::path::{Path, PathBuf};

use cm_proto::{ApiError, MAX_ROLE_MONOGRAM_CHARS, MAX_TEAM_FOLDERS, TeamRoleAvatar};
use cm_store::FolderRecord;

use crate::mcp::is_within;

/// Longest model or effort name taken.
const MAX_MODEL_CHARS: usize = 128;

fn invalid(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid_request(message).with_param("field", field)
}

/// One line of 1–`most` characters without control characters, trimmed.
fn line(field: &str, text: &str, most: usize) -> Result<String, ApiError> {
    let text = text.trim();
    let count = text.chars().count();
    if count == 0 {
        return Err(invalid(field, format!("{field} is empty")).with_param("reason", "empty"));
    }
    if count > most {
        return Err(
            invalid(field, format!("{field} is longer than {most} characters"))
                .with_param("reason", "too_long")
                .with_param("limit", most),
        );
    }
    if text.chars().any(char::is_control) {
        return Err(invalid(field, format!("{field} has control characters"))
            .with_param("reason", "control"));
    }
    Ok(text.to_owned())
}

/// An icon, or a monogram of 1–2 characters; a picture only as the member already has it
/// (`crew.setMemberImage` gives a new one).
pub(crate) fn avatar(
    avatar: TeamRoleAvatar,
    current: Option<&TeamRoleAvatar>,
) -> Result<TeamRoleAvatar, ApiError> {
    match avatar {
        TeamRoleAvatar::Icon { .. } => Ok(avatar),
        TeamRoleAvatar::Text { text, color } => {
            let text = line("avatar", &text, MAX_ROLE_MONOGRAM_CHARS)?;
            if text.chars().any(char::is_whitespace) {
                return Err(invalid("avatar", "a monogram has no spaces"));
            }
            Ok(TeamRoleAvatar::Text { text, color })
        }
        TeamRoleAvatar::Image { version } => match current {
            Some(TeamRoleAvatar::Image { version: kept }) if *kept == version => {
                Ok(TeamRoleAvatar::Image { version })
            }
            _ => Err(
                invalid("avatar", "a member gets a picture with crew.setMemberImage")
                    .with_param("reason", "image_unchanged_only"),
            ),
        },
    }
}

/// A model or effort name: printable ASCII without spaces, begun with a letter or digit so that
/// no program ever reads it as an option; or none.
pub(crate) fn option_name(field: &str, value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let is_name = value.len() <= MAX_MODEL_CHARS
        && value.starts_with(|first: char| first.is_ascii_alphanumeric())
        && value.bytes().all(|byte| byte.is_ascii_graphic());
    if !is_name {
        return Err(invalid(
            field,
            format!("{field} is not a name Claude Manager can pass on"),
        ));
    }
    Ok(Some(value.to_owned()))
}

/// The project's folders, each resolved on this computer and inside a shared folder, in
/// the order given without repeats. Blocking.
pub(crate) fn folders(
    folders: Vec<String>,
    shared: &[FolderRecord],
) -> Result<Vec<String>, ApiError> {
    if folders.len() > MAX_TEAM_FOLDERS {
        return Err(invalid(
            "folders",
            format!("a project has at most {MAX_TEAM_FOLDERS} folders"),
        ));
    }
    let mut kept: Vec<String> = Vec::with_capacity(folders.len());
    for folder in folders {
        let resolved = folder_in_shared(&folder, shared)?;
        let text = resolved.display().to_string();
        if !kept.contains(&text) {
            kept.push(text);
        }
    }
    Ok(kept)
}

/// `folder` resolved, when it is an absolute path to a folder inside a shared folder. Blocking.
fn folder_in_shared(folder: &str, shared: &[FolderRecord]) -> Result<PathBuf, ApiError> {
    let refused = || {
        invalid(
            "folders",
            format!("{folder} is not a folder inside a shared folder"),
        )
        .with_param("folder", folder)
    };
    let path = Path::new(folder);
    if folder.contains('\0') || !path.is_absolute() {
        return Err(refused());
    }
    let resolved = cm_platform::inspect_folder(path)
        .map(|info| plain(Path::new(&info.path)))
        .map_err(|_| refused())?;
    shared_folder(&resolved, shared).ok_or_else(refused)?;
    Ok(resolved)
}

/// The shared folder that holds `path`.
fn shared_folder<'a>(path: &Path, shared: &'a [FolderRecord]) -> Option<&'a FolderRecord> {
    shared
        .iter()
        .find(|record| is_within(path, &plain(Path::new(&record.folder.path))))
}

/// Without Windows' `\\?\` prefix, which the system adds to the paths it resolves.
pub(crate) fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{TeamColor, TeamRoleIcon};

    use super::*;

    #[test]
    fn monograms_have_one_or_two_characters_and_pictures_stay_as_they_are() {
        let text = |text: &str| TeamRoleAvatar::Text {
            text: text.to_owned(),
            color: TeamColor::Blue,
        };
        assert_eq!(avatar(text(" 監 "), None).unwrap(), text("監"));
        assert!(avatar(text("UI"), None).is_ok());
        assert!(avatar(text("駕駛"), None).is_ok());
        assert!(avatar(text("駕駛員"), None).is_err());
        assert!(avatar(text("ABC"), None).is_err());
        assert!(avatar(text(""), None).is_err());
        assert!(avatar(text("a b"), None).is_err());
        let icon = TeamRoleAvatar::Icon {
            icon: TeamRoleIcon::Security,
            color: TeamColor::Red,
        };
        assert!(avatar(icon, None).is_ok());
        let picture = TeamRoleAvatar::Image {
            version: "0123456789abcdef".to_owned(),
        };
        assert!(avatar(picture.clone(), None).is_err());
        assert!(avatar(picture.clone(), Some(&picture)).is_ok());
        let other = TeamRoleAvatar::Image {
            version: "fedcba9876543210".to_owned(),
        };
        assert!(avatar(other, Some(&picture)).is_err());
    }

    #[test]
    fn options_are_names_claude_manager_can_pass_on() {
        assert_eq!(
            option_name("model", Some(" opus ".into()))
                .unwrap()
                .as_deref(),
            Some("opus")
        );
        assert_eq!(option_name("model", Some(String::new())).unwrap(), None);
        let of_a_provider = Some("openrouter/anthropic/claude-opus-5.6:free".to_owned());
        assert_eq!(
            option_name("model", of_a_provider.clone()).unwrap(),
            of_a_provider
        );
        for refused in ["two words", "-m", "--yolo", "/x", "a\nb"] {
            assert!(
                option_name("model", Some(refused.into())).is_err(),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn folders_must_be_inside_a_shared_folder() {
        use cm_model::{Folder, FolderId, FolderIdentity};
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        let inside = shared.join("repo");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let canonical = plain(Path::new(
            &cm_platform::inspect_folder(&shared).unwrap().path,
        ));
        let records = [FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: canonical.display().to_string(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 2,
                },
                created_at: jiff::Timestamp::UNIX_EPOCH,
            },
            instances: Vec::new(),
            read_only: Vec::new(),
        }];
        let inside_text = inside.display().to_string();
        let kept = folders(vec![inside_text.clone(), inside_text.clone()], &records).unwrap();
        assert_eq!(kept, [canonical.join("repo").display().to_string()]);
        assert!(folders(vec![outside.display().to_string()], &records).is_err());
        assert!(folders(vec!["relative/path".into()], &records).is_err());
        assert!(folders(vec![inside.join("missing").display().to_string()], &records).is_err());
        let many = vec![inside_text; MAX_TEAM_FOLDERS + 1];
        assert!(folders(many, &records).is_err());
    }
}
