//! Checks of what the person gives a team, before anything is kept.

use std::path::{Path, PathBuf};

use cm_proto::{
    ApiError, MAX_FAILURES_BEFORE_SWITCH, MAX_MEMBER_CONCURRENCY, MAX_ROLE_DUTY_BYTES,
    MAX_ROLE_MONOGRAM_CHARS, MAX_ROLE_NAME_CHARS, MAX_TEAM_FOLDERS, MAX_TEAM_NAME_CHARS,
    TeamMember, TeamMemberRef, TeamRoleAvatar, TeamRules, is_role_id, is_team_id,
};
use cm_store::FolderRecord;

use super::secrets;
use crate::mcp::is_within;
use crate::team::roles::choice::Choice;

/// Longest model or effort name a role may give.
const MAX_MODEL_CHARS: usize = 128;

fn invalid(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid_request(message).with_param("field", field)
}

/// A team id as the protocol spells it; unknown ids are refused by the store.
pub(super) fn team_id(id: &str) -> Result<(), ApiError> {
    if is_team_id(id) {
        Ok(())
    } else {
        Err(invalid("team", "not a team id"))
    }
}

pub(super) fn role_id(id: &str) -> Result<(), ApiError> {
    if is_role_id(id) {
        Ok(())
    } else {
        Err(invalid("role", "not a role id"))
    }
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

pub(super) fn team_name(name: &str) -> Result<String, ApiError> {
    line("name", name, MAX_TEAM_NAME_CHARS)
}

pub(super) fn role_name(name: &str) -> Result<String, ApiError> {
    line("name", name, MAX_ROLE_NAME_CHARS)
}

/// What a role does: up to [`MAX_ROLE_DUTY_BYTES`], line breaks and tabs allowed, never a
/// secret (it goes into every member's instructions).
pub(super) fn duty(text: &str) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid("duty", "duty is empty").with_param("reason", "empty"));
    }
    if text.len() > MAX_ROLE_DUTY_BYTES {
        return Err(invalid(
            "duty",
            format!("duty is longer than {} KiB", MAX_ROLE_DUTY_BYTES / 1024),
        )
        .with_param("reason", "too_long")
        .with_param("limit", MAX_ROLE_DUTY_BYTES));
    }
    if text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\t' | '\r'))
    {
        return Err(invalid("duty", "duty has control characters").with_param("reason", "control"));
    }
    if let Some(line) = secrets::secret_line(text) {
        return Err(invalid(
            "duty",
            format!("line {line} looks like a key, token or password"),
        )
        .with_param("reason", "secret")
        .with_param("line", line));
    }
    Ok(text.to_owned())
}

/// An icon, or a monogram of 1–2 characters; a picture only as the role already has it
/// (`teams.setRoleImage` gives a new one).
pub(super) fn avatar(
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
                invalid("avatar", "a role gets a picture with teams.setRoleImage")
                    .with_param("reason", "image_unchanged_only"),
            ),
        },
    }
}

/// A model or effort name: printable ASCII without spaces, or none.
pub(super) fn option_name(field: &str, value: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() > MAX_MODEL_CHARS || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(invalid(
            field,
            format!("{field} is not a name Claude Manager can pass on"),
        ));
    }
    Ok(Some(value.to_owned()))
}

/// A model and effort a person gives one assignment, before what its member offers is
/// asked: names Claude Manager can pass on, or none.
pub(super) fn member_choice(
    model: Option<String>,
    effort: Option<String>,
) -> Result<Choice, ApiError> {
    Ok(Choice {
        model: option_name("model", model)
            .map_err(|error| error.with_param("reason", "unknown_model"))?,
        effort: option_name("effort", effort)
            .map_err(|error| error.with_param("reason", "unknown_effort"))?,
    })
}

/// Whether `worker` has `choice` in the role already: kept as it is, without asking what it
/// offers again.
pub(super) fn is_kept(current: &[TeamMember], worker: &TeamMemberRef, choice: &Choice) -> bool {
    current.iter().any(|known| {
        &known.worker == worker && known.model == choice.model && known.effort == choice.effort
    })
}

pub(super) fn rules(rules: TeamRules) -> Result<TeamRules, ApiError> {
    if (1..=MAX_FAILURES_BEFORE_SWITCH).contains(&rules.failures_before_switch) {
        Ok(rules)
    } else {
        Err(invalid(
            "failuresBeforeSwitch",
            format!("failuresBeforeSwitch is 1 to {MAX_FAILURES_BEFORE_SWITCH}"),
        ))
    }
}

pub(super) fn concurrency(value: u32) -> Result<u32, ApiError> {
    if (1..=MAX_MEMBER_CONCURRENCY).contains(&value) {
        Ok(value)
    } else {
        Err(invalid(
            "concurrency",
            format!("concurrency is 1 to {MAX_MEMBER_CONCURRENCY}"),
        ))
    }
}

