//! A team's automatic checks and how often its 監工 is woken (`docs/role-teams.md`, owner's
//! decision 4): each project's list of checks (驗收清單, `docs/team-dispatch.md`〈任務驗收從允許
//! 清單挑〉), its old single check command, and the review policy, moved from the main account
//! to the team. The limits are those of `team.setProject` and `team.setReviewPolicy`
//! ([`crate::MAX_CHECK_TIMEOUT_MINUTES`] and the others), which old tasks still use.

use serde::{Deserialize, Serialize};

use crate::teams_dispatch::{MAX_CHECK_ID_CHARS, WorkPlatform};

/// Most checks one project lists.
pub const MAX_PROJECT_CHECKS: usize = 16;
/// Longest check name, in characters.
pub const MAX_CHECK_NAME_CHARS: usize = 80;
/// The id the project's old check command (`checkCommand`) has in its list.
pub const DEFAULT_CHECK_ID: &str = "default";

/// Whether `id` names a check: 1 to [`MAX_CHECK_ID_CHARS`] lowercase letters, digits, `-` or
/// `_`.
pub fn is_check_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_CHECK_ID_CHARS
        && id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        })
}

/// When a check of a project's list runs by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamCheckWhen {
    /// After each run of a task that reported, unless the task names its own checks.
    Task,
    /// After each merge into a goal's integration branch, before the branch moves.
    Merge,
    /// Once a goal's tasks are all merged (最後總驗收).
    Final,
}

/// One check of a project's list (驗收清單): a command only the person writes, in the app or
/// `cm`. 監工 sees the list (its `checks` tool) and names checks by id; it never writes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamCheckDef {
    /// See [`is_check_id`]; unique in the project. The old check command is [`DEFAULT_CHECK_ID`].
    pub id: String,
    /// What the app shows, at most [`MAX_CHECK_NAME_CHARS`]; the id when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    /// Run with `sh -lc` (Command Prompt on Windows) in the worktree; exit code 0 passes. At
    /// most [`crate::MAX_CHECK_COMMAND_BYTES`].
    pub command: String,
    /// 1–[`crate::MAX_CHECK_TIMEOUT_MINUTES`].
    #[serde(default = "default_timeout")]
    pub timeout_minutes: u32,
    /// Where it must run: `linux` in an account's Linux, `mac` or `windows` on this computer
    /// (when it is one). Left out: where the work is (the task's member; for a goal's
    /// integration branch, its git account's Linux).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub platform: Option<WorkPlatform>,
    /// When it runs by itself, at least one; `[task]` when left out. A task's own `checks`
    /// may name any check of the list, whatever its `when`.
    #[serde(default = "task_only")]
    pub when: Vec<TeamCheckWhen>,
}

fn default_timeout() -> u32 {
    crate::DEFAULT_CHECK_TIMEOUT_MINUTES
}

fn task_only() -> Vec<TeamCheckWhen> {
    vec![TeamCheckWhen::Task]
}

/// One project (repository folder) of a team as its tasks use it: `teams.projects`,
/// `teams.setProject`. Set only by the person in the app or `cm`; the team tools cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamsProject {
    pub team: String,
    /// The repository folder, a path on this computer inside one of the team's folders.
    pub folder: String,
    /// Run in the task's worktree after each run that reported, as `TeamProject`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_command: Option<String>,
    /// 1–[`crate::MAX_CHECK_TIMEOUT_MINUTES`].
    pub check_timeout_minutes: u32,
    /// The project's checks (驗收清單), in order; `checkCommand` is the one with id
    /// [`DEFAULT_CHECK_ID`] and `when: [task]`, kept for older apps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamCheckDef>>"))]
    pub checks: Vec<TeamCheckDef>,
}

/// Parameters of `teams.setProject`: only the fields given change; an empty command removes it.
/// `checks` replaces the whole list and may not come with `checkCommand` or
/// `checkTimeoutMinutes`, which change the check [`DEFAULT_CHECK_ID`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamsProject {
    pub team: String,
    /// A git repository in one of the team's folders.
    pub folder: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_command: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_timeout_minutes: Option<u32>,
    /// The whole list, at most [`MAX_PROJECT_CHECKS`]; an empty list removes every check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub checks: Option<Vec<TeamCheckDef>>,
}

/// How often a team's 監工 is woken for review: `teams.reviewPolicy`,
/// `teams.setReviewPolicy`. The fields mean what `TeamReviewPolicy`'s do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamsReviewPolicy {
    pub team: String,
    pub check_rounds: u32,
    pub digest_minutes: u32,
    pub digest_tasks: u32,
}

/// Parameters of `teams.setReviewPolicy`: only the fields given change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamsReviewPolicy {
    pub team: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_rounds: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub digest_minutes: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub digest_tasks: Option<u32>,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn check_ids_are_short_lowercase_words() {
        for id in ["default", "e2e", "unit_tests", "lint-mac", &"a".repeat(32)] {
            assert!(is_check_id(id), "{id}");
        }
        for id in [
            "",
            "Default",
            "run tests",
            "a/b",
            "測試",
            &"a".repeat(33),
            "$(rm)",
        ] {
            assert!(!is_check_id(id), "{id}");
        }
    }

    /// A check the app sends without `when` or a time limit runs after each task's report, for
    /// ten minutes at most.
    #[test]
    fn a_check_runs_on_tasks_for_ten_minutes_unless_it_says_otherwise() {
        let check: TeamCheckDef =
            serde_json::from_value(json!({"id": "default", "command": "just test"})).unwrap();
        assert_eq!(check.when, [TeamCheckWhen::Task]);
        assert_eq!(check.timeout_minutes, crate::DEFAULT_CHECK_TIMEOUT_MINUTES);
        assert_eq!(check.platform, None);
        let value = serde_json::to_value(&check).unwrap();
        assert_eq!(
            value,
            json!({"id": "default", "command": "just test", "timeoutMinutes": 10, "when": ["task"]})
        );
        let full: TeamCheckDef = serde_json::from_value(json!({
            "id": "e2e-mac",
            "name": "End to end on the Mac",
            "command": "just e2e",
            "timeoutMinutes": 60,
            "platform": "mac",
            "when": ["merge", "final"],
        }))
        .unwrap();
        assert_eq!(full.platform, Some(WorkPlatform::Mac));
        assert_eq!(full.when, [TeamCheckWhen::Merge, TeamCheckWhen::Final]);
        assert!(
            serde_json::from_value::<TeamCheckDef>(
                json!({"id": "x", "command": "y", "shell": "bash"})
            )
            .is_err()
        );
    }

    /// Older apps send and read `checkCommand` only; the list is left out when empty.
    #[test]
    fn a_project_without_a_list_looks_as_before() {
        let project = TeamsProject {
            team: "gaaaaa".into(),
            folder: "/repo".into(),
            check_command: None,
            check_timeout_minutes: 10,
            checks: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(&project).unwrap(),
            json!({"team": "gaaaaa", "folder": "/repo", "checkTimeoutMinutes": 10})
        );
        let set: SetTeamsProject = serde_json::from_value(
            json!({"team": "gaaaaa", "folder": "/repo", "checkCommand": "make"}),
        )
        .unwrap();
        assert_eq!(set.checks, None);
    }
}