/// The team's project folders, each resolved on this computer and inside a shared folder, in
/// the order given without repeats. Blocking.
pub(super) fn folders(
    folders: Vec<String>,
    shared: &[FolderRecord],
) -> Result<Vec<String>, ApiError> {
    if folders.len() > MAX_TEAM_FOLDERS {
        return Err(invalid(
            "folders",
            format!("a team has at most {MAX_TEAM_FOLDERS} folders"),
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
pub(super) fn folder_in_shared(folder: &str, shared: &[FolderRecord]) -> Result<PathBuf, ApiError> {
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
pub(super) fn shared_folder<'a>(
    path: &Path,
    shared: &'a [FolderRecord],
) -> Option<&'a FolderRecord> {
    shared
        .iter()
        .find(|record| is_within(path, &plain(Path::new(&record.folder.path))))
}

/// Without Windows' `\\?\` prefix, which the system adds to the paths it resolves.
pub(super) fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{ErrorCode, TeamColor, TeamRoleIcon};

    use super::*;

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(team_name("  Claude Manager  ").unwrap(), "Claude Manager");
        assert!(team_name(" ").is_err());
        assert!(team_name(&"團".repeat(64)).is_ok());
        assert_eq!(
            team_name(&"團".repeat(65)).unwrap_err().param("reason"),
            Some("too_long")
        );
        assert!(team_name("a\u{7}b").is_err());
        assert!(role_name(&"x".repeat(32)).is_ok());
        assert!(role_name(&"x".repeat(33)).is_err());
    }

    #[test]
    fn duties_are_bounded_and_never_secret() {
        assert!(duty("Review every change.\n\tThen report.").is_ok());
        assert!(duty(&"a".repeat(MAX_ROLE_DUTY_BYTES)).is_ok());
        assert!(duty(&"a".repeat(MAX_ROLE_DUTY_BYTES + 1)).is_err());
        assert!(duty("").is_err());
        let secret = duty("Deploy.\npassword=hunter22").unwrap_err();
        assert_eq!(
            (secret.param("reason"), secret.param("line")),
            (Some("secret"), Some("2"))
        );
    }

    #[test]
    fn monograms_have_one_or_two_characters_and_pictures_stay_as_they_are() {
        let text = |text: &str| TeamRoleAvatar::Text {
            text: text.to_owned(),
            color: TeamColor::Blue,
        };
        assert_eq!(avatar(text(" 監 "), None).unwrap(), text("監"));
        assert!(avatar(text("UI"), None).is_ok());
        assert!(avatar(text("監工"), None).is_ok());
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
    fn ids_rules_and_concurrency() {
        assert!(team_id("g12abc").is_ok());
        assert_eq!(
            team_id("../etc").unwrap_err().code,
            ErrorCode::InvalidRequest
        );
        assert!(role_id("coding").is_ok());
        assert!(role_id("rab12c").is_ok());
        assert!(role_id("r../..").is_err());
        assert!(concurrency(0).is_err());
        assert!(concurrency(1024).is_ok());
        assert!(concurrency(1025).is_err());
        let mut checked = TeamRules::default();
        assert!(rules(checked).is_ok());
        checked.failures_before_switch = 0;
        assert!(rules(checked).is_err());
        checked.failures_before_switch = 11;
        assert!(rules(checked).is_err());
        assert_eq!(
            option_name("model", Some(" opus ".into()))
                .unwrap()
                .as_deref(),
            Some("opus")
        );
        assert_eq!(option_name("model", Some(String::new())).unwrap(), None);
        assert!(option_name("model", Some("two words".into())).is_err());
    }

    #[test]
    fn a_members_choice_is_a_name_or_none_and_what_it_has_is_kept() {
        let chosen = member_choice(Some(" opus ".into()), Some(String::new())).unwrap();
        assert_eq!(
            (chosen.model.as_deref(), chosen.effort.as_deref()),
            (Some("opus"), None),
            "empty follows the role"
        );
        let refused = member_choice(Some("two words".into()), None).unwrap_err();
        assert_eq!(
            (refused.param("field"), refused.param("reason")),
            (Some("model"), Some("unknown_model"))
        );
        let refused = member_choice(None, Some("x\u{7}".into())).unwrap_err();
        assert_eq!(refused.param("reason"), Some("unknown_effort"));

        let work = TeamMemberRef::Account(cm_model::InstanceId::generate());
        let current = [TeamMember {
            worker: work.clone(),
            name: "Work".into(),
            concurrency: 1,
            running: 0,
            model: Some("sonnet[1m]".into()),
            effort: None,
        }];
        assert!(is_kept(
            &current,
            &work,
            &chosen_of(Some("sonnet[1m]"), None)
        ));
        assert!(!is_kept(
            &current,
            &work,
            &chosen_of(Some("sonnet[1m]"), Some("low"))
        ));
        let other = TeamMemberRef::Agent("a7k2".into());
        assert!(!is_kept(
            &current,
            &other,
            &chosen_of(Some("sonnet[1m]"), None)
        ));
    }

    fn chosen_of(model: Option<&str>, effort: Option<&str>) -> Choice {
        Choice {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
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
